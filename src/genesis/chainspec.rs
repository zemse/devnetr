//! Nethermind's execution-layer genesis dialect (`chainspec.json`).
//!
//! Unlike besu's, this is not a rename of geth's document: the chainspec format
//! is OpenEthereum's, where forks are not named at all. Every EIP has its own
//! `eip<n>Transition` (by block) or `eip<n>TransitionTimestamp` (by time) key,
//! and a fork is expressed by giving all of its EIPs the same activation.
//!
//! # What is approximated
//!
//! - **The EIP-per-fork lists are a snapshot.** [`SHANGHAI_EIPS`] through
//!   [`AMSTERDAM_EIPS`] are copied from the published devnet-7 chainspec, a
//!   file nethermind actually runs. They are as complete as that bundle was.
//!   When a new EIP is scheduled into a fork, it has to be added here by hand;
//!   nothing in this crate can derive the membership.
//! - **Everything pre-merge activates at block 0.** devnetr only builds
//!   post-merge chains, so the block-numbered transitions are pinned rather
//!   than translated from the geth config's `*Block` keys.
//! - **The blob schedule is collapsed.** geth keys blob parameters by fork
//!   name; nethermind wants a list ordered by timestamp. Forks that activate at
//!   the same instant collapse into one entry, last one winning, which is what
//!   nethermind does with duplicate timestamps anyway.
//! - **Client-tuning knobs are constants.** `gasLimitBoundDivisor`,
//!   `maxCodeSize`, `maximumExtraDataSize` and friends are protocol constants
//!   the geth dialect never states, so they are taken from devnet-7 verbatim.
//!
//! Anything the geth document carries that has no chainspec spelling is
//! dropped, so this file is not a round trip.

use serde_json::{json, Value};

use crate::genesis::el_genesis::as_u64;

/// Network name nethermind reports. Kept off the devnet name so a chainspec
/// stays byte-identical between devnets that share a chain config.
const NETWORK_NAME: &str = "Testnet";

/// EIPs Shanghai activates, as scheduled by the devnet-7 bundle.
const SHANGHAI_EIPS: &[u32] = &[4895, 3855, 3651, 3860];
/// EIPs Cancun activates.
const CANCUN_EIPS: &[u32] = &[4844, 4788, 1153, 5656, 6780];
/// EIPs Prague activates.
const PRAGUE_EIPS: &[u32] = &[2537, 2935, 6110, 7002, 7251, 7623, 7702];
/// EIPs Osaka activates.
const OSAKA_EIPS: &[u32] = &[7594, 7823, 7825, 7883, 7918, 7934, 7939, 7951];
/// EIPs Amsterdam activates, the fork paired with the CL's Gloas.
const AMSTERDAM_EIPS: &[u32] = &[
    2780, 7708, 7778, 7843, 7928, 7954, 7976, 7981, 8024, 8037, 8038, 8246, 8282,
];

/// EIPs that predate the merge, all activated at block 0.
const PRE_MERGE_EIPS: &[&str] = &[
    "eip150",
    "eip158",
    "eip160",
    "eip161abc",
    "eip161d",
    "eip155",
    "eip140",
    "eip211",
    "eip214",
    "eip658",
    "eip145",
    "eip1014",
    "eip1052",
    "eip1283",
    "eip1283Disable",
    "eip152",
    "eip1108",
    "eip1344",
    "eip1884",
    "eip2028",
    "eip2200",
    "eip2565",
    "eip2929",
    "eip2930",
    "eip1559",
    "eip3198",
    "eip3529",
    "eip3541",
];

/// Convert a geth-dialect genesis document into a nethermind chainspec.
pub fn from_geth(geth: &Value) -> Value {
    let config = &geth["config"];
    let chain_id = as_u64(&config["chainId"]).unwrap_or_default();

    let mut params = serde_json::Map::new();
    let mut put = |key: &str, value: Value| {
        params.insert(key.to_string(), value);
    };

    put("gasLimitBoundDivisor", json!("0x400"));
    put(
        "registrar",
        json!("0x0000000000000000000000000000000000000000"),
    );
    put("accountStartNonce", json!("0x0"));
    put("maximumExtraDataSize", json!("0xffff"));
    put("minGasLimit", json!("0x1388"));
    put("networkID", json!(hex(chain_id)));
    put("maxCodeSize", json!("0x6000"));
    put("maxCodeSizeTransition", json!("0x0"));
    // Spelled both ways in the published bundles; nethermind reads one and
    // ignores the other, and which one has changed across releases.
    put("MergeForkIdTransition", json!("0x0"));
    put("mergeForkIdTransition", json!("0x0"));
    put("terminalTotalDifficulty", json!("0x0"));

    for eip in PRE_MERGE_EIPS {
        put(&format!("{eip}Transition"), json!("0x0"));
    }

    for (eips, time_key) in [
        (SHANGHAI_EIPS, "shanghaiTime"),
        (CANCUN_EIPS, "cancunTime"),
        (PRAGUE_EIPS, "pragueTime"),
        (OSAKA_EIPS, "osakaTime"),
        (AMSTERDAM_EIPS, "amsterdamTime"),
    ] {
        // A fork the geth config does not schedule is left out entirely rather
        // than pinned to zero, which would activate it at genesis.
        let Some(time) = as_u64(&config[time_key]) else {
            continue;
        };
        for eip in eips {
            put(&format!("eip{eip}TransitionTimestamp"), json!(hex(time)));
        }
    }

    if let Some(address) = config.get("depositContractAddress") {
        put("depositContractAddress", address.clone());
    }
    put("blobSchedule", blob_schedule(config));

    json!({
        "name": NETWORK_NAME,
        // Difficulty and terminal total difficulty are both zero, so this is a
        // post-merge chain from block 0 and the engine never actually mines.
        "engine": { "Ethash": {} },
        "params": Value::Object(params),
        "genesis": {
            "seal": {
                "ethereum": {
                    "nonce": geth.get("nonce").cloned().unwrap_or(json!("0x0")),
                    "mixHash": mix_hash(geth),
                }
            },
            "difficulty": geth.get("difficulty").cloned().unwrap_or(json!("0x0")),
            "author": geth.get("coinbase").cloned().unwrap_or(json!(
                "0x0000000000000000000000000000000000000000"
            )),
            "timestamp": hex(as_u64(&geth["timestamp"]).unwrap_or_default()),
            "parentHash": geth.get("parentHash").cloned().unwrap_or(json!(
                "0x0000000000000000000000000000000000000000000000000000000000000000"
            )),
            "extraData": geth.get("extraData").cloned().unwrap_or(json!("0x")),
            "gasLimit": geth.get("gasLimit").cloned().unwrap_or(json!("0x1c9c380")),
        },
        "accounts": crate::genesis::el_genesis::prefixed_alloc(geth),
        "nodes": [],
    })
}

/// Order blob parameters take effect in, latest last.
///
/// The geth document keys them by fork name in a map, which has no order, so
/// the activation order has to be stated. A fork missing from this list still
/// gets an entry, sorted by its timestamp alone.
const BLOB_FORK_ORDER: &[&str] = &["cancun", "prague", "osaka", "bpo1", "bpo2", "amsterdam"];

/// geth's per-fork blob parameters as nethermind's timestamp-ordered list.
fn blob_schedule(config: &Value) -> Value {
    let Some(forks) = config.get("blobSchedule").and_then(Value::as_object) else {
        return json!([]);
    };

    let mut entries: Vec<(u64, usize, Value)> = Vec::new();
    for (fork, params) in forks {
        let Some(time) = as_u64(&config[format!("{fork}Time")]) else {
            // A blob entry for a fork that is not scheduled would activate at
            // whatever timestamp we invented for it, so it is skipped.
            continue;
        };
        let order = BLOB_FORK_ORDER
            .iter()
            .position(|f| f == fork)
            .unwrap_or(BLOB_FORK_ORDER.len());
        let entry = json!({
            "timestamp": hex(time),
            "target": params["target"],
            "max": params["max"],
            "baseFeeUpdateFraction": hex(as_u64(&params["baseFeeUpdateFraction"]).unwrap_or_default()),
        });
        entries.push((time, order, entry));
    }
    entries.sort_by_key(|(time, order, _)| (*time, *order));

    // Forks sharing a timestamp collapse to the latest of them, which is what
    // the chain actually runs: an earlier fork's blob parameters were never in
    // effect for a single block.
    let mut out: Vec<Value> = Vec::new();
    let mut last_time = None;
    for (time, _, entry) in entries {
        if last_time == Some(time) {
            out.pop();
        }
        last_time = Some(time);
        out.push(entry);
    }
    Value::Array(out)
}

/// geth spells this `mixHash`, older bundles `mixhash`.
fn mix_hash(geth: &Value) -> Value {
    geth.get("mixHash")
        .or_else(|| geth.get("mixhash"))
        .cloned()
        .unwrap_or(json!(
            "0x0000000000000000000000000000000000000000000000000000000000000000"
        ))
}

fn hex(n: u64) -> String {
    format!("0x{n:x}")
}

/// Render and write `chainspec.json`.
pub fn write(geth: &Value, path: &std::path::Path) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(&from_geth(geth))?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ChainConfig;
    use crate::genesis::el_genesis;

    fn cfg() -> ChainConfig {
        ChainConfig {
            genesis_time: 1784030400,
            gloas_fork_epoch: 38,
            ..Default::default()
        }
    }

    #[test]
    fn chain_id_survives_the_conversion() {
        let spec = from_geth(&el_genesis::render(&cfg(), &[]));
        assert_eq!(spec["params"]["networkID"], hex(cfg().chain_id));
    }

    #[test]
    fn fork_activations_survive_the_conversion() {
        let cfg = cfg();
        let spec = from_geth(&el_genesis::render(&cfg, &[]));
        let params = &spec["params"];

        // Everything up to Osaka is at genesis.
        for eip in SHANGHAI_EIPS
            .iter()
            .chain(CANCUN_EIPS)
            .chain(PRAGUE_EIPS)
            .chain(OSAKA_EIPS)
        {
            let key = format!("eip{eip}TransitionTimestamp");
            assert_eq!(params[&key], "0x0", "{key}");
        }

        // Amsterdam is at the instant the CL activates Gloas.
        let amsterdam = hex(cfg.amsterdam_time());
        for eip in AMSTERDAM_EIPS {
            let key = format!("eip{eip}TransitionTimestamp");
            assert_eq!(params[&key], amsterdam.as_str(), "{key}");
        }
        assert_eq!(
            u64::from_str_radix(amsterdam.trim_start_matches("0x"), 16).unwrap(),
            cfg.amsterdam_time()
        );
    }

    #[test]
    fn genesis_header_fields_are_carried_over() {
        let cfg = cfg();
        let geth = el_genesis::render(&cfg, &[]);
        let spec = from_geth(&geth);
        assert_eq!(spec["genesis"]["timestamp"], hex(cfg.genesis_time));
        assert_eq!(spec["genesis"]["gasLimit"], geth["gasLimit"]);
        assert_eq!(spec["genesis"]["difficulty"], geth["difficulty"]);
        assert_eq!(spec["genesis"]["author"], geth["coinbase"]);
        assert_eq!(spec["genesis"]["seal"]["ethereum"]["nonce"], geth["nonce"]);
        assert_eq!(
            spec["genesis"]["seal"]["ethereum"]["mixHash"],
            geth["mixHash"]
        );
    }

    #[test]
    fn prefunded_accounts_reach_nethermind_prefixed() {
        let address = "0x8943545177806ED17B9F23F0a21ee5948eCaa776";
        let spec = from_geth(&el_genesis::render(&cfg(), &[address.to_string()]));
        let accounts = spec["accounts"].as_object().unwrap();
        // The accounts map also carries the predeployed system contracts.
        assert_eq!(
            accounts.len(),
            crate::genesis::el_genesis::SYSTEM_CONTRACT_ADDRESSES.len() + 1
        );
        assert!(accounts.contains_key(address), "{accounts:?}");
    }

    #[test]
    fn the_blob_schedule_collapses_onto_timestamps() {
        let cfg = cfg();
        let spec = from_geth(&el_genesis::render(&cfg, &[]));
        let schedule = spec["params"]["blobSchedule"].as_array().unwrap();

        // cancun, prague and osaka all sit at genesis, so they collapse into
        // one entry; amsterdam keeps its own.
        assert_eq!(schedule.len(), 2, "{schedule:?}");
        assert_eq!(schedule[0]["timestamp"], "0x0");
        // Osaka is the last fork at genesis, so its parameters are the ones in
        // effect there, not cancun's.
        assert_eq!(schedule[0]["max"], 9);
        assert_eq!(schedule[1]["timestamp"], hex(cfg.amsterdam_time()));
        assert_eq!(schedule[1]["max"], 21);
        // Entries stay ordered, which is how nethermind reads them.
        let times: Vec<&str> = schedule
            .iter()
            .map(|e| e["timestamp"].as_str().unwrap())
            .collect();
        let mut sorted = times.clone();
        sorted.sort_by_key(|t| u64::from_str_radix(t.trim_start_matches("0x"), 16).unwrap());
        assert_eq!(times, sorted);
    }

    #[test]
    fn a_fork_at_genesis_is_not_confused_with_an_unscheduled_one() {
        let mut geth = el_genesis::render(&cfg(), &[]);
        geth["config"]
            .as_object_mut()
            .unwrap()
            .remove("amsterdamTime");
        let spec = from_geth(&geth);
        for eip in AMSTERDAM_EIPS {
            let key = format!("eip{eip}TransitionTimestamp");
            assert!(spec["params"].get(&key).is_none(), "{key}");
        }
    }

    #[test]
    fn every_transition_key_is_a_hex_string() {
        let spec = from_geth(&el_genesis::render(&cfg(), &[]));
        for (key, value) in spec["params"].as_object().unwrap() {
            if !key.ends_with("Transition") && !key.ends_with("TransitionTimestamp") {
                continue;
            }
            let s = value
                .as_str()
                .unwrap_or_else(|| panic!("{key} is not text"));
            assert!(s.starts_with("0x"), "{key} = {s}");
            assert!(
                u64::from_str_radix(&s[2..], 16).is_ok(),
                "{key} = {s} is not hex"
            );
        }
    }

    #[test]
    fn as_u64_reads_every_encoding_a_genesis_file_uses() {
        assert_eq!(as_u64(&json!(1784030400)), Some(1784030400));
        assert_eq!(as_u64(&json!("1784030400")), Some(1784030400));
        assert_eq!(as_u64(&json!("0x6a5624c0")), Some(1784030400));
        assert_eq!(as_u64(&json!(null)), None);
    }
}
