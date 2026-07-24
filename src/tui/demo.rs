//! A synthetic devnet, for tests and for `dn tui --demo`.
//!
//! Deliberately not all-green: it carries a crashed execution client, a lagging
//! node and a partitioned node, because those are the states the dashboard
//! exists to make obvious.

use crate::core::{
    ClClient, DevnetSnapshot, DevnetSummary, ElClient, EpochRow, ForkStatus, NodeSnapshot,
    ProcessSnapshot, ProcessState, Runtime, SlotRow, SlotStatus,
};

const SECONDS_PER_SLOT: u64 = 12;
const SLOTS_PER_EPOCH: u64 = 32;
const WALL_SLOT: u64 = 1157;
const HEAD_SLOT: u64 = 1155;

/// A realistic four-node devnet snapshot.
#[doc(hidden)]
pub fn demo_snapshot() -> DevnetSnapshot {
    DevnetSnapshot {
        name: "glamsterdam-local".into(),
        band: 0,
        chain_id: 7_088_181,
        genesis_time: 1_763_000_000,
        genesis_validators_root: Some(
            "0x9f1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f8".into(),
        ),
        seconds_per_slot: SECONDS_PER_SLOT,
        slots_per_epoch: SLOTS_PER_EPOCH,
        observed_at: 1_763_000_000 + WALL_SLOT * 12,
        wall_slot: WALL_SLOT,
        head_slot: HEAD_SLOT,
        justified_epoch: 34,
        finalized_epoch: 33,
        active_validators: 240,
        total_validators: 256,
        forks: forks(),
        nodes: nodes(),
        recent_slots: recent_slots(),
        recent_epochs: recent_epochs(),
    }
}

/// The same devnet as one row of a list, so `--demo` has something to draw when
/// the user backs out to the picker.
#[doc(hidden)]
pub fn demo_summary() -> DevnetSummary {
    let snapshot = demo_snapshot();
    DevnetSummary {
        name: snapshot.name.clone(),
        band: snapshot.band,
        nodes: snapshot.nodes.len(),
        running: snapshot.healthy_nodes() == snapshot.nodes.len(),
        started_at: snapshot.genesis_time,
    }
}

/// A plausible log tail, so `--demo` shows the pane doing its job rather than
/// an empty box.
#[doc(hidden)]
pub fn demo_logs(node: &str, stream: crate::tui::LogStream) -> Vec<String> {
    let what = match stream {
        crate::tui::LogStream::Cl => {
            "INFO Synced   slot: 1155, block: 0xb4c5\u{2026}, epoch: 36, peers: 3"
        }
        crate::tui::LogStream::El => {
            "INFO Imported new potential chain segment number=1014882 hash=0x8f21\u{2026}"
        }
        crate::tui::LogStream::Vc => {
            "INFO Successfully published attestations slot: 1155, count: 64"
        }
    };
    (0..12)
        .map(|i| format!("2025-11-13T02:13:{:02}Z {node} {what}", 20 + i))
        .collect()
}

fn forks() -> Vec<ForkStatus> {
    let activated = |name: &str, epoch: u64| ForkStatus {
        name: name.into(),
        epoch: Some(epoch),
        active: true,
    };
    vec![
        activated("phase0", 0),
        activated("deneb", 0),
        activated("electra", 0),
        activated("fulu", 1),
        activated("gloas", 4),
        ForkStatus {
            name: "heze".into(),
            epoch: Some(64),
            active: false,
        },
        ForkStatus {
            name: "eip7928".into(),
            epoch: None,
            active: false,
        },
    ]
}

fn running(runtime: Runtime, pid: u32, version: &str) -> ProcessSnapshot {
    ProcessSnapshot {
        state: ProcessState::Running,
        runtime,
        pid: Some(pid),
        restarts: 0,
        version: Some(version.into()),
    }
}

fn nodes() -> Vec<NodeSnapshot> {
    vec![
        NodeSnapshot {
            node_id: "lighthouse-reth-1".into(),
            cl_client: ClClient::Lighthouse,
            el_client: ElClient::Reth,
            cl: running(Runtime::Host, 41_201, "Lighthouse/v7.1.0-1a2b3c4"),
            el: running(Runtime::Host, 41_202, "reth/v1.5.1-9acd642"),
            vc: Some(running(Runtime::Host, 41_203, "Lighthouse/v7.1.0-1a2b3c4")),
            head_slot: 1155,
            justified_epoch: 34,
            finalized_epoch: 33,
            el_block: 1_014_882,
            cl_peers: 3,
            el_peers: 3,
            validators: 64,
            network_cut: false,
            beacon_url: "http://127.0.0.1:5052".into(),
            el_rpc_url: "http://127.0.0.1:8545".into(),
            engine_url: "http://127.0.0.1:8551".into(),
        },
        NodeSnapshot {
            node_id: "prysm-geth-1".into(),
            cl_client: ClClient::Prysm,
            el_client: ElClient::Geth,
            cl: running(Runtime::Host, 41_301, "Prysm/v6.0.4-f00dcafe"),
            el: running(Runtime::Host, 41_302, "Geth/v1.16.2-deadbeef"),
            vc: Some(running(Runtime::Host, 41_303, "Prysm/v6.0.4-f00dcafe")),
            // Trailing the chain head by a few slots: the case the lag column
            // exists to surface.
            head_slot: 1148,
            justified_epoch: 34,
            finalized_epoch: 33,
            el_block: 1_014_875,
            cl_peers: 3,
            el_peers: 2,
            validators: 64,
            network_cut: false,
            beacon_url: "http://127.0.0.1:5152".into(),
            el_rpc_url: "http://127.0.0.1:8645".into(),
            engine_url: "http://127.0.0.1:8651".into(),
        },
        NodeSnapshot {
            node_id: "teku-besu-1".into(),
            cl_client: ClClient::Teku,
            el_client: ElClient::Besu,
            cl: running(Runtime::Docker, 41_401, "teku/v25.6.0"),
            el: ProcessSnapshot {
                state: ProcessState::Crashed,
                runtime: Runtime::Docker,
                pid: None,
                restarts: 3,
                version: Some("besu/v25.6.0".into()),
            },
            vc: Some(ProcessSnapshot {
                state: ProcessState::Starting,
                runtime: Runtime::Docker,
                pid: Some(41_403),
                restarts: 1,
                version: None,
            }),
            head_slot: 1140,
            justified_epoch: 34,
            finalized_epoch: 33,
            el_block: 1_014_860,
            cl_peers: 2,
            el_peers: 0,
            validators: 64,
            network_cut: false,
            beacon_url: "http://127.0.0.1:5252".into(),
            el_rpc_url: "http://127.0.0.1:8745".into(),
            engine_url: "http://127.0.0.1:8751".into(),
        },
        NodeSnapshot {
            node_id: "grandine-erigon-1".into(),
            cl_client: ClClient::Grandine,
            el_client: ElClient::Erigon,
            cl: running(Runtime::Host, 41_501, "Grandine/v1.1.4"),
            el: running(Runtime::Host, 41_502, "erigon/v3.0.9"),
            // Grandine runs validators in-process, so there is no separate vc.
            vc: None,
            head_slot: 1102,
            justified_epoch: 33,
            finalized_epoch: 32,
            el_block: 1_014_822,
            cl_peers: 0,
            el_peers: 0,
            validators: 48,
            network_cut: true,
            beacon_url: "http://127.0.0.1:5352".into(),
            el_rpc_url: "http://127.0.0.1:8845".into(),
            engine_url: "http://127.0.0.1:8851".into(),
        },
    ]
}

/// As many epochs as the daemon keeps, so the demo fills a tall terminal the
/// way a running devnet does rather than trailing off after a handful of rows.
const EPOCH_HISTORY: u64 = 32;

fn recent_epochs() -> Vec<EpochRow> {
    let head = WALL_SLOT / SLOTS_PER_EPOCH;
    let into = WALL_SLOT % SLOTS_PER_EPOCH;

    (head.saturating_sub(EPOCH_HISTORY - 1)..=head)
        .rev()
        .map(|epoch| {
            // The epoch in progress counts the slots it has had, not the 32 it
            // will end with, which is what the daemon reports.
            let slots = if epoch == head {
                into as u32
            } else {
                SLOTS_PER_EPOCH as u32
            };
            // A miss every few epochs, so the table shows both states.
            let missed = u32::from(epoch % 3 == 0).min(slots);
            EpochRow {
                epoch,
                age_secs: (WALL_SLOT.saturating_sub(epoch * SLOTS_PER_EPOCH)) * SECONDS_PER_SLOT,
                finalized: epoch + 3 <= head,
                justified: epoch < head,
                proposed: slots - missed,
                slots,
                participation_bps: 9_800 + (epoch as u32 % 5) * 30,
            }
        })
        .collect()
}

fn recent_slots() -> Vec<SlotRow> {
    let proposers = [
        "lighthouse-reth-1",
        "prysm-geth-1",
        "teku-besu-1",
        "grandine-erigon-1",
    ];
    let statuses = [
        SlotStatus::Scheduled,
        SlotStatus::Scheduled,
        SlotStatus::Proposed,
        SlotStatus::Proposed,
        SlotStatus::Missed,
        SlotStatus::Proposed,
        SlotStatus::Proposed,
        SlotStatus::Orphaned,
        SlotStatus::Proposed,
        SlotStatus::Proposed,
        SlotStatus::Proposed,
        SlotStatus::Missed,
    ];
    statuses
        .into_iter()
        .enumerate()
        .map(|(i, status)| {
            let slot = WALL_SLOT - i as u64;
            SlotRow {
                slot,
                epoch: slot / SLOTS_PER_EPOCH,
                status,
                age_secs: i as u64 * SECONDS_PER_SLOT,
                proposer: match status {
                    // Nothing to attribute a future slot to yet.
                    SlotStatus::Scheduled => None,
                    _ => Some(proposers[i % proposers.len()].to_string()),
                },
                block_number: match status {
                    SlotStatus::Proposed => Some(1_014_882 - i as u64),
                    _ => None,
                },
                // The newest proposed block is deliberately left unconfirmed:
                // the rule takes about a slot, so the top of a live table
                // almost always has one waiting, and the layout has to look
                // right with a gap in the shield column rather than only when
                // every row is filled in.
                confirmed_at_slot: match status {
                    SlotStatus::Proposed if i > 2 => Some(slot + 1),
                    _ => None,
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_exercises_every_interesting_state() {
        let s = demo_snapshot();
        assert_eq!(s.current_epoch(), 36);
        assert_eq!(s.head_lag(), 2);
        assert_eq!(
            s.healthy_nodes(),
            3,
            "one node has a crashed execution client"
        );
        assert!(s.nodes.iter().any(|n| n.network_cut));
        assert!(s.nodes.iter().any(|n| n.vc.is_none()));
        assert!(s.forks.iter().any(|f| !f.active));
        assert!(s
            .recent_slots
            .iter()
            .any(|r| r.status == SlotStatus::Missed));
    }
}
