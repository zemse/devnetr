use std::path::{Path, PathBuf};

use crate::core::{ClClient, ClContext, VcContext};

use crate::adapters::util::{bootnodes_flag, log_level};
use crate::adapters::ClAdapter;

/// lighthouse.
///
/// Takes a `--testnet-dir` holding `config.yaml` and `genesis.ssz` rather than
/// pointing at each file. `--allow-insecure-genesis-sync` is required because a
/// freshly generated devnet has no weak-subjectivity checkpoint to verify
/// against.
pub struct LighthouseAdapter;

impl ClAdapter for LighthouseAdapter {
    fn client(&self) -> ClClient {
        ClClient::Lighthouse
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("beacon_node/Cargo.toml").is_file()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("target/release/lighthouse")
    }

    fn validator_artifact_path(&self, dir: &Path) -> Option<PathBuf> {
        // One binary, two subcommands.
        Some(self.artifact_path(dir))
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        (
            "cargo",
            vec![
                "build".into(),
                "--release".into(),
                "--bin".into(),
                "lighthouse".into(),
            ],
        )
    }

    fn beacon_argv(&self, ctx: &ClContext) -> Vec<String> {
        let mut argv = vec![
            "beacon_node".into(),
            format!("--datadir={}", ctx.data_dir.display()),
            format!("--testnet-dir={}", ctx.artifacts.dir.display()),
            format!(
                "--debug-level={}",
                log_level(ctx.verbosity, ["error", "warn", "info", "debug", "trace"])
            ),
            format!("--execution-endpoint={}", ctx.engine_url),
            format!("--execution-jwt={}", ctx.artifacts.jwt_secret.display()),
            "--http".into(),
            format!("--http-address={}", ctx.bind_address),
            format!("--http-port={}", ctx.ports.cl_http),
            "--http-allow-origin=*".into(),
            format!("--listen-address={}", ctx.bind_address),
            format!("--port={}", ctx.ports.cl_p2p_tcp),
            format!("--discovery-port={}", ctx.ports.cl_p2p_udp),
            format!("--quic-port={}", ctx.ports.cl_p2p_quic),
            format!("--enr-address={}", ctx.advertise_address),
            format!("--enr-tcp-port={}", ctx.ports.cl_p2p_tcp),
            format!("--enr-udp-port={}", ctx.ports.cl_p2p_udp),
            format!("--enr-quic-port={}", ctx.ports.cl_p2p_quic),
            "--disable-enr-auto-update".into(),
            "--enable-private-discovery".into(),
            // Devnet peers are all on one host, so the discv5 packet filter
            // would rate-limit them as if they were a single flooding peer.
            "--disable-packet-filter".into(),
            // A devnet genesis has no checkpoint to weak-subjectivity check.
            "--allow-insecure-genesis-sync".into(),
            // The fast confirmation rule, off by default. A devnet exists to
            // exercise what is being shipped, and without this the node never
            // publishes the `fast_confirmation` event the dashboard reads, so
            // every slot looks unconfirmed. It also feeds the confirmed root to
            // the execution layer as `safe_block_hash`, which is worth having
            // under test.
            "--enable-fast-confirmation".into(),
            "--metrics".into(),
            format!("--metrics-address={}", ctx.bind_address),
            format!("--metrics-port={}", ctx.ports.cl_metrics),
            "--metrics-allow-origin=*".into(),
        ];
        argv.extend(bootnodes_flag("--boot-nodes", &ctx.bootnodes));
        argv.extend(ctx.extra_args.iter().cloned());
        argv
    }

    fn validator_argv(&self, ctx: &VcContext) -> Option<Vec<String>> {
        let mut argv = vec![
            "validator_client".into(),
            // No `--datadir`: lighthouse rejects it alongside `--validators-dir`,
            // which is where it also keeps the slashing protection database and
            // `validator_definitions.yml`. That directory is per node, so the
            // state still lands somewhere private to this node.
            format!("--testnet-dir={}", ctx.artifacts.dir.display()),
            format!("--beacon-nodes={}", ctx.beacon_url),
            format!("--validators-dir={}", ctx.keys_dir.display()),
            format!("--secrets-dir={}", ctx.secrets_dir.display()),
            // Lighthouse refuses to start if any loaded validator has no fee
            // recipient, so this is required rather than cosmetic.
            format!("--suggested-fee-recipient={}", ctx.fee_recipient),
            format!(
                "--debug-level={}",
                log_level(ctx.verbosity, ["error", "warn", "info", "debug", "trace"])
            ),
            // Every devnet key is fresh, so the 2-epoch doppelganger wait only
            // delays the chain reaching finality.
            "--init-slashing-protection".into(),
            "--metrics".into(),
            format!("--metrics-address={}", "127.0.0.1"),
            format!("--metrics-port={}", ctx.ports.vc_metrics),
        ];
        argv.extend(ctx.extra_args.iter().cloned());
        Some(argv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::cl::tests::{ctx, vc_ctx};

    #[test]
    fn uses_a_testnet_dir_rather_than_individual_files() {
        let c = ctx(ClClient::Lighthouse);
        let argv = LighthouseAdapter.beacon_argv(&c).join(" ");
        assert!(
            argv.contains(&format!("--testnet-dir={}", c.artifacts.dir.display())),
            "{argv}"
        );
    }

    #[test]
    fn tolerates_a_genesis_with_no_checkpoint() {
        // Without this flag lighthouse refuses to sync a chain it cannot
        // weak-subjectivity check, which is every freshly created devnet.
        assert!(LighthouseAdapter
            .beacon_argv(&ctx(ClClient::Lighthouse))
            .contains(&"--allow-insecure-genesis-sync".to_string()));
    }

    #[test]
    fn subcommands_distinguish_beacon_from_validator() {
        assert_eq!(
            LighthouseAdapter.beacon_argv(&ctx(ClClient::Lighthouse))[0],
            "beacon_node"
        );
        assert_eq!(
            LighthouseAdapter
                .validator_argv(&vc_ctx(ClClient::Lighthouse))
                .unwrap()[0],
            "validator_client"
        );
    }
}
