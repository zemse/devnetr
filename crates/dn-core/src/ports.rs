//! Port allocation.
//!
//! An Ethereum node is three processes (EL, beacon node, and for most clients a
//! separate validator client), each wanting several listeners. Rather than hunt
//! for free ports at random, devnetr lays them out deterministically: node `i`
//! owns the contiguous block `[BASE + i*STRIDE, BASE + (i+1)*STRIDE)`. That
//! makes a node's ports predictable from its index alone, which matters when
//! you are reading logs or attaching a debugger.

use serde::{Deserialize, Serialize};

/// First port devnetr will hand out. Chosen above the ephemeral range clients
/// commonly use and below the 49152+ dynamic range macOS allocates from.
pub const BASE_PORT: u16 = 30000;

/// Ports reserved per node. Ten are used; the slack leaves room to add
/// listeners without renumbering existing devnets.
pub const STRIDE: u16 = 20;

/// The ports belonging to one EL+CL node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodePorts {
    /// EL devp2p, used for both TCP and UDP discovery.
    pub el_p2p: u16,
    /// EL JSON-RPC over HTTP.
    pub el_rpc: u16,
    /// EL JSON-RPC over websocket.
    pub el_ws: u16,
    /// EL engine API (authenticated, JWT).
    pub el_engine: u16,
    /// EL Prometheus metrics.
    pub el_metrics: u16,
    /// Beacon node libp2p TCP.
    pub cl_p2p_tcp: u16,
    /// Beacon node discv5 UDP.
    pub cl_p2p_udp: u16,
    /// Beacon node QUIC UDP.
    pub cl_p2p_quic: u16,
    /// Beacon node REST API.
    pub cl_http: u16,
    /// Beacon node Prometheus metrics.
    pub cl_metrics: u16,
    /// Beacon node gRPC, which prysm exposes separately from both its REST API
    /// and its metrics endpoint.
    pub cl_rpc: u16,
    /// Validator client Prometheus metrics.
    pub vc_metrics: u16,
}

impl NodePorts {
    /// Allocate the block for node `index`.
    pub fn for_index(index: u16) -> Self {
        let base = BASE_PORT + index * STRIDE;
        NodePorts {
            el_p2p: base,
            el_rpc: base + 1,
            el_ws: base + 2,
            el_engine: base + 3,
            el_metrics: base + 4,
            cl_p2p_tcp: base + 5,
            cl_p2p_udp: base + 6,
            cl_p2p_quic: base + 7,
            cl_http: base + 8,
            cl_metrics: base + 9,
            cl_rpc: base + 10,
            vc_metrics: base + 11,
        }
    }

    /// Every allocated port, for conflict checks and container publishing.
    pub fn all(&self) -> [u16; 12] {
        [
            self.el_p2p,
            self.el_rpc,
            self.el_ws,
            self.el_engine,
            self.el_metrics,
            self.cl_p2p_tcp,
            self.cl_p2p_udp,
            self.cl_p2p_quic,
            self.cl_http,
            self.cl_metrics,
            self.cl_rpc,
            self.vc_metrics,
        ]
    }

    /// Highest node index that fits below the dynamic port range.
    pub fn max_index() -> u16 {
        (49152 - BASE_PORT) / STRIDE - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn blocks_do_not_overlap() {
        let mut seen = HashSet::new();
        for i in 0..64 {
            for p in NodePorts::for_index(i).all() {
                assert!(seen.insert(p), "port {p} allocated twice (node {i})");
            }
        }
    }

    /// Distinct listeners must not share a number. prysm in particular wants
    /// its gRPC, REST and metrics endpoints on three different ports, and a
    /// collision there makes the node fail to bind rather than fail loudly.
    #[test]
    fn a_nodes_own_ports_are_all_distinct() {
        let ports = NodePorts::for_index(3);
        let unique: HashSet<u16> = ports.all().into_iter().collect();
        assert_eq!(unique.len(), ports.all().len(), "{ports:?}");
    }

    #[test]
    fn used_ports_fit_inside_the_stride() {
        let ports = NodePorts::for_index(0);
        assert!(ports.all().iter().all(|p| *p < BASE_PORT + STRIDE));
        assert_eq!(ports.el_p2p, BASE_PORT);
        assert_eq!(NodePorts::for_index(1).el_p2p, BASE_PORT + STRIDE);
    }

    #[test]
    fn max_index_stays_below_the_dynamic_range() {
        let last = NodePorts::for_index(NodePorts::max_index());
        assert!(last.all().iter().all(|p| *p < 49152), "{last:?}");
    }
}
