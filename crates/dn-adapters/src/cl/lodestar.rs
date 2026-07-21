use std::path::{Path, PathBuf};

use dn_core::{ClClient, ClContext, VcContext};

use crate::util::{bootnodes_flag, log_level};
use crate::ClAdapter;

/// lodestar.
///
/// A TypeScript client run through node, so the "binary" is the repo's
/// `lodestar` wrapper script. Its flags are camelCase and dotted.
pub struct LodestarAdapter;

impl ClAdapter for LodestarAdapter {
    fn client(&self) -> ClClient {
        ClClient::Lodestar
    }

    fn detect_project(&self, dir: &Path) -> bool {
        dir.join("packages/cli/package.json").is_file()
    }

    fn artifact_path(&self, dir: &Path) -> PathBuf {
        dir.join("lodestar")
    }

    fn validator_artifact_path(&self, dir: &Path) -> Option<PathBuf> {
        Some(self.artifact_path(dir))
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        ("yarn", vec!["install".into(), "--frozen-lockfile".into()])
    }

    fn beacon_argv(&self, ctx: &ClContext) -> Vec<String> {
        let mut argv = vec![
            "beacon".into(),
            format!("--dataDir={}", ctx.data_dir.display()),
            format!("--paramsFile={}", ctx.artifacts.cl_config.display()),
            format!(
                "--genesisStateFile={}",
                ctx.artifacts.cl_genesis_ssz.display()
            ),
            format!(
                "--logLevel={}",
                log_level(ctx.verbosity, ["error", "warn", "info", "debug", "trace"])
            ),
            format!("--execution.urls={}", ctx.engine_url),
            format!("--jwt-secret={}", ctx.artifacts.jwt_secret.display()),
            "--eth1=true".into(),
            format!("--eth1.providerUrls={}", ctx.engine_url),
            format!(
                "--eth1.depositContractDeployBlock={}",
                ctx.artifacts.deposit_contract_block
            ),
            "--rest=true".into(),
            format!("--rest.address={}", ctx.bind_address),
            format!("--rest.port={}", ctx.ports.cl_http),
            "--rest.namespace=*".into(),
            format!("--port={}", ctx.ports.cl_p2p_tcp),
            format!("--discoveryPort={}", ctx.ports.cl_p2p_udp),
            format!("--enr.ip={}", ctx.advertise_address),
            format!("--enr.tcp={}", ctx.ports.cl_p2p_tcp),
            format!("--enr.udp={}", ctx.ports.cl_p2p_udp),
            "--discv5=true".into(),
            "--nat=true".into(),
            "--network.connectToDiscv5Bootnodes=true".into(),
            "--chain.persistInvalidSszObjects=true".into(),
            "--metrics".into(),
            format!("--metrics.address={}", ctx.bind_address),
            format!("--metrics.port={}", ctx.ports.cl_metrics),
        ];
        argv.extend(bootnodes_flag("--bootnodes", &ctx.bootnodes));
        argv.extend(ctx.extra_args.iter().cloned());
        argv
    }

    fn validator_argv(&self, ctx: &VcContext) -> Option<Vec<String>> {
        let mut argv = vec![
            "validator".into(),
            format!("--dataDir={}", ctx.data_dir.display()),
            format!("--paramsFile={}", ctx.artifacts.cl_config.display()),
            format!("--beaconNodes={}", ctx.beacon_url),
            format!("--importKeystores={}", ctx.keys_dir.display()),
            format!(
                "--importKeystoresPassword={}",
                ctx.keys_password_file.display()
            ),
            format!(
                "--logLevel={}",
                log_level(ctx.verbosity, ["error", "warn", "info", "debug", "trace"])
            ),
            "--metrics".into(),
            format!("--metrics.port={}", ctx.ports.vc_metrics),
        ];
        argv.extend(ctx.extra_args.iter().cloned());
        Some(argv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cl::tests::ctx;

    #[test]
    fn flags_use_lodestar_camel_case() {
        let argv = LodestarAdapter
            .beacon_argv(&ctx(ClClient::Lodestar))
            .join(" ");
        assert!(argv.contains("--dataDir="), "{argv}");
        assert!(argv.contains("--genesisStateFile="), "{argv}");
        assert!(argv.contains("--paramsFile="), "{argv}");
    }

    #[test]
    fn subcommand_selects_beacon_or_validator() {
        assert_eq!(
            LodestarAdapter.beacon_argv(&ctx(ClClient::Lodestar))[0],
            "beacon"
        );
    }
}
