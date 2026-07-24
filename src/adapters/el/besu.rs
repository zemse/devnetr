use std::path::{Path, PathBuf};

use crate::core::{ElClient, ElContext};

use crate::adapters::util::{bootnodes_flag, log_level};
use crate::adapters::ElAdapter;

/// besu.
///
/// Besu's CLI is entirely `--kebab-case=value`, its log levels are uppercase,
/// and it reads its own genesis dialect (`besu.json`).
pub struct BesuAdapter;

impl ElAdapter for BesuAdapter {
    fn client(&self) -> ElClient {
        ElClient::Besu
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("besu/build.gradle").is_file() || dir.join("settings.gradle").is_file()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("build/install/besu/bin/besu")
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        ("./gradlew", vec!["installDist".into()])
    }

    fn argv(&self, ctx: &ElContext) -> Vec<String> {
        let mut argv = vec![
            format!("--data-path={}", ctx.data_dir.display()),
            format!("--genesis-file={}", ctx.genesis_file().display()),
            "--data-storage-format=BONSAI".into(),
            format!(
                "--logging={}",
                log_level(ctx.verbosity, ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"])
            ),
            "--host-allowlist=*".into(),
            "--rpc-http-enabled=true".into(),
            format!("--rpc-http-host={}", ctx.bind_address),
            format!("--rpc-http-port={}", ctx.ports.el_rpc),
            "--rpc-http-api=ADMIN,ETH,NET,DEBUG,TXPOOL,ENGINE,TRACE,WEB3".into(),
            "--rpc-http-cors-origins=*".into(),
            "--rpc-http-max-active-connections=300".into(),
            "--rpc-ws-enabled=true".into(),
            format!("--rpc-ws-host={}", ctx.bind_address),
            format!("--rpc-ws-port={}", ctx.ports.el_ws),
            "--rpc-ws-api=ADMIN,ETH,NET,DEBUG,TXPOOL,ENGINE,TRACE,WEB3".into(),
            "--engine-rpc-enabled=true".into(),
            format!("--engine-rpc-port={}", ctx.ports.el_engine),
            format!("--engine-jwt-secret={}", ctx.artifacts.jwt_secret.display()),
            "--engine-host-allowlist=*".into(),
            "--p2p-enabled=true".into(),
            format!("--p2p-host={}", ctx.advertise_address),
            format!("--p2p-port={}", ctx.ports.el_p2p),
            "--sync-mode=FULL".into(),
            "--metrics-enabled=true".into(),
            format!("--metrics-host={}", ctx.bind_address),
            format!("--metrics-port={}", ctx.ports.el_metrics),
            "--min-gas-price=1".into(),
        ];
        argv.extend(bootnodes_flag("--bootnodes", &ctx.bootnodes));
        argv.extend(ctx.extra_args.iter().cloned());
        argv
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::el::tests::ctx;

    #[test]
    fn reads_the_besu_genesis_dialect() {
        let argv = BesuAdapter.argv(&ctx(ElClient::Besu)).join(" ");
        assert!(argv.contains("--genesis-file="), "{argv}");
        assert!(argv.contains("besu.json"), "{argv}");
    }

    #[test]
    fn log_levels_are_uppercase() {
        let mut c = ctx(ElClient::Besu);
        c.verbosity = 4;
        assert!(BesuAdapter
            .argv(&c)
            .contains(&"--logging=DEBUG".to_string()));
    }

    #[test]
    fn falls_back_to_geth_genesis_when_besu_dialect_is_absent() {
        let mut c = ctx(ElClient::Besu);
        c.artifacts.el_genesis_besu = None;
        let argv = BesuAdapter.argv(&c).join(" ");
        assert!(argv.contains("genesis.json"), "{argv}");
    }
}
