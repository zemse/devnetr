//! The external genesis toolchain.
//!
//! `lcli new-testnet` was removed from lighthouse, so devnetr cannot lean on
//! the lighthouse tree it already builds. The remaining path is the same three
//! Go programs `ethpandaops/ethereum-genesis-generator` wraps — its Dockerfile
//! is nothing more than a `go install` of these plus a shell entrypoint, so
//! devnetr installs them directly and skips the container.

use std::path::PathBuf;
use std::process::Command;

use crate::core::paths;

/// A helper devnetr installs into `$DN_HOME/tools`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Builds `genesis.ssz` from the EL genesis, CL config, and validator set.
    BeaconGenesis,
    /// Derives validator keystores from a mnemonic.
    ValTools,
    /// Derives EL accounts from a mnemonic, for prefunding.
    Hdwallet,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::BeaconGenesis, Tool::ValTools, Tool::Hdwallet];

    /// The installed executable's name.
    pub fn binary(&self) -> &'static str {
        match self {
            Tool::BeaconGenesis => "eth-genesis-state-generator",
            Tool::ValTools => "eth2-val-tools",
            Tool::Hdwallet => "geth-hdwallet",
        }
    }

    /// The Go module path `go install` takes.
    pub fn module(&self) -> &'static str {
        match self {
            // The module root holds no main package; the command lives under
            // `cmd/`, and `go install` on the root fails outright.
            Tool::BeaconGenesis => {
                "github.com/ethpandaops/eth-beacon-genesis/cmd/eth-genesis-state-generator@latest"
            }
            Tool::ValTools => "github.com/protolambda/eth2-val-tools@latest",
            Tool::Hdwallet => "github.com/miguelmota/go-ethereum-hdwallet/cmd/geth-hdwallet@latest",
        }
    }

    /// Where devnetr expects to find it.
    pub fn path(&self) -> PathBuf {
        paths::tools_dir().join(self.binary())
    }

    pub fn is_installed(&self) -> bool {
        self.path().is_file()
    }

    /// A command for the installed tool, or an error saying how to get it.
    ///
    /// Genesis generation is usually a user's first contact with the Go
    /// toolchain, so the error names the fix rather than leaving them with a
    /// "no such file or directory" from `exec`.
    pub fn command(&self) -> anyhow::Result<Command> {
        let path = self.path();
        if !path.is_file() {
            anyhow::bail!(
                "{} is not installed (looked in {}); run `dn doctor --fix` to install \
                 the genesis toolchain",
                self.binary(),
                path.display()
            );
        }
        Ok(Command::new(path))
    }
}

/// Tools that still need installing.
pub fn missing() -> Vec<Tool> {
    Tool::ALL
        .into_iter()
        .filter(|t| !t.is_installed())
        .collect()
}

/// `go install` a tool into `$DN_HOME/tools`.
///
/// `GOBIN` is set rather than relying on `GOPATH/bin` so a devnetr install
/// never shadows or is shadowed by whatever the user already has on PATH.
pub fn install(tool: Tool) -> anyhow::Result<PathBuf> {
    let dir = paths::tools_dir();
    std::fs::create_dir_all(&dir)?;

    let status = Command::new("go")
        .arg("install")
        .arg(tool.module())
        .env("GOBIN", &dir)
        .status()
        .map_err(|e| anyhow::anyhow!("go install {}: {e} (is Go on PATH?)", tool.module()))?;

    if !status.success() {
        anyhow::bail!("go install {} failed with {status}", tool.module());
    }

    let path = tool.path();
    if !path.is_file() {
        anyhow::bail!(
            "go install {} reported success but {} is missing",
            tool.module(),
            path.display()
        );
    }
    Ok(path)
}

/// Install everything missing. Returns what was installed.
pub fn install_missing() -> anyhow::Result<Vec<Tool>> {
    let todo = missing();
    for tool in &todo {
        install(*tool)?;
    }
    Ok(todo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_distinct_binary_and_module() {
        let bins: Vec<_> = Tool::ALL.iter().map(|t| t.binary()).collect();
        let mods: Vec<_> = Tool::ALL.iter().map(|t| t.module()).collect();
        for set in [&bins, &mods] {
            let unique: std::collections::HashSet<_> = set.iter().collect();
            assert_eq!(unique.len(), set.len(), "{set:?}");
        }
    }

    #[test]
    fn modules_are_pinned_to_go_installable_paths() {
        for tool in Tool::ALL {
            let m = tool.module();
            assert!(m.starts_with("github.com/"), "{m}");
            assert!(m.ends_with("@latest"), "{m}");
        }
    }

    #[test]
    fn a_missing_tool_points_at_dn_doctor() {
        let _guard = crate::genesis::testing::lock_env();
        std::env::set_var("DN_HOME", "/tmp/dn-tools-test-missing");
        for tool in Tool::ALL {
            let err = tool.command().unwrap_err().to_string();
            assert!(err.contains("dn doctor"), "{err}");
            assert!(err.contains(tool.binary()), "{err}");
        }
        std::env::remove_var("DN_HOME");
    }

    #[test]
    fn install_paths_live_under_dn_home() {
        let _guard = crate::genesis::testing::lock_env();
        std::env::set_var("DN_HOME", "/tmp/dn-tools-test");
        assert_eq!(
            Tool::BeaconGenesis.path(),
            PathBuf::from("/tmp/dn-tools-test/tools/eth-genesis-state-generator")
        );
        std::env::remove_var("DN_HOME");
    }
}
