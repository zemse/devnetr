use std::path::{Path, PathBuf};

use crate::core::{ElClient, ElContext};

use crate::adapters::util::{bootnodes_flag, log_level};
use crate::adapters::ElAdapter;

/// go-ethereum.
///
/// geth cannot start against an empty datadir, so a `geth init` pass runs
/// first. `--override.genesis` then keeps the running node pinned to the same
/// file (verified present in `cmd/utils/flags.go` on the devnet-7 branch).
pub struct GethAdapter;

impl ElAdapter for GethAdapter {
    fn client(&self) -> ElClient {
        ElClient::Geth
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("cmd/geth/main.go").is_file()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("build/bin/geth")
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        ("make", vec!["geth".into()])
    }

    fn init_argv(&self, ctx: &ElContext) -> Option<Vec<String>> {
        Some(vec![
            "init".into(),
            format!("--datadir={}", ctx.data_dir.display()),
            ctx.genesis_file().display().to_string(),
        ])
    }

    fn argv(&self, ctx: &ElContext) -> Vec<String> {
        let mut argv = vec![
            format!("--override.genesis={}", ctx.genesis_file().display()),
            format!(
                "--verbosity={}",
                log_level(ctx.verbosity, ["1", "2", "3", "4", "5"])
            ),
            format!("--datadir={}", ctx.data_dir.display()),
            "--http".into(),
            format!("--http.addr={}", ctx.bind_address),
            format!("--http.port={}", ctx.ports.el_rpc),
            "--http.vhosts=*".into(),
            "--http.corsdomain=*".into(),
            "--http.api=admin,engine,net,eth,web3,debug,txpool".into(),
            "--ws".into(),
            format!("--ws.addr={}", ctx.bind_address),
            format!("--ws.port={}", ctx.ports.el_ws),
            "--ws.api=admin,engine,net,eth,web3,debug,txpool".into(),
            "--ws.origins=*".into(),
            format!("--nat=extip:{}", ctx.advertise_address),
            format!("--authrpc.addr={}", ctx.bind_address),
            format!("--authrpc.port={}", ctx.ports.el_engine),
            "--authrpc.vhosts=*".into(),
            format!("--authrpc.jwtsecret={}", ctx.artifacts.jwt_secret.display()),
            "--syncmode=full".into(),
            "--rpc.allow-unprotected-txs".into(),
            "--metrics".into(),
            format!("--metrics.addr={}", ctx.bind_address),
            format!("--metrics.port={}", ctx.ports.el_metrics),
            format!("--port={}", ctx.ports.el_p2p),
            format!("--discovery.port={}", ctx.ports.el_p2p),
            // A devnet has no real fee market; keep the floor low enough that
            // spammers and faucets do not need to guess a gas price.
            "--miner.gasprice=1".into(),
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
    fn init_runs_against_the_same_genesis_the_node_overrides_with() {
        let c = ctx(ElClient::Geth);
        let init = GethAdapter.init_argv(&c).unwrap();
        let genesis = c.genesis_file().display().to_string();
        assert_eq!(init[0], "init");
        assert!(init.contains(&genesis), "{init:?}");
        assert!(GethAdapter
            .argv(&c)
            .contains(&format!("--override.genesis={genesis}")));
    }

    #[test]
    fn binds_and_advertises_separately() {
        let mut c = ctx(ElClient::Geth);
        c.bind_address = "0.0.0.0".into();
        c.advertise_address = "192.168.1.5".into();
        let argv = GethAdapter.argv(&c).join(" ");
        assert!(argv.contains("--http.addr=0.0.0.0"), "{argv}");
        assert!(argv.contains("--nat=extip:192.168.1.5"), "{argv}");
    }
}
