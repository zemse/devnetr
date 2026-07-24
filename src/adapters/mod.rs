//! Per-client adapters: detect an executable, build it from source, and turn a
//! [`ElContext`]/[`ClContext`] into argv.
//!
//! The argv dialects follow `ethpandaops/ethereum-package`'s per-client
//! launchers (`src/el/<client>/*_launcher.star`,
//! `src/cl/<client>/<client>_launcher.star`), which is the reference the devnets
//! themselves are run from.

use std::path::{Path, PathBuf};

use crate::core::{ClClient, ClContext, ElClient, ElContext, VcContext};

pub mod cl;
pub mod el;
pub mod resolve;
mod util;

pub use resolve::{resolve, resolve_all, Executable, ResolvedPair, ResolvedSide, Workspace};
pub use util::{git_commit, log_level};

/// An execution-client strategy.
pub trait ElAdapter: Send + Sync {
    fn client(&self) -> ElClient;

    /// True if `dir` looks like this client's source tree.
    fn detect_project(&self, dir: &Path) -> bool;

    /// Path the client's build produces inside its source tree.
    fn artifact_path(&self, dir: &Path) -> PathBuf;

    /// The build command to run in the source tree, as (program, args).
    fn build_command(&self) -> (&'static str, Vec<String>);

    /// Whether the client is initialised from genesis by a separate step
    /// before the node starts (geth and erigon need `init`).
    fn init_argv(&self, _ctx: &ElContext) -> Option<Vec<String>> {
        None
    }

    /// Argv for the running node, excluding the binary itself.
    fn argv(&self, ctx: &ElContext) -> Vec<String>;
}

/// A consensus-client strategy.
pub trait ClAdapter: Send + Sync {
    fn client(&self) -> ClClient;

    fn detect_project(&self, dir: &Path) -> bool;

    fn artifact_path(&self, dir: &Path) -> PathBuf;

    /// A file that exists only after a successful build.
    ///
    /// Usually the artifact itself. It differs when the thing that gets run is
    /// checked into the repository, as lodestar's launcher script is: that file
    /// is present in a freshly cloned tree and says nothing about whether the
    /// client has been built.
    fn build_marker_path(&self, dir: &Path) -> PathBuf {
        self.artifact_path(dir)
    }

    fn build_command(&self) -> (&'static str, Vec<String>);

    /// Where the separate validator binary lands, given the beacon binary.
    ///
    /// Only prysm has one; every other client's validator is a subcommand of
    /// the beacon binary. Derived from the beacon path rather than the source
    /// tree, so it works for an already-built checkout too, where the tree is
    /// no longer in hand.
    fn validator_binary_beside(&self, _beacon: &Path) -> Option<PathBuf> {
        None
    }

    /// Argv for the beacon node.
    fn beacon_argv(&self, ctx: &ClContext) -> Vec<String>;

    /// Argv for the validator client, where the client ships a separate one.
    fn validator_argv(&self, _ctx: &VcContext) -> Option<Vec<String>> {
        None
    }

    /// Path to the validator binary inside the source tree, if distinct from
    /// the beacon binary.
    fn validator_artifact_path(&self, dir: &Path) -> Option<PathBuf> {
        let _ = dir;
        None
    }
}

/// Adapter for an execution client.
pub fn el_adapter(client: ElClient) -> Box<dyn ElAdapter> {
    match client {
        ElClient::Geth => Box::new(el::GethAdapter),
        ElClient::Reth => Box::new(el::RethAdapter),
        ElClient::Erigon => Box::new(el::ErigonAdapter),
        ElClient::Ethrex => Box::new(el::EthrexAdapter),
        ElClient::Besu => Box::new(el::BesuAdapter),
        ElClient::Nethermind => Box::new(el::NethermindAdapter),
        ElClient::NimbusEth1 => Box::new(el::NimbusEth1Adapter),
    }
}

/// Adapter for a consensus client.
pub fn cl_adapter(client: ClClient) -> Box<dyn ClAdapter> {
    match client {
        ClClient::Lighthouse => Box::new(cl::LighthouseAdapter),
        ClClient::Prysm => Box::new(cl::PrysmAdapter),
        ClClient::Teku => Box::new(cl::TekuAdapter),
        ClClient::Lodestar => Box::new(cl::LodestarAdapter),
        ClClient::Grandine => Box::new(cl::GrandineAdapter),
        ClClient::NimbusEth2 => Box::new(cl::NimbusEth2Adapter),
    }
}

/// Identify which client a source tree belongs to.
pub fn detect_project(dir: &Path) -> Option<crate::core::AnyClient> {
    for c in ElClient::ALL {
        if el_adapter(c).detect_project(dir) {
            return Some(crate::core::AnyClient::El(c));
        }
    }
    for c in ClClient::ALL {
        if cl_adapter(c).detect_project(dir) {
            return Some(crate::core::AnyClient::Cl(c));
        }
    }
    None
}
