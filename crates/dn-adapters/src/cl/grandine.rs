use std::path::{Path, PathBuf};

use dn_core::{ClClient, ClContext};

use crate::util::{bootnodes_flag, log_level};
use crate::ClAdapter;

/// grandine.
///
/// Runs validators in-process, so there is no separate validator client. Takes
/// a `--configuration-directory` the way lighthouse takes `--testnet-dir`.
pub struct GrandineAdapter;

impl ClAdapter for GrandineAdapter {
    fn client(&self) -> ClClient {
        ClClient::Grandine
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("grandine/Cargo.toml").is_file() || dir.join("fork_choice_control").is_dir()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("target/release/grandine")
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        (
            "cargo",
            vec![
                "build".into(),
                "--release".into(),
                "--bin".into(),
                "grandine".into(),
            ],
        )
    }

    fn beacon_argv(&self, ctx: &ClContext) -> Vec<String> {
        let mut argv = vec![
            format!("--data-dir={}", ctx.data_dir.display()),
            format!("--configuration-directory={}", ctx.artifacts.dir.display()),
            format!(
                "--verbosity={}",
                log_level(ctx.verbosity, ["error", "warn", "info", "debug", "trace"])
            ),
            format!("--eth1-rpc-urls={}", ctx.engine_url),
            format!("--jwt-secret={}", ctx.artifacts.jwt_secret.display()),
            format!("--http-address={}", ctx.bind_address),
            format!("--http-port={}", ctx.ports.cl_http),
            format!("--libp2p-port={}", ctx.ports.cl_p2p_tcp),
            format!("--discovery-port={}", ctx.ports.cl_p2p_udp),
            format!("--quic-port={}", ctx.ports.cl_p2p_quic),
            format!("--enr-address={}", ctx.advertise_address),
            format!("--enr-tcp-port={}", ctx.ports.cl_p2p_tcp),
            format!("--enr-udp-port={}", ctx.ports.cl_p2p_udp),
            format!("--enr-quic-port={}", ctx.ports.cl_p2p_quic),
            "--disable-enr-auto-update".into(),
            "--enable-private-discovery".into(),
            "--metrics".into(),
            format!("--metrics-address={}", ctx.bind_address),
            format!("--metrics-port={}", ctx.ports.cl_metrics),
        ];
        if ctx.validators {
            // Validators run inside the beacon process, so keys are supplied
            // here rather than to a separate client.
            argv.push(format!(
                "--keystore-dir={}",
                ctx.artifacts.dir.join("keys").display()
            ));
            argv.push(format!(
                "--keystore-password-file={}",
                ctx.artifacts.dir.join("password.txt").display()
            ));
        }
        argv.extend(bootnodes_flag("--boot-nodes", &ctx.bootnodes));
        argv.extend(ctx.extra_args.iter().cloned());
        argv
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cl::tests::ctx;

    #[test]
    fn runs_validators_in_process() {
        let argv = GrandineAdapter
            .beacon_argv(&ctx(ClClient::Grandine))
            .join(" ");
        assert!(argv.contains("--keystore-dir="), "{argv}");
        assert!(GrandineAdapter
            .validator_argv(&crate::cl::tests::vc_ctx(ClClient::Grandine))
            .is_none());
    }

    #[test]
    fn follower_nodes_omit_keystores() {
        let mut c = ctx(ClClient::Grandine);
        c.validators = false;
        let argv = GrandineAdapter.beacon_argv(&c).join(" ");
        assert!(!argv.contains("--keystore-dir="), "{argv}");
    }
}
