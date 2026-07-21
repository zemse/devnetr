//! Genesis artifact generation.
//!
//! Two modes, as planned:
//!
//! - **local** (default): render the EL genesis natively, then drive the Go
//!   genesis toolchain to produce `genesis.ssz` and validator keystores.
//! - **`--from-devnet`**: fetch a published ethpandaops bundle instead, so a
//!   devnet reproduces a real network's exact chain config.

pub mod besu;
pub mod chainspec;
pub mod cl_config;
pub mod el_genesis;
pub mod fetch;
pub mod generate;
pub mod jwt;
pub mod tools;

pub use fetch::fetch;
pub use generate::{generate, resolve_chain, NodeValidators};
pub use tools::Tool;

/// Files a published ethpandaops devnet bundle provides.
///
/// Names match `network-configs/<devnet>/metadata/` in the devnet repos.
pub const UPSTREAM_FILES: &[&str] = &[
    "config.yaml",
    "genesis.ssz",
    "genesis.json",
    "chainspec.json",
    "besu.json",
    "bootstrap_nodes.txt",
    "enodes.txt",
    "deposit_contract.txt",
    "deposit_contract_block.txt",
    "genesis_validators_root.txt",
];

/// Helpers shared by this crate's tests.
#[cfg(test)]
pub(crate) mod testing {
    use std::sync::{Mutex, MutexGuard};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// Serialise a test that mutates `DN_HOME`.
    ///
    /// Environment variables are per-process and cargo runs tests on threads,
    /// so without this one test clears the variable while another reads it.
    pub(crate) fn lock_env() -> MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_bundle_covers_every_el_genesis_dialect() {
        // besu and nethermind read their own dialect; if the bundle list drops
        // one, those clients silently fall back to geth's genesis and fork.
        for f in ["genesis.json", "besu.json", "chainspec.json"] {
            assert!(UPSTREAM_FILES.contains(&f), "missing {f}");
        }
    }

    #[test]
    fn upstream_bundle_covers_both_layers() {
        assert!(UPSTREAM_FILES.contains(&"config.yaml"));
        assert!(UPSTREAM_FILES.contains(&"genesis.ssz"));
    }
}
