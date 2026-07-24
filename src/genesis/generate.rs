//! Producing a devnet's genesis artifacts.
//!
//! The order matters: the EL genesis has to exist before the beacon state can
//! be built from it, and the validator keys have to be assigned before the
//! state knows how many validators there are. Everything is written under one
//! directory so a devnet is a single tree that can be deleted wholesale.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::core::{ChainConfig, DevnetArtifacts};

use crate::genesis::tools::Tool;
use crate::genesis::{besu, chainspec, cl_config, el_genesis, jwt};

/// How many EL accounts are derived from the mnemonic and prefunded.
///
/// Enough for a few spammers and deployment scripts to work in parallel
/// without every one of them fighting over one account's nonce.
pub const PREFUNDED_ACCOUNTS: u32 = 10;

/// BIP-44 path the prefunded accounts are derived at, the same one every wallet
/// shows first, so the mnemonic can be pasted straight into MetaMask.
fn hd_path(index: u32) -> String {
    format!("m/44'/60'/0'/0/{index}")
}

/// Password protecting the generated keystores.
///
/// Fixed and public on purpose: these keys only ever hold devnet ether, and a
/// per-devnet random password buys nothing while making a stuck validator
/// client harder to debug. `eth2-val-tools` randomises the per-keystore
/// passwords it writes into `secrets/` regardless, so this one only unlocks the
/// prysm all-accounts wallet.
pub const KEYSTORE_PASSWORD: &str = "devnetr";

/// How many validators a node runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeValidators {
    /// Matches `NodeContext::node_id`, since the keystore directory is looked
    /// up by that name.
    pub node_id: String,
    /// First validator index this node owns.
    pub start: u64,
    pub count: u64,
}

impl NodeValidators {
    pub fn new(node_id: impl Into<String>, start: u64, count: u64) -> Self {
        NodeValidators {
            node_id: node_id.into(),
            start,
            count,
        }
    }

    /// The half-open index range `[start, end)` this node signs for.
    pub fn range(&self) -> (u64, u64) {
        (self.start, self.start + self.count)
    }
}

/// Fill in the parts of a [`ChainConfig`] that depend on the moment of
/// generation and on the node list.
///
/// Call this before [`generate`] and persist the result: the genesis instant is
/// picked here exactly once, and every fork time on both layers is derived from
/// it. Deriving it again later would move the chain out from under the nodes.
pub fn resolve_chain(cfg: &ChainConfig, nodes: &[NodeValidators]) -> ChainConfig {
    let mut out = cfg.clone();
    if out.genesis_time == 0 {
        out.genesis_time = now() + cfg.genesis_delay;
    }
    let assigned: u64 = nodes.iter().map(|n| n.count).sum();
    if assigned > 0 {
        out.validator_count = assigned;
    }
    out
}

/// Generate every artifact a devnet needs, into `dir`.
///
/// `cfg` must have come from [`resolve_chain`] with the same node list.
pub fn generate(
    cfg: &ChainConfig,
    dir: &Path,
    nodes: &[NodeValidators],
) -> anyhow::Result<DevnetArtifacts> {
    if cfg.genesis_time == 0 {
        anyhow::bail!(
            "chain config has no genesis time; call crate::genesis::resolve_chain first so the \
             CL and EL are built against the same instant"
        );
    }
    let assigned: u64 = nodes.iter().map(|n| n.count).sum();
    if assigned != cfg.validator_count {
        anyhow::bail!(
            "nodes were assigned {assigned} validators but the chain config says \
             {}; the beacon state and the keystores would disagree",
            cfg.validator_count
        );
    }
    if cfg.validator_count == 0 {
        anyhow::bail!("a devnet with no validators can never produce a block");
    }

    std::fs::create_dir_all(dir)?;

    // EL first: the beacon state embeds the execution genesis header, so it
    // cannot be built until the exact bytes of genesis.json are settled.
    let prefunded = derive_prefunded(&cfg.mnemonic, PREFUNDED_ACCOUNTS)?;
    let addresses: Vec<String> = prefunded.iter().map(|a| a.address.clone()).collect();
    let geth = el_genesis::render(cfg, &addresses);

    let el_genesis_path = dir.join("genesis.json");
    std::fs::write(&el_genesis_path, serde_json::to_vec_pretty(&geth)?)?;
    let besu_path = dir.join("besu.json");
    besu::write(&geth, &besu_path)?;
    let chainspec_path = dir.join("chainspec.json");
    chainspec::write(&geth, &chainspec_path)?;
    std::fs::write(
        dir.join("prefunded_accounts.json"),
        serde_json::to_vec_pretty(&prefunded)?,
    )?;

    let cl_config_path = dir.join("config.yaml");
    cl_config::write(cfg, &cl_config_path)?;

    // Lighthouse reads the whole devnet directory as a testnet dir and refuses
    // to open one without this file, even though the deposit contract is part
    // of genesis here and there is no deployment block to record.
    std::fs::write(dir.join("deposit_contract_block.txt"), "0\n")?;

    // Grandine reads the same directory and requires this one, empty or not.
    // devnetr discovers bootnodes at runtime and passes them as flags, so there
    // is nothing to put in it.
    std::fs::write(dir.join("bootstrap_nodes.txt"), "")?;

    let jwt_path = dir.join("jwtsecret");
    jwt::write(&jwt_path)?;

    let validators_dir = dir.join("validators");
    write_keystores(cfg, &validators_dir, nodes)?;

    let mnemonics_path = dir.join("mnemonics.yaml");
    std::fs::write(&mnemonics_path, mnemonics_yaml(cfg))?;

    let ssz_path = dir.join("genesis.ssz");
    build_beacon_state(
        &el_genesis_path,
        &cl_config_path,
        &mnemonics_path,
        &ssz_path,
    )?;

    Ok(DevnetArtifacts {
        el_genesis: el_genesis_path,
        el_genesis_besu: Some(besu_path),
        el_genesis_chainspec: Some(chainspec_path),
        cl_config: cl_config_path,
        cl_genesis_ssz: ssz_path,
        jwt_secret: jwt_path,
        validators_dir,
        // The deposit contract is part of genesis rather than deployed by a
        // transaction, so there is no later block for a CL to start following
        // deposits from.
        deposit_contract_block: 0,
        chain_id: cfg.chain_id,
        dir: dir.to_path_buf(),
    })
}

/// Read back the accounts [`generate`] prefunded.
///
/// Lets the caller point block rewards at an account this devnet's own mnemonic
/// holds the key for, instead of a hardcoded address that goes stale the moment
/// the mnemonic changes.
pub fn prefunded_accounts(dir: &Path) -> anyhow::Result<Vec<PrefundedAccount>> {
    let raw = std::fs::read(dir.join("prefunded_accounts.json"))?;
    Ok(serde_json::from_slice(&raw)?)
}

/// An EL account derived from the devnet mnemonic.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PrefundedAccount {
    pub address: String,
    /// Kept because a prefunded account nobody holds the key to is not
    /// prefunded at all: transaction spammers and deploy scripts need it.
    pub private_key: String,
    pub hd_path: String,
}

/// Derive the prefunded accounts with `geth-hdwallet`.
fn derive_prefunded(mnemonic: &str, count: u32) -> anyhow::Result<Vec<PrefundedAccount>> {
    let mut out = Vec::with_capacity(count as usize);
    for index in 0..count {
        let path = hd_path(index);
        let mut cmd = Tool::Hdwallet.command()?;
        cmd.arg("-mnemonic").arg(mnemonic).arg("-path").arg(&path);
        let stdout = run(&mut cmd)?;
        out.push(parse_hdwallet(&stdout, path)?);
    }
    Ok(out)
}

/// `geth-hdwallet` prints two labelled lines and nothing else.
fn parse_hdwallet(stdout: &str, path: String) -> anyhow::Result<PrefundedAccount> {
    let field = |label: &str| {
        stdout
            .lines()
            .find_map(|l| l.trim().strip_prefix(label))
            .map(|v| v.trim().to_string())
    };
    let address = field("public address:")
        .ok_or_else(|| anyhow::anyhow!("geth-hdwallet printed no address:\n{stdout}"))?;
    let private_key = field("private key:")
        .ok_or_else(|| anyhow::anyhow!("geth-hdwallet printed no private key:\n{stdout}"))?;
    if !address.starts_with("0x") || address.len() != 42 {
        anyhow::bail!("geth-hdwallet returned a malformed address '{address}'");
    }
    Ok(PrefundedAccount {
        address,
        private_key,
        hd_path: path,
    })
}

/// Split the validator range across nodes and run `eth2-val-tools` per node.
///
/// Ranges are contiguous and disjoint, so two nodes can never be handed the
/// same key: a devnet that double-signs from the first slot is a confusing way
/// to learn about a slicing bug.
fn write_keystores(
    cfg: &ChainConfig,
    validators_dir: &Path,
    nodes: &[NodeValidators],
) -> anyhow::Result<()> {
    std::fs::create_dir_all(validators_dir)?;
    std::fs::write(validators_dir.join("password.txt"), KEYSTORE_PASSWORD)?;

    let mut expected = 0u64;
    for node in nodes {
        let (start, end) = node.range();
        // The beacon state is built from indices 0..validator_count in order,
        // so a gap or an overlap here means some keys are in genesis with
        // nobody signing for them, or two nodes signing for the same key.
        if start != expected {
            anyhow::bail!(
                "validator ranges are not contiguous: '{}' starts at {start} but the \
                 previous node ended at {expected}",
                node.node_id
            );
        }
        expected = end;
        let out = validators_dir.join(&node.node_id);
        // eth2-val-tools refuses to write into a directory that exists, and a
        // regenerated devnet reuses the same paths.
        if out.exists() {
            std::fs::remove_dir_all(&out)?;
        }

        let mut cmd = Tool::ValTools.command()?;
        cmd.arg("keystores")
            // Weak KDF. These keystores live for the length of one devnet and
            // the strong one takes minutes per key.
            .arg("--insecure")
            .arg("--out-loc")
            .arg(&out)
            .arg("--source-mnemonic")
            .arg(&cfg.mnemonic)
            .arg("--source-min")
            .arg(start.to_string())
            .arg("--source-max")
            .arg(end.to_string())
            .arg("--prysm-pass")
            .arg(KEYSTORE_PASSWORD);
        run(&mut cmd)?;
    }
    Ok(())
}

/// The validator set `eth-genesis-state-generator` builds the state from.
///
/// One entry covering the whole range, because the per-node split only decides
/// who signs; genesis just needs the keys in the same order the ranges were
/// handed out.
fn mnemonics_yaml(cfg: &ChainConfig) -> String {
    format!(
        "- mnemonic: \"{}\"\n  name: \"devnetr\"\n  start: 0\n  count: {}\n  balance: 32000000000\n",
        cfg.mnemonic, cfg.validator_count
    )
}

/// Build `genesis.ssz` from both layers' configs.
fn build_beacon_state(
    el_genesis: &Path,
    cl_config: &Path,
    mnemonics: &Path,
    output: &Path,
) -> anyhow::Result<()> {
    let mut cmd = Tool::BeaconGenesis.command()?;
    cmd.arg("beaconchain")
        .arg("--eth1-config")
        .arg(el_genesis)
        .arg("--config")
        .arg(cl_config)
        .arg("--mnemonics")
        .arg(mnemonics)
        .arg("--state-output")
        .arg(output);
    run(&mut cmd)?;

    if !output.is_file() {
        anyhow::bail!(
            "eth-genesis-state-generator reported success but {} is missing",
            output.display()
        );
    }
    Ok(())
}

/// Run a helper and return its stdout.
///
/// A failing Go binary exits with a bare status and puts the reason on stderr,
/// so both the command line and that stderr have to survive into the error or
/// the user is left with "exit status 1".
fn run(cmd: &mut Command) -> anyhow::Result<String> {
    let output = cmd
        .output()
        .map_err(|e| anyhow::anyhow!("failed to run `{}`: {e}", display(cmd)))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!(
            "`{}` failed with {}\n{}",
            display(cmd),
            output.status,
            stderr.trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The command as a user could retype it.
fn display(cmd: &Command) -> String {
    let mut out = cmd.get_program().to_string_lossy().into_owned();
    for arg in cmd.get_args() {
        let arg = arg.to_string_lossy();
        if arg.contains(' ') {
            out.push_str(&format!(" \"{arg}\""));
        } else {
            out.push(' ');
            out.push_str(&arg);
        }
    }
    out
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// Where a node's keystores land, mirroring what the planner puts in
/// [`crate::core::VcContext`].
pub fn node_keys_dir(validators_dir: &Path, node_id: &str) -> PathBuf {
    validators_dir.join(node_id).join("keys")
}

/// Where a node's per-keystore passwords land.
pub fn node_secrets_dir(validators_dir: &Path, node_id: &str) -> PathBuf {
    validators_dir.join(node_id).join("secrets")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes() -> Vec<NodeValidators> {
        vec![
            NodeValidators::new("lighthouse-geth-1", 0, 32),
            NodeValidators::new("prysm-reth-1", 32, 32),
        ]
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dn-gen-{}-{name}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        dir
    }

    #[test]
    fn resolve_chain_picks_a_genesis_time_once() {
        let cfg = ChainConfig {
            genesis_delay: 20,
            ..Default::default()
        };
        let resolved = resolve_chain(&cfg, &nodes());
        assert!(resolved.genesis_time >= now() + 20);
        // Already-resolved configs are left alone, or regenerating artifacts
        // would move genesis away from the running nodes.
        let again = resolve_chain(&resolved, &nodes());
        assert_eq!(again.genesis_time, resolved.genesis_time);
    }

    #[test]
    fn resolve_chain_counts_the_assigned_validators() {
        let resolved = resolve_chain(&ChainConfig::default(), &nodes());
        assert_eq!(resolved.validator_count, 64);
    }

    #[test]
    fn generate_refuses_an_unresolved_genesis_time() {
        let cfg = ChainConfig {
            genesis_time: 0,
            validator_count: 64,
            ..Default::default()
        };
        let err = generate(&cfg, &temp("unresolved"), &nodes())
            .unwrap_err()
            .to_string();
        assert!(err.contains("resolve_chain"), "{err}");
    }

    #[test]
    fn generate_refuses_a_validator_count_that_disagrees_with_the_nodes() {
        let cfg = ChainConfig {
            genesis_time: 1784030400,
            validator_count: 100,
            ..Default::default()
        };
        let err = generate(&cfg, &temp("mismatch"), &nodes())
            .unwrap_err()
            .to_string();
        assert!(err.contains("100"), "{err}");
        assert!(err.contains("64"), "{err}");
    }

    #[test]
    fn generate_without_the_toolchain_points_at_dn_doctor() {
        let guard = crate::genesis::testing::lock_env();
        std::env::set_var("DN_HOME", "/tmp/dn-genesis-no-tools");
        let dir = temp("no-tools");
        let cfg = resolve_chain(&ChainConfig::default(), &nodes());
        let err = generate(&cfg, &dir, &nodes()).unwrap_err().to_string();
        std::env::remove_var("DN_HOME");
        drop(guard);
        std::fs::remove_dir_all(&dir).ok();
        assert!(err.contains("dn doctor"), "{err}");
    }

    #[test]
    fn hdwallet_output_is_parsed() {
        let stdout = "public address: 0x8943545177806ED17B9F23F0a21ee5948eCaa776\n\
                      private key: bcdf20249abf0ed6d944c0288fad489e33f66b3960d9e6229c1cd214ed3bbe31\n";
        let account = parse_hdwallet(stdout, hd_path(0)).unwrap();
        assert_eq!(
            account.address,
            "0x8943545177806ED17B9F23F0a21ee5948eCaa776"
        );
        assert_eq!(
            account.private_key,
            "bcdf20249abf0ed6d944c0288fad489e33f66b3960d9e6229c1cd214ed3bbe31"
        );
        assert_eq!(account.hd_path, "m/44'/60'/0'/0/0");
    }

    #[test]
    fn a_truncated_hdwallet_run_is_an_error_not_an_empty_account() {
        let err = parse_hdwallet("public address: 0x00\n", hd_path(0)).unwrap_err();
        assert!(err.to_string().contains("private key"), "{err}");
        let err = parse_hdwallet("panic: bad mnemonic\n", hd_path(0)).unwrap_err();
        assert!(err.to_string().contains("address"), "{err}");
    }

    #[test]
    fn prefunded_accounts_land_in_the_el_alloc() {
        let cfg = ChainConfig {
            genesis_time: 1784030400,
            ..Default::default()
        };
        let addresses: Vec<String> = (0..PREFUNDED_ACCOUNTS)
            .map(|i| format!("0x{:040x}", i + 1))
            .collect();
        let geth = el_genesis::render(&cfg, &addresses);
        let alloc = geth["alloc"].as_object().unwrap();
        assert_eq!(
            alloc.len(),
            PREFUNDED_ACCOUNTS as usize
                + crate::genesis::el_genesis::SYSTEM_CONTRACT_ADDRESSES.len()
        );
        for address in &addresses {
            let bare = address.trim_start_matches("0x");
            assert!(alloc.contains_key(bare), "{address} missing from {alloc:?}");
            assert_ne!(alloc[bare]["balance"], "0x0");
        }
        // And through to the other two dialects.
        let expected = PREFUNDED_ACCOUNTS as usize
            + crate::genesis::el_genesis::SYSTEM_CONTRACT_ADDRESSES.len();
        assert_eq!(
            chainspec::from_geth(&geth)["accounts"]
                .as_object()
                .unwrap()
                .len(),
            expected
        );
        assert_eq!(
            besu::from_geth(&geth)["alloc"].as_object().unwrap().len(),
            expected
        );
    }

    #[test]
    fn hd_paths_are_the_standard_bip44_ones() {
        assert_eq!(hd_path(0), "m/44'/60'/0'/0/0");
        assert_eq!(hd_path(9), "m/44'/60'/0'/0/9");
    }

    #[test]
    fn mnemonics_file_covers_the_whole_validator_set() {
        let cfg = ChainConfig {
            validator_count: 64,
            ..Default::default()
        };
        let yaml = mnemonics_yaml(&cfg);
        let parsed: Vec<serde_yaml::Value> = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(parsed.len(), 1);
        let entry = &parsed[0];
        assert_eq!(entry["start"].as_u64(), Some(0));
        assert_eq!(entry["count"].as_u64(), Some(64));
        assert_eq!(entry["mnemonic"].as_str(), Some(cfg.mnemonic.as_str()));
    }

    #[test]
    fn failed_commands_report_the_command_line() {
        // `false` is on every unix, and exits 1 with no output, which is the
        // shape of failure this helper exists to make legible.
        let mut cmd = Command::new("false");
        cmd.arg("--some-flag").arg("a value");
        let err = run(&mut cmd).unwrap_err().to_string();
        assert!(err.contains("false --some-flag \"a value\""), "{err}");
        assert!(err.contains("exit status: 1"), "{err}");

        let err = run(&mut Command::new("dn-no-such-binary"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("dn-no-such-binary"), "{err}");
    }

    #[test]
    fn keystore_paths_match_what_the_planner_expects() {
        let dir = Path::new("/tmp/dn/devnets/t1/validators");
        assert_eq!(
            node_keys_dir(dir, "lighthouse-geth-1"),
            dir.join("lighthouse-geth-1").join("keys")
        );
        assert_eq!(
            node_secrets_dir(dir, "lighthouse-geth-1"),
            dir.join("lighthouse-geth-1").join("secrets")
        );
    }

    /// Stand-ins for the three Go binaries, installed where
    /// [`crate::genesis::tools`] looks for them.
    ///
    /// They mimic only the surface `generate` depends on: what the tools print,
    /// which flags carry the output paths, and what they leave on disk. That is
    /// enough to catch the orchestration bugs, argv shapes and directory layout
    /// mistakes that would otherwise only show up on a machine with the real
    /// toolchain installed.
    fn install_stub_tools(home: &Path) {
        use std::os::unix::fs::PermissionsExt;

        let dir = home.join("tools");
        std::fs::create_dir_all(&dir).unwrap();

        let scripts = [
            (
                Tool::Hdwallet,
                // One distinct address per HD path, so a bug that derives the
                // same account ten times collapses the alloc and is noticed.
                r#"#!/bin/sh
while [ $# -gt 0 ]; do
  case "$1" in
    -path) index=${2##*/}; shift 2;;
    *) shift;;
  esac
done
printf 'public address: 0x%040d\n' "$index"
printf 'private key: %064d\n' "$index"
"#,
            ),
            (
                Tool::ValTools,
                r#"#!/bin/sh
while [ $# -gt 0 ]; do
  case "$1" in
    --out-loc) out=$2; shift 2;;
    *) shift;;
  esac
done
[ -d "$out" ] && { echo "output for assignments already exists! Aborting" >&2; exit 1; }
mkdir -p "$out/keys/0xabc" "$out/secrets" "$out/prysm"
echo '{}' > "$out/keys/0xabc/voting-keystore.json"
echo 'pw' > "$out/secrets/0xabc"
"#,
            ),
            (
                Tool::BeaconGenesis,
                r#"#!/bin/sh
while [ $# -gt 0 ]; do
  case "$1" in
    --state-output) out=$2; shift 2;;
    *) shift;;
  esac
done
printf 'ssz' > "$out"
"#,
            ),
        ];

        for (tool, script) in scripts {
            let path = dir.join(tool.binary());
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn generate_produces_every_artifact_a_node_reads() {
        let _guard = crate::genesis::testing::lock_env();
        let home = temp("stub-home");
        install_stub_tools(&home);
        std::env::set_var("DN_HOME", &home);

        let dir = home.join("devnets/t1");
        let nodes = nodes();
        let cfg = resolve_chain(&ChainConfig::default(), &nodes);
        let result = generate(&cfg, &dir, &nodes);
        std::env::remove_var("DN_HOME");
        let artifacts = result.unwrap();

        for path in [
            &artifacts.el_genesis,
            &artifacts.cl_config,
            &artifacts.cl_genesis_ssz,
            &artifacts.jwt_secret,
        ] {
            assert!(path.is_file(), "{} is missing", path.display());
        }
        assert!(artifacts.el_genesis_besu.as_ref().unwrap().is_file());
        assert!(artifacts.el_genesis_chainspec.as_ref().unwrap().is_file());
        assert_eq!(artifacts.chain_id, cfg.chain_id);
        assert_eq!(artifacts.dir, dir);

        // The validator client wants exactly these three paths.
        assert!(artifacts.validators_dir.join("password.txt").is_file());
        for node in &nodes {
            assert!(node_keys_dir(&artifacts.validators_dir, &node.node_id).is_dir());
            assert!(node_secrets_dir(&artifacts.validators_dir, &node.node_id).is_dir());
        }

        // Ten distinct prefunded accounts, all of them in the alloc.
        let accounts: Vec<PrefundedAccount> =
            serde_json::from_slice(&std::fs::read(dir.join("prefunded_accounts.json")).unwrap())
                .unwrap();
        assert_eq!(accounts.len(), PREFUNDED_ACCOUNTS as usize);
        let geth: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&artifacts.el_genesis).unwrap()).unwrap();
        let alloc = geth["alloc"].as_object().unwrap();
        assert_eq!(
            alloc.len(),
            PREFUNDED_ACCOUNTS as usize
                + crate::genesis::el_genesis::SYSTEM_CONTRACT_ADDRESSES.len()
        );
        for account in &accounts {
            assert!(alloc.contains_key(account.address.trim_start_matches("0x")));
        }

        // Regenerating over the same directory has to work: eth2-val-tools
        // refuses to write into a keystore directory that already exists.
        std::env::set_var("DN_HOME", &home);
        let again = generate(&cfg, &dir, &nodes);
        std::env::remove_var("DN_HOME");
        again.unwrap();

        std::fs::remove_dir_all(&home).ok();
    }

    /// Needs the Go toolchain installed (`dn doctor --fix`) and takes tens of
    /// seconds, so it is not part of the default run.
    #[test]
    #[ignore]
    fn end_to_end_generation() {
        let dir = temp("e2e");
        let nodes = nodes();
        let cfg = resolve_chain(&ChainConfig::default(), &nodes);
        let artifacts = generate(&cfg, &dir, &nodes).unwrap();

        assert!(artifacts.cl_genesis_ssz.is_file());
        assert!(artifacts.el_genesis.is_file());
        assert!(artifacts.cl_config.is_file());
        assert!(artifacts.jwt_secret.is_file());
        // Lighthouse will not open the testnet dir without this, and grandine
        // will not open it without the other.
        assert!(dir.join("deposit_contract_block.txt").is_file());
        assert!(dir.join("bootstrap_nodes.txt").is_file());
        for node in &nodes {
            assert!(node_keys_dir(&artifacts.validators_dir, &node.node_id).is_dir());
            assert!(node_secrets_dir(&artifacts.validators_dir, &node.node_id).is_dir());
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
