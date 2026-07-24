use std::path::{Path, PathBuf};

use crate::core::{ClClient, ClContext};

use crate::adapters::util::bootnodes_flag;
use crate::adapters::ClAdapter;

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
        // Grandine's `bls` crate takes its backend from a feature and defines
        // the same names once per backend, so enabling two is a compile error.
        // A plain workspace build pulls in the zkVM crates, which select the
        // other backend, so the excludes are not optional. This mirrors the
        // project's own Makefile.
        (
            "cargo",
            vec![
                "build".into(),
                "--release".into(),
                "--bin".into(),
                "grandine".into(),
                "--features".into(),
                "default-networks".into(),
                "--workspace".into(),
                "--exclude".into(),
                "zkvm_host".into(),
                "--exclude".into(),
                "zkvm_guest_risc0".into(),
                "--exclude".into(),
                "c_grandine".into(),
                "--exclude".into(),
                "csharp_grandine".into(),
            ],
        )
    }

    fn beacon_argv(&self, ctx: &ClContext) -> Vec<String> {
        let mut argv = vec![
            format!("--data-dir={}", ctx.data_dir.display()),
            format!("--configuration-directory={}", ctx.artifacts.dir.display()),
            // Grandine takes no log-level flag at all; it reads `RUST_LOG`.
            // The genesis state comes from the configuration directory; passing
            // `--genesis-state-file` as well only makes it warn about the two
            // overlapping.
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
            // here rather than to a separate client. The keys are this node's
            // slice, not the whole devnet's, and `eth2-val-tools` gives each
            // keystore its own random password, which is why this is the
            // password *directory* and not a single file.
            // Not the `keys/` layout: that one nests a `voting-keystore.json`
            // inside a directory per pubkey, and grandine expects each entry to
            // be the keystore file itself. `eth2-val-tools` writes that flat
            // form as `teku-keys/<pubkey>.json` with `teku-secrets/<pubkey>.txt`
            // beside it.
            let node_keys = ctx.artifacts.validators_dir.join(&ctx.node_id);
            argv.push(format!(
                "--keystore-dir={}",
                node_keys.join("teku-keys").display()
            ));
            argv.push(format!(
                "--keystore-password-dir={}",
                node_keys.join("teku-secrets").display()
            ));
            argv.push(format!("--suggested-fee-recipient={}", ctx.fee_recipient));
        }
        argv.extend(bootnodes_flag("--boot-nodes", &ctx.bootnodes));
        argv.extend(ctx.extra_args.iter().cloned());
        argv
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::cl::tests::ctx;

    #[test]
    fn runs_validators_in_process() {
        let argv = GrandineAdapter
            .beacon_argv(&ctx(ClClient::Grandine))
            .join(" ");
        assert!(argv.contains("--keystore-dir="), "{argv}");
        assert!(GrandineAdapter
            .validator_argv(&crate::adapters::cl::tests::vc_ctx(ClClient::Grandine))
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
