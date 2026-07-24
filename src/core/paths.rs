//! Where devnetr keeps its state.
//!
//! Everything lives under `~/.devnetr` unless `DN_HOME` overrides it, mirroring
//! lean-manager's `LM_HOME`.

use std::path::{Path, PathBuf};

/// Root of devnetr state.
pub fn home() -> PathBuf {
    if let Ok(dir) = std::env::var("DN_HOME") {
        return PathBuf::from(dir);
    }
    let base = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    Path::new(&base).join(".devnetr")
}

/// Helper binaries devnetr builds once (`eth-genesis-state-generator`,
/// `eth2-val-tools`, `geth-hdwallet`).
pub fn tools_dir() -> PathBuf {
    home().join("tools")
}

/// The pnpm devnetr pins for the JavaScript clients.
///
/// Kept here rather than taken from `PATH`, because lodestar pins a pnpm major
/// whose lockfile older pnpm refuses outright, and silently upgrading the
/// machine's pnpm would change every other project on it.
pub fn pnpm() -> PathBuf {
    tools_dir().join("node/bin/pnpm")
}

/// Registered client binaries, keyed by detection cache key.
pub fn bin_dir() -> PathBuf {
    home().join("bin")
}

/// All devnets.
pub fn devnets_dir() -> PathBuf {
    home().join("devnets")
}

/// One devnet's directory.
pub fn devnet_dir(name: &str) -> PathBuf {
    devnets_dir().join(name)
}

/// A node's directory inside a devnet.
pub fn node_dir(devnet: &str, node_id: &str) -> PathBuf {
    devnet_dir(devnet).join("nodes").join(node_id)
}

/// Cached upstream devnet metadata bundles, keyed by devnet name.
pub fn cache_dir() -> PathBuf {
    home().join("cache")
}

/// The daemon's unix socket.
pub fn daemon_socket() -> PathBuf {
    home().join("dnd.sock")
}

/// The sqlite database backing devnet and node records.
pub fn database() -> PathBuf {
    home().join("devnetr.sqlite")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dn_home_overrides_default() {
        // Not run in parallel with other env-mutating tests in this crate.
        std::env::set_var("DN_HOME", "/tmp/dn-test-home");
        assert_eq!(home(), PathBuf::from("/tmp/dn-test-home"));
        assert_eq!(tools_dir(), PathBuf::from("/tmp/dn-test-home/tools"));
        assert_eq!(
            node_dir("t1", "geth_lighthouse_0"),
            PathBuf::from("/tmp/dn-test-home/devnets/t1/nodes/geth_lighthouse_0")
        );
        std::env::remove_var("DN_HOME");
    }
}
