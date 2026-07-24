use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// An execution-layer client.
///
/// The set mirrors the clients running on the ethpandaops glamsterdam devnets.
/// `NimbusEth1` is the client dora labels `nimbusel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ElClient {
    Geth,
    Besu,
    Nethermind,
    NimbusEth1,
    Reth,
    Ethrex,
    Erigon,
}

impl ElClient {
    pub const ALL: [ElClient; 7] = [
        ElClient::Geth,
        ElClient::Besu,
        ElClient::Nethermind,
        ElClient::NimbusEth1,
        ElClient::Reth,
        ElClient::Ethrex,
        ElClient::Erigon,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            ElClient::Geth => "geth",
            ElClient::Besu => "besu",
            ElClient::Nethermind => "nethermind",
            ElClient::NimbusEth1 => "nimbus-eth1",
            ElClient::Reth => "reth",
            ElClient::Ethrex => "ethrex",
            ElClient::Erigon => "erigon",
        }
    }

    /// Directory name under `execution/` in the workspace checkout.
    pub fn repo_dir(&self) -> &'static str {
        self.as_str()
    }

    /// Upstream repository, verified against the GitHub API (note the
    /// `hyperledger/besu` -> `besu-eth/besu` move).
    pub fn upstream_repo(&self) -> &'static str {
        match self {
            ElClient::Geth => "ethereum/go-ethereum",
            ElClient::Besu => "besu-eth/besu",
            ElClient::Nethermind => "NethermindEth/nethermind",
            ElClient::NimbusEth1 => "status-im/nimbus-eth1",
            ElClient::Reth => "paradigmxyz/reth",
            ElClient::Ethrex => "lambdaclass/ethrex",
            ElClient::Erigon => "erigontech/erigon",
        }
    }

    /// The ethpandaops image repository (tag is the devnet name).
    pub fn image_repo(&self) -> &'static str {
        match self {
            ElClient::Geth => "ethpandaops/geth",
            ElClient::Besu => "ethpandaops/besu",
            ElClient::Nethermind => "ethpandaops/nethermind",
            ElClient::NimbusEth1 => "ethpandaops/nimbus-eth1",
            ElClient::Reth => "ethpandaops/reth",
            ElClient::Ethrex => "ethpandaops/ethrex",
            ElClient::Erigon => "ethpandaops/erigon",
        }
    }

    /// How devnetr expects to run this client by default.
    ///
    /// Go and Rust clients build on a macOS host without much ceremony; the
    /// JVM, .NET and Nim toolchains are heavy enough that images are the
    /// pragmatic default.
    pub fn default_runtime(&self) -> Runtime {
        match self {
            ElClient::Geth | ElClient::Reth | ElClient::Ethrex | ElClient::Erigon => Runtime::Host,
            ElClient::Besu | ElClient::Nethermind | ElClient::NimbusEth1 => Runtime::Docker,
        }
    }

    /// Which EL genesis dialect this client consumes. Most clients read geth's
    /// `genesis.json`; besu and nethermind want their own files.
    pub fn genesis_flavour(&self) -> ElGenesisFlavour {
        match self {
            ElClient::Besu => ElGenesisFlavour::Besu,
            ElClient::Nethermind => ElGenesisFlavour::Chainspec,
            _ => ElGenesisFlavour::Geth,
        }
    }
}

impl fmt::Display for ElClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

impl FromStr for ElClient {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "geth" | "go-ethereum" => Ok(ElClient::Geth),
            "besu" => Ok(ElClient::Besu),
            "nethermind" => Ok(ElClient::Nethermind),
            // dora reports this client as `nimbusel`.
            "nimbus-eth1" | "nimbusel" | "nimbus-el" => Ok(ElClient::NimbusEth1),
            "reth" => Ok(ElClient::Reth),
            "ethrex" => Ok(ElClient::Ethrex),
            "erigon" => Ok(ElClient::Erigon),
            other => Err(format!("unknown execution client '{other}'")),
        }
    }
}

/// A consensus-layer client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClClient {
    Prysm,
    Lighthouse,
    NimbusEth2,
    Teku,
    Lodestar,
    Grandine,
}

impl ClClient {
    pub const ALL: [ClClient; 6] = [
        ClClient::Prysm,
        ClClient::Lighthouse,
        ClClient::NimbusEth2,
        ClClient::Teku,
        ClClient::Lodestar,
        ClClient::Grandine,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            ClClient::Prysm => "prysm",
            ClClient::Lighthouse => "lighthouse",
            ClClient::NimbusEth2 => "nimbus-eth2",
            ClClient::Teku => "teku",
            ClClient::Lodestar => "lodestar",
            ClClient::Grandine => "grandine",
        }
    }

    pub fn repo_dir(&self) -> &'static str {
        self.as_str()
    }

    /// Upstream repository, verified against the GitHub API (note the
    /// `prysmaticlabs/prysm` -> `OffchainLabs/prysm` move).
    pub fn upstream_repo(&self) -> &'static str {
        match self {
            ClClient::Prysm => "OffchainLabs/prysm",
            ClClient::Lighthouse => "sigp/lighthouse",
            ClClient::NimbusEth2 => "status-im/nimbus-eth2",
            ClClient::Teku => "Consensys/teku",
            ClClient::Lodestar => "ChainSafe/lodestar",
            ClClient::Grandine => "grandinetech/grandine",
        }
    }

    pub fn image_repo(&self) -> &'static str {
        match self {
            // prysm publishes the beacon node and validator as separate images.
            ClClient::Prysm => "ethpandaops/prysm-beacon-chain",
            ClClient::Lighthouse => "ethpandaops/lighthouse",
            ClClient::NimbusEth2 => "ethpandaops/nimbus-eth2",
            ClClient::Teku => "ethpandaops/teku",
            ClClient::Lodestar => "ethpandaops/lodestar",
            ClClient::Grandine => "ethpandaops/grandine",
        }
    }

    pub fn default_runtime(&self) -> Runtime {
        match self {
            ClClient::Prysm | ClClient::Lighthouse | ClClient::Grandine | ClClient::Lodestar => {
                Runtime::Host
            }
            ClClient::NimbusEth2 | ClClient::Teku => Runtime::Docker,
        }
    }

    /// Whether the validator client is a separate process from the beacon node.
    ///
    /// Lighthouse, prysm, teku and lodestar ship a distinct validator binary or
    /// subcommand; nimbus and grandine run validators in-process by default.
    pub fn has_separate_validator(&self) -> bool {
        match self {
            ClClient::Prysm | ClClient::Lighthouse | ClClient::Teku | ClClient::Lodestar => true,
            ClClient::NimbusEth2 | ClClient::Grandine => false,
        }
    }
}

impl fmt::Display for ClClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

impl FromStr for ClClient {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "prysm" => Ok(ClClient::Prysm),
            "lighthouse" | "lh" => Ok(ClClient::Lighthouse),
            "nimbus-eth2" | "nimbus" => Ok(ClClient::NimbusEth2),
            "teku" => Ok(ClClient::Teku),
            "lodestar" => Ok(ClClient::Lodestar),
            "grandine" => Ok(ClClient::Grandine),
            other => Err(format!("unknown consensus client '{other}'")),
        }
    }
}

/// Either layer's client, for messages and registries that span both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AnyClient {
    El(ElClient),
    Cl(ClClient),
}

impl AnyClient {
    pub fn as_str(&self) -> &'static str {
        match self {
            AnyClient::El(c) => c.as_str(),
            AnyClient::Cl(c) => c.as_str(),
        }
    }

    pub fn layer(&self) -> Layer {
        match self {
            AnyClient::El(_) => Layer::Execution,
            AnyClient::Cl(_) => Layer::Consensus,
        }
    }

    pub fn upstream_repo(&self) -> &'static str {
        match self {
            AnyClient::El(c) => c.upstream_repo(),
            AnyClient::Cl(c) => c.upstream_repo(),
        }
    }

    pub fn image_repo(&self) -> &'static str {
        match self {
            AnyClient::El(c) => c.image_repo(),
            AnyClient::Cl(c) => c.image_repo(),
        }
    }

    pub fn default_runtime(&self) -> Runtime {
        match self {
            AnyClient::El(c) => c.default_runtime(),
            AnyClient::Cl(c) => c.default_runtime(),
        }
    }
}

impl fmt::Display for AnyClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

impl FromStr for AnyClient {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Ok(el) = ElClient::from_str(s) {
            return Ok(AnyClient::El(el));
        }
        if let Ok(cl) = ClClient::from_str(s) {
            return Ok(AnyClient::Cl(cl));
        }
        Err(format!("unknown client '{s}'"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    Execution,
    Consensus,
}

impl Layer {
    pub fn as_str(&self) -> &'static str {
        match self {
            Layer::Execution => "execution",
            Layer::Consensus => "consensus",
        }
    }
}

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

/// Execution backend for a single process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    /// A child process on this machine.
    #[default]
    Host,
    /// A container from a published image.
    Docker,
}

impl Runtime {
    pub fn as_str(&self) -> &'static str {
        match self {
            Runtime::Host => "host",
            Runtime::Docker => "docker",
        }
    }
}

impl fmt::Display for Runtime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

impl FromStr for Runtime {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "host" => Ok(Runtime::Host),
            "docker" => Ok(Runtime::Docker),
            other => Err(format!("unknown runtime '{other}' (use host or docker)")),
        }
    }
}

/// Which EL genesis file dialect a client wants written for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ElGenesisFlavour {
    /// `genesis.json` (geth format) — the majority.
    Geth,
    /// `besu.json`.
    Besu,
    /// `chainspec.json` (nethermind).
    Chainspec,
}

impl ElGenesisFlavour {
    /// Filename this flavour is written to inside a devnet's config dir.
    pub fn filename(&self) -> &'static str {
        match self {
            ElGenesisFlavour::Geth => "genesis.json",
            ElGenesisFlavour::Besu => "besu.json",
            ElGenesisFlavour::Chainspec => "chainspec.json",
        }
    }
}

/// Result of identifying a client from a binary or a project directory.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Detection {
    pub client: AnyClient,
    /// Short git commit, if recoverable from `--version` or `git rev-parse`.
    pub commit: Option<String>,
    /// Whether the source tree was dirty (project detection only).
    #[serde(default)]
    pub dirty: bool,
    /// The raw `--version` line or project marker, for display and debugging.
    pub raw: String,
}

impl Detection {
    /// A cache key component: `<client>-<commit|unknown>[-dirty]`.
    pub fn cache_key(&self) -> String {
        let commit = self.commit.as_deref().unwrap_or("unknown");
        if self.dirty {
            format!("{}-{commit}-dirty", self.client)
        } else {
            format!("{}-{commit}", self.client)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_roundtrip() {
        for c in ElClient::ALL {
            assert_eq!(ElClient::from_str(c.as_str()).unwrap(), c);
            assert_eq!(ElClient::from_str(&c.as_str().to_uppercase()).unwrap(), c);
        }
        assert!(ElClient::from_str("lighthouse").is_err());
    }

    #[test]
    fn cl_roundtrip() {
        for c in ClClient::ALL {
            assert_eq!(ClClient::from_str(c.as_str()).unwrap(), c);
        }
        assert!(ClClient::from_str("geth").is_err());
    }

    #[test]
    fn dora_aliases_resolve() {
        // dora labels nimbus-eth1 as `nimbusel` and nimbus-eth2 as `nimbus`.
        assert_eq!(
            ElClient::from_str("nimbusel").unwrap(),
            ElClient::NimbusEth1
        );
        assert_eq!(ClClient::from_str("nimbus").unwrap(), ClClient::NimbusEth2);
    }

    #[test]
    fn any_client_prefers_el_on_disjoint_names() {
        assert_eq!(
            AnyClient::from_str("geth").unwrap(),
            AnyClient::El(ElClient::Geth)
        );
        assert_eq!(
            AnyClient::from_str("teku").unwrap(),
            AnyClient::Cl(ClClient::Teku)
        );
        // No name is valid on both layers, so resolution is unambiguous.
        for el in ElClient::ALL {
            assert!(
                ClClient::from_str(el.as_str()).is_err(),
                "{el} is ambiguous"
            );
        }
    }

    #[test]
    fn genesis_flavours_are_distinct_files() {
        assert_eq!(ElClient::Besu.genesis_flavour().filename(), "besu.json");
        assert_eq!(
            ElClient::Nethermind.genesis_flavour().filename(),
            "chainspec.json"
        );
        assert_eq!(ElClient::Geth.genesis_flavour().filename(), "genesis.json");
    }

    #[test]
    fn cache_key_shape() {
        let d = Detection {
            client: AnyClient::El(ElClient::Reth),
            commit: Some("9acd64229e46".into()),
            dirty: true,
            raw: String::new(),
        };
        assert_eq!(d.cache_key(), "reth-9acd64229e46-dirty");
    }
}
