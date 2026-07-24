use std::path::{Path, PathBuf};

use crate::core::{ClClient, ClContext, VcContext};

use crate::adapters::util::{bootnodes_flag, log_level};
use crate::adapters::ClAdapter;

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

    /// The `lodestar` launcher is checked into the repository, so it exists in
    /// a tree that has never been built. The compiled CLI does not.
    fn build_marker_path(&self, dir: &Path) -> PathBuf {
        dir.join("packages/cli/lib/index.js")
    }

    fn build_command(&self) -> (&'static str, Vec<String>) {
        // Two steps, and `install` alone leaves nothing runnable, so they are
        // run as one shell command rather than silently building half of it.
        // Prefer devnetr's pinned pnpm: lodestar's lockfile needs a pnpm major
        // that an older one on `PATH` rejects outright.
        let pinned = crate::core::paths::pnpm();
        let pnpm = if pinned.is_file() || pinned.is_symlink() {
            pinned.display().to_string()
        } else {
            "pnpm".to_string()
        };
        (
            "sh",
            vec![
                "-c".into(),
                format!("{pnpm} install --frozen-lockfile && {pnpm} build"),
            ],
        )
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
            // lodestar defaults its QUIC port to `port + 1`, which is exactly
            // the discovery port in this layout. It refuses to start on the
            // collision rather than picking another, so pin it explicitly.
            format!("--quicPort={}", ctx.ports.cl_p2p_quic),
            format!("--enr.ip={}", ctx.advertise_address),
            format!("--enr.tcp={}", ctx.ports.cl_p2p_tcp),
            format!("--enr.udp={}", ctx.ports.cl_p2p_udp),
            "--discv5=true".into(),
            "--nat=true".into(),
            "--network.connectToDiscv5Bootnodes=true".into(),
            "--chain.persistInvalidSszObjects=true".into(),
            // The fast confirmation rule, off by default here as in lighthouse.
            // Enabled so the node publishes `fast_confirmation` events and the
            // dashboard can mark slots as confirmed.
            "--chain.fastConfirmation=true".into(),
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
        ];

        // `--importKeystores` decrypts every keystore with a single password,
        // but `eth2-val-tools` randomises one per keystore, so lodestar can
        // only open them if it derives the keys itself. `--mnemonicIndexes`
        // takes an inclusive range, hence `end - 1`.
        match ctx.validator_range {
            Some((start, end)) if end > start => {
                argv.push(format!("--fromMnemonic={}", ctx.mnemonic));
                argv.push(format!("--mnemonicIndexes={start}..{}", end - 1));
            }
            _ => {
                argv.push(format!("--importKeystores={}", ctx.keys_dir.display()));
                argv.push(format!(
                    "--importKeystoresPassword={}",
                    ctx.keys_password_file.display()
                ));
            }
        }

        argv.extend([
            format!("--suggestedFeeRecipient={}", ctx.fee_recipient),
            format!(
                "--logLevel={}",
                log_level(ctx.verbosity, ["error", "warn", "info", "debug", "trace"])
            ),
            "--metrics".into(),
            format!("--metrics.port={}", ctx.ports.vc_metrics),
        ]);
        argv.extend(ctx.extra_args.iter().cloned());
        Some(argv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::cl::tests::ctx;

    #[test]
    fn flags_use_lodestar_camel_case() {
        let argv = LodestarAdapter
            .beacon_argv(&ctx(ClClient::Lodestar))
            .join(" ");
        assert!(argv.contains("--dataDir="), "{argv}");
        assert!(argv.contains("--genesisStateFile="), "{argv}");
        assert!(argv.contains("--paramsFile="), "{argv}");
    }

    /// `--mnemonicIndexes` is inclusive at both ends while the assignment is
    /// half-open, so passing the range through unconverted would hand this node
    /// one validator that belongs to the next one, and both would sign for it.
    #[test]
    fn the_mnemonic_range_is_converted_to_lodestars_inclusive_form() {
        let mut c = crate::adapters::cl::tests::vc_ctx(ClClient::Lodestar);
        c.validator_range = Some((32, 64));
        let argv = LodestarAdapter.validator_argv(&c).unwrap().join(" ");
        assert!(argv.contains("--mnemonicIndexes=32..63"), "{argv}");
        assert!(!argv.contains("--importKeystores"), "{argv}");
    }

    /// Without a range there is nothing to derive, so it has to fall back
    /// rather than ask lodestar to validate with an empty set.
    #[test]
    fn no_range_falls_back_to_keystores() {
        let mut c = crate::adapters::cl::tests::vc_ctx(ClClient::Lodestar);
        c.validator_range = None;
        let argv = LodestarAdapter.validator_argv(&c).unwrap().join(" ");
        assert!(argv.contains("--importKeystores="), "{argv}");
        assert!(!argv.contains("--fromMnemonic"), "{argv}");
    }

    #[test]
    fn subcommand_selects_beacon_or_validator() {
        assert_eq!(
            LodestarAdapter.beacon_argv(&ctx(ClClient::Lodestar))[0],
            "beacon"
        );
    }
}
