//! Turning resolved pairs into concrete node plans.

use crate::adapters::{Executable, ResolvedPair};
use crate::core::{
    ChainConfig, ClContext, DevnetArtifacts, ElContext, NodeContext, NodePorts, Runtime, VcContext,
};

/// A node plan: the contexts plus how each side's executable is obtained.
#[derive(Clone, Debug)]
pub struct PlannedNode {
    pub ctx: NodeContext,
    pub cl_exe: Executable,
    pub el_exe: Executable,
}

/// Build the node list for a devnet, assigning indices, ports and data dirs.
///
/// Bootnodes are left empty: they are only knowable once the first node is up
/// and has published its enode/ENR, so the supervisor fills them in.
///
/// `assignments` says which slice of the validator set each node owns. It is
/// empty on the first pass, since node ids have to exist before the set can be
/// split; the second pass, after genesis, has the real ranges.
pub fn plan(
    name: &str,
    band: u16,
    pairs: &[ResolvedPair],
    cfg: &ChainConfig,
    artifacts: DevnetArtifacts,
    assignments: &[crate::genesis::NodeValidators],
) -> anyhow::Result<Vec<PlannedNode>> {
    if band > NodePorts::max_band() {
        anyhow::bail!(
            "devnet '{name}' was given port band {band}, but only {} exist",
            NodePorts::bands()
        );
    }
    let mut nodes = Vec::new();
    let mut index: u16 = 0;

    // Nodes are named `<cl>-<el>-<n>`, 1-based, matching how the devnets label
    // theirs (`lighthouse-nethermind-1`). The counter is per client pairing, so
    // two `lighthouse:reth` tokens keep numbering upwards instead of colliding.
    let mut pair_counts: std::collections::HashMap<String, u16> = std::collections::HashMap::new();

    for pair in pairs {
        let base = format!("{}-{}", pair.cl.client, pair.el.client);
        for _ in 0..pair.count {
            if index > NodePorts::max_index() {
                anyhow::bail!(
                    "devnet '{name}' needs more than {} nodes, which is as many as one \
                     devnet's port band holds",
                    NodePorts::max_index() + 1
                );
            }
            let n = pair_counts.entry(base.clone()).or_insert(0);
            *n += 1;
            let node_id = format!("{base}-{n}");

            let ports = NodePorts::for_band(band, index);
            let node_dir = crate::core::paths::node_dir(name, &node_id);

            let el_runtime = pair.el.executable.runtime();
            let cl_runtime = pair.cl.executable.runtime();

            // A container cannot reach the host's loopback, so as soon as one
            // process is containerised the whole node binds and advertises a
            // routable address instead.
            let containerised = el_runtime == Runtime::Docker || cl_runtime == Runtime::Docker;
            let bind = if containerised {
                "0.0.0.0"
            } else {
                "127.0.0.1"
            };
            let advertise = if containerised {
                host_reachable_address()
            } else {
                "127.0.0.1".to_string()
            };

            let el = ElContext {
                client: pair.el.client,
                runtime: el_runtime,
                node_id: node_id.clone(),
                data_dir: node_dir.join("el"),
                artifacts: artifacts.clone(),
                ports,
                bind_address: bind.to_string(),
                advertise_address: advertise.clone(),
                bootnodes: vec![],
                verbosity: 3,
                extra_args: pair.el.flags.clone(),
            };

            let cl = ClContext {
                client: pair.cl.client,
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
                validator_range: assignments
                    .iter()
                    .find(|a| a.node_id == node_id)
                    .map(|a| a.range()),
                fee_recipient: cfg.fee_recipient.clone(),
                extra_args: pair.cl.flags.clone(),
            };

            let vc = pair.cl.client.has_separate_validator().then(|| VcContext {
                client: pair.cl.client,
                runtime: cl_runtime,
                node_id: node_id.clone(),
                data_dir: node_dir.join("vc"),
                artifacts: artifacts.clone(),
                ports,
                beacon_url: format!("http://{}:{}", cl.advertise_address, ports.cl_http),
                keys_dir: keys_dir_for(pair.cl.client, &artifacts.validators_dir.join(&node_id)),
                secrets_dir: artifacts.validators_dir.join(&node_id).join("secrets"),
                keys_password_file: artifacts.validators_dir.join("password.txt"),
                mnemonic: cfg.mnemonic.clone(),
                validator_range: assignments
                    .iter()
                    .find(|a| a.node_id == node_id)
                    .map(|a| a.range()),
                fee_recipient: cfg.fee_recipient.clone(),
                verbosity: 3,
                // Flags given to the consensus side apply to the beacon node,
                // not the validator client; they are different CLIs.
                extra_args: vec![],
            });

            // The runnable host path is known now, before the build runs: a
            // build's artifact path is where its output will land, and a plain
            // binary's is itself. Carrying it per node is what lets two trees of
            // the same client launch their own binaries rather than colliding on
            // a name-keyed lookup. Image sides never reach here; they are
            // rejected before a devnet starts.
            let el_bin = pair.el.executable.host_path().cloned().unwrap_or_default();
            let cl_bin = pair.cl.executable.host_path().cloned().unwrap_or_default();

            nodes.push(PlannedNode {
                ctx: NodeContext {
                    node_id,
                    index,
                    el,
                    cl,
                    vc,
                    el_bin,
                    cl_bin,
                },
                cl_exe: pair.cl.executable.clone(),
                el_exe: pair.el.executable.clone(),
            });
            index += 1;
        }
    }

    Ok(nodes)
}

/// The keystore directory a client expects, inside its per-node key root.
///
/// `eth2-val-tools` writes the same keys three ways: `keys/` plus `secrets/` in
/// the EIP-2335 layout most clients read, and `prysm/` as a prysm wallet.
/// Pointing prysm at `keys/` gives it a directory it cannot open, and it starts
/// up signing for nothing rather than failing outright.
fn keys_dir_for(
    client: crate::core::ClClient,
    node_keys_root: &std::path::Path,
) -> std::path::PathBuf {
    match client {
        crate::core::ClClient::Prysm => node_keys_root.join("prysm"),
        _ => node_keys_root.join("keys"),
    }
}

/// An address a container can reach the host on.
///
/// `host.docker.internal` resolves from inside Docker Desktop containers. It is
/// a hostname rather than an IP, which devp2p enode URLs do not accept, so
/// mixed host/container devnets still need a real LAN address here.
fn host_reachable_address() -> String {
    "host.docker.internal".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::resolve_all;
    use crate::core::{parse_specs, ClClient, ElClient};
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

    /// Plan straight from spec text, with no workspace so named clients fall
    /// back to images and the test never touches the disk.
    fn plan_from(tokens: &[&str]) -> Vec<PlannedNode> {
        let specs = parse_specs(tokens).unwrap();
        let resolved = resolve_all(&specs, None, false).unwrap();
        plan(
            "t1",
            0,
            &resolved,
            &ChainConfig::default(),
            artifacts(),
            &[],
        )
        .unwrap()
    }

    #[test]
    fn node_ids_follow_the_devnet_naming_convention() {
        let nodes = plan_from(&["lighthouse:reth", "lighthouse:geth:2"]);
        let ids: Vec<&str> = nodes.iter().map(|n| n.ctx.node_id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "lighthouse-reth-1",
                "lighthouse-geth-1",
                "lighthouse-geth-2"
            ]
        );
    }

    #[test]
    fn repeated_pairings_keep_counting_instead_of_colliding() {
        let nodes = plan_from(&["lighthouse:geth", "lighthouse:geth:2"]);
        let ids: Vec<&str> = nodes.iter().map(|n| n.ctx.node_id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "lighthouse-geth-1",
                "lighthouse-geth-2",
                "lighthouse-geth-3"
            ],
            "two tokens naming the same pairing must not reuse node ids"
        );
    }

    #[test]
    fn nodes_get_disjoint_port_blocks() {
        let nodes = plan_from(&["lighthouse:reth:2", "prysm:geth:2"]);
        assert_eq!(nodes.len(), 4);
        let mut seen = std::collections::HashSet::new();
        for n in &nodes {
            for p in n.ctx.el.ports.all() {
                assert!(seen.insert(p), "port {p} reused by {}", n.ctx.node_id);
            }
        }
    }

    #[test]
    fn beacon_node_points_at_its_own_execution_client() {
        let nodes = plan_from(&["lighthouse:geth:3"]);
        for n in &nodes {
            assert_eq!(n.ctx.cl.engine_url, n.ctx.el.engine_url());
        }
        assert_ne!(nodes[0].ctx.cl.engine_url, nodes[1].ctx.cl.engine_url);
    }

    #[test]
    fn per_side_flags_reach_the_right_process() {
        let nodes = plan_from(&["lighthouse[--target-peers 3]:reth[--full]"]);
        let ctx = &nodes[0].ctx;
        assert_eq!(ctx.cl.extra_args, ["--target-peers", "3"]);
        assert_eq!(ctx.el.extra_args, ["--full"]);
        // The validator client is a different CLI; beacon flags would be
        // rejected by it.
        assert!(ctx.vc.as_ref().unwrap().extra_args.is_empty());
    }

    #[test]
    fn flags_land_at_the_end_of_the_generated_argv() {
        let nodes = plan_from(&["lighthouse[--subscribe-all-subnets]:reth[--full]"]);
        let ctx = &nodes[0].ctx;
        let cl_argv = crate::adapters::cl_adapter(ctx.cl.client).beacon_argv(&ctx.cl);
        assert_eq!(cl_argv.last().unwrap(), "--subscribe-all-subnets");
        let el_argv = crate::adapters::el_adapter(ctx.el.client).argv(&ctx.el);
        assert_eq!(el_argv.last().unwrap(), "--full");
    }

    #[test]
    fn validator_clients_appear_only_where_the_client_has_one() {
        let nodes = plan_from(&["lighthouse:geth", "grandine:geth", "nimbus-eth2:geth"]);
        assert!(
            nodes[0].ctx.vc.is_some(),
            "lighthouse has a separate validator"
        );
        assert!(nodes[1].ctx.vc.is_none(), "grandine validates in-process");
        assert!(nodes[2].ctx.vc.is_none(), "nimbus validates in-process");
        assert_eq!(nodes[0].ctx.cl.client, ClClient::Lighthouse);
        assert_eq!(nodes[0].ctx.el.client, ElClient::Geth);
    }

    #[test]
    fn prysm_gets_its_wallet_directory_not_the_eip2335_one() {
        // eth2-val-tools writes the same keys as `keys/` + `secrets/` and again
        // as a `prysm/` wallet. Handing prysm the former makes it start up
        // signing for nothing instead of failing.
        let nodes = plan_from(&["prysm:geth", "lighthouse:geth"]);
        let prysm = nodes[0].ctx.vc.as_ref().unwrap();
        assert!(
            prysm.keys_dir.ends_with("prysm"),
            "{}",
            prysm.keys_dir.display()
        );

        let lighthouse = nodes[1].ctx.vc.as_ref().unwrap();
        assert!(
            lighthouse.keys_dir.ends_with("keys"),
            "{}",
            lighthouse.keys_dir.display()
        );
        assert!(lighthouse.secrets_dir.ends_with("secrets"));
    }

    #[test]
    fn every_validator_client_gets_keys_under_its_own_node_directory() {
        // Two nodes sharing a keystore directory would double-sign.
        let nodes = plan_from(&["lighthouse:geth:2"]);
        let a = nodes[0].ctx.vc.as_ref().unwrap();
        let b = nodes[1].ctx.vc.as_ref().unwrap();
        assert_ne!(a.keys_dir, b.keys_dir);
        assert!(a.keys_dir.to_string_lossy().contains("lighthouse-geth-1"));
        assert!(b.keys_dir.to_string_lossy().contains("lighthouse-geth-2"));
    }

    #[test]
    fn refuses_to_plan_past_the_port_range() {
        let specs = parse_specs([format!("lighthouse:geth:{}", u16::MAX)]).unwrap();
        let resolved = resolve_all(&specs, None, false).unwrap();
        let err = plan(
            "big",
            0,
            &resolved,
            &ChainConfig::default(),
            artifacts(),
            &[],
        )
        .unwrap_err();
        assert!(err.to_string().contains("more than"), "{err}");
    }

    #[test]
    fn refuses_a_band_that_does_not_exist() {
        let specs = parse_specs(["lighthouse:geth"]).unwrap();
        let resolved = resolve_all(&specs, None, false).unwrap();
        let err = plan(
            "far",
            NodePorts::max_band() + 1,
            &resolved,
            &ChainConfig::default(),
            artifacts(),
            &[],
        )
        .unwrap_err();
        assert!(err.to_string().contains("port band"), "{err}");
    }

    /// The band has to reach the ports, not just the signature. This caught the
    /// threading being inert: every argument was in place while the allocation
    /// still asked for band 0, so two devnets would have collided exactly as
    /// before with nothing failing to say so.
    #[test]
    fn a_bands_ports_do_not_overlap_another_bands() {
        let specs = parse_specs(["lighthouse:geth:2"]).unwrap();
        let resolved = resolve_all(&specs, None, false).unwrap();
        let cfg = ChainConfig::default();

        let ports_of = |band| -> Vec<u16> {
            plan("d", band, &resolved, &cfg, artifacts(), &[])
                .unwrap()
                .iter()
                .flat_map(|n| n.ctx.el.ports.all())
                .collect()
        };

        let first = ports_of(0);
        let second = ports_of(1);
        assert!(
            !first.iter().any(|p| second.contains(p)),
            "band 0 {first:?} overlaps band 1 {second:?}"
        );
        assert_eq!(
            first[0],
            crate::core::ports::BASE_PORT,
            "band 0 must not move"
        );
    }
}
