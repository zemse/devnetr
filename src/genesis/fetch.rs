//! `--from-devnet`: reproduce a published network's chain config.
//!
//! Generating a devnet locally gives a chain nobody else has seen. Pointing at
//! an ethpandaops bundle instead gives the exact config a real devnet is
//! running, which is the only way to reproduce a bug that only shows up there.
//!
//! The bundle carries the chain, not the network: validator keys are not
//! published, so nodes started from a fetched bundle follow the chain rather
//! than propose on it. The upstream devnet's own validators are the ones
//! signing, and this devnet cannot join them.

use std::path::{Path, PathBuf};

use crate::core::{paths, DevnetArtifacts, UpstreamDevnet};

use crate::genesis::{jwt, UPSTREAM_FILES};

/// Files without which nothing can start. The rest of the bundle is optional:
/// not every devnet publishes every EL dialect.
const REQUIRED_FILES: [&str; 2] = ["config.yaml", "genesis.ssz"];

/// Where a devnet's bundle is cached.
///
/// The repo name contains a slash, which would otherwise nest the cache under
/// an owner directory that nothing ever looks in.
pub fn cache_dir_for(devnet: &UpstreamDevnet) -> PathBuf {
    paths::cache_dir()
        .join(devnet.repo.replace('/', "_"))
        .join(&devnet.name)
}

/// Download a bundle into the cache and describe it.
///
/// Files already in the cache are not re-fetched: a published devnet's metadata
/// is immutable in practice, and re-running `dn up` should not depend on
/// GitHub being reachable.
pub fn fetch(devnet: &UpstreamDevnet) -> anyhow::Result<DevnetArtifacts> {
    let dir = cache_dir_for(devnet);
    download(devnet, &dir, false)?;
    assemble(&dir)
}

/// Download a bundle into `dir`, optionally re-fetching what is already there.
pub fn download(devnet: &UpstreamDevnet, dir: &Path, refresh: bool) -> anyhow::Result<Vec<String>> {
    std::fs::create_dir_all(dir)?;
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;

    let mut fetched = Vec::new();
    for file in UPSTREAM_FILES {
        let path = dir.join(file);
        if path.is_file() && !refresh {
            fetched.push((*file).to_string());
            continue;
        }

        let url = devnet.metadata_url(file);
        let response = client
            .get(&url)
            .send()
            .map_err(|e| anyhow::anyhow!("GET {url}: {e}"))?;

        if response.status() == reqwest::StatusCode::NOT_FOUND {
            // Expected: a devnet with no besu nodes publishes no besu.json.
            continue;
        }
        if !response.status().is_success() {
            anyhow::bail!("GET {url}: {}", response.status());
        }

        let body = response
            .bytes()
            .map_err(|e| anyhow::anyhow!("reading {url}: {e}"))?;
        std::fs::write(&path, &body)?;
        fetched.push((*file).to_string());
    }
    Ok(fetched)
}

/// Turn a downloaded bundle directory into artifacts.
///
/// Kept separate from the download so the assembly rules can be exercised
/// without a network, and so a hand-assembled bundle works the same way.
pub fn assemble(dir: &Path) -> anyhow::Result<DevnetArtifacts> {
    for file in REQUIRED_FILES {
        let path = dir.join(file);
        if !path.is_file() {
            anyhow::bail!(
                "upstream bundle at {} has no {file}; nothing can start without it",
                dir.display()
            );
        }
    }

    let config = std::fs::read_to_string(dir.join("config.yaml"))?;
    let chain_id = chain_id(&config, dir).ok_or_else(|| {
        anyhow::anyhow!(
            "could not read a chain id from {}: neither config.yaml's DEPOSIT_CHAIN_ID nor \
             genesis.json's chainId is usable",
            dir.display()
        )
    })?;

    // Not published by every devnet, and only some CL clients ask for it.
    let deposit_contract_block = std::fs::read_to_string(dir.join("deposit_contract_block.txt"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);

    // The bundle has no JWT: it is per-deployment, not per-chain. One is
    // generated beside the cached files, shared by every devnet reproducing
    // this bundle, which is harmless because it only guards a loopback engine
    // API on this machine.
    let jwt_secret = dir.join("jwtsecret");
    if !jwt_secret.is_file() {
        jwt::write(&jwt_secret)?;
    }

    Ok(DevnetArtifacts {
        // Not in the required set, and `DevnetArtifacts` has no way to say
        // "absent", so a bundle that publishes no geth genesis leaves a path
        // pointing at nothing. Every EL adapter needs one, so that devnet will
        // fail at spawn time rather than here.
        el_genesis: dir.join("genesis.json"),
        el_genesis_besu: optional(dir, "besu.json"),
        el_genesis_chainspec: optional(dir, "chainspec.json"),
        cl_config: dir.join("config.yaml"),
        cl_genesis_ssz: dir.join("genesis.ssz"),
        jwt_secret,
        // No keys ship with a bundle, so this stays empty and every node runs
        // as a follower.
        validators_dir: dir.join("validators"),
        deposit_contract_block,
        chain_id,
        dir: dir.to_path_buf(),
    })
}

fn optional(dir: &Path, file: &str) -> Option<PathBuf> {
    let path = dir.join(file);
    path.is_file().then_some(path)
}

/// Only the one field, so the rest of the document is skipped rather than
/// interpreted.
///
/// Loading a published config into an untyped `serde_yaml::Value` does not
/// work: `DEPOSIT_CONTRACT_ADDRESS` is an unquoted 20-byte hex literal, which
/// no integer type holds, and an untyped loader has to guess a type for it.
/// Declaring the field is how the CL clients read these files too.
#[derive(serde::Deserialize)]
struct DepositChainId {
    #[serde(rename = "DEPOSIT_CHAIN_ID")]
    deposit_chain_id: u64,
}

/// The chain id, from the CL config if possible.
///
/// `DEPOSIT_CHAIN_ID` is authoritative because it is what the CL clients
/// themselves check the EL against; `genesis.json` is the fallback for a bundle
/// that omits it.
fn chain_id(config_yaml: &str, dir: &Path) -> Option<u64> {
    if let Ok(parsed) = serde_yaml::from_str::<DepositChainId>(config_yaml) {
        return Some(parsed.deposit_chain_id);
    }

    let genesis = std::fs::read_to_string(dir.join("genesis.json")).ok()?;
    let genesis: serde_json::Value = serde_json::from_str(&genesis).ok()?;
    crate::genesis::el_genesis::as_u64(&genesis["config"]["chainId"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dn-fetch-{}-{name}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_bundle(dir: &Path, files: &[(&str, &str)]) {
        for (name, body) in files {
            std::fs::write(dir.join(name), body).unwrap();
        }
    }

    #[test]
    fn urls_are_built_for_every_file_in_the_bundle() {
        let devnet = UpstreamDevnet::parse("glamsterdam-devnet-7").unwrap();
        for file in UPSTREAM_FILES {
            assert_eq!(
                devnet.metadata_url(file),
                format!(
                    "https://raw.githubusercontent.com/ethpandaops/glamsterdam-devnets/master\
                     /network-configs/devnet-7/metadata/{file}"
                )
            );
        }
    }

    #[test]
    fn the_cache_path_flattens_the_repo_name() {
        let _guard = crate::genesis::testing::lock_env();
        std::env::set_var("DN_HOME", "/tmp/dn-fetch-home");
        let devnet = UpstreamDevnet::parse("glamsterdam-devnet-7").unwrap();
        assert_eq!(
            cache_dir_for(&devnet),
            PathBuf::from("/tmp/dn-fetch-home/cache/ethpandaops_glamsterdam-devnets/devnet-7")
        );
        std::env::remove_var("DN_HOME");
    }

    #[test]
    fn assemble_reads_the_chain_id_from_the_cl_config() {
        let dir = temp("chain-id");
        write_bundle(
            &dir,
            &[
                ("config.yaml", "DEPOSIT_CHAIN_ID: 7082904758\n"),
                ("genesis.ssz", "not really ssz"),
                ("deposit_contract_block.txt", "42\n"),
            ],
        );
        let artifacts = assemble(&dir).unwrap();
        assert_eq!(artifacts.chain_id, 7082904758);
        assert_eq!(artifacts.deposit_contract_block, 42);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The published devnet-7 config, kept beside the renderer's copy. A real
    /// bundle is the only thing that proves this parser survives the parts of
    /// the document it does not care about.
    #[test]
    fn the_chain_id_is_read_out_of_a_real_published_config() {
        let dir = temp("real-config");
        write_bundle(
            &dir,
            &[
                ("config.yaml", include_str!("testdata/devnet7-config.yaml")),
                ("genesis.ssz", ""),
            ],
        );
        assert_eq!(assemble(&dir).unwrap().chain_id, 7082904758);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn assemble_falls_back_to_the_el_genesis_for_the_chain_id() {
        let dir = temp("chain-id-fallback");
        write_bundle(
            &dir,
            &[
                ("config.yaml", "PRESET_BASE: 'mainnet'\n"),
                ("genesis.ssz", ""),
                ("genesis.json", r#"{"config":{"chainId":7088181}}"#),
            ],
        );
        assert_eq!(assemble(&dir).unwrap().chain_id, 7088181);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_el_dialects_are_tolerated() {
        let dir = temp("partial");
        write_bundle(
            &dir,
            &[
                ("config.yaml", "DEPOSIT_CHAIN_ID: 1\n"),
                ("genesis.ssz", ""),
                ("besu.json", "{}"),
            ],
        );
        let artifacts = assemble(&dir).unwrap();
        assert_eq!(artifacts.el_genesis_besu, Some(dir.join("besu.json")));
        assert_eq!(artifacts.el_genesis_chainspec, None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_bundle_without_the_essentials_is_rejected() {
        for missing in REQUIRED_FILES {
            let dir = temp(&format!("missing-{missing}"));
            for file in REQUIRED_FILES {
                if file != missing {
                    std::fs::write(dir.join(file), "DEPOSIT_CHAIN_ID: 1\n").unwrap();
                }
            }
            let err = assemble(&dir).unwrap_err().to_string();
            assert!(err.contains(missing), "{err}");
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn a_jwt_is_generated_beside_the_bundle() {
        let dir = temp("jwt");
        write_bundle(
            &dir,
            &[
                ("config.yaml", "DEPOSIT_CHAIN_ID: 1\n"),
                ("genesis.ssz", ""),
            ],
        );
        let first = assemble(&dir).unwrap();
        let secret = std::fs::read_to_string(&first.jwt_secret).unwrap();
        assert_eq!(secret.len(), 64);
        // Stable across calls, or the EL and CL of an already-running node
        // would end up with different secrets.
        assert_eq!(
            std::fs::read_to_string(assemble(&dir).unwrap().jwt_secret).unwrap(),
            secret
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Needs the network and hits GitHub, so it is not part of the default run.
    #[test]
    #[ignore]
    fn fetches_a_real_devnet_bundle() {
        let dir = temp("real");
        let devnet = UpstreamDevnet::parse("glamsterdam-devnet-7").unwrap();
        let fetched = download(&devnet, &dir, true).unwrap();
        for file in REQUIRED_FILES {
            assert!(fetched.contains(&file.to_string()), "{fetched:?}");
        }
        let artifacts = assemble(&dir).unwrap();
        assert_eq!(artifacts.chain_id, 7082904758);
        std::fs::remove_dir_all(&dir).ok();
    }
}
