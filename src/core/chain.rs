//! Chain parameters for a devnet.
//!
//! Defaults track the ethpandaops glamsterdam devnets: every fork through Fulu
//! at genesis, then Gloas (CL) and Amsterdam (EL) at a configurable epoch. The
//! two must activate at the same wall-clock time or the layers disagree about
//! which fork they are on; [`ChainConfig::amsterdam_time`] derives the EL side
//! from the CL side so they cannot drift apart.

use serde::{Deserialize, Serialize};

/// Slots per epoch under the mainnet preset.
pub const SLOTS_PER_EPOCH: u64 = 32;

/// Named upstream devnet, for `--from-devnet`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpstreamDevnet {
    /// Repository holding the network configs, e.g.
    /// `ethpandaops/glamsterdam-devnets`.
    pub repo: String,
    /// Directory under `network-configs`, e.g. `devnet-7`.
    pub name: String,
}

impl UpstreamDevnet {
    /// Parse `glamsterdam-devnet-7` or `<repo>#<devnet>`.
    pub fn parse(spec: &str) -> Result<Self, String> {
        if let Some((repo, name)) = spec.split_once('#') {
            return Ok(UpstreamDevnet {
                repo: repo.to_string(),
                name: name.to_string(),
            });
        }
        // `<series>-devnet-<n>` maps to the ethpandaops repo for that series.
        let Some((series, tail)) = spec.split_once("-devnet-") else {
            return Err(format!(
                "cannot infer a repo from '{spec}'; use <owner>/<repo>#<devnet>"
            ));
        };
        if tail.is_empty() || !tail.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("'{spec}' does not end in a devnet number"));
        }
        Ok(UpstreamDevnet {
            repo: format!("ethpandaops/{series}-devnets"),
            name: format!("devnet-{tail}"),
        })
    }

    /// Raw URL of one metadata file.
    pub fn metadata_url(&self, file: &str) -> String {
        format!(
            "https://raw.githubusercontent.com/{}/master/network-configs/{}/metadata/{}",
            self.repo, self.name, file
        )
    }
}

/// Genesis and fork parameters for a locally generated devnet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainConfig {
    pub chain_id: u64,
    pub genesis_time: u64,
    /// Seconds of slack between generating genesis and starting nodes.
    pub genesis_delay: u64,
    pub seconds_per_slot: u64,
    pub validator_count: u64,
    /// Epoch at which Gloas (CL) and Amsterdam (EL) activate.
    ///
    /// `0` starts the devnet already on the fork, and is a bad idea: geth and
    /// erigon disagree about whether a genesis header activating Amsterdam
    /// carries the EIP-7928 block access list hash, so they derive different
    /// genesis hashes from the same `genesis.json` and the chain cannot start.
    /// Real devnets always schedule the fork after genesis, so nothing upstream
    /// exercises the other case.
    pub gloas_fork_epoch: u64,
    /// Mnemonic the validator keys and prefunded accounts derive from.
    pub mnemonic: String,
    /// Where block rewards go.
    ///
    /// Lighthouse refuses to start a validator client without one, so this is
    /// not optional in practice. It defaults to the first account derived from
    /// [`DEFAULT_MNEMONIC`], and `devnetr` overwrites it after genesis with the
    /// real first prefunded account, so the fees always land somewhere the
    /// devnet's own mnemonic holds the key for.
    #[serde(default = "default_fee_recipient")]
    pub fee_recipient: String,
    pub deposit_contract_address: String,
}

impl ChainConfig {
    /// The wall-clock time at which the Glamsterdam forks activate.
    ///
    /// The CL schedules by epoch and the EL by timestamp, so this is the single
    /// place the two are reconciled.
    pub fn amsterdam_time(&self) -> u64 {
        self.genesis_time + self.gloas_fork_epoch * SLOTS_PER_EPOCH * self.seconds_per_slot
    }

    /// Fork version bytes for a fork index, following the ethpandaops scheme of
    /// `0x<n0>` followed by a per-devnet suffix.
    pub fn fork_version(&self, index: u8) -> String {
        let suffix = (self.chain_id & 0xffffff) as u32;
        format!("0x{:02x}{:06x}", (index + 1) << 4, suffix)
    }
}

impl Default for ChainConfig {
    fn default() -> Self {
        ChainConfig {
            // Arbitrary but distinctive, so a stray mainnet tx cannot replay.
            chain_id: 7088181,
            genesis_time: 0,
            genesis_delay: 20,
            seconds_per_slot: 12,
            validator_count: 64,
            // Not 0. See the field's documentation: a genesis that already has
            // Amsterdam active is one geth and erigon hash differently.
            gloas_fork_epoch: 1,
            mnemonic: DEFAULT_MNEMONIC.to_string(),
            fee_recipient: default_fee_recipient(),
            deposit_contract_address: "0x00000000219ab540356cBB839Cbe05303d7705Fa".to_string(),
        }
    }
}

/// The first account derived from [`DEFAULT_MNEMONIC`] at `m/44'/60'/0'/0/0`,
/// which is also the address every ethpandaops devnet prefunds first.
fn default_fee_recipient() -> String {
    "0x8943545177806ED17B9F23F0a21ee5948eCaa776".to_string()
}

/// The test mnemonic ethpandaops uses for devnet validators and prefunded
/// accounts. Public by design — never fund these on a real network.
pub const DEFAULT_MNEMONIC: &str =
    "giant issue aisle success illegal bike spike question tent bar rely arctic volcano \
     long crawl hungry vocal artwork sniff fantasy very lucky have athlete";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fork_times_line_up_across_layers() {
        let cfg = ChainConfig {
            genesis_time: 1784030400,
            gloas_fork_epoch: 38,
            seconds_per_slot: 12,
            ..Default::default()
        };
        // Matches devnet-7's amsterdamTime exactly.
        assert_eq!(cfg.amsterdam_time(), 1784044992);
    }

    /// A genesis with Amsterdam already active is one geth and erigon derive
    /// different hashes for, so the chain cannot start at all. The default has
    /// to schedule the fork after genesis.
    #[test]
    fn the_default_does_not_fork_at_genesis() {
        assert!(ChainConfig::default().gloas_fork_epoch > 0);
    }

    #[test]
    fn fork_at_genesis_activates_immediately() {
        let cfg = ChainConfig {
            genesis_time: 1000,
            gloas_fork_epoch: 0,
            ..Default::default()
        };
        assert_eq!(cfg.amsterdam_time(), 1000);
    }

    #[test]
    fn parses_upstream_devnet_names() {
        let d = UpstreamDevnet::parse("glamsterdam-devnet-7").unwrap();
        assert_eq!(d.repo, "ethpandaops/glamsterdam-devnets");
        assert_eq!(d.name, "devnet-7");
        assert!(d.metadata_url("genesis.ssz").ends_with(
            "ethpandaops/glamsterdam-devnets/master/network-configs/devnet-7/metadata/genesis.ssz"
        ));

        let d = UpstreamDevnet::parse("ethpandaops/fusaka-devnets#devnet-3").unwrap();
        assert_eq!(d.repo, "ethpandaops/fusaka-devnets");
        assert_eq!(d.name, "devnet-3");

        assert!(UpstreamDevnet::parse("nonsense").is_err());
        assert!(UpstreamDevnet::parse("glamsterdam-devnet-x").is_err());
    }

    #[test]
    fn fork_versions_are_distinct_and_well_formed() {
        let cfg = ChainConfig::default();
        let versions: Vec<String> = (0..8).map(|i| cfg.fork_version(i)).collect();
        for v in &versions {
            assert_eq!(v.len(), 10, "{v}");
            assert!(v.starts_with("0x"), "{v}");
        }
        let unique: std::collections::HashSet<_> = versions.iter().collect();
        assert_eq!(unique.len(), versions.len(), "{versions:?}");
    }
}
