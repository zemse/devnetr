use std::path::{Path, PathBuf};

use crate::core::{ClClient, ClContext, VcContext};

use crate::adapters::util::log_level;
use crate::adapters::ClAdapter;

/// prysm.
///
/// Ships the beacon node and validator as separate binaries. Bootnodes are
/// repeated flags rather than one comma-separated list, and `--min-sync-peers=0`
/// is needed so a single-node devnet can produce blocks at all.
pub struct PrysmAdapter;

impl ClAdapter for PrysmAdapter {
    fn client(&self) -> ClClient {
        ClClient::Prysm
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("cmd/beacon-chain/main.go").is_file()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("build/bin/beacon-chain")
    }

    fn validator_artifact_path(&self, dir: &Path) -> Option<PathBuf> {
        Some(dir.join("build/bin/validator"))
    }

    fn validator_binary_beside(&self, beacon: &Path) -> Option<PathBuf> {
        Some(beacon.with_file_name("validator"))
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        // Two binaries, and a beacon node with no validator client is a devnet
        // that never proposes, so they are built as one command that has to
        // succeed as a whole.
        (
            "sh",
            vec![
                "-c".into(),
                "go build -o build/bin/beacon-chain ./cmd/beacon-chain && \
                 go build -o build/bin/validator ./cmd/validator"
                    .into(),
            ],
        )
    }

    fn beacon_argv(&self, ctx: &ClContext) -> Vec<String> {
        let mut argv = vec![
            "--accept-terms-of-use=true".into(),
            format!("--datadir={}", ctx.data_dir.display()),
            format!("--chain-config-file={}", ctx.artifacts.cl_config.display()),
            format!("--genesis-state={}", ctx.artifacts.cl_genesis_ssz.display()),
            format!(
                "--contract-deployment-block={}",
                ctx.artifacts.deposit_contract_block
            ),
            format!(
                "--verbosity={}",
                log_level(ctx.verbosity, ["error", "warn", "info", "debug", "trace"])
            ),
            format!("--execution-endpoint={}", ctx.engine_url),
            format!("--jwt-secret={}", ctx.artifacts.jwt_secret.display()),
            format!("--rpc-host={}", ctx.bind_address),
            format!("--rpc-port={}", ctx.ports.cl_rpc),
            format!("--http-host={}", ctx.bind_address),
            format!("--http-port={}", ctx.ports.cl_http),
            "--http-cors-domain=*".into(),
            format!("--p2p-host-ip={}", ctx.advertise_address),
            format!("--p2p-tcp-port={}", ctx.ports.cl_p2p_tcp),
            format!("--p2p-udp-port={}", ctx.ports.cl_p2p_udp),
            format!("--p2p-quic-port={}", ctx.ports.cl_p2p_quic),
            "--p2p-static-id=true".into(),
            // Every devnet node shares one host IP, which prysm's colocation
            // filter would otherwise treat as a sybil cluster and drop.
            "--p2p-colocation-whitelist=0.0.0.0/0,::/0".into(),
            // A devnet can legitimately have one peer, or none at genesis.
            "--min-sync-peers=0".into(),
            "--disable-monitoring=false".into(),
            format!("--monitoring-host={}", ctx.bind_address),
            format!("--monitoring-port={}", ctx.ports.cl_metrics),
        ];
        // prysm wants one flag per bootnode rather than a joined list.
        for b in &ctx.bootnodes {
            argv.push(format!("--bootstrap-node={b}"));
        }
        argv.extend(ctx.extra_args.iter().cloned());
        argv
    }

    fn validator_argv(&self, ctx: &VcContext) -> Option<Vec<String>> {
        let mut argv = vec![
            "--accept-terms-of-use=true".into(),
            format!("--datadir={}", ctx.data_dir.display()),
            format!("--chain-config-file={}", ctx.artifacts.cl_config.display()),
            format!("--beacon-rpc-provider={}", ctx.beacon_url),
            format!("--beacon-rest-api-provider={}", ctx.beacon_url),
            format!("--wallet-dir={}", ctx.keys_dir.display()),
            format!(
                "--wallet-password-file={}",
                ctx.keys_password_file.display()
            ),
            format!(
                "--verbosity={}",
                log_level(ctx.verbosity, ["error", "warn", "info", "debug", "trace"])
            ),
            "--disable-monitoring=false".into(),
            format!("--monitoring-port={}", ctx.ports.vc_metrics),
        ];
        argv.extend(ctx.extra_args.iter().cloned());
        Some(argv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::cl::tests::ctx;

    #[test]
    fn bootnodes_are_repeated_flags_not_a_joined_list() {
        let mut c = ctx(ClClient::Prysm);
        c.bootnodes = vec!["enr:-a".into(), "enr:-b".into()];
        let argv = PrysmAdapter.beacon_argv(&c);
        assert!(
            argv.contains(&"--bootstrap-node=enr:-a".to_string()),
            "{argv:?}"
        );
        assert!(
            argv.contains(&"--bootstrap-node=enr:-b".to_string()),
            "{argv:?}"
        );
        assert!(
            !argv.iter().any(|a| a.contains("enr:-a,enr:-b")),
            "{argv:?}"
        );
    }

    #[test]
    fn allows_a_devnet_with_no_peers_to_progress() {
        // The mainnet default of 3 would stall a small devnet at genesis.
        assert!(PrysmAdapter
            .beacon_argv(&ctx(ClClient::Prysm))
            .contains(&"--min-sync-peers=0".to_string()));
    }

    #[test]
    fn whitelists_colocated_peers() {
        assert!(PrysmAdapter
            .beacon_argv(&ctx(ClClient::Prysm))
            .iter()
            .any(|a| a.starts_with("--p2p-colocation-whitelist=")));
    }
}
