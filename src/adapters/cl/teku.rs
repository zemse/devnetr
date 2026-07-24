use std::path::{Path, PathBuf};

use crate::core::{ClClient, ClContext, VcContext};

use crate::adapters::util::{bootnodes_flag, log_level};
use crate::adapters::ClAdapter;

/// teku.
///
/// `--network` takes the config file path directly. The validator lives in the
/// same binary under the `validator-client` subcommand.
pub struct TekuAdapter;

impl ClAdapter for TekuAdapter {
    fn client(&self) -> ClClient {
        ClClient::Teku
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("teku/build.gradle").is_file()
            || (dir.join("settings.gradle").is_file() && dir.join("beacon").is_dir())
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("build/install/teku/bin/teku")
    }

    fn validator_artifact_path(&self, dir: &Path) -> Option<PathBuf> {
        Some(self.artifact_path(dir))
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        ("./gradlew", vec!["installDist".into()])
    }

    fn beacon_argv(&self, ctx: &ClContext) -> Vec<String> {
        let mut argv = vec![
            format!("--data-path={}", ctx.data_dir.display()),
            format!("--network={}", ctx.artifacts.cl_config.display()),
            format!("--initial-state={}", ctx.artifacts.cl_genesis_ssz.display()),
            format!(
                "--logging={}",
                log_level(ctx.verbosity, ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"])
            ),
            "--log-destination=CONSOLE".into(),
            format!("--ee-endpoint={}", ctx.engine_url),
            format!(
                "--ee-jwt-secret-file={}",
                ctx.artifacts.jwt_secret.display()
            ),
            "--rest-api-enabled=true".into(),
            format!("--rest-api-interface={}", ctx.bind_address),
            format!("--rest-api-port={}", ctx.ports.cl_http),
            "--rest-api-host-allowlist=*".into(),
            "--rest-api-docs-enabled=true".into(),
            "--p2p-enabled=true".into(),
            format!("--p2p-port={}", ctx.ports.cl_p2p_tcp),
            format!("--p2p-advertised-ip={}", ctx.advertise_address),
            // Devnet peers share a LAN, which teku otherwise refuses to
            // discover on.
            "--p2p-discovery-site-local-addresses-enabled=true".into(),
            format!("--p2p-peer-lower-bound={}", 0),
            "--data-storage-mode=ARCHIVE".into(),
            "--data-storage-non-canonical-blocks-enabled=true".into(),
            // A fresh devnet is always outside a weak-subjectivity period.
            "--ignore-weak-subjectivity-period-enabled=true".into(),
            "--metrics-enabled".into(),
            format!("--metrics-interface={}", ctx.bind_address),
            format!("--metrics-port={}", ctx.ports.cl_metrics),
            "--metrics-host-allowlist=*".into(),
            "--metrics-categories=BEACON,PROCESS,LIBP2P,JVM,NETWORK".into(),
        ];
        argv.extend(bootnodes_flag("--p2p-discovery-bootnodes", &ctx.bootnodes));
        argv.extend(ctx.extra_args.iter().cloned());
        argv
    }

    fn validator_argv(&self, ctx: &VcContext) -> Option<Vec<String>> {
        let mut argv = vec![
            "validator-client".into(),
            format!("--data-path={}", ctx.data_dir.display()),
            format!("--network={}", ctx.artifacts.cl_config.display()),
            format!("--beacon-node-api-endpoint={}", ctx.beacon_url),
            // teku pairs a keystore dir with a matching password dir, colon
            // separated, rather than taking two flags.
            format!(
                "--validator-keys={}:{}",
                ctx.keys_dir.display(),
                ctx.secrets_dir.display()
            ),
            format!(
                "--logging={}",
                log_level(ctx.verbosity, ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"])
            ),
            "--log-destination=CONSOLE".into(),
            "--metrics-enabled".into(),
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
    fn network_flag_points_at_the_config_file() {
        let c = ctx(ClClient::Teku);
        assert!(TekuAdapter
            .beacon_argv(&c)
            .contains(&format!("--network={}", c.artifacts.cl_config.display())));
    }

    #[test]
    fn validator_keys_use_teku_colon_pair_syntax() {
        let c = vc_ctx(ClClient::Teku);
        let argv = TekuAdapter.validator_argv(&c).unwrap().join(" ");
        let expected = format!(
            "--validator-keys={}:{}",
            c.keys_dir.display(),
            c.secrets_dir.display()
        );
        assert!(argv.contains(&expected), "{argv}");
    }
}
