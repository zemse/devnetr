use std::path::{Path, PathBuf};

use crate::core::{ElClient, ElContext};

use crate::adapters::util::{bootnodes_flag, log_level};
use crate::adapters::ElAdapter;

/// nethermind.
///
/// Its CLI is `--Section.Key=value` in PascalCase, and it reads a chainspec
/// rather than a geth-style genesis.
pub struct NethermindAdapter;

impl ElAdapter for NethermindAdapter {
    fn client(&self) -> ElClient {
        ElClient::Nethermind
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("src/Nethermind/Nethermind.sln").is_file() || dir.join("src/Nethermind").is_dir()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("src/Nethermind/artifacts/bin/Nethermind.Runner/release/nethermind")
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        (
            "dotnet",
            vec![
                "build".into(),
                "src/Nethermind/Nethermind.sln".into(),
                "-c".into(),
                "release".into(),
            ],
        )
    }

    fn argv(&self, ctx: &ElContext) -> Vec<String> {
        let mut argv = vec![
            format!("--datadir={}", ctx.data_dir.display()),
            format!("--Init.ChainSpecPath={}", ctx.genesis_file().display()),
            format!(
                "--log={}",
                log_level(ctx.verbosity, ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"])
            ),
            "--Init.WebSocketsEnabled=true".into(),
            "--JsonRpc.Enabled=true".into(),
            "--JsonRpc.EnabledModules=net,eth,consensus,subscribe,web3,admin,debug,txpool,trace"
                .into(),
            format!("--JsonRpc.Host={}", ctx.bind_address),
            format!("--JsonRpc.Port={}", ctx.ports.el_rpc),
            format!("--JsonRpc.WebSocketsPort={}", ctx.ports.el_ws),
            format!("--JsonRpc.EngineHost={}", ctx.bind_address),
            format!("--JsonRpc.EnginePort={}", ctx.ports.el_engine),
            format!(
                "--JsonRpc.JwtSecretFile={}",
                ctx.artifacts.jwt_secret.display()
            ),
            format!("--Network.ExternalIp={}", ctx.advertise_address),
            format!("--Network.P2PPort={}", ctx.ports.el_p2p),
            format!("--Network.DiscoveryPort={}", ctx.ports.el_p2p),
            "--Metrics.Enabled=true".into(),
            format!("--Metrics.ExposeHost={}", ctx.bind_address),
            format!("--Metrics.ExposePort={}", ctx.ports.el_metrics),
        ];
        argv.extend(bootnodes_flag("--Network.Bootnodes", &ctx.bootnodes));
        argv.extend(ctx.extra_args.iter().cloned());
        argv
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::el::tests::ctx;

    #[test]
    fn reads_a_chainspec_not_a_geth_genesis() {
        let argv = NethermindAdapter.argv(&ctx(ElClient::Nethermind)).join(" ");
        assert!(argv.contains("--Init.ChainSpecPath="), "{argv}");
        assert!(argv.contains("chainspec.json"), "{argv}");
    }

    #[test]
    fn bootnodes_use_the_network_section_key() {
        let mut c = ctx(ElClient::Nethermind);
        c.bootnodes = vec!["enode://a@1.2.3.4:30303".into()];
        let argv = NethermindAdapter.argv(&c).join(" ");
        assert!(
            argv.contains("--Network.Bootnodes=enode://a@1.2.3.4:30303"),
            "{argv}"
        );
    }
}
