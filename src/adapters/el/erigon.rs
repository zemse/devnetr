use std::path::{Path, PathBuf};

use crate::core::{ElClient, ElContext};

use crate::adapters::util::{bootnodes_flag, log_level};
use crate::adapters::ElAdapter;

/// erigon.
///
/// Like geth, erigon initialises its datadir from genesis in a separate pass.
/// `--externalcl` stops it from running its own embedded consensus client.
pub struct ErigonAdapter;

impl ElAdapter for ErigonAdapter {
    fn client(&self) -> ElClient {
        ElClient::Erigon
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("cmd/erigon/main.go").is_file()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("build/bin/erigon")
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        ("make", vec!["erigon".into()])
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
            format!("--datadir={}", ctx.data_dir.display()),
            format!("--networkid={}", ctx.artifacts.chain_id),
            format!(
                "--log.console.verbosity={}",
                log_level(ctx.verbosity, ["crit", "warn", "info", "dbug", "trce"])
            ),
            format!("--port={}", ctx.ports.el_p2p),
            "--http".into(),
            format!("--http.addr={}", ctx.bind_address),
            format!("--http.port={}", ctx.ports.el_rpc),
            "--http.vhosts=*".into(),
            "--http.corsdomain=*".into(),
            "--http.api=eth,erigon,engine,web3,net,debug,trace,txpool,admin".into(),
            "--ws".into(),
            format!("--authrpc.addr={}", ctx.bind_address),
            format!("--authrpc.port={}", ctx.ports.el_engine),
            "--authrpc.vhosts=*".into(),
            format!("--authrpc.jwtsecret={}", ctx.artifacts.jwt_secret.display()),
            format!("--nat=extip:{}", ctx.advertise_address),
            // Without this erigon drives its own caplin beacon node and ignores
            // the beacon node devnetr paired it with.
            "--externalcl".into(),
            "--allow-insecure-unlock".into(),
            "--metrics".into(),
            format!("--metrics.addr={}", ctx.bind_address),
            format!("--metrics.port={}", ctx.ports.el_metrics),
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
    fn disables_the_embedded_consensus_client() {
        // erigon ships caplin; without --externalcl it would ignore the beacon
        // node devnetr paired it with and the node would look healthy while
        // following a different chain.
        assert!(ErigonAdapter
            .argv(&ctx(ElClient::Erigon))
            .contains(&"--externalcl".to_string()));
    }

    #[test]
    fn network_id_comes_from_the_devnet_chain_id() {
        let c = ctx(ElClient::Erigon);
        assert!(ErigonAdapter
            .argv(&c)
            .contains(&format!("--networkid={}", c.artifacts.chain_id)));
    }
}
