//! Starting and watching a devnet.
//!
//! Startup is deliberately two-phase. The first node comes up with no
//! bootnodes, because nothing exists yet to point it at. Once it is
//! addressable, its enode and ENR become the bootnodes for everyone else. That
//! ordering is the whole reason the supervisor exists rather than the planner
//! just spawning everything at once.

use std::time::Duration;

use crate::core::{NodeContext, NodeSnapshot, ProcessSnapshot, ProcessState, Runtime};

use crate::daemon::discover::{self, NodeAddresses};
use crate::daemon::proc::Process;

/// The processes making up one node.
#[derive(Debug)]
pub struct NodeProcesses {
    pub ctx: NodeContext,
    pub el: Process,
    pub cl: Process,
    pub vc: Option<Process>,
}

impl NodeProcesses {
    /// Fail if any of this node's processes has already exited.
    ///
    /// A client that dies on a bad flag or a taken port does so within a second
    /// of exec, long before anything queries it. Without this the devnet
    /// reports itself up, and the first symptom is a chain that never
    /// progresses, or worse, a surviving process from an earlier run answering
    /// on the same port.
    pub fn check_alive(&mut self) -> anyhow::Result<()> {
        let named: [(&str, Option<&mut Process>); 3] = [
            ("el", Some(&mut self.el)),
            ("cl", Some(&mut self.cl)),
            ("vc", self.vc.as_mut()),
        ];
        for (label, proc) in named {
            let Some(proc) = proc else { continue };
            if proc.poll() == crate::core::ProcessState::Crashed {
                let tail = proc.log_tail(12).join("\n");
                anyhow::bail!(
                    "{}: the {label} process exited immediately\n{tail}",
                    self.ctx.node_id
                );
            }
        }
        Ok(())
    }

    /// Poll every process, so crashed ones stop reporting as running.
    pub fn poll(&mut self) {
        self.el.poll();
        self.cl.poll();
        if let Some(vc) = self.vc.as_mut() {
            vc.poll();
        }
    }

    pub fn stop(&mut self) {
        if let Some(vc) = self.vc.as_mut() {
            vc.stop().ok();
        }
        // Consensus first: stopping the execution client out from under a
        // running beacon node produces a page of engine-API errors before it
        // dies anyway.
        self.cl.stop().ok();
        self.el.stop().ok();
    }

    /// This node's contribution to a snapshot, with only the process state
    /// filled in. Chain data is layered on by [`crate::daemon::observe`].
    pub fn snapshot(&self) -> NodeSnapshot {
        NodeSnapshot {
            node_id: self.ctx.node_id.clone(),
            cl_client: self.ctx.cl.client,
            el_client: self.ctx.el.client,
            cl: process_snapshot(&self.cl, self.ctx.cl.runtime),
            el: process_snapshot(&self.el, self.ctx.el.runtime),
            vc: self
                .vc
                .as_ref()
                .map(|p| process_snapshot(p, self.ctx.cl.runtime)),
            head_slot: 0,
            justified_epoch: 0,
            finalized_epoch: 0,
            el_block: 0,
            cl_peers: 0,
            el_peers: 0,
            validators: self.ctx.validator_count(),
            network_cut: false,
            beacon_url: self.ctx.beacon_url(),
            el_rpc_url: self.ctx.el_rpc_url(),
            engine_url: self.ctx.cl.engine_url.clone(),
        }
    }
}

fn process_snapshot(p: &Process, runtime: Runtime) -> ProcessSnapshot {
    ProcessSnapshot {
        state: p.state(),
        runtime,
        pid: p.pid(),
        restarts: p.restarts(),
        version: None,
    }
}

/// Build the process list for one node from its context.
///
/// Each side's binary rides on the [`NodeContext`] itself ([`NodeContext::el_bin`]
/// and [`NodeContext::cl_bin`]), resolved per node so two nodes running the same
/// client from different trees launch their own binaries. Container-run
/// processes are not handled here yet.
pub fn processes_for(
    ctx: &NodeContext,
    log_dir: &std::path::Path,
) -> anyhow::Result<NodeProcesses> {
    let el_adapter = crate::adapters::el_adapter(ctx.el.client);
    let cl_adapter = crate::adapters::cl_adapter(ctx.cl.client);

    if ctx.el_bin.as_os_str().is_empty() {
        anyhow::bail!("no binary for {}", ctx.el.client);
    }
    if ctx.cl_bin.as_os_str().is_empty() {
        anyhow::bail!("no binary for {}", ctx.cl.client);
    }
    let el_bin = &ctx.el_bin;
    let cl_bin = &ctx.cl_bin;

    let el = Process::new(
        format!("{}/el", ctx.node_id),
        el_bin,
        el_adapter.argv(&ctx.el),
        log_dir.join(format!("{}-el.log", ctx.node_id)),
    );
    let cl = Process::new(
        format!("{}/cl", ctx.node_id),
        cl_bin,
        cl_adapter.beacon_argv(&ctx.cl),
        log_dir.join(format!("{}-cl.log", ctx.node_id)),
    );
    let vc = ctx
        .vc
        .as_ref()
        .and_then(|vc_ctx| cl_adapter.validator_argv(vc_ctx))
        .map(|args| {
            // prysm is the only client whose validator is a genuinely separate
            // binary, sitting beside the beacon one; the rest reuse the beacon
            // binary with a subcommand.
            let bin = cl_adapter
                .validator_binary_beside(cl_bin)
                .unwrap_or_else(|| cl_bin.clone());
            Process::new(
                format!("{}/vc", ctx.node_id),
                &bin,
                args,
                log_dir.join(format!("{}-vc.log", ctx.node_id)),
            )
        });

    Ok(NodeProcesses {
        ctx: ctx.clone(),
        el,
        cl,
        vc,
    })
}

/// Run the execution client's genesis init pass, for the clients that need one.
pub fn init_el(ctx: &NodeContext, binary: &std::path::Path) -> anyhow::Result<()> {
    let adapter = crate::adapters::el_adapter(ctx.el.client);
    let Some(args) = adapter.init_argv(&ctx.el) else {
        return Ok(());
    };
    std::fs::create_dir_all(&ctx.el.data_dir)?;

    let output = std::process::Command::new(binary).args(&args).output()?;
    if !output.status.success() {
        anyhow::bail!(
            "{} init failed ({}): {}",
            ctx.el.client,
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

/// Apply discovered bootnodes to every node except the bootstrap one.
///
/// Called between phases: the contexts were planned with empty bootnode lists
/// because the addresses did not exist yet.
pub fn apply_bootnodes(nodes: &mut [NodeProcesses], addrs: &NodeAddresses, bootstrap: usize) {
    for (i, node) in nodes.iter_mut().enumerate() {
        if i == bootstrap {
            continue;
        }
        // A node bound to 0.0.0.0 advertises an address nobody can dial, so the
        // enode host is rewritten to the address the node actually advertises.
        let enode = discover::rewrite_enode_host(&addrs.enode, &node.ctx.el.advertise_address);
        node.ctx.el.bootnodes = vec![enode];
        node.ctx.cl.bootnodes = vec![addrs.enr.clone()];

        node.el
            .set_args(crate::adapters::el_adapter(node.ctx.el.client).argv(&node.ctx.el));
        node.cl
            .set_args(crate::adapters::cl_adapter(node.ctx.cl.client).beacon_argv(&node.ctx.cl));
    }
}

/// How long to wait for the bootstrap node to become addressable.
///
/// Generous, because a cold JVM or a first-run client with a large genesis can
/// take a while to open its APIs.
pub const BOOTSTRAP_TIMEOUT: Duration = Duration::from_secs(120);

/// Whether every process in the devnet is up.
pub fn all_running(nodes: &[NodeProcesses]) -> bool {
    nodes.iter().all(|n| {
        n.el.state() == ProcessState::Running
            && n.cl.state() == ProcessState::Running
            && n.vc
                .as_ref()
                .is_none_or(|v| v.state() == ProcessState::Running)
    })
}

/// Processes that died, as `<node>/<layer>` labels.
pub fn crashed(nodes: &[NodeProcesses]) -> Vec<String> {
    let mut out = Vec::new();
    for n in nodes {
        for p in [Some(&n.el), Some(&n.cl), n.vc.as_ref()]
            .into_iter()
            .flatten()
        {
            if p.state() == ProcessState::Crashed {
                out.push(p.label.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{ChainConfig, ClContext, DevnetArtifacts, ElContext, NodePorts};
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

    fn ctx(index: u16, id: &str) -> NodeContext {
        let ports = NodePorts::for_index(index);
        let el = ElContext {
            client: crate::core::ElClient::Geth,
            runtime: Runtime::Host,
            node_id: id.into(),
            data_dir: PathBuf::from("/tmp/dn/el"),
            artifacts: artifacts(),
            ports,
            bind_address: "127.0.0.1".into(),
            advertise_address: "127.0.0.1".into(),
            bootnodes: vec![],
            verbosity: 3,
            extra_args: vec![],
        };
        let cl = ClContext {
            client: crate::core::ClClient::Lighthouse,
            runtime: Runtime::Host,
            node_id: id.into(),
            data_dir: PathBuf::from("/tmp/dn/cl"),
            artifacts: artifacts(),
            ports,
            bind_address: "127.0.0.1".into(),
            advertise_address: "127.0.0.1".into(),
            engine_url: el.engine_url(),
            bootnodes: vec![],
            verbosity: 3,
            validators: true,
            validator_range: Some((0, 32)),
            fee_recipient: "0x8943545177806ED17B9F23F0a21ee5948eCaa776".into(),
            extra_args: vec![],
        };
        NodeContext {
            node_id: id.into(),
            index,
            el,
            cl,
            vc: None,
            el_bin: PathBuf::from("/bin/echo"),
            cl_bin: PathBuf::from("/bin/echo"),
        }
    }

    fn nodes() -> Vec<NodeProcesses> {
        let log_dir = std::env::temp_dir().join("dn-sup-test");
        (0..3)
            .map(|i| {
                processes_for(&ctx(i, &format!("lighthouse-geth-{}", i + 1)), &log_dir).unwrap()
            })
            .collect()
    }

    #[test]
    fn bootnodes_reach_every_node_except_the_bootstrap_one() {
        let mut nodes = nodes();
        let addrs = NodeAddresses {
            enode: "enode://abc@0.0.0.0:30000".into(),
            enr: "enr:-boot".into(),
        };
        apply_bootnodes(&mut nodes, &addrs, 0);

        assert!(
            nodes[0].ctx.el.bootnodes.is_empty(),
            "the bootstrap node must not be told to dial itself"
        );
        for node in &nodes[1..] {
            assert_eq!(node.ctx.cl.bootnodes, ["enr:-boot"]);
            assert_eq!(node.ctx.el.bootnodes.len(), 1);
        }
    }

    #[test]
    fn an_unroutable_bootstrap_address_is_rewritten_before_use() {
        // A client bound to 0.0.0.0 reports that as its enode host, which no
        // peer can dial.
        let mut nodes = nodes();
        let addrs = NodeAddresses {
            enode: "enode://abc@0.0.0.0:30000".into(),
            enr: "enr:-boot".into(),
        };
        apply_bootnodes(&mut nodes, &addrs, 0);
        assert_eq!(nodes[1].ctx.el.bootnodes[0], "enode://abc@127.0.0.1:30000");
    }

    #[test]
    fn applying_bootnodes_rewrites_the_argv_not_just_the_context() {
        // Changing the context alone would leave the process still launching
        // with no bootnodes, which is the failure that looks like "the devnet
        // came up but nothing peers".
        let mut nodes = nodes();
        let addrs = NodeAddresses {
            enode: "enode://abc@127.0.0.1:30000".into(),
            enr: "enr:-boot".into(),
        };
        apply_bootnodes(&mut nodes, &addrs, 0);
        assert!(
            nodes[1].cl.command_line().contains("enr:-boot"),
            "{}",
            nodes[1].cl.command_line()
        );
        assert!(
            nodes[1].el.command_line().contains("enode://abc"),
            "{}",
            nodes[1].el.command_line()
        );
        assert!(
            !nodes[0].cl.command_line().contains("enr:-boot"),
            "bootstrap node argv should be untouched"
        );
    }

    #[test]
    fn processes_are_labelled_by_node_and_layer() {
        let nodes = nodes();
        assert_eq!(nodes[0].el.label, "lighthouse-geth-1/el");
        assert_eq!(nodes[0].cl.label, "lighthouse-geth-1/cl");
    }

    #[test]
    fn a_missing_binary_is_refused_at_wiring_time() {
        // An empty binary path is how an unresolved (or image) side reaches the
        // supervisor; it must be refused rather than launched as an empty exec.
        let mut ctx = ctx(0, "n1");
        ctx.el_bin = PathBuf::new();
        let err = processes_for(&ctx, std::path::Path::new("/tmp"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("no binary for"), "{err}");
    }

    #[test]
    fn health_reflects_every_process_not_just_the_beacon_node() {
        let nodes = nodes();
        assert!(!all_running(&nodes), "nothing has been started yet");
        assert!(crashed(&nodes).is_empty(), "stopped is not crashed");
    }

    #[test]
    fn a_node_snapshot_carries_its_urls_for_the_tui() {
        let nodes = nodes();
        let snap = nodes[0].snapshot();
        assert_eq!(snap.node_id, "lighthouse-geth-1");
        assert!(snap.beacon_url.starts_with("http://127.0.0.1:"));
        assert_eq!(snap.engine_url, nodes[0].ctx.cl.engine_url);
        assert!(!snap.is_healthy(), "a stopped node is not healthy");
    }
}
