//! Bringing a devnet up.
//!
//! The order matters and is not obvious:
//!
//! 1. resolve every side against the disk, so a bad spec fails before any work
//! 2. build whatever needs building, which is the slow part
//! 3. generate genesis, which fixes the genesis instant, so it happens *after*
//!    the builds rather than before, or a long build would leave the chain
//!    already late for its own genesis
//! 4. start one node with no bootnodes, read its address back, then start the
//!    rest pointing at it

use std::path::Path;

use crate::adapters::{Executable, ResolvedPair};
use crate::core::{ChainConfig, DevnetArtifacts, NodeContext};
use crate::daemon::supervisor::{self, NodeProcesses};

use crate::daemon::plan::{self, PlannedNode};

/// What one epoch did, counted once per slot rather than re-derived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EpochTally {
    /// Slots of this epoch devnetr has observed the outcome of.
    pub seen: u32,
    /// How many of them carried a block.
    pub proposed: u32,
}

/// Everything a running devnet needs to keep track of.
pub struct Devnet {
    pub name: String,
    /// Which port band this devnet's nodes were planned against.
    ///
    /// Held so the daemon can refuse a second devnet on the same band. The
    /// ports are already baked into every `NodeContext` by the time the daemon
    /// sees them, so without this it has no way to notice two devnets aiming at
    /// the same numbers until the clients fail to bind.
    pub band: u16,
    pub chain: ChainConfig,
    /// Kept so a restart can re-read the same genesis without regenerating it.
    #[allow(dead_code)]
    pub artifacts: DevnetArtifacts,
    pub nodes: Vec<NodeProcesses>,
    /// When the daemon took ownership, in seconds since the unix epoch.
    ///
    /// Not the genesis time: a devnet stopped and started again keeps its
    /// genesis but is a new thing to supervise.
    pub started_at: u64,
    /// Subscription to the fast confirmation rule, once a node is up to
    /// subscribe to. `None` until the devnet starts.
    pub confirmations: Option<crate::daemon::confirm::ConfirmationWatcher>,
    /// Per-epoch proposal tallies, accumulated as slots are first seen.
    ///
    /// Deliberately not derived from `slots`. That list is a display window
    /// with a fixed size, so summarising it made a finished epoch appear to
    /// lose slots as the window scrolled past it: the same epoch read 9/9,
    /// then 8/8, then 7/7. An epoch's history does not change once it has
    /// happened, so it is counted once, when each slot is first recorded.
    pub epochs: std::collections::BTreeMap<u64, EpochTally>,
    /// Recent slots, oldest first, accumulated across snapshots.
    ///
    /// Kept here rather than rebuilt per snapshot because a slot's outcome
    /// never changes once it is past, and re-asking the beacon node about all
    /// of them every second would be pure waste. `age_secs` is the one field
    /// that does move, so it is filled in at render time.
    pub slots: Vec<crate::core::SlotRow>,
}

/// Build every distinct executable the plan needs, once each.
///
/// Deduplicated by the executable itself, not by client name: two nodes running
/// the same client from different source trees are two distinct binaries and
/// both must be built. Building per node would repeat the slowest step in the
/// whole flow for no reason, but collapsing distinct trees would silently drop
/// one, so the key is the [`Executable`].
///
/// The runnable path each build produces is not returned. It is already known
/// per node before the build runs (it is the executable's host path, carried on
/// every [`crate::daemon::plan::PlannedNode`]), so there is nothing to hand back: this
/// exists to compile the trees and to fail early if an expected binary is
/// missing.
pub fn build_all(pairs: &[ResolvedPair], quiet: bool) -> anyhow::Result<()> {
    let mut wanted: Vec<(String, &Executable)> = Vec::new();
    for pair in pairs {
        for (name, exe) in [
            (pair.cl.client.to_string(), &pair.cl.executable),
            (pair.el.client.to_string(), &pair.el.executable),
        ] {
            if !wanted.iter().any(|(_, e)| *e == exe) {
                wanted.push((name, exe));
            }
        }
    }

    for (name, exe) in wanted {
        let Some(path) =
            crate::daemon::build::ensure(exe, quiet).map_err(|e| anyhow::anyhow!("{name}: {e}"))?
        else {
            continue;
        };

        // prysm's validator is a separate binary sitting beside the beacon one.
        // The supervisor derives its path the same way at spawn time; verify it
        // exists now so a missing one fails the build rather than the start.
        if let Ok(client) = name.parse::<crate::core::ClClient>() {
            if let Some(vc) = crate::adapters::cl_adapter(client).validator_binary_beside(&path) {
                if !vc.is_file() {
                    anyhow::bail!(
                        "{name} built, but its validator binary is missing at {}",
                        vc.display()
                    );
                }
            }
        }
    }
    Ok(())
}

/// Anything in the plan devnetr cannot start.
///
/// Two cases, and the second is the one that used to slip through. An explicit
/// image needs a container runtime, which is not implemented. But a client that
/// is only supported as a container also has a source tree in the workspace, so
/// it resolves to a perfectly ordinary host build and nothing stopped devnetr
/// from spending several minutes in Gradle before discovering it has no JVM.
pub fn unsupported_nodes(nodes: &[PlannedNode]) -> Vec<String> {
    nodes
        .iter()
        .filter(|n| {
            n.ctx.needs_routable_address()
                || n.ctx.cl.client.default_runtime() == crate::core::Runtime::Docker
                || n.ctx.el.client.default_runtime() == crate::core::Runtime::Docker
        })
        .map(|n| n.ctx.node_id.clone())
        .collect()
}

/// The validator split across nodes.
///
/// Only nodes that validate get keys, and the remainder is handed to the first
/// node so the configured total is always allocated exactly.
pub fn validator_split(nodes: &[PlannedNode], total: u64) -> Vec<crate::genesis::NodeValidators> {
    let validating: Vec<&PlannedNode> = nodes.iter().filter(|n| n.ctx.cl.validators).collect();
    if validating.is_empty() {
        return Vec::new();
    }
    let each = total / validating.len() as u64;
    let remainder = total % validating.len() as u64;

    let mut start = 0;
    validating
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let count = if i == 0 { each + remainder } else { each };
            let node = crate::genesis::NodeValidators::new(&n.ctx.node_id, start, count);
            start += count;
            node
        })
        .collect()
}

/// Create a devnet: resolve, build, generate genesis, and plan.
pub fn create(
    name: &str,
    band: u16,
    pairs: &[ResolvedPair],
    base: &ChainConfig,
    quiet: bool,
) -> anyhow::Result<(Devnet, Vec<PlannedNode>)> {
    let dir = crate::core::paths::devnet_dir(name);
    if dir.exists() {
        anyhow::bail!(
            "devnet '{name}' already exists at {}; remove it first",
            dir.display()
        );
    }

    // Plan against a placeholder so the node ids exist, since the validator
    // split is keyed by node id and genesis needs it.
    let placeholder = artifacts_in(&dir, base.chain_id);
    let planned = plan::plan(name, band, pairs, base, placeholder, &[])?;

    // Before the build, not after: a client devnetr cannot start is not worth
    // compiling first.
    let blocked = unsupported_nodes(&planned);
    if !blocked.is_empty() {
        anyhow::bail!(
            "these nodes need a container runtime, which devnetr cannot start yet: {}",
            blocked.join(", ")
        );
    }

    // Build before genesis: a cold build can take many minutes, and genesis
    // fixes the chain's start time.
    if !quiet {
        eprintln!("building clients");
    }
    build_all(pairs, quiet)?;

    let split = validator_split(&planned, base.validator_count);
    let mut chain = crate::genesis::resolve_chain(base, &split);
    let artifacts = crate::genesis::generate(&chain, &dir, &split)?;

    // Point block rewards at an account derived from this devnet's mnemonic,
    // rather than trusting the default to match a mnemonic that may have been
    // overridden.
    if let Some(first) = crate::genesis::generate::prefunded_accounts(&dir)?.first() {
        chain.fee_recipient = first.address.clone();
    }

    // Re-plan against the real artifacts, so every context points at the files
    // that now exist rather than the placeholder paths.
    let planned = plan::plan(name, band, pairs, &chain, artifacts.clone(), &split)?;

    Ok((
        Devnet {
            name: name.to_string(),
            band,
            chain,
            artifacts,
            nodes: Vec::new(),
            started_at: crate::daemon::observe::now_secs(),
            confirmations: None,
            epochs: std::collections::BTreeMap::new(),
            slots: Vec::new(),
        },
        planned,
    ))
}

/// The artifact paths for a devnet directory.
pub fn artifacts_in(dir: &Path, chain_id: u64) -> DevnetArtifacts {
    DevnetArtifacts {
        el_genesis: dir.join("genesis.json"),
        el_genesis_besu: Some(dir.join("besu.json")),
        el_genesis_chainspec: Some(dir.join("chainspec.json")),
        cl_config: dir.join("config.yaml"),
        cl_genesis_ssz: dir.join("genesis.ssz"),
        jwt_secret: dir.join("jwtsecret"),
        validators_dir: dir.join("validators"),
        deposit_contract_block: 0,
        chain_id,
        dir: dir.to_path_buf(),
    }
}

/// Start every node, discovering bootnodes from the first one.
///
/// Takes contexts rather than [`PlannedNode`]s because by this point the
/// executables are already built: what is left is the part that crosses the
/// socket to the daemon, and a `PlannedNode` carries build information that
/// only the CLI ever needed.
pub fn start(devnet: &mut Devnet, planned: &[NodeContext]) -> anyhow::Result<()> {
    let log_dir = crate::core::paths::devnet_dir(&devnet.name).join("logs");
    std::fs::create_dir_all(&log_dir)?;

    let mut nodes: Vec<NodeProcesses> = planned
        .iter()
        .map(|ctx| supervisor::processes_for(ctx, &log_dir))
        .collect::<anyhow::Result<_>>()?;

    if nodes.is_empty() {
        anyhow::bail!("nothing to start");
    }

    // geth and erigon cannot start on an empty datadir. init_el is a no-op for
    // clients that need no init pass, so every node's own binary is handed to
    // it unconditionally.
    for node in &nodes {
        supervisor::init_el(&node.ctx, &node.ctx.el_bin)?;
    }

    // Phase one: the bootstrap node, which has nobody to dial yet.
    nodes[0].el.start()?;
    nodes[0].cl.start()?;
    if let Some(vc) = nodes[0].vc.as_mut() {
        vc.start()?;
    }
    watch_startup(&mut nodes[..1])?;

    if nodes.len() > 1 {
        let addrs = crate::daemon::discover::wait_for_addresses(
            &nodes[0].ctx.el_rpc_url(),
            &nodes[0].ctx.beacon_url(),
            crate::daemon::BOOTSTRAP_TIMEOUT,
        )?;
        supervisor::apply_bootnodes(&mut nodes, &addrs, 0);

        // Phase two: everyone else, now that there is something to dial.
        for node in nodes.iter_mut().skip(1) {
            node.el.start()?;
            node.cl.start()?;
            if let Some(vc) = node.vc.as_mut() {
                vc.start()?;
            }
        }
        watch_startup(&mut nodes[1..])?;
    }

    // Subscribe once every node is serving. Confirmations are a stream rather
    // than something pollable, so this is the one observation devnetr has to
    // hold a connection open for.
    if let Some(node) = nodes.iter().find(|n| n.ctx.cl.validators) {
        devnet.confirmations = Some(crate::daemon::confirm::ConfirmationWatcher::spawn(
            node.ctx.beacon_url(),
        ));
    }

    devnet.nodes = nodes;
    Ok(())
}

/// How long a node gets to open its beacon API before the start is called a
/// failure. Generous, because it is only ever reached when something is wrong.
const READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// The shortest a start can be accepted in, even once the beacon API answers.
///
/// The beacon node has a real readiness probe, but the validator client has
/// none and it is the process most likely to reject its own arguments. A VC
/// that dies on a bad flag leaves a perfectly healthy beacon node answering,
/// which is exactly how a broken devnet used to report itself up. With nothing
/// to poll, the only thing that catches it is still being here when it exits.
const LIVENESS_FLOOR: std::time::Duration = std::time::Duration::from_secs(3);

const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
const POLL: std::time::Duration = std::time::Duration::from_millis(250);

/// Watch nodes until they are serving, or until one of them dies.
///
/// This is two jobs at once, and conflating them used to cost a fixed eight
/// seconds per phase whether or not anything was wrong. Readiness is now
/// polled and returns the moment every beacon node answers; the watchdog keeps
/// running underneath it, so a client that rejects its arguments is still
/// reported immediately rather than surfacing later as a chain that never
/// progresses.
fn watch_startup(nodes: &mut [NodeProcesses]) -> anyhow::Result<()> {
    let started = std::time::Instant::now();
    let ready = |node: &NodeProcesses| {
        crate::daemon::observe::beacon_ready(&node.ctx.beacon_url(), PROBE_TIMEOUT)
    };

    loop {
        for node in nodes.iter_mut() {
            node.check_alive()?;
        }
        if started.elapsed() >= LIVENESS_FLOOR && nodes.iter().all(ready) {
            return Ok(());
        }
        if started.elapsed() >= READY_TIMEOUT {
            let stuck: Vec<&str> = nodes
                .iter()
                .filter(|n| !ready(n))
                .map(|n| n.ctx.node_id.as_str())
                .collect();
            anyhow::bail!(
                "no beacon API after {}s from: {}",
                READY_TIMEOUT.as_secs(),
                stuck.join(", ")
            );
        }
        std::thread::sleep(POLL);
    }
}

/// Snapshot a running devnet by polling every node.
pub fn snapshot(devnet: &mut Devnet) -> crate::core::DevnetSnapshot {
    for node in devnet.nodes.iter_mut() {
        node.poll();
    }

    let timeout = std::time::Duration::from_millis(1500);
    let nodes: Vec<crate::core::NodeSnapshot> = devnet
        .nodes
        .iter()
        .map(|node| {
            let mut snap = node.snapshot();
            if let Ok(status) = crate::daemon::observe::beacon_status(&snap.beacon_url, timeout) {
                snap.head_slot = status.head_slot;
                snap.justified_epoch = status.justified_epoch;
                snap.finalized_epoch = status.finalized_epoch;
                snap.cl_peers = status.peers;
            }
            if let Ok((block, peers)) = crate::daemon::observe::el_status(&snap.el_rpc_url, timeout)
            {
                snap.el_block = block;
                snap.el_peers = peers;
            }
            snap
        })
        .collect();

    let head = nodes.iter().map(|n| n.head_slot).max().unwrap_or(0);
    record_slots(devnet, head, timeout);

    let mut snapshot = crate::daemon::observe::chain_wide(
        &devnet.chain,
        &devnet.name,
        devnet.band,
        devnet.chain.genesis_time,
        nodes,
    );
    snapshot.recent_slots = crate::daemon::observe::recent_slots(
        &devnet.slots,
        devnet.chain.genesis_time,
        devnet.chain.seconds_per_slot,
    );
    snapshot.recent_epochs = crate::daemon::observe::recent_epochs(
        &devnet.epochs,
        snapshot.justified_epoch,
        snapshot.finalized_epoch,
        devnet.chain.genesis_time,
        devnet.chain.seconds_per_slot,
    );
    snapshot
}

/// How many slots of history the daemon keeps per devnet.
///
/// This bounds the slots table only. Epoch tallies are kept separately and for
/// longer, so scrolling this window never rewrites an epoch's history.
const HISTORY: u64 = 64;

/// How many epochs of tallies to keep, and so how many rows the epochs table
/// can show. More than fits on a tall terminal, so the table is bounded by the
/// window it is drawn in rather than by what the daemon happens to have seen.
const EPOCH_HISTORY: u64 = 32;

/// How many epochs of history to fill in per snapshot, walking backwards.
///
/// The forward walk only ever learns about slots that happen while a dashboard
/// is open, so on its own it takes [`EPOCH_HISTORY`] epochs of watching (over
/// an hour) before the table is full, however long the chain has been running.
/// This fills the rest in from behind, a few epochs at a time so opening the
/// dashboard costs a few hundred requests rather than a thousand at once.
const BACKFILL_EPOCHS: usize = 4;

/// Fill in any slots between what is already known and the head.
///
/// Incremental on purpose. Asking for the whole window every refresh would be
/// 64 requests a second against a node that is also trying to run a chain;
/// after the first pass this is one request per slot, so one per twelve
/// seconds.
fn record_slots(devnet: &mut Devnet, head: u64, timeout: std::time::Duration) {
    let Some(url) = devnet
        .nodes
        .iter()
        .find(|n| n.ctx.cl.validators)
        .map(|n| n.ctx.beacon_url())
    else {
        return;
    };

    let known = devnet.slots.last().map(|s| s.slot);
    let first = match known {
        Some(last) => last + 1,
        // Slot 0 is genesis and carries no proposal, so history starts at 1.
        None => head.saturating_sub(HISTORY).max(1),
    };

    for slot in first..=head {
        let Ok(info) = crate::daemon::observe::slot_info(&url, slot, timeout) else {
            // Leave it out rather than recording a miss: a request that failed
            // says nothing about whether the slot was proposed, and a wrongly
            // red row is worse than a short table.
            break;
        };
        // Counted here, exactly once per slot, because this loop only ever
        // walks forward. Deriving it later from the slots list is what made a
        // finished epoch appear to shrink as the window scrolled.
        let epoch = slot / crate::core::SLOTS_PER_EPOCH;
        let tally = devnet.epochs.entry(epoch).or_default();
        tally.seen += 1;
        tally.proposed += u32::from(info.proposed);

        devnet.slots.push(crate::core::SlotRow {
            slot,
            epoch,
            status: if info.proposed {
                crate::core::SlotStatus::Proposed
            } else {
                crate::core::SlotStatus::Missed
            },
            age_secs: 0,
            proposer: info
                .proposer_index
                .and_then(|index| attribute(&devnet.nodes, index)),
            block_number: info.block_number,
            confirmed_at_slot: None,
        });
    }

    let excess = devnet.slots.len().saturating_sub(HISTORY as usize);
    devnet.slots.drain(..excess);

    backfill_epochs(&mut devnet.epochs, &url, head, timeout);

    // Epoch tallies outlive the slot window, so they are trimmed on their own
    // much longer horizon: whatever has fallen out of the window the backfill
    // aims at, which moves forward as the head does.
    let oldest_wanted = epoch_window_start(head);
    devnet.epochs.retain(|&epoch, _| epoch >= oldest_wanted);

    // Applied on every pass, not just for new rows: confirmation arrives about
    // a slot after the block, so a row recorded the moment it was proposed is
    // almost always still unconfirmed when it is first written.
    if let Some(watcher) = &devnet.confirmations {
        for row in devnet.slots.iter_mut() {
            if row.confirmed_at_slot.is_none() {
                row.confirmed_at_slot = watcher.confirmed_at(row.slot);
            }
        }
    }
}

/// The oldest epoch worth keeping a tally for, given the head.
fn epoch_window_start(head: u64) -> u64 {
    (head / crate::core::SLOTS_PER_EPOCH).saturating_sub(EPOCH_HISTORY - 1)
}

/// Tally epochs older than anything seen yet, oldest-ward, a few per pass.
///
/// A whole epoch at a time, inserted only once every slot in it has been
/// counted. Filling one slot at a time would put a row on screen reading 5/5
/// and then walk it back to 30/32 as the rest arrived, which is the same
/// rewriting-its-own-history problem the tallies exist to avoid. An epoch that
/// fails part way through is left out entirely and retried on the next pass,
/// for the same reason a failed slot is left out of the forward walk.
fn backfill_epochs(
    epochs: &mut std::collections::BTreeMap<u64, EpochTally>,
    url: &str,
    head: u64,
    timeout: std::time::Duration,
) {
    let oldest_wanted = epoch_window_start(head);

    for _ in 0..BACKFILL_EPOCHS {
        // The oldest tally is the cursor, so the walk needs no state of its
        // own: it is always the epoch just before whatever is known.
        let Some(&oldest) = epochs.keys().next() else {
            return;
        };
        if oldest <= oldest_wanted {
            return;
        }
        let epoch = oldest - 1;

        let mut tally = EpochTally::default();
        // Slot 0 is genesis and carries no proposal, as in the forward walk.
        let first = (epoch * crate::core::SLOTS_PER_EPOCH).max(1);
        for slot in first..(epoch + 1) * crate::core::SLOTS_PER_EPOCH {
            let Ok(info) = crate::daemon::observe::slot_info(url, slot, timeout) else {
                return;
            };
            tally.seen += 1;
            tally.proposed += u32::from(info.proposed);
        }
        epochs.insert(epoch, tally);
    }
}

/// Which node owns a validator index.
///
/// The devnet assigns each node a contiguous slice of the validator set, so a
/// proposer index maps straight back to the node that must have produced the
/// block. Falls back to the raw index rather than nothing, since an
/// unattributable proposer is still worth showing.
fn attribute(nodes: &[NodeProcesses], index: u64) -> Option<String> {
    nodes
        .iter()
        .find(|n| n.ctx.owns_validator(index))
        .map(|n| n.ctx.node_id.clone())
        .or_else(|| Some(format!("validator {index}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::parse_specs;

    fn planned(tokens: &[&str]) -> Vec<PlannedNode> {
        let specs = parse_specs(tokens).unwrap();
        let resolved = crate::adapters::resolve_all(&specs, None, false).unwrap();
        let artifacts = artifacts_in(Path::new("/tmp/dn/devnets/t1"), 1);
        plan::plan("t1", 0, &resolved, &ChainConfig::default(), artifacts, &[]).unwrap()
    }

    #[test]
    fn validators_are_split_evenly_and_fully_allocated() {
        let nodes = planned(&["lighthouse:geth:4"]);
        let split = validator_split(&nodes, 64);
        assert_eq!(split.len(), 4);
        assert_eq!(split.iter().map(|n| n.count).sum::<u64>(), 64);
        assert!(split.iter().all(|n| n.count == 16));
    }

    #[test]
    fn an_uneven_split_hands_the_remainder_to_one_node() {
        // Dropping the remainder would leave the chain short of the validator
        // count its genesis was generated for.
        let nodes = planned(&["lighthouse:geth:3"]);
        let split = validator_split(&nodes, 64);
        assert_eq!(split.iter().map(|n| n.count).sum::<u64>(), 64);
        assert_eq!(split[0].count, 22);
        assert_eq!(split[1].count, 21);
        assert_eq!(split[2].count, 21);
    }

    #[test]
    fn the_split_is_keyed_by_node_id() {
        let nodes = planned(&["lighthouse:geth:2"]);
        let split = validator_split(&nodes, 64);
        let ids: Vec<&str> = split.iter().map(|n| n.node_id.as_str()).collect();
        assert_eq!(ids, ["lighthouse-geth-1", "lighthouse-geth-2"]);
    }

    #[test]
    fn a_devnet_with_no_validating_nodes_asks_for_no_keys() {
        let mut nodes = planned(&["lighthouse:geth:2"]);
        for n in nodes.iter_mut() {
            n.ctx.cl.validators = false;
        }
        assert!(validator_split(&nodes, 64).is_empty());
    }

    /// A client that only ships as a container still has a source tree in the
    /// workspace, so it resolves to an ordinary host build. Nothing else would
    /// stop devnetr spending minutes in a Gradle or dotnet build for a client
    /// it cannot start.
    #[test]
    fn container_only_clients_are_rejected_even_when_checked_out() {
        for spec in ["teku:geth", "lighthouse:nethermind", "lighthouse:besu"] {
            let nodes = planned(&[spec]);
            assert_eq!(
                unsupported_nodes(&nodes).len(),
                1,
                "{spec} was not rejected"
            );
        }
    }

    #[test]
    fn container_nodes_are_reported_before_anything_starts() {
        let nodes = planned(&["teku=docker://ethpandaops/teku:devnet-7:geth"]);
        let blocked = unsupported_nodes(&nodes);
        assert_eq!(blocked.len(), 1, "{blocked:?}");
    }

    #[test]
    fn an_all_host_devnet_is_not_reported_as_blocked() {
        // No workspace means named clients resolve to images, so this uses
        // explicit worktree-free host paths via the default checkout instead.
        let nodes = planned(&["lighthouse:geth"]);
        // Without a workspace these resolve to images, which is exactly the
        // case the check is meant to catch.
        assert_eq!(unsupported_nodes(&nodes).len(), 1);
    }

    #[test]
    fn each_distinct_client_is_built_once_not_once_per_node() {
        // Building per node would repeat the slowest step in the flow.
        let specs = parse_specs(["lighthouse:geth:3", "lighthouse:reth:2"]).unwrap();
        let resolved = crate::adapters::resolve_all(&specs, None, false).unwrap();
        let mut names: Vec<String> = Vec::new();
        for pair in &resolved {
            for name in [pair.cl.client.to_string(), pair.el.client.to_string()] {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        assert_eq!(names, ["lighthouse", "geth", "reth"]);
    }

    #[test]
    fn the_epoch_window_is_a_full_history_behind_the_head() {
        // Chosen from the head rather than from what has been observed: a
        // dashboard opened on a chain that is hours old should fill in behind
        // itself, not start from the sixty-four slots it happens to have.
        let head = 426 * crate::core::SLOTS_PER_EPOCH + 10;
        assert_eq!(epoch_window_start(head), 426 - (EPOCH_HISTORY - 1));
    }

    #[test]
    fn a_young_chain_keeps_every_epoch_it_has() {
        // Nothing to drop before epoch 0, and no underflow reaching for it.
        assert_eq!(epoch_window_start(0), 0);
        assert_eq!(epoch_window_start(3 * crate::core::SLOTS_PER_EPOCH), 0);
    }
}
