//! What the daemon observes and the TUI renders.
//!
//! Shaped after the dora explorer's overview: a chain-wide header, a fork
//! schedule, recent epochs and slots, and per-node detail.

use serde::{Deserialize, Serialize};

use crate::core::types::{ClClient, ElClient, Runtime};

/// How a supervised process is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProcessState {
    #[default]
    Stopped,
    Starting,
    Running,
    /// Exited on its own. Carries no code here; the log tail has the detail.
    Crashed,
}

impl ProcessState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProcessState::Stopped => "stopped",
            ProcessState::Starting => "starting",
            ProcessState::Running => "running",
            ProcessState::Crashed => "crashed",
        }
    }

    pub fn is_healthy(&self) -> bool {
        matches!(self, ProcessState::Running)
    }
}

/// A fork in the schedule, and whether it has activated.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForkStatus {
    pub name: String,
    /// Activation epoch. `None` means scheduled far future.
    pub epoch: Option<u64>,
    pub active: bool,
}

/// Whether a slot produced a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SlotStatus {
    Proposed,
    Missed,
    Orphaned,
    /// In the future, or not yet observed.
    Scheduled,
}

impl SlotStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            SlotStatus::Proposed => "proposed",
            SlotStatus::Missed => "missed",
            SlotStatus::Orphaned => "orphaned",
            SlotStatus::Scheduled => "scheduled",
        }
    }
}

/// One row of the recent-slots table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotRow {
    pub slot: u64,
    pub epoch: u64,
    pub status: SlotStatus,
    /// Seconds since the slot's wall-clock time.
    pub age_secs: u64,
    /// Node id of the proposer, when devnetr can attribute it.
    pub proposer: Option<String>,
    /// Execution block number, if the slot carried a payload.
    pub block_number: Option<u64>,
    /// The slot at which the fast confirmation rule confirmed this block.
    ///
    /// The rule can declare a block canonical about a slot after it is
    /// proposed, long before it is finalized, so this is the earliest point the
    /// block was known not to revert. `None` means either not confirmed yet or
    /// a beacon node that does not publish confirmations.
    #[serde(default)]
    pub confirmed_at_slot: Option<u64>,
}

impl SlotRow {
    /// Whether the fast confirmation rule has confirmed this block.
    pub fn is_confirmed(&self) -> bool {
        self.confirmed_at_slot.is_some()
    }

    /// How many slots the confirmation took.
    ///
    /// Zero means confirmed within its own slot, which is the case the rule
    /// exists for and the number worth watching on a devnet.
    pub fn confirmation_lag(&self) -> Option<u64> {
        self.confirmed_at_slot
            .map(|at| at.saturating_sub(self.slot))
    }
}

/// One row of the recent-epochs table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpochRow {
    pub epoch: u64,
    pub age_secs: u64,
    pub finalized: bool,
    pub justified: bool,
    /// Blocks actually proposed out of the slots in the epoch.
    pub proposed: u32,
    pub slots: u32,
    /// Participation in basis points, avoiding a float on the wire.
    pub participation_bps: u32,
}

impl EpochRow {
    /// Participation as a percentage, for display only.
    pub fn participation_pct(&self) -> f64 {
        f64::from(self.participation_bps) / 100.0
    }

    /// Proposal rate as a percentage.
    pub fn proposal_pct(&self) -> f64 {
        if self.slots == 0 {
            return 0.0;
        }
        f64::from(self.proposed) * 100.0 / f64::from(self.slots)
    }
}

/// One process's observed state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessSnapshot {
    pub state: ProcessState,
    pub runtime: Runtime,
    pub pid: Option<u32>,
    /// Restarts since the devnet was created.
    pub restarts: u32,
    /// Version string scraped from the client, when available.
    pub version: Option<String>,
}

impl Default for ProcessSnapshot {
    fn default() -> Self {
        ProcessSnapshot {
            state: ProcessState::Stopped,
            runtime: Runtime::Host,
            pid: None,
            restarts: 0,
            version: None,
        }
    }
}

/// Everything known about one EL+CL node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeSnapshot {
    /// e.g. `lighthouse-reth-1`.
    pub node_id: String,
    pub cl_client: ClClient,
    pub el_client: ElClient,
    pub cl: ProcessSnapshot,
    pub el: ProcessSnapshot,
    pub vc: Option<ProcessSnapshot>,

    /// Beacon head slot.
    pub head_slot: u64,
    pub justified_epoch: u64,
    pub finalized_epoch: u64,
    /// Execution head block number.
    pub el_block: u64,
    /// libp2p peers the beacon node sees.
    pub cl_peers: u32,
    /// devp2p peers the execution client sees.
    pub el_peers: u32,
    /// Validators this node is signing for.
    pub validators: u32,
    /// Whether the node is currently cut off from the rest of the devnet.
    pub network_cut: bool,

    pub beacon_url: String,
    pub el_rpc_url: String,
    pub engine_url: String,
}

impl NodeSnapshot {
    /// A node is only usable when both layers are up.
    pub fn is_healthy(&self) -> bool {
        self.cl.state.is_healthy()
            && self.el.state.is_healthy()
            && self.vc.as_ref().is_none_or(|v| v.state.is_healthy())
    }

    /// How far this node's head trails the devnet's.
    pub fn head_lag(&self, chain_head: u64) -> u64 {
        chain_head.saturating_sub(self.head_slot)
    }
}

/// One devnet, as it appears in a list of them.
///
/// Cheap next to a [`DevnetSnapshot`], which polls every node: this is what
/// `devnetr ls` prints and what the dashboard's picker draws, and neither wants
/// to wait on a dozen HTTP requests per devnet to find out what is running.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevnetSummary {
    pub name: String,
    /// Port band this devnet holds. The CLI picks the lowest free one from a
    /// list before it plans, which is the only reason two devnets can be up at
    /// the same time.
    pub band: u16,
    pub nodes: usize,
    pub running: bool,
    /// Seconds since the unix epoch.
    pub started_at: u64,
}

/// The whole devnet at one instant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevnetSnapshot {
    pub name: String,
    /// Port band the devnet's nodes were planned against.
    ///
    /// Carried here as well as in [`DevnetSummary`] so anything watching a
    /// single devnet can say which ports it holds. Without it the dashboard
    /// would have to keep listing every devnet just to name the band of the one
    /// already on screen.
    pub band: u16,
    pub chain_id: u64,
    pub genesis_time: u64,
    pub genesis_validators_root: Option<String>,
    pub seconds_per_slot: u64,
    pub slots_per_epoch: u64,

    /// Unix time the daemon took this snapshot.
    ///
    /// Carried rather than read from the system clock at render time, so a
    /// given snapshot always renders identically and ages can be tested.
    pub observed_at: u64,

    /// Slot derived from the wall clock, which advances even when every node
    /// is stalled. The gap against `head_slot` is the interesting signal.
    pub wall_slot: u64,
    pub head_slot: u64,
    pub justified_epoch: u64,
    pub finalized_epoch: u64,

    pub active_validators: u32,
    pub total_validators: u32,

    pub forks: Vec<ForkStatus>,
    pub nodes: Vec<NodeSnapshot>,
    pub recent_slots: Vec<SlotRow>,
    pub recent_epochs: Vec<EpochRow>,
}

impl DevnetSnapshot {
    pub fn current_epoch(&self) -> u64 {
        if self.slots_per_epoch == 0 {
            return 0;
        }
        self.wall_slot / self.slots_per_epoch
    }

    /// Slots the chain is behind the wall clock. Non-zero and growing means
    /// the devnet is not producing.
    pub fn head_lag(&self) -> u64 {
        self.wall_slot.saturating_sub(self.head_slot)
    }

    /// Nodes with both layers running.
    pub fn healthy_nodes(&self) -> usize {
        self.nodes.iter().filter(|n| n.is_healthy()).count()
    }

    /// True once the chain has finalized anything, the signal that a devnet is
    /// genuinely working rather than merely running.
    pub fn is_finalizing(&self) -> bool {
        self.finalized_epoch > 0
    }

    /// How long ago genesis was, at the moment this snapshot was taken.
    ///
    /// Uses the recorded observation time rather than the slot arithmetic,
    /// which would only agree while the chain is exactly on schedule.
    pub fn genesis_age_secs(&self) -> u64 {
        self.observed_at.saturating_sub(self.genesis_time)
    }

    /// The fork the chain is currently on.
    pub fn active_fork(&self) -> Option<&ForkStatus> {
        self.forks.iter().rfind(|f| f.active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> DevnetSnapshot {
        DevnetSnapshot {
            name: "t1".into(),
            band: 0,
            chain_id: 7088181,
            genesis_time: 1000,
            genesis_validators_root: None,
            seconds_per_slot: 12,
            slots_per_epoch: 32,
            observed_at: 2200,
            wall_slot: 100,
            head_slot: 96,
            justified_epoch: 2,
            finalized_epoch: 1,
            active_validators: 64,
            total_validators: 64,
            forks: vec![
                ForkStatus {
                    name: "phase0".into(),
                    epoch: Some(0),
                    active: true,
                },
                ForkStatus {
                    name: "gloas".into(),
                    epoch: Some(3),
                    active: true,
                },
                ForkStatus {
                    name: "heze".into(),
                    epoch: None,
                    active: false,
                },
            ],
            nodes: vec![],
            recent_slots: vec![],
            recent_epochs: vec![],
        }
    }

    #[test]
    fn epoch_derives_from_the_wall_clock_not_the_head() {
        // A stalled devnet must still show the epoch advancing, otherwise the
        // stall is invisible.
        let s = snapshot();
        assert_eq!(s.current_epoch(), 3);
        assert_eq!(s.head_lag(), 4);
    }

    #[test]
    fn genesis_age_comes_from_the_observation_time_not_the_slot_count() {
        // A stalled chain still ages, so deriving this from head slots would
        // freeze the clock exactly when you most want to see it moving.
        let mut s = snapshot();
        assert_eq!(s.genesis_age_secs(), 1200);
        s.head_slot = 0;
        assert_eq!(
            s.genesis_age_secs(),
            1200,
            "a stall must not stop the clock"
        );
    }

    #[test]
    fn an_observation_before_genesis_does_not_underflow() {
        let mut s = snapshot();
        s.observed_at = 0;
        assert_eq!(s.genesis_age_secs(), 0);
    }

    #[test]
    fn zero_slots_per_epoch_does_not_divide_by_zero() {
        let mut s = snapshot();
        s.slots_per_epoch = 0;
        assert_eq!(s.current_epoch(), 0);
    }

    #[test]
    fn active_fork_is_the_latest_activated_one() {
        assert_eq!(snapshot().active_fork().unwrap().name, "gloas");
    }

    #[test]
    fn finalizing_is_the_bar_for_a_working_devnet() {
        let mut s = snapshot();
        assert!(s.is_finalizing());
        s.finalized_epoch = 0;
        assert!(
            !s.is_finalizing(),
            "epoch 0 finalized is the genesis default"
        );
    }

    #[test]
    fn a_node_is_unhealthy_if_either_layer_is_down() {
        let mut n = NodeSnapshot {
            node_id: "lighthouse-reth-1".into(),
            cl_client: ClClient::Lighthouse,
            el_client: ElClient::Reth,
            cl: ProcessSnapshot {
                state: ProcessState::Running,
                ..Default::default()
            },
            el: ProcessSnapshot {
                state: ProcessState::Running,
                ..Default::default()
            },
            vc: Some(ProcessSnapshot {
                state: ProcessState::Running,
                ..Default::default()
            }),
            head_slot: 90,
            justified_epoch: 2,
            finalized_epoch: 1,
            el_block: 90,
            cl_peers: 3,
            el_peers: 3,
            validators: 32,
            network_cut: false,
            beacon_url: String::new(),
            el_rpc_url: String::new(),
            engine_url: String::new(),
        };
        assert!(n.is_healthy());
        assert_eq!(n.head_lag(96), 6);

        n.el.state = ProcessState::Crashed;
        assert!(
            !n.is_healthy(),
            "a dead execution client is not a healthy node"
        );

        n.el.state = ProcessState::Running;
        n.vc = Some(ProcessSnapshot {
            state: ProcessState::Crashed,
            ..Default::default()
        });
        assert!(
            !n.is_healthy(),
            "a dead validator client stops the node validating"
        );
    }

    #[test]
    fn epoch_row_percentages_handle_an_empty_epoch() {
        let row = EpochRow {
            epoch: 0,
            age_secs: 0,
            finalized: false,
            justified: false,
            proposed: 0,
            slots: 0,
            participation_bps: 0,
        };
        assert_eq!(row.proposal_pct(), 0.0);
        assert_eq!(row.participation_pct(), 0.0);

        let row = EpochRow {
            proposed: 30,
            slots: 32,
            participation_bps: 9875,
            ..row
        };
        assert!((row.proposal_pct() - 93.75).abs() < 1e-9);
        assert!((row.participation_pct() - 98.75).abs() < 1e-9);
    }
}
