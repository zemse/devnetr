use std::path::{Path, PathBuf};

use crate::core::{ElClient, ElContext};

use crate::adapters::util::{bootnodes_flag, log_level};
use crate::adapters::ElAdapter;

/// ethrex (LambdaClass).
///
/// Takes genesis via `--network`, and splits p2p into separate TCP and
/// discovery ports.
pub struct EthrexAdapter;

impl ElAdapter for EthrexAdapter {
    fn client(&self) -> ElClient {
        ElClient::Ethrex
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("cmd/ethrex/Cargo.toml").is_file() || dir.join("crates/blockchain").is_dir()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("target/release/ethrex")
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        (
            "cargo",
            vec![
                "build".into(),
                "--release".into(),
                "--bin".into(),
                "ethrex".into(),
            ],
        )
    }

    fn argv(&self, ctx: &ElContext) -> Vec<String> {
        let mut argv = vec![
            format!("--datadir={}", ctx.data_dir.display()),
            format!("--network={}", ctx.genesis_file().display()),
            "--syncmode=full".into(),
            format!(
                "--log.level={}",
                log_level(ctx.verbosity, ["error", "warn", "info", "debug", "trace"])
            ),
            format!("--http.addr={}", ctx.bind_address),
            format!("--http.port={}", ctx.ports.el_rpc),
            "--http.api=eth,net,web3,debug,admin,txpool".into(),
            format!("--authrpc.addr={}", ctx.bind_address),
            format!("--authrpc.port={}", ctx.ports.el_engine),
            format!("--authrpc.jwtsecret={}", ctx.artifacts.jwt_secret.display()),
            format!("--p2p.port={}", ctx.ports.el_p2p),
            format!("--discovery.port={}", ctx.ports.el_p2p),
            "--metrics".into(),
            format!("--metrics.addr={}", ctx.bind_address),
            format!("--metrics.port={}", ctx.ports.el_metrics),
            format!("--nat.extip={}", ctx.advertise_address),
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
    fn genesis_is_passed_as_the_network() {
        let c = ctx(ElClient::Ethrex);
        assert!(EthrexAdapter
            .argv(&c)
            .contains(&format!("--network={}", c.genesis_file().display())));
    }

    #[test]
    fn nat_flag_uses_ethrex_spelling() {
        // ethrex spells this `--nat.extip=`, unlike geth's `--nat=extip:`.
        let argv = EthrexAdapter.argv(&ctx(ElClient::Ethrex)).join(" ");
        assert!(argv.contains("--nat.extip=127.0.0.1"), "{argv}");
    }
}
