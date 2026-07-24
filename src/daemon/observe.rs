//! Turning live nodes into a [`DevnetSnapshot`].
//!
//! Everything here goes through the standard beacon REST API and the standard
//! execution JSON-RPC, never a client's own metrics dialect, so one code path
//! serves all thirteen clients.

use std::time::Duration;

use crate::core::{ChainConfig, DevnetSnapshot, ForkStatus, SLOTS_PER_EPOCH};
use serde_json::json;

/// What a single beacon node reports about the chain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BeaconStatus {
    pub head_slot: u64,
    pub justified_epoch: u64,
    pub finalized_epoch: u64,
    pub peers: u32,
}

fn client(timeout: Duration) -> anyhow::Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .timeout(timeout)
        .build()?)
}

fn parse_u64(value: Option<&serde_json::Value>) -> u64 {
    value
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse().ok())
        .or_else(|| value.and_then(|v| v.as_u64()))
        .unwrap_or(0)
}

/// Poll a beacon node's finality and peer count.
pub fn beacon_status(beacon_url: &str, timeout: Duration) -> anyhow::Result<BeaconStatus> {
    let base = beacon_url.trim_end_matches('/');
    let http = client(timeout)?;

    let finality: serde_json::Value = http
        .get(format!(
            "{base}/eth/v1/beacon/states/head/finality_checkpoints"
        ))
        .send()?
        .json()?;
    let header: serde_json::Value = http
        .get(format!("{base}/eth/v1/beacon/headers/head"))
        .send()?
        .json()?;
    let peers: serde_json::Value = http
        .get(format!("{base}/eth/v1/node/peer_count"))
        .send()?
        .json()?;

    Ok(BeaconStatus {
        head_slot: parse_u64(header.pointer("/data/header/message/slot")),
        justified_epoch: parse_u64(finality.pointer("/data/current_justified/epoch")),
        finalized_epoch: parse_u64(finality.pointer("/data/finalized/epoch")),
        peers: parse_u64(peers.pointer("/data/connected")) as u32,
    })
}

/// Whether a beacon node has opened its REST API yet.
///
/// `/eth/v1/node/version` is the cheapest endpoint every client serves and it
/// reads no chain state, so it answers the moment the HTTP server is listening
/// rather than once the node has caught up. Any failure is "not ready", since
/// a node that is still binding and a node that is refusing connections are the
/// same thing to a caller that is about to poll again.
pub fn beacon_ready(beacon_url: &str, timeout: Duration) -> bool {
    let Ok(http) = client(timeout) else {
        return false;
    };
    let url = format!("{}/eth/v1/node/version", beacon_url.trim_end_matches('/'));
    matches!(http.get(&url).send(), Ok(r) if r.status().is_success())
}

/// What a beacon node knows about one slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlotInfo {
    /// Absent when the slot was missed.
    pub proposer_index: Option<u64>,
    /// Execution block number, when the block carried a payload.
    pub block_number: Option<u64>,
    pub proposed: bool,
}

/// Ask a beacon node about one slot.
///
/// A missed slot is not an error: the standard API answers 404 for a slot with
/// no block, which is exactly the thing the slots table exists to show.
pub fn slot_info(beacon_url: &str, slot: u64, timeout: Duration) -> anyhow::Result<SlotInfo> {
    let url = format!(
        "{}/eth/v2/beacon/blocks/{slot}",
        beacon_url.trim_end_matches('/')
    );
    let resp = client(timeout)?.get(&url).send()?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(SlotInfo::default());
    }
    if !resp.status().is_success() {
        anyhow::bail!("{url} returned {}", resp.status());
    }
    let body: serde_json::Value = resp.json()?;

    Ok(SlotInfo {
        proposer_index: Some(parse_u64(body.pointer("/data/message/proposer_index"))),
        block_number: execution_block_number(&body),
        proposed: true,
    })
}

/// The execution block number inside a beacon block.
///
/// Two shapes, because ePBS moved it. Before Gloas the payload is embedded in
/// the body; from Gloas the body carries a signed header instead and the
/// payload itself arrives separately. Checking both keeps one code path across
/// the fork rather than branching on the version string, which clients spell
/// inconsistently.
fn execution_block_number(body: &serde_json::Value) -> Option<u64> {
    const PATHS: [&str; 3] = [
        "/data/message/body/execution_payload/block_number",
        "/data/message/body/signed_execution_payload_header/message/block_number",
        "/data/message/body/execution_payload_header/block_number",
    ];
    PATHS
        .iter()
        .find_map(|p| body.pointer(p))
        .map(|v| parse_u64(Some(v)))
}

/// Execution head block number and peer count.
pub fn el_status(rpc_url: &str, timeout: Duration) -> anyhow::Result<(u64, u32)> {
    let http = client(timeout)?;

    let call = |method: &str| -> anyhow::Result<serde_json::Value> {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": []});
        Ok(http.post(rpc_url).json(&body).send()?.json()?)
    };

    let block = call("eth_blockNumber")?;
    let peers = call("net_peerCount")?;

    Ok((
        hex_u64(block.get("result")),
        hex_u64(peers.get("result")) as u32,
    ))
}

/// Parse an `0x`-prefixed quantity, which is how JSON-RPC returns numbers.
fn hex_u64(value: Option<&serde_json::Value>) -> u64 {
    let Some(text) = value.and_then(|v| v.as_str()) else {
        return 0;
    };
    u64::from_str_radix(text.trim_start_matches("0x"), 16).unwrap_or(0)
}

/// The slot the wall clock is on.
///
/// This advances whether or not the chain does, so the gap against the observed
/// head is what reveals a stalled devnet.
pub fn wall_slot(genesis_time: u64, seconds_per_slot: u64, now: u64) -> u64 {
    if seconds_per_slot == 0 || now < genesis_time {
        return 0;
    }
    (now - genesis_time) / seconds_per_slot
}

/// Seconds since the unix epoch.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The fork schedule a devnet is running, with activation resolved against the
/// current epoch.
pub fn forks(cfg: &ChainConfig, current_epoch: u64) -> Vec<ForkStatus> {
    let mut forks: Vec<ForkStatus> = [
        "phase0",
        "altair",
        "bellatrix",
        "capella",
        "deneb",
        "electra",
        "fulu",
    ]
    .iter()
    .map(|name| ForkStatus {
        name: (*name).to_string(),
        epoch: Some(0),
        active: true,
    })
    .collect();

    forks.push(ForkStatus {
        name: "gloas".to_string(),
        epoch: Some(cfg.gloas_fork_epoch),
        active: current_epoch >= cfg.gloas_fork_epoch,
    });
    // Heze is scheduled but never activates on a glamsterdam devnet.
    forks.push(ForkStatus {
        name: "heze".to_string(),
        epoch: None,
        active: false,
    });
    forks
}

/// The slots table, newest first, with ages resolved against the clock.
///
/// Ages are computed here rather than stored, because they are the only part
/// of a past slot that keeps changing.
pub fn recent_slots(
    history: &[crate::core::SlotRow],
    genesis_time: u64,
    seconds_per_slot: u64,
) -> Vec<crate::core::SlotRow> {
    let now = now_secs();
    let mut rows: Vec<crate::core::SlotRow> = history
        .iter()
        .map(|row| {
            let slot_time = genesis_time + row.slot * seconds_per_slot;
            crate::core::SlotRow {
                age_secs: now.saturating_sub(slot_time),
                ..row.clone()
            }
        })
        .collect();
    rows.reverse();
    rows
}

/// Build the epochs table from accumulated tallies, newest first.
///
/// Takes tallies rather than the slots table on purpose. The slots table is a
/// fixed-size display window, so summarising it made a finished epoch appear to
/// lose slots as the window scrolled past it, reading 9/9, then 8/8, then 7/7
/// for an epoch whose history had not changed at all. An epoch is counted once,
/// when each of its slots is first observed.
pub fn recent_epochs(
    tallies: &std::collections::BTreeMap<u64, crate::daemon::devnet::EpochTally>,
    justified_epoch: u64,
    finalized_epoch: u64,
    genesis_time: u64,
    seconds_per_slot: u64,
) -> Vec<crate::core::EpochRow> {
    let now = now_secs();
    let mut rows: Vec<crate::core::EpochRow> = tallies
        .iter()
        .map(|(&epoch, tally)| {
            let epoch_start = genesis_time + epoch * SLOTS_PER_EPOCH * seconds_per_slot;
            crate::core::EpochRow {
                epoch,
                age_secs: now.saturating_sub(epoch_start),
                // A checkpoint of 0 is what a beacon node reports when nothing
                // has finalized yet, not a claim about epoch 0, so guarding on
                // it is what stops a brand new devnet from showing its first
                // epoch as already final.
                finalized: finalized_epoch > 0 && epoch <= finalized_epoch,
                justified: justified_epoch > 0 && epoch <= justified_epoch,
                proposed: tally.proposed,
                // The slots observed, not the 32 an epoch holds, so the epoch
                // in progress reads 4/4 rather than 4/32 missed.
                slots: tally.seen,
                // Proposal rate, which is what devnetr can see without asking
                // for attestation aggregates.
                participation_bps: (tally.proposed * 10_000)
                    .checked_div(tally.seen)
                    .unwrap_or(0),
            }
        })
        .collect();
    rows.reverse();
    rows
}

/// Assemble a snapshot's chain-wide fields from the per-node observations.
///
/// The chain head is the furthest any node has got, while finality is the
/// *lowest* finalized epoch across nodes: a devnet has only really finalized
/// once every node agrees, and taking the maximum would paper over a node that
/// is stuck.
pub fn chain_wide(
    cfg: &ChainConfig,
    name: &str,
    band: u16,
    genesis_time: u64,
    nodes: Vec<crate::core::NodeSnapshot>,
) -> DevnetSnapshot {
    let head_slot = nodes.iter().map(|n| n.head_slot).max().unwrap_or(0);
    let healthy: Vec<&crate::core::NodeSnapshot> =
        nodes.iter().filter(|n| n.is_healthy()).collect();

    let finalized_epoch = healthy.iter().map(|n| n.finalized_epoch).min().unwrap_or(0);
    let justified_epoch = healthy.iter().map(|n| n.justified_epoch).min().unwrap_or(0);

    let now = now_secs();
    let wall = wall_slot(genesis_time, cfg.seconds_per_slot, now);
    let current_epoch = wall / SLOTS_PER_EPOCH;

    DevnetSnapshot {
        name: name.to_string(),
        band,
        chain_id: cfg.chain_id,
        genesis_time,
        genesis_validators_root: None,
        seconds_per_slot: cfg.seconds_per_slot,
        slots_per_epoch: SLOTS_PER_EPOCH,
        observed_at: now,
        wall_slot: wall,
        head_slot,
        justified_epoch,
        finalized_epoch,
        active_validators: nodes.iter().map(|n| n.validators).sum(),
        total_validators: cfg.validator_count as u32,
        forks: forks(cfg, current_epoch),
        nodes,
        recent_slots: Vec::new(),
        recent_epochs: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{ClClient, ElClient, NodeSnapshot, ProcessSnapshot, ProcessState};

    fn node(id: &str, head: u64, finalized: u64, healthy: bool) -> NodeSnapshot {
        let state = if healthy {
            ProcessState::Running
        } else {
            ProcessState::Crashed
        };
        NodeSnapshot {
            node_id: id.into(),
            cl_client: ClClient::Lighthouse,
            el_client: ElClient::Reth,
            cl: ProcessSnapshot {
                state,
                ..Default::default()
            },
            el: ProcessSnapshot {
                state,
                ..Default::default()
            },
            vc: None,
            head_slot: head,
            justified_epoch: finalized + 1,
            finalized_epoch: finalized,
            el_block: head,
            cl_peers: 2,
            el_peers: 2,
            validators: 32,
            network_cut: false,
            beacon_url: String::new(),
            el_rpc_url: String::new(),
            engine_url: String::new(),
        }
    }

    #[test]
    fn a_node_that_is_not_listening_is_not_ready() {
        // Port 1 refuses instantly on loopback, which is the same answer a node
        // still binding its API gives. Neither may be reported as ready, and
        // neither may hang the poll loop.
        assert!(!beacon_ready(
            "http://127.0.0.1:1",
            Duration::from_millis(500)
        ));
        assert!(!beacon_ready("not a url", Duration::from_millis(500)));
    }

    fn slot_row(slot: u64, proposed: bool) -> crate::core::SlotRow {
        crate::core::SlotRow {
            slot,
            epoch: slot / SLOTS_PER_EPOCH,
            status: if proposed {
                crate::core::SlotStatus::Proposed
            } else {
                crate::core::SlotStatus::Missed
            },
            age_secs: 0,
            proposer: None,
            block_number: proposed.then_some(slot),
            confirmed_at_slot: proposed.then_some(slot + 1),
        }
    }

    #[test]
    fn the_slots_table_is_newest_first_with_ages_resolved() {
        // The dashboard reads top-down and the interesting slot is the newest.
        let history: Vec<crate::core::SlotRow> = (1..=4).map(|s| slot_row(s, true)).collect();
        let rows = recent_slots(&history, 0, 12);
        assert_eq!(
            rows.iter().map(|r| r.slot).collect::<Vec<_>>(),
            [4, 3, 2, 1]
        );
        // Older slots are older, whatever the wall clock says.
        assert!(rows[3].age_secs > rows[0].age_secs, "{rows:?}");
    }

    #[test]
    fn a_slot_in_the_future_does_not_underflow_its_age() {
        let far_future = now_secs() + 10_000;
        let rows = recent_slots(&[slot_row(1, true)], far_future, 12);
        assert_eq!(rows[0].age_secs, 0);
    }

    /// Build tallies the way `record_slots` does, one slot at a time.
    fn tally(
        slots: &[(u64, bool)],
    ) -> std::collections::BTreeMap<u64, crate::daemon::devnet::EpochTally> {
        let mut out = std::collections::BTreeMap::new();
        for &(slot, proposed) in slots {
            let e: &mut crate::daemon::devnet::EpochTally =
                out.entry(slot / SLOTS_PER_EPOCH).or_default();
            e.seen += 1;
            e.proposed += u32::from(proposed);
        }
        out
    }

    /// A partial epoch must not report the slots that have not happened yet as
    /// missed, or a healthy devnet looks like it is failing every proposal.
    #[test]
    fn a_partial_epoch_counts_only_the_slots_observed() {
        let slots: Vec<(u64, bool)> = (1..=4).map(|s| (s, true)).collect();
        let epochs = recent_epochs(&tally(&slots), 0, 0, 0, 12);

        assert_eq!(epochs.len(), 1);
        assert_eq!(epochs[0].epoch, 0);
        assert_eq!(epochs[0].proposed, 4);
        assert_eq!(epochs[0].slots, 4, "an unfinished epoch is not 32 slots");
        assert_eq!(epochs[0].participation_bps, 10_000);
    }

    #[test]
    fn a_missed_slot_shows_up_in_the_epoch_summary() {
        let epochs = recent_epochs(
            &tally(&[(1, true), (2, false), (3, true), (4, true)]),
            0,
            0,
            0,
            12,
        );
        assert_eq!(epochs[0].proposed, 3);
        assert_eq!(epochs[0].slots, 4);
        assert_eq!(epochs[0].participation_bps, 7_500);
    }

    /// The bug this table was rebuilt for: epoch counts used to be derived from
    /// the fixed-size slots window, so a finished epoch appeared to lose slots
    /// as the window scrolled past it, reading 9/9, then 8/8, then 7/7 for an
    /// epoch whose history had not changed at all. Tallies are accumulated, so
    /// a past epoch is immutable no matter how far the chain moves on.
    #[test]
    fn a_finished_epoch_does_not_shrink_as_the_chain_advances() {
        let mut tallies = tally(&(1..=31).map(|s| (s, true)).collect::<Vec<_>>());
        let first = recent_epochs(&tallies, 0, 0, 0, 12);
        assert_eq!(
            (first[0].epoch, first[0].proposed, first[0].slots),
            (0, 31, 31)
        );

        // Three more epochs go by, far more than the 64-slot slots window.
        for slot in 32..=127u64 {
            let e: &mut crate::daemon::devnet::EpochTally =
                tallies.entry(slot / SLOTS_PER_EPOCH).or_default();
            e.seen += 1;
            e.proposed += 1;
        }

        let later = recent_epochs(&tallies, 0, 0, 0, 12);
        let epoch_0 = later.iter().find(|r| r.epoch == 0).unwrap();
        assert_eq!(
            (epoch_0.proposed, epoch_0.slots),
            (31, 31),
            "epoch 0 rewrote its own history"
        );
    }

    #[test]
    fn epochs_are_newest_first_and_carry_finality() {
        // Four epochs of history on a chain that has justified epoch 2 and
        // finalized epoch 1, which is the usual one-epoch lag between them.
        let slots: Vec<(u64, bool)> = (1..=127).map(|s| (s, true)).collect();
        let epochs = recent_epochs(&tally(&slots), 2, 1, 0, 12);
        let by_epoch = |e: u64| epochs.iter().find(|r| r.epoch == e).unwrap();

        assert_eq!(epochs.first().unwrap().epoch, 3, "newest first");
        assert!(epochs.windows(2).all(|w| w[0].epoch > w[1].epoch));

        assert!(by_epoch(1).finalized, "epoch 1 is the finalized checkpoint");
        assert!(by_epoch(0).finalized, "and everything before it");
        assert!(!by_epoch(2).finalized, "epoch 2 is only justified");
        assert!(by_epoch(2).justified);
        assert!(!by_epoch(3).justified, "the current epoch is neither");
    }

    /// A beacon node reports checkpoint 0 when nothing has finalized, so a
    /// devnet nine slots old must not claim its first epoch is already final.
    #[test]
    fn a_brand_new_devnet_has_finalized_nothing() {
        let slots: Vec<(u64, bool)> = (1..=9).map(|s| (s, true)).collect();
        let epochs = recent_epochs(&tally(&slots), 0, 0, 0, 12);
        assert!(!epochs[0].finalized, "epoch 0 finalized at genesis");
        assert!(!epochs[0].justified, "epoch 0 justified at genesis");
    }

    #[test]
    fn an_empty_history_summarises_to_nothing() {
        assert!(recent_slots(&[], 0, 12).is_empty());
        assert!(recent_epochs(&Default::default(), 0, 0, 0, 12).is_empty());
    }

    /// ePBS moved the execution payload out of the block body, so both shapes
    /// have to resolve or the slots table loses its block numbers at the fork.
    #[test]
    fn the_execution_block_number_is_found_either_side_of_the_fork() {
        let pre = json!({"data":{"message":{"body":{"execution_payload":{"block_number":"42"}}}}});
        assert_eq!(execution_block_number(&pre), Some(42));

        let epbs = json!({"data":{"message":{"body":{
            "signed_execution_payload_header":{"message":{"block_number":"77"}}}}}});
        assert_eq!(execution_block_number(&epbs), Some(77));

        let neither = json!({"data":{"message":{"body":{}}}});
        assert_eq!(execution_block_number(&neither), None);
    }

    #[test]
    fn wall_slot_advances_with_the_clock() {
        assert_eq!(wall_slot(1000, 12, 1000), 0);
        assert_eq!(wall_slot(1000, 12, 1011), 0);
        assert_eq!(wall_slot(1000, 12, 1012), 1);
        assert_eq!(wall_slot(1000, 12, 1132), 11);
    }

    #[test]
    fn wall_slot_before_genesis_is_zero_not_an_underflow() {
        assert_eq!(wall_slot(1000, 12, 500), 0);
        assert_eq!(
            wall_slot(1000, 0, 5000),
            0,
            "a zero slot time must not divide by zero"
        );
    }

    #[test]
    fn hex_quantities_parse_the_way_json_rpc_sends_them() {
        assert_eq!(hex_u64(Some(&json!("0x1a"))), 26);
        assert_eq!(hex_u64(Some(&json!("0x0"))), 0);
        assert_eq!(hex_u64(None), 0);
        assert_eq!(hex_u64(Some(&json!("garbage"))), 0);
    }

    #[test]
    fn beacon_numbers_parse_from_strings_or_numbers() {
        // The spec says strings, but not every client is disciplined about it.
        assert_eq!(parse_u64(Some(&json!("42"))), 42);
        assert_eq!(parse_u64(Some(&json!(42))), 42);
        assert_eq!(parse_u64(None), 0);
    }

    #[test]
    fn chain_head_is_the_furthest_node() {
        let cfg = ChainConfig::default();
        let snap = chain_wide(
            &cfg,
            "t1",
            0,
            0,
            vec![node("a", 100, 2, true), node("b", 90, 2, true)],
        );
        assert_eq!(snap.head_slot, 100);
    }

    #[test]
    fn finality_is_the_worst_healthy_node_not_the_best() {
        // A devnet where one node is stuck two epochs back has not finalized
        // to that point, and taking the max would hide exactly that.
        let cfg = ChainConfig::default();
        let snap = chain_wide(
            &cfg,
            "t1",
            0,
            0,
            vec![node("a", 100, 5, true), node("b", 100, 3, true)],
        );
        assert_eq!(snap.finalized_epoch, 3);
    }

    #[test]
    fn a_crashed_node_does_not_drag_finality_down() {
        // A dead node reports epoch 0 forever; counting it would make the whole
        // devnet look permanently unfinalized.
        let cfg = ChainConfig::default();
        let snap = chain_wide(
            &cfg,
            "t1",
            0,
            0,
            vec![node("a", 100, 5, true), node("dead", 0, 0, false)],
        );
        assert_eq!(snap.finalized_epoch, 5);
        assert_eq!(snap.healthy_nodes(), 1);
    }

    #[test]
    fn an_empty_devnet_snapshots_without_panicking() {
        let snap = chain_wide(&ChainConfig::default(), "t1", 0, 0, vec![]);
        assert_eq!(snap.head_slot, 0);
        assert_eq!(snap.finalized_epoch, 0);
        assert!(!snap.is_finalizing());
    }

    #[test]
    fn gloas_activates_at_its_configured_epoch() {
        let cfg = ChainConfig {
            gloas_fork_epoch: 38,
            ..Default::default()
        };
        let before = forks(&cfg, 37);
        let gloas = before.iter().find(|f| f.name == "gloas").unwrap();
        assert!(!gloas.active, "gloas must not activate an epoch early");

        let after = forks(&cfg, 38);
        assert!(after.iter().find(|f| f.name == "gloas").unwrap().active);
        assert_eq!(after.last().unwrap().name, "heze");
        assert!(!after.last().unwrap().active, "heze never activates here");
    }

    #[test]
    fn every_pre_gloas_fork_is_active_from_genesis() {
        let forks = forks(&ChainConfig::default(), 0);
        for name in [
            "phase0",
            "altair",
            "bellatrix",
            "capella",
            "deneb",
            "electra",
            "fulu",
        ] {
            let f = forks.iter().find(|f| f.name == name).unwrap();
            assert!(f.active, "{name} should be active at genesis");
        }
    }
}
