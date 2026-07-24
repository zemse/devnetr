//! Everything an adapter needs to build a process's argv.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::core::ports::NodePorts;
use crate::core::types::{ClClient, ElClient, Runtime};

/// Paths to the shared, per-devnet artifacts every node reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DevnetArtifacts {
    /// The devnet directory holding all of the below.
    pub dir: PathBuf,
    /// EL genesis in geth format.
    pub el_genesis: PathBuf,
    /// EL genesis in besu format, if written.
    pub el_genesis_besu: Option<PathBuf>,
    /// EL genesis in nethermind chainspec format, if written.
    pub el_genesis_chainspec: Option<PathBuf>,
    /// CL runtime config (`config.yaml`).
    pub cl_config: PathBuf,
    /// CL genesis state (`genesis.ssz`).
    pub cl_genesis_ssz: PathBuf,
    /// Shared JWT hex secret for the engine API.
    pub jwt_secret: PathBuf,
    /// Directory of generated validator keystores, partitioned per node.
    pub validators_dir: PathBuf,
    /// `deposit_contract_block.txt` value, needed by several CL clients.
    pub deposit_contract_block: u64,
    /// Chain id shared by both layers.
    pub chain_id: u64,
}

/// Context for one node's execution client process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ElContext {
    pub client: ElClient,
    pub runtime: Runtime,
    /// e.g. `geth_lighthouse_0`.
    pub node_id: String,
    /// Per-node EL data directory.
    pub data_dir: PathBuf,
    pub artifacts: DevnetArtifacts,
    pub ports: NodePorts,
    /// Address to bind listeners to. `127.0.0.1` for an all-host devnet,
    /// `0.0.0.0` once any node runs in a container.
    pub bind_address: String,
    /// Address other nodes should dial this node on.
    pub advertise_address: String,
    /// `enode://` URLs of the EL bootnodes. Empty for the first node.
    pub bootnodes: Vec<String>,
    /// Log verbosity 1..=5, mapped per client.
    pub verbosity: u8,
    /// Extra flags appended verbatim after the generated argv.
    #[serde(default)]
    pub extra_args: Vec<String>,
}

impl ElContext {
    /// The EL genesis file this client wants, falling back to geth format.
    pub fn genesis_file(&self) -> &PathBuf {
        match self.client {
            ElClient::Besu => self
                .artifacts
                .el_genesis_besu
                .as_ref()
                .unwrap_or(&self.artifacts.el_genesis),
            ElClient::Nethermind => self
                .artifacts
                .el_genesis_chainspec
                .as_ref()
                .unwrap_or(&self.artifacts.el_genesis),
            _ => &self.artifacts.el_genesis,
        }
    }

    /// The engine API endpoint the paired beacon node should dial.
    pub fn engine_url(&self) -> String {
        format!("http://{}:{}", self.advertise_address, self.ports.el_engine)
    }
}

/// Context for one node's beacon node process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClContext {
    pub client: ClClient,
    pub runtime: Runtime,
    pub node_id: String,
    pub data_dir: PathBuf,
    pub artifacts: DevnetArtifacts,
    pub ports: NodePorts,
    pub bind_address: String,
    pub advertise_address: String,
    /// Engine API URL of this node's paired execution client.
    pub engine_url: String,
    /// ENRs or multiaddrs of the CL bootnodes. Empty for the first node.
    pub bootnodes: Vec<String>,
    pub verbosity: u8,
    /// Whether this node runs validators. A follower node syncs only.
    pub validators: bool,
    /// This node's slice of the validator set, as `[start, end)`.
    ///
    /// On the beacon context rather than only on [`VcContext`] because the
    /// clients that run validators in-process have no `VcContext` at all, and
    /// a devnet of nothing but grandine would otherwise report no validators
    /// anywhere while happily proposing every slot.
    #[serde(default)]
    pub validator_range: Option<(u64, u64)>,
    /// Where this node's block rewards go. Needed by the clients that run
    /// their validators inside the beacon node.
    #[serde(default)]
    pub fee_recipient: String,
    #[serde(default)]
    pub extra_args: Vec<String>,
}

/// Context for one node's validator client process, where the client ships a
/// separate one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VcContext {
    pub client: ClClient,
    pub runtime: Runtime,
    pub node_id: String,
    pub data_dir: PathBuf,
    pub artifacts: DevnetArtifacts,
    pub ports: NodePorts,
    /// REST API of this node's beacon node.
    pub beacon_url: String,
    /// Keystore directory assigned to this node (`eth2-val-tools`' `keys/`).
    pub keys_dir: PathBuf,
    /// Directory of per-pubkey password files (`eth2-val-tools`' `secrets/`).
    ///
    /// Lighthouse and teku want this directory; prysm and lodestar want a
    /// single password file instead, so both forms are carried.
    pub secrets_dir: PathBuf,
    /// Single password file protecting every keystore.
    pub keys_password_file: PathBuf,
    /// The mnemonic every validator key on this devnet derives from.
    ///
    /// Carried because some clients can derive their keys directly and skip
    /// keystores entirely, which sidesteps `eth2-val-tools` randomising a
    /// password per keystore.
    #[serde(default)]
    pub mnemonic: String,
    /// This node's slice of the validator set, as `[start, end)` indices into
    /// the mnemonic, matching the keystores written for it.
    #[serde(default)]
    pub validator_range: Option<(u64, u64)>,
    /// Where this node's block rewards go.
    #[serde(default)]
    pub fee_recipient: String,
    pub verbosity: u8,
    #[serde(default)]
    pub extra_args: Vec<String>,
}

/// A full node: an execution client, a beacon node, and optionally a validator
/// client, all sharing a JWT secret and a port block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeContext {
    pub node_id: String,
    pub index: u16,
    pub el: ElContext,
    pub cl: ClContext,
    pub vc: Option<VcContext>,
    /// The resolved host binary this node's execution client runs.
    ///
    /// Carried per node rather than looked up by client name, because two nodes
    /// can run the same client from different source trees (a worktree and the
    /// canonical checkout), which must launch different binaries.
    pub el_bin: PathBuf,
    /// The resolved host binary this node's beacon node runs. When the validator
    /// client is a separate binary (prysm), it is derived from this one's
    /// location rather than carried separately.
    pub cl_bin: PathBuf,
}

impl NodeContext {
    /// The beacon node REST endpoint, for status polling.
    pub fn beacon_url(&self) -> String {
        format!(
            "http://{}:{}",
            self.cl.advertise_address, self.cl.ports.cl_http
        )
    }

    /// The EL JSON-RPC endpoint.
    pub fn el_rpc_url(&self) -> String {
        format!(
            "http://{}:{}",
            self.el.advertise_address, self.el.ports.el_rpc
        )
    }

    /// True if any process in this node runs in a container, which forces the
    /// whole devnet onto a routable bind address.
    /// How many validators this node is responsible for.
    pub fn validator_count(&self) -> u32 {
        match self.cl.validator_range {
            Some((start, end)) if end > start => (end - start) as u32,
            _ => 0,
        }
    }

    /// Whether a validator index belongs to this node.
    pub fn owns_validator(&self, index: u64) -> bool {
        matches!(self.cl.validator_range, Some((start, end)) if index >= start && index < end)
    }

    pub fn needs_routable_address(&self) -> bool {
        self.el.runtime == Runtime::Docker
            || self.cl.runtime == Runtime::Docker
            || self
                .vc
                .as_ref()
                .is_some_and(|v| v.runtime == Runtime::Docker)
    }
}
