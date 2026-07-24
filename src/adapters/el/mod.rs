//! Execution-client adapters.

mod besu;
mod erigon;
mod ethrex;
mod geth;
mod nethermind;
mod nimbus_eth1;
mod reth;

pub use besu::BesuAdapter;
pub use erigon::ErigonAdapter;
pub use ethrex::EthrexAdapter;
pub use geth::GethAdapter;
pub use nethermind::NethermindAdapter;
pub use nimbus_eth1::NimbusEth1Adapter;
pub use reth::RethAdapter;

#[cfg(test)]
mod tests {
    use crate::core::{ChainConfig, DevnetArtifacts, ElClient, ElContext, NodePorts, Runtime};
    use std::path::PathBuf;

    /// A context every adapter test can share.
    pub(crate) fn ctx(client: ElClient) -> ElContext {
        let dir = PathBuf::from("/tmp/dn/devnets/t1");
        ElContext {
            client,
            runtime: Runtime::Host,
            node_id: format!("{client}_lighthouse_0"),
            data_dir: dir.join("nodes/n0/el"),
            artifacts: DevnetArtifacts {
                el_genesis: dir.join("genesis.json"),
                el_genesis_besu: Some(dir.join("besu.json")),
                el_genesis_chainspec: Some(dir.join("chainspec.json")),
                cl_config: dir.join("config.yaml"),
                cl_genesis_ssz: dir.join("genesis.ssz"),
                jwt_secret: dir.join("jwtsecret"),
                validators_dir: dir.join("validators"),
                deposit_contract_block: 0,
                chain_id: ChainConfig::default().chain_id,
                dir,
            },
            ports: NodePorts::for_index(0),
            bind_address: "127.0.0.1".into(),
            advertise_address: "127.0.0.1".into(),
            bootnodes: vec![],
            verbosity: 3,
            extra_args: vec![],
        }
    }

    /// Every adapter must wire the four things that make a node joinable: its
    /// data dir, the JWT secret, the engine port, and the p2p port. If any is
    /// missing the node silently fails to pair with its beacon node.
    #[test]
    fn every_el_adapter_wires_the_essentials() {
        for client in ElClient::ALL {
            let c = ctx(client);
            let argv = crate::adapters::el_adapter(client).argv(&c).join(" ");
            let jwt = c.artifacts.jwt_secret.display().to_string();
            assert!(argv.contains(&jwt), "{client}: no jwt secret in {argv}");
            assert!(
                argv.contains(&c.ports.el_engine.to_string()),
                "{client}: no engine port in {argv}"
            );
            assert!(
                argv.contains(&c.ports.el_p2p.to_string()),
                "{client}: no p2p port in {argv}"
            );
            assert!(
                argv.contains(&c.data_dir.display().to_string()),
                "{client}: no data dir in {argv}"
            );
        }
    }

    /// Bootnode flags must be omitted rather than emitted empty — several
    /// clients treat `--bootnodes=` as a parse error.
    #[test]
    fn no_empty_bootnode_flags() {
        for client in ElClient::ALL {
            let argv = crate::adapters::el_adapter(client).argv(&ctx(client));
            for arg in &argv {
                assert!(!arg.ends_with('='), "{client}: emitted empty flag {arg:?}");
            }
        }
    }

    #[test]
    fn bootnodes_are_passed_when_present() {
        for client in ElClient::ALL {
            let mut c = ctx(client);
            c.bootnodes = vec!["enode://abc@127.0.0.1:30000".into()];
            let argv = crate::adapters::el_adapter(client).argv(&c).join(" ");
            assert!(
                argv.contains("enode://abc"),
                "{client}: dropped bootnodes: {argv}"
            );
        }
    }

    /// besu and nethermind read their own genesis dialect; everyone else reads
    /// geth's.
    #[test]
    fn genesis_flavour_reaches_argv() {
        let argv = crate::adapters::el_adapter(ElClient::Besu)
            .argv(&ctx(ElClient::Besu))
            .join(" ");
        assert!(argv.contains("besu.json"), "{argv}");

        let argv = crate::adapters::el_adapter(ElClient::Nethermind)
            .argv(&ctx(ElClient::Nethermind))
            .join(" ");
        assert!(argv.contains("chainspec.json"), "{argv}");

        let argv = crate::adapters::el_adapter(ElClient::Reth)
            .argv(&ctx(ElClient::Reth))
            .join(" ");
        assert!(argv.contains("genesis.json"), "{argv}");
    }

    /// geth and erigon cannot start on an empty datadir; they need an init
    /// pass. The others read genesis at startup.
    #[test]
    fn only_geth_and_erigon_need_init() {
        for client in ElClient::ALL {
            let needs_init = crate::adapters::el_adapter(client)
                .init_argv(&ctx(client))
                .is_some();
            let expected = matches!(client, ElClient::Geth | ElClient::Erigon);
            assert_eq!(needs_init, expected, "{client}");
        }
    }

    #[test]
    fn extra_args_are_appended_last() {
        for client in ElClient::ALL {
            let mut c = ctx(client);
            c.extra_args = vec!["--custom-flag".into()];
            let argv = crate::adapters::el_adapter(client).argv(&c);
            assert_eq!(
                argv.last().map(String::as_str),
                Some("--custom-flag"),
                "{client}"
            );
        }
    }
}
