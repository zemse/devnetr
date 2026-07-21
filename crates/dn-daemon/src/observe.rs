//! Turning live nodes into a [`DevnetSnapshot`].
//!
//! Everything here goes through the standard beacon REST API and the standard
//! execution JSON-RPC, never a client's own metrics dialect, so one code path
//! serves all thirteen clients.

use std::time::Duration;

use dn_core::{ChainConfig, DevnetSnapshot, ForkStatus, SLOTS_PER_EPOCH};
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

/// Assemble a snapshot's chain-wide fields from the per-node observations.
///
/// The chain head is the furthest any node has got, while finality is the
/// *lowest* finalized epoch across nodes: a devnet has only really finalized
/// once every node agrees, and taking the maximum would paper over a node that
/// is stuck.
pub fn chain_wide(
    cfg: &ChainConfig,
    name: &str,
    genesis_time: u64,
    nodes: Vec<dn_core::NodeSnapshot>,
) -> DevnetSnapshot {
    let head_slot = nodes.iter().map(|n| n.head_slot).max().unwrap_or(0);
    let healthy: Vec<&dn_core::NodeSnapshot> = nodes.iter().filter(|n| n.is_healthy()).collect();

    let finalized_epoch = healthy.iter().map(|n| n.finalized_epoch).min().unwrap_or(0);
    let justified_epoch = healthy.iter().map(|n| n.justified_epoch).min().unwrap_or(0);

    let now = now_secs();
    let wall = wall_slot(genesis_time, cfg.seconds_per_slot, now);
    let current_epoch = wall / SLOTS_PER_EPOCH;

    DevnetSnapshot {
        name: name.to_string(),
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
    use dn_core::{ClClient, ElClient, NodeSnapshot, ProcessSnapshot, ProcessState};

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
            vec![node("a", 100, 5, true), node("dead", 0, 0, false)],
        );
        assert_eq!(snap.finalized_epoch, 5);
        assert_eq!(snap.healthy_nodes(), 1);
    }

    #[test]
    fn an_empty_devnet_snapshots_without_panicking() {
        let snap = chain_wide(&ChainConfig::default(), "t1", 0, vec![]);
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
