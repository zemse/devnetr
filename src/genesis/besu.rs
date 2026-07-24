//! Besu's execution-layer genesis dialect (`besu.json`).
//!
//! Besu reads geth's document almost verbatim, so this is a translation rather
//! than a re-render: whatever [`crate::genesis::el_genesis::render`] produced is copied
//! through and only the keys besu spells differently are touched. Anything
//! added to the geth genesis later therefore reaches besu for free.
//!
//! The differences below are taken from the published devnet-7 pair
//! (`metadata/genesis.json` versus `metadata/besu.json`), which is a bundle
//! besu actually runs:
//!
//! - `mergeNetsplitBlock` is spelled `preMergeForkBlock`.
//! - `terminalTotalDifficultyPassed` does not exist; besu infers it from the
//!   genesis difficulty being at or above the terminal total difficulty.
//! - the consensus engine is named explicitly (`"ethash": {}`), which with a
//!   terminal total difficulty of zero means post-merge from block 0.
//! - alloc addresses are `0x`-prefixed.

use serde_json::Value;

/// Convert a geth-dialect genesis document into besu's.
///
/// Unknown keys are preserved. Besu logs and ignores config keys it does not
/// recognise, so carrying a field it has not implemented yet is safer than
/// dropping one it has.
pub fn from_geth(geth: &Value) -> Value {
    let mut out = geth.clone();

    let Some(obj) = out.as_object_mut() else {
        return out;
    };
    obj.insert(
        "alloc".to_string(),
        crate::genesis::el_genesis::prefixed_alloc(geth),
    );

    let Some(config) = obj.get_mut("config").and_then(Value::as_object_mut) else {
        return out;
    };

    if let Some(block) = config.remove("mergeNetsplitBlock") {
        config.insert("preMergeForkBlock".to_string(), block);
    }
    config.remove("terminalTotalDifficultyPassed");
    config.insert("ethash".to_string(), serde_json::json!({}));

    out
}

/// Render and write `besu.json`.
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
        let cfg = cfg();
        let besu = from_geth(&el_genesis::render(&cfg, &[]));
        assert_eq!(besu["config"]["chainId"].as_u64(), Some(cfg.chain_id));
    }

    #[test]
    fn fork_activations_survive_the_conversion() {
        let cfg = cfg();
        let geth = el_genesis::render(&cfg, &[]);
        let besu = from_geth(&geth);
        for key in [
            "shanghaiTime",
            "cancunTime",
            "pragueTime",
            "osakaTime",
            "amsterdamTime",
        ] {
            assert_eq!(besu["config"][key], geth["config"][key], "{key}");
        }
        // The one that matters most: a besu node whose Amsterdam time drifted
        // from the CL's Gloas epoch splits off at the fork.
        assert_eq!(
            besu["config"]["amsterdamTime"].as_u64(),
            Some(cfg.amsterdam_time())
        );
    }

    #[test]
    fn merge_netsplit_block_is_renamed() {
        let besu = from_geth(&el_genesis::render(&cfg(), &[]));
        assert_eq!(besu["config"]["preMergeForkBlock"], 0);
        assert!(besu["config"].get("mergeNetsplitBlock").is_none());
    }

    #[test]
    fn the_engine_is_named_and_the_ttd_flag_is_dropped() {
        let besu = from_geth(&el_genesis::render(&cfg(), &[]));
        assert!(besu["config"]["ethash"].is_object());
        assert_eq!(besu["config"]["terminalTotalDifficulty"], 0);
        assert!(besu["config"]
            .get("terminalTotalDifficultyPassed")
            .is_none());
    }

    #[test]
    fn prefunded_accounts_reach_besu_prefixed() {
        let address = "0x8943545177806ED17B9F23F0a21ee5948eCaa776";
        let besu = from_geth(&el_genesis::render(&cfg(), &[address.to_string()]));
        let alloc = besu["alloc"].as_object().unwrap();
        // The alloc also carries the predeployed system contracts.
        assert_eq!(
            alloc.len(),
            crate::genesis::el_genesis::SYSTEM_CONTRACT_ADDRESSES.len() + 1
        );
        // besu wants 0x-prefixed alloc keys, unlike geth's bare form.
        let account = alloc
            .get(address)
            .unwrap_or_else(|| panic!("{address} missing from {alloc:?}"));
        assert!(account["balance"].as_str().unwrap().starts_with("0x"));
    }

    #[test]
    fn the_blob_schedule_is_carried_over_untouched() {
        let geth = el_genesis::render(&cfg(), &[]);
        let besu = from_geth(&geth);
        assert_eq!(
            besu["config"]["blobSchedule"],
            geth["config"]["blobSchedule"]
        );
    }
}
