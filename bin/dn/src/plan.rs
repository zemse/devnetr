//! Turning spec tokens into concrete node plans.

use dn_core::{
    ChainConfig, ClContext, DevnetArtifacts, ElContext, NodeContext, NodePorts, PairSpec, Runtime,
    VcContext,
};

/// Build the node list for a devnet, assigning indices, ports and data dirs.
///
/// Bootnodes are left empty here: they are only knowable once the first node is
/// running and has published its enode/ENR, so the supervisor fills them in.
pub fn plan(
    name: &str,
    specs: &[PairSpec],
    cfg: &ChainConfig,
    artifacts: DevnetArtifacts,
) -> anyhow::Result<Vec<NodeContext>> {
    let mut nodes = Vec::new();
    let mut index: u16 = 0;

    for spec in specs {
        for n in 0..spec.count {
            if index > NodePorts::max_index() {
                anyhow::bail!(
                    "devnet '{name}' needs more than {} nodes, which would run past the \
                     usable port range",
                    NodePorts::max_index() + 1
                );
            }
            let node_id = format!("{}_{n}", spec.base_name());
            let ports = NodePorts::for_index(index);
            let node_dir = dn_core::paths::node_dir(name, &node_id);

            let el_runtime = spec
                .el
                .source
                .runtime()
                .unwrap_or_else(|| spec.el.client.default_runtime());
            let cl_runtime = spec
                .cl
                .source
                .runtime()
                .unwrap_or_else(|| spec.cl.client.default_runtime());

            // A container cannot reach 127.0.0.1 on the host, so as soon as one
            // process is containerised the whole devnet has to bind and
            // advertise a routable address.
            let containerised = el_runtime == Runtime::Docker || cl_runtime == Runtime::Docker;
            let bind = if containerised {
                "0.0.0.0"
            } else {
                "127.0.0.1"
            };
            let advertise = if containerised {
                host_lan_ip()
            } else {
                "127.0.0.1".to_string()
            };

            let el = ElContext {
                client: spec.el.client,
                runtime: el_runtime,
                node_id: node_id.clone(),
                data_dir: node_dir.join("el"),
                artifacts: artifacts.clone(),
                ports,
                bind_address: bind.to_string(),
                advertise_address: advertise.clone(),
                bootnodes: vec![],
                verbosity: 3,
                extra_args: vec![],
            };

            let cl = ClContext {
                client: spec.cl.client,
                runtime: cl_runtime,
                node_id: node_id.clone(),
                data_dir: node_dir.join("cl"),
                artifacts: artifacts.clone(),
                ports,
                bind_address: bind.to_string(),
                advertise_address: advertise,
                engine_url: el.engine_url(),
                bootnodes: vec![],
                verbosity: 3,
                validators: true,
                extra_args: vec![],
            };

            let vc = spec.cl.client.has_separate_validator().then(|| VcContext {
                client: spec.cl.client,
                runtime: cl_runtime,
                node_id: node_id.clone(),
                data_dir: node_dir.join("vc"),
                artifacts: artifacts.clone(),
                ports,
                beacon_url: format!("http://{}:{}", cl.advertise_address, ports.cl_http),
                keys_dir: artifacts.validators_dir.join(&node_id).join("keys"),
                secrets_dir: artifacts.validators_dir.join(&node_id).join("secrets"),
                keys_password_file: artifacts.validators_dir.join("password.txt"),
                verbosity: 3,
                extra_args: vec![],
            });

            nodes.push(NodeContext {
                node_id,
                index,
                el,
                cl,
                vc,
            });
            index += 1;
        }
    }

    let _ = cfg;
    Ok(nodes)
}

/// Best-effort LAN address for container-to-host reachability.
///
/// Falls back to the docker-desktop alias, which resolves from inside a
/// container even when the host has no routable address.
fn host_lan_ip() -> String {
    "host.docker.internal".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dn_core::{parse_specs, ClClient, ElClient};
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
            chain_id: 7088181,
            dir,
        }
    }

    #[test]
    fn nodes_get_disjoint_port_blocks() {
        let specs = parse_specs(["geth+lighthouse:2", "reth+prysm:2"]).unwrap();
        let nodes = plan("t1", &specs, &ChainConfig::default(), artifacts()).unwrap();
        assert_eq!(nodes.len(), 4);

        let mut seen = std::collections::HashSet::new();
        for n in &nodes {
            for p in n.el.ports.all() {
                assert!(seen.insert(p), "port {p} reused by {}", n.node_id);
            }
        }
    }

    #[test]
    fn node_ids_are_unique_and_readable() {
        let specs = parse_specs(["geth+lighthouse:2", "reth+prysm"]).unwrap();
        let nodes = plan("t1", &specs, &ChainConfig::default(), artifacts()).unwrap();
        let ids: Vec<&str> = nodes.iter().map(|n| n.node_id.as_str()).collect();
        assert_eq!(
            ids,
            ["geth_lighthouse_0", "geth_lighthouse_1", "reth_prysm_0"]
        );
    }

    #[test]
    fn beacon_node_points_at_its_own_execution_client() {
        let specs = parse_specs(["geth+lighthouse:3"]).unwrap();
        let nodes = plan("t1", &specs, &ChainConfig::default(), artifacts()).unwrap();
        for n in &nodes {
            assert_eq!(n.cl.engine_url, n.el.engine_url());
            assert!(
                n.cl.engine_url.ends_with(&n.el.ports.el_engine.to_string()),
                "{} paired with the wrong engine port",
                n.node_id
            );
        }
        // And crucially, not at another node's.
        assert_ne!(nodes[0].cl.engine_url, nodes[1].cl.engine_url);
    }

    #[test]
    fn a_single_container_forces_the_whole_node_onto_a_routable_address() {
        let specs = parse_specs(["nethermind=docker://ethpandaops/nethermind:devnet-7+lighthouse"])
            .unwrap();
        let nodes = plan("t1", &specs, &ChainConfig::default(), artifacts()).unwrap();
        let n = &nodes[0];
        assert_eq!(n.el.runtime, Runtime::Docker);
        // The host-run beacon node must still bind somewhere the container can
        // reach, so it cannot stay on loopback.
        assert_eq!(n.cl.bind_address, "0.0.0.0");
        assert_ne!(n.cl.advertise_address, "127.0.0.1");
        assert!(n.needs_routable_address());
    }

    #[test]
    fn all_host_devnets_stay_on_loopback() {
        let specs = parse_specs(["geth+lighthouse:2"]).unwrap();
        let nodes = plan("t1", &specs, &ChainConfig::default(), artifacts()).unwrap();
        for n in &nodes {
            assert_eq!(n.el.bind_address, "127.0.0.1");
            assert_eq!(n.cl.advertise_address, "127.0.0.1");
            assert!(!n.needs_routable_address());
        }
    }

    #[test]
    fn validator_clients_appear_only_where_the_client_has_one() {
        let specs = parse_specs(["geth+lighthouse", "geth+grandine", "geth+nimbus-eth2"]).unwrap();
        let nodes = plan("t1", &specs, &ChainConfig::default(), artifacts()).unwrap();
        assert!(nodes[0].vc.is_some(), "lighthouse has a separate validator");
        assert!(nodes[1].vc.is_none(), "grandine validates in-process");
        assert!(nodes[2].vc.is_none(), "nimbus validates in-process");
    }

    #[test]
    fn default_runtimes_follow_the_toolchain_split() {
        let specs = parse_specs(["besu+teku", "reth+lighthouse"]).unwrap();
        let nodes = plan("t1", &specs, &ChainConfig::default(), artifacts()).unwrap();
        assert_eq!(nodes[0].el.runtime, Runtime::Docker, "besu is JVM");
        assert_eq!(nodes[0].cl.runtime, Runtime::Docker, "teku is JVM");
        assert_eq!(nodes[1].el.runtime, Runtime::Host, "reth is Rust");
        assert_eq!(nodes[1].cl.runtime, Runtime::Host, "lighthouse is Rust");
        assert_eq!(nodes[0].el.client, ElClient::Besu);
        assert_eq!(nodes[1].cl.client, ClClient::Lighthouse);
    }

    #[test]
    fn refuses_to_plan_past_the_port_range() {
        let specs = parse_specs([format!("geth+lighthouse:{}", u16::MAX)]).unwrap();
        let err = plan("big", &specs, &ChainConfig::default(), artifacts()).unwrap_err();
        assert!(err.to_string().contains("port range"), "{err}");
    }
}
