use std::path::{Path, PathBuf};

use crate::core::{ElClient, ElContext};

use crate::adapters::util::{bootnodes_flag, log_level};
use crate::adapters::ElAdapter;

/// reth.
///
/// reth takes the genesis file directly via `--chain`, so it needs no init
/// pass. Verbosity is the repeated `-v` form rather than a level name.
pub struct RethAdapter;

impl ElAdapter for RethAdapter {
    fn client(&self) -> ElClient {
        ElClient::Reth
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("bin/reth/Cargo.toml").is_file()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("target/release/reth")
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        // reth's default features include `jit`, which pulls in `revmc-llvm`
        // and fails the build outright on any machine without a matching
        // system LLVM. The devnet does not need the JIT, so the default set is
        // respelled without it rather than making LLVM a prerequisite.
        (
            "cargo",
            vec![
                "build".into(),
                "--release".into(),
                "--bin".into(),
                "reth".into(),
                "--no-default-features".into(),
                "--features".into(),
                [
                    "jemalloc",
                    "otlp",
                    "otlp-logs",
                    "reth-revm/portable",
                    "js-tracer",
                    "keccak-cache-global",
                    "asm-keccak",
                    "gmp",
                    "min-trace-logs",
                ]
                .join(","),
            ],
        )
    }

    fn argv(&self, ctx: &ElContext) -> Vec<String> {
        let mut argv = vec![
            "node".into(),
            format!("--datadir={}", ctx.data_dir.display()),
            format!("--chain={}", ctx.genesis_file().display()),
            log_level(ctx.verbosity, ["-v", "-vv", "-vvv", "-vvvv", "-vvvvv"]),
            "--http".into(),
            format!("--http.addr={}", ctx.bind_address),
            format!("--http.port={}", ctx.ports.el_rpc),
            "--http.corsdomain=*".into(),
            "--http.api=admin,net,eth,web3,debug,txpool,trace".into(),
            "--ws".into(),
            format!("--ws.addr={}", ctx.bind_address),
            format!("--ws.port={}", ctx.ports.el_ws),
            "--ws.api=net,eth".into(),
            "--ws.origins=*".into(),
            format!("--nat=extip:{}", ctx.advertise_address),
            format!("--authrpc.addr={}", ctx.bind_address),
            format!("--authrpc.port={}", ctx.ports.el_engine),
            format!("--authrpc.jwtsecret={}", ctx.artifacts.jwt_secret.display()),
            format!("--metrics={}:{}", ctx.bind_address, ctx.ports.el_metrics),
            format!("--port={}", ctx.ports.el_p2p),
            format!("--discovery.port={}", ctx.ports.el_p2p),
            "--full".into(),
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
    fn subcommand_comes_first() {
        assert_eq!(RethAdapter.argv(&ctx(ElClient::Reth))[0], "node");
    }

    #[test]
    fn verbosity_uses_repeated_v_form() {
        let mut c = ctx(ElClient::Reth);
        c.verbosity = 5;
        assert!(RethAdapter.argv(&c).contains(&"-vvvvv".to_string()));
        c.verbosity = 1;
        assert!(RethAdapter.argv(&c).contains(&"-v".to_string()));
    }

    #[test]
    fn metrics_flag_is_a_socket_address() {
        let c = ctx(ElClient::Reth);
        let argv = RethAdapter.argv(&c).join(" ");
        assert!(
            argv.contains(&format!("--metrics=127.0.0.1:{}", c.ports.el_metrics)),
            "{argv}"
        );
    }
}
