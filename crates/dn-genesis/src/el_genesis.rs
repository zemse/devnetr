//! The execution-layer genesis file.
//!
//! Shape follows the devnet-7 bundle at
//! `ethpandaops/glamsterdam-devnets/network-configs/devnet-7/metadata/genesis.json`:
//! every pre-merge fork at block 0, the post-merge forks at timestamp 0, and
//! Amsterdam at the timestamp derived from the CL's Gloas epoch.

use serde_json::{json, Value};

use dn_core::ChainConfig;

/// Prefunded devnet accounts, in wei. 10^24 is a million ether, plenty for
/// spammers without overflowing any client's balance parsing.
const PREFUND_WEI: &str = "0xd3c21bcecceda1000000";

/// Render the geth-dialect genesis document.
pub fn render(cfg: &ChainConfig, prefunded: &[String]) -> Value {
    let mut alloc = serde_json::Map::new();
    for address in prefunded {
        alloc.insert(
            address.trim_start_matches("0x").to_string(),
            json!({ "balance": PREFUND_WEI }),
        );
    }

    json!({
        "config": {
            "chainId": cfg.chain_id,
            "homesteadBlock": 0,
            "eip150Block": 0,
            "eip155Block": 0,
            "eip158Block": 0,
            "byzantiumBlock": 0,
            "constantinopleBlock": 0,
            "petersburgBlock": 0,
            "istanbulBlock": 0,
            "berlinBlock": 0,
            "londonBlock": 0,
            "mergeNetsplitBlock": 0,
            "terminalTotalDifficulty": 0,
            "terminalTotalDifficultyPassed": true,
            "shanghaiTime": 0,
            "cancunTime": 0,
            "pragueTime": 0,
            "osakaTime": 0,
            "amsterdamTime": cfg.amsterdam_time(),
            "depositContractAddress": cfg.deposit_contract_address,
            "blobSchedule": blob_schedule(),
        },
        "nonce": "0x0",
        "timestamp": format!("0x{:x}", cfg.genesis_time),
        "extraData": "0x",
        "gasLimit": "0x1c9c380",
        "difficulty": "0x0",
        "mixHash": "0x0000000000000000000000000000000000000000000000000000000000000000",
        "coinbase": "0x0000000000000000000000000000000000000000",
        "alloc": Value::Object(alloc),
        "number": "0x0",
        "gasUsed": "0x0",
        "parentHash": "0x0000000000000000000000000000000000000000000000000000000000000000",
        "baseFeePerGas": "0x3b9aca00",
        "excessBlobGas": "0x0",
        "blobGasUsed": "0x0",
    })
}

/// Per-fork blob parameters, matching devnet-7's schedule.
fn blob_schedule() -> Value {
    json!({
        "cancun":    { "target": 3,  "max": 6,  "baseFeeUpdateFraction": 3338477 },
        "prague":    { "target": 6,  "max": 9,  "baseFeeUpdateFraction": 5007716 },
        "osaka":     { "target": 6,  "max": 9,  "baseFeeUpdateFraction": 5007716 },
        "amsterdam": { "target": 14, "max": 21, "baseFeeUpdateFraction": 11684671 },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amsterdam_time_tracks_the_cl_fork_epoch() {
        let cfg = ChainConfig {
            genesis_time: 1784030400,
            gloas_fork_epoch: 38,
            ..Default::default()
        };
        let g = render(&cfg, &[]);
        // Must equal the CL's Gloas activation, or the layers fork apart.
        assert_eq!(g["config"]["amsterdamTime"], 1784044992u64);
        assert_eq!(g["config"]["amsterdamTime"], cfg.amsterdam_time());
    }

    #[test]
    fn every_pre_amsterdam_fork_is_active_at_genesis() {
        let g = render(&ChainConfig::default(), &[]);
        for key in ["shanghaiTime", "cancunTime", "pragueTime", "osakaTime"] {
            assert_eq!(g["config"][key], 0, "{key} should be active at genesis");
        }
    }

    #[test]
    fn prefunded_accounts_are_stripped_of_their_prefix() {
        let g = render(
            &ChainConfig::default(),
            &["0x8943545177806ED17B9F23F0a21ee5948eCaa776".to_string()],
        );
        let alloc = g["alloc"].as_object().unwrap();
        assert!(
            alloc.contains_key("8943545177806ED17B9F23F0a21ee5948eCaa776"),
            "{alloc:?}"
        );
        assert_eq!(alloc.len(), 1);
    }

    #[test]
    fn blob_schedule_targets_are_below_their_maxima() {
        let g = render(&ChainConfig::default(), &[]);
        let schedule = g["config"]["blobSchedule"].as_object().unwrap();
        assert!(!schedule.is_empty());
        for (fork, params) in schedule {
            let target = params["target"].as_u64().unwrap();
            let max = params["max"].as_u64().unwrap();
            assert!(target <= max, "{fork}: target {target} exceeds max {max}");
        }
    }

    #[test]
    fn genesis_timestamp_is_hex_encoded() {
        let cfg = ChainConfig {
            genesis_time: 255,
            ..Default::default()
        };
        assert_eq!(render(&cfg, &[])["timestamp"], "0xff");
    }
}
