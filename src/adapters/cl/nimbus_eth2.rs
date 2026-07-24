use std::path::{Path, PathBuf};

use crate::core::{ClClient, ClContext};

use crate::adapters::util::log_level;
use crate::adapters::ClAdapter;

/// nimbus-eth2.
///
/// Runs validators in-process. `--non-interactive` matters when supervised:
/// without it nimbus can block on a terminal prompt and look like a hang.
pub struct NimbusEth2Adapter;

impl ClAdapter for NimbusEth2Adapter {
    fn client(&self) -> ClClient {
        ClClient::NimbusEth2
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("beacon_chain/nimbus_beacon_node.nim").is_file()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("build/nimbus_beacon_node")
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        ("make", vec!["nimbus_beacon_node".into()])
    }

    fn beacon_argv(&self, ctx: &ClContext) -> Vec<String> {
        let mut argv = vec![
            format!("--data-dir={}", ctx.data_dir.display()),
            format!("--network={}", ctx.artifacts.dir.display()),
            format!(
                "--log-level={}",
                log_level(ctx.verbosity, ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"])
            ),
            format!("--web3-url={}", ctx.engine_url),
            format!("--jwt-secret={}", ctx.artifacts.jwt_secret.display()),
            "--rest".into(),
            format!("--rest-address={}", ctx.bind_address),
            format!("--rest-port={}", ctx.ports.cl_http),
            "--rest-allow-origin=*".into(),
            format!("--listen-address={}", ctx.bind_address),
            format!("--tcp-port={}", ctx.ports.cl_p2p_tcp),
            format!("--udp-port={}", ctx.ports.cl_p2p_udp),
            format!("--nat=extip:{}", ctx.advertise_address),
            "--enr-auto-update=false".into(),
            // Under a supervisor there is no terminal to answer prompts on.
            "--non-interactive=true".into(),
            "--insecure-netkey-password=true".into(),
            // Every devnet key is fresh, so doppelganger protection only costs
            // two epochs of missed duties at startup.
            "--doppelganger-detection=false".into(),
            "--metrics".into(),
            format!("--metrics-address={}", ctx.bind_address),
            format!("--metrics-port={}", ctx.ports.cl_metrics),
        ];
        if ctx.validators {
            argv.push(format!(
                "--validators-dir={}",
                ctx.artifacts.dir.join("keys").display()
            ));
            argv.push(format!(
                "--secrets-dir={}",
                ctx.artifacts.dir.join("secrets").display()
            ));
        }
        for b in &ctx.bootnodes {
            argv.push(format!("--bootstrap-node={b}"));
        }
        argv.extend(ctx.extra_args.iter().cloned());
        argv
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::cl::tests::ctx;

    #[test]
    fn never_blocks_on_a_prompt() {
        // A supervised nimbus that prompts is indistinguishable from a hung one.
        assert!(NimbusEth2Adapter
            .beacon_argv(&ctx(ClClient::NimbusEth2))
            .contains(&"--non-interactive=true".to_string()));
    }

    #[test]
    fn skips_doppelganger_detection() {
        assert!(NimbusEth2Adapter
            .beacon_argv(&ctx(ClClient::NimbusEth2))
            .contains(&"--doppelganger-detection=false".to_string()));
    }
}
