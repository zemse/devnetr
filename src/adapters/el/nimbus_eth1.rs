use std::path::{Path, PathBuf};

use crate::core::{ElClient, ElContext};

use crate::adapters::util::{bootnodes_flag, log_level};
use crate::adapters::ElAdapter;

/// nimbus-eth1, which dora labels `nimbusel`.
///
/// Splits TCP and UDP p2p into separate flags and needs `--engine-api` to be
/// switched on explicitly.
pub struct NimbusEth1Adapter;

impl ElAdapter for NimbusEth1Adapter {
    fn client(&self) -> ElClient {
        ElClient::NimbusEth1
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("execution_chain.nim").is_file()
            || dir.join("nimbus_execution_client.nim").is_file()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("build/nimbus_execution_client")
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        ("make", vec!["nimbus_execution_client".into()])
    }

    fn argv(&self, ctx: &ElContext) -> Vec<String> {
        let mut argv = vec![
            format!("--data-dir={}", ctx.data_dir.display()),
            format!("--custom-network={}", ctx.genesis_file().display()),
            format!(
                "--log-level={}",
                log_level(ctx.verbosity, ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"])
            ),
            "--rpc".into(),
            format!("--http-address={}", ctx.bind_address),
            format!("--http-port={}", ctx.ports.el_rpc),
            "--rpc-api=admin,eth,debug".into(),
            "--ws".into(),
            "--ws-api=admin,eth,debug".into(),
            "--engine-api".into(),
            format!("--engine-api-address={}", ctx.bind_address),
            format!("--engine-api-port={}", ctx.ports.el_engine),
            format!("--jwt-secret={}", ctx.artifacts.jwt_secret.display()),
            format!("--nat=extip:{}", ctx.advertise_address),
            format!("--tcp-port={}", ctx.ports.el_p2p),
            format!("--udp-port={}", ctx.ports.el_p2p),
            "--metrics".into(),
            format!("--metrics-address={}", ctx.bind_address),
            format!("--metrics-port={}", ctx.ports.el_metrics),
        ];
        argv.extend(bootnodes_flag("--bootstrap-node", &ctx.bootnodes));
        argv.extend(ctx.extra_args.iter().cloned());
        argv
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::el::tests::ctx;

    #[test]
    fn engine_api_is_explicitly_enabled() {
        // nimbus-eth1 leaves the engine API off by default, so a missing
        // --engine-api produces a node the beacon node can never drive.
        assert!(NimbusEth1Adapter
            .argv(&ctx(ElClient::NimbusEth1))
            .contains(&"--engine-api".to_string()));
    }

    #[test]
    fn tcp_and_udp_ports_are_set_separately() {
        let c = ctx(ElClient::NimbusEth1);
        let argv = NimbusEth1Adapter.argv(&c);
        assert!(argv.contains(&format!("--tcp-port={}", c.ports.el_p2p)));
        assert!(argv.contains(&format!("--udp-port={}", c.ports.el_p2p)));
    }
}
