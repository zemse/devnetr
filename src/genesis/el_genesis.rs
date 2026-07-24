//! The execution-layer genesis file.
//!
//! Shape follows the devnet-7 bundle at
//! `ethpandaops/glamsterdam-devnets/network-configs/devnet-7/metadata/genesis.json`:
//! every pre-merge fork at block 0, the post-merge forks at timestamp 0, and
//! Amsterdam at the timestamp derived from the CL's Gloas epoch.
//!
//! # System contracts
//!
//! The `alloc` carries six predeployed contracts alongside the prefunded
//! accounts: the deposit contract, EIP-4788 beacon roots, EIP-2935 history
//! storage, EIP-7002 withdrawal requests, EIP-7251 consolidation requests, and
//! the deterministic-deployment proxy. Prague onwards makes a system call into
//! several of them at the end of every block, and Prague is active from genesis
//! here, so a chain without them fails on its first block rather than
//! degrading gracefully.
//!
//! Their bytecode cannot be derived, so it is vendored verbatim from devnet-7's
//! published `metadata/genesis.json` in `system_contracts.json`.

use serde_json::{json, Value};

use crate::core::ChainConfig;

/// Prefunded devnet accounts, in wei. 10^24 is a million ether, plenty for
/// spammers without overflowing any client's balance parsing.
const PREFUND_WEI: &str = "0xd3c21bcecceda1000000";

/// The predeployed system contracts, as published.
const SYSTEM_CONTRACTS: &str = include_str!("system_contracts.json");

/// Addresses the protocol itself calls into, checked at load so a malformed
/// vendored file is caught by a test rather than by a dead devnet.
pub const SYSTEM_CONTRACT_ADDRESSES: [&str; 8] = [
    // Deposit contract.
    "0x00000000219ab540356cBB839Cbe05303d7705Fa",
    // EIP-7002 withdrawal requests.
    "0x00000961Ef480Eb55e80D19ad83579A64c007002",
    // EIP-7251 consolidation requests.
    "0x0000BBdDc7CE488642fb579F8B00f3a590007251",
    // EIP-2935 historical block hashes.
    "0x0000F90827F1C53a10cb7A02335B175320002935",
    // EIP-4788 beacon block roots.
    "0x000F3df6D732807Ef1319fB7B8bB8522d0Beac02",
    // Deterministic deployment proxy.
    "0x4e59b44847b379578588920cA78FbF26c0B4956C",
    // EIP-8282 builder deposits. Amsterdam system-calls this every block, and
    // erigon refuses to finalize execution when there is no code at it, so the
    // chain stops dead the moment the fork activates.
    "0x0000BFF46984E3725691FA540A8C7589300D8282",
    // EIP-8282 builder exits.
    "0x000064D678505AD48F8CCB093BC65613800E8282",
];

/// The vendored predeploys, keyed without the `0x` prefix to match the rest of
/// the alloc this renderer emits.
pub fn system_contracts() -> serde_json::Map<String, Value> {
    let parsed: Value =
        serde_json::from_str(SYSTEM_CONTRACTS).expect("vendored system_contracts.json is valid");
    let mut out = serde_json::Map::new();
    if let Some(map) = parsed.as_object() {
        for (address, account) in map {
            out.insert(
                address.trim_start_matches("0x").to_string(),
                account.clone(),
            );
        }
    }
    out
}

/// Render the geth-dialect genesis document.
pub fn render(cfg: &ChainConfig, prefunded: &[String]) -> Value {
    let mut alloc = system_contracts();
    for address in prefunded {
        let key = address.trim_start_matches("0x").to_string();
        // The system contract addresses are well known, so a caller passing one
        // as a prefunded account would replace a contract the protocol calls
        // into with a plain balance, and the chain would die on its first
        // block. Funding never wins over a predeploy.
        if let Some(existing) = alloc.get_mut(&key) {
            existing["balance"] = json!(PREFUND_WEI);
            continue;
        }
        alloc.insert(key, json!({ "balance": PREFUND_WEI }));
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

/// Read a number that may be a JSON number, a `0x` string or a decimal string.
///
/// Genesis files in the wild use all three for the same field (devnet-7 writes
/// `timestamp` as decimal text and `baseFeePerGas` as hex), so the dialect
/// converters cannot assume one encoding.
pub(crate) fn as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None => s.parse().ok(),
        },
        _ => None,
    }
}

/// The alloc with every address `0x`-prefixed.
///
/// [`render`] strips the prefix, which geth and besu both accept, but
/// nethermind's chainspec loader wants the prefixed form. Normalising once
/// keeps the converters from each having an opinion.
pub(crate) fn prefixed_alloc(genesis: &Value) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(alloc) = genesis.get("alloc").and_then(Value::as_object) {
        for (address, account) in alloc {
            let key = match address
                .strip_prefix("0x")
                .or_else(|| address.strip_prefix("0X"))
            {
                Some(bare) => format!("0x{bare}"),
                None => format!("0x{address}"),
            };
            out.insert(key, account.clone());
        }
    }
    Value::Object(out)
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
        assert_eq!(alloc.len(), SYSTEM_CONTRACT_ADDRESSES.len() + 1);
    }

    /// Prague makes a system call into several of these at the end of every
    /// block, and Prague is active from genesis, so a missing predeploy kills
    /// the chain on block 1 rather than degrading.
    #[test]
    fn every_system_contract_is_predeployed_with_code() {
        let g = render(&ChainConfig::default(), &[]);
        let alloc = g["alloc"].as_object().unwrap();

        for address in SYSTEM_CONTRACT_ADDRESSES {
            let key = address.trim_start_matches("0x");
            let account = alloc
                .get(key)
                .unwrap_or_else(|| panic!("{address} is not predeployed"));
            let code = account["code"].as_str().unwrap_or_default();
            assert!(code.starts_with("0x"), "{address}: code is not hex: {code}");
            assert!(code.len() > 2, "{address}: predeployed with empty code");
        }
    }

    #[test]
    fn a_prefunded_account_cannot_overwrite_a_system_contract() {
        // The deposit contract address is well known, so a caller passing it as
        // a prefunded account would silently replace the contract with an EOA.
        let deposit = SYSTEM_CONTRACT_ADDRESSES[0];
        let g = render(&ChainConfig::default(), &[deposit.to_string()]);
        let alloc = g["alloc"].as_object().unwrap();
        let account = &alloc[deposit.trim_start_matches("0x")];
        assert!(
            account.get("code").is_some(),
            "prefunding clobbered the deposit contract: {account}"
        );
    }

    #[test]
    fn the_vendored_predeploys_parse_and_are_complete() {
        let contracts = system_contracts();
        assert_eq!(contracts.len(), SYSTEM_CONTRACT_ADDRESSES.len());
        for address in SYSTEM_CONTRACT_ADDRESSES {
            assert!(
                contracts.contains_key(address.trim_start_matches("0x")),
                "{address} missing from the vendored file"
            );
        }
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
