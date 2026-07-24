//! Consensus-client adapters.

mod grandine;
mod lighthouse;
mod lodestar;
mod nimbus_eth2;
mod prysm;
mod teku;

pub use grandine::GrandineAdapter;
pub use lighthouse::LighthouseAdapter;
pub use lodestar::LodestarAdapter;
pub use nimbus_eth2::NimbusEth2Adapter;
pub use prysm::PrysmAdapter;
pub use teku::TekuAdapter;

#[cfg(test)]
mod tests {
    use crate::core::{
        ChainConfig, ClClient, ClContext, DevnetArtifacts, NodePorts, Runtime, VcContext,
    };
    use std::path::PathBuf;

    fn artifacts() -> DevnetArtifacts {
        let dir = PathBuf::from("/tmp/dn/devnets/t1");
        DevnetArtifacts {
            el_genesis: dir.join("genesis.json"),
            el_genesis_besu: None,
            el_genesis_chainspec: None,
            cl_config: dir.join("config.yaml"),
            cl_genesis_ssz: dir.join("genesis.ssz"),
            jwt_secret: dir.join("jwtsecret"),
            validators_dir: dir.join("validators"),
            deposit_contract_block: 0,
            chain_id: ChainConfig::default().chain_id,
            dir,
        }
    }

    pub(crate) fn ctx(client: ClClient) -> ClContext {
        ClContext {
            client,
            runtime: Runtime::Host,
            node_id: format!("geth_{client}_0"),
            data_dir: PathBuf::from("/tmp/dn/devnets/t1/nodes/n0/cl"),
            artifacts: artifacts(),
            ports: NodePorts::for_index(0),
            bind_address: "127.0.0.1".into(),
            advertise_address: "127.0.0.1".into(),
            engine_url: "http://127.0.0.1:30003".into(),
            bootnodes: vec![],
            verbosity: 3,
            validators: true,
            validator_range: Some((0, 32)),
            fee_recipient: "0x8943545177806ED17B9F23F0a21ee5948eCaa776".into(),
            extra_args: vec![],
        }
    }

    pub(crate) fn vc_ctx(client: ClClient) -> VcContext {
        VcContext {
            client,
            runtime: Runtime::Host,
            node_id: format!("geth_{client}_0"),
            data_dir: PathBuf::from("/tmp/dn/devnets/t1/nodes/n0/vc"),
            artifacts: artifacts(),
            ports: NodePorts::for_index(0),
            beacon_url: "http://127.0.0.1:30008".into(),
            keys_dir: PathBuf::from("/tmp/dn/devnets/t1/validators/n0/keys"),
            secrets_dir: PathBuf::from("/tmp/dn/devnets/t1/validators/n0/secrets"),
            keys_password_file: PathBuf::from("/tmp/dn/devnets/t1/validators/password.txt"),
            mnemonic: "test test test".into(),
            validator_range: Some((0, 32)),
            fee_recipient: "0x8943545177806ED17B9F23F0a21ee5948eCaa776".into(),
            verbosity: 3,
            extra_args: vec![],
        }
    }

    /// A beacon node that cannot reach its execution client, cannot be dialed,
    /// or has no genesis is useless. Every adapter must wire all four.
    #[test]
    fn every_cl_adapter_wires_the_essentials() {
        for client in ClClient::ALL {
            let c = ctx(client);
            let argv = crate::adapters::cl_adapter(client)
                .beacon_argv(&c)
                .join(" ");
            assert!(
                argv.contains(&c.engine_url),
                "{client}: no engine url in {argv}"
            );
            assert!(
                argv.contains(&c.artifacts.jwt_secret.display().to_string()),
                "{client}: no jwt secret in {argv}"
            );
            assert!(
                argv.contains(&c.ports.cl_http.to_string()),
                "{client}: no rest api port in {argv}"
            );
            assert!(
                argv.contains(&c.ports.cl_p2p_tcp.to_string()),
                "{client}: no p2p port in {argv}"
            );
        }
    }

    /// The genesis state has to reach the beacon node somehow, either as a
    /// file flag or via a testnet directory.
    #[test]
    fn every_cl_adapter_supplies_genesis() {
        for client in ClClient::ALL {
            let c = ctx(client);
            let argv = crate::adapters::cl_adapter(client)
                .beacon_argv(&c)
                .join(" ");
            let has_ssz = argv.contains("genesis.ssz");
            let has_dir = argv.contains(&c.artifacts.dir.display().to_string());
            assert!(
                has_ssz || has_dir,
                "{client}: no genesis reference in {argv}"
            );
        }
    }

    /// No adapter may point two different listeners at the same port. prysm
    /// exposes gRPC, REST and metrics separately, and a collision makes the
    /// node fail to bind at startup for a reason the logs barely explain.
    #[test]
    fn no_adapter_binds_two_listeners_to_one_port() {
        for client in ClClient::ALL {
            let c = ctx(client);
            let argv = crate::adapters::cl_adapter(client).beacon_argv(&c);
            let mut ports: Vec<u16> = Vec::new();
            for arg in &argv {
                let Some(value) = arg.rsplit('=').next() else {
                    continue;
                };
                // Only consider values that are a port devnetr allocated, so
                // unrelated numeric flags do not trip the check.
                // ENR flags advertise a port rather than bind one, so they
                // legitimately repeat the listen ports.
                let advertises = arg.contains("enr-") || arg.contains("enr.");
                if let Ok(p) = value.parse::<u16>() {
                    if c.ports.all().contains(&p) && !advertises {
                        ports.push(p);
                    }
                }
            }
            let unique: std::collections::HashSet<u16> = ports.iter().copied().collect();
            assert_eq!(
                unique.len(),
                ports.len(),
                "{client}: reused a port across listeners: {ports:?} in {argv:?}"
            );
        }
    }

    #[test]
    fn no_empty_flags() {
        for client in ClClient::ALL {
            for arg in crate::adapters::cl_adapter(client).beacon_argv(&ctx(client)) {
                assert!(!arg.ends_with('='), "{client}: emitted empty flag {arg:?}");
            }
        }
    }

    #[test]
    fn bootnodes_are_passed_when_present() {
        for client in ClClient::ALL {
            let mut c = ctx(client);
            c.bootnodes = vec!["enr:-abc123".into()];
            let argv = crate::adapters::cl_adapter(client)
                .beacon_argv(&c)
                .join(" ");
            assert!(
                argv.contains("enr:-abc123"),
                "{client}: dropped bootnodes: {argv}"
            );
        }
    }

    /// Clients with a separate validator binary must produce validator argv;
    /// those that run validators in-process must not.
    #[test]
    fn validator_argv_matches_the_client_process_model() {
        for client in ClClient::ALL {
            let a = crate::adapters::cl_adapter(client);
            let has_vc = a.validator_argv(&vc_ctx(client)).is_some();
            assert_eq!(
                has_vc,
                client.has_separate_validator(),
                "{client}: validator_argv disagrees with has_separate_validator"
            );
        }
    }

    /// A separate validator client must be told where the beacon node is and
    /// where its keys live, or it starts and does nothing.
    #[test]
    fn validator_argv_wires_beacon_and_keys() {
        for client in ClClient::ALL
            .into_iter()
            .filter(|c| c.has_separate_validator())
        {
            let c = vc_ctx(client);
            let argv = crate::adapters::cl_adapter(client)
                .validator_argv(&c)
                .unwrap()
                .join(" ");
            assert!(
                argv.contains(&c.beacon_url),
                "{client}: no beacon url in {argv}"
            );
            // Either the client is pointed at its keystores, or it derives the
            // same keys from the mnemonic itself. Both are "knows which
            // validators it signs for"; neither being present means it starts
            // and does nothing.
            let keys = argv.contains(&c.keys_dir.display().to_string());
            let derived = argv.contains(&c.mnemonic) && argv.contains("mnemonicIndexes");
            assert!(
                keys || derived,
                "{client}: no keys and no mnemonic in {argv}"
            );
        }
    }

    /// A follower node syncs without validating. In-process-validator clients
    /// must drop their key flags when `validators` is false.
    #[test]
    fn follower_nodes_carry_no_keys() {
        for client in ClClient::ALL {
            let mut c = ctx(client);
            c.validators = false;
            let argv = crate::adapters::cl_adapter(client)
                .beacon_argv(&c)
                .join(" ");
            assert!(
                !argv.contains("validators"),
                "{client}: follower node still references validators: {argv}"
            );
        }
    }
}
