//! Port allocation.
//!
//! An Ethereum node is three processes (EL, beacon node, and for most clients a
//! separate validator client), each wanting several listeners. Rather than hunt
//! for free ports at random, devnetr lays them out deterministically: node `i`
//! of devnet band `b` owns the contiguous block
//! `[BASE + (b*NODES_PER_BAND + i)*STRIDE, .. + STRIDE)`. That makes a node's
//! ports predictable from two small integers, which matters when you are
//! reading logs or attaching a debugger.
//!
//! The band is what lets two devnets run at once. Without it every devnet's
//! node 0 wanted [`BASE_PORT`], so starting a second one failed at bind time
//! with nothing to say why. Band 0 is laid out exactly as it was before bands
//! existed, so a single devnet still lives at 30000 and every port in the docs
//! and in muscle memory still points where it used to.
//!
//! "Band" rather than "slot" on purpose. This is a beacon chain tool, `slot`
//! already means a twelve-second chain slot, and [`crate::core::DevnetSnapshot`]
//! carries a list of those. Two unrelated meanings one letter apart is a bug
//! waiting to be written.

use serde::{Deserialize, Serialize};

/// First port devnetr will hand out. Chosen above the ephemeral range clients
/// commonly use and below the 49152+ dynamic range macOS allocates from.
pub const BASE_PORT: u16 = 30000;

/// Ports reserved per node. Ten are used; the slack leaves room to add
/// listeners without renumbering existing devnets.
pub const STRIDE: u16 = 20;

/// One above the highest port devnetr will hand out. macOS allocates ephemeral
/// ports from here upwards, so a listener placed at or above it can collide
/// with an unrelated process at any moment.
pub const CEILING: u16 = 49152;

/// Nodes a single devnet may have, and so the width of one devnet's port band.
///
/// This trades nodes-per-devnet for devnets-at-once: the usable range is fixed,
/// so a wider band means fewer bands. Sixteen nodes is far past what a laptop
/// will run (each is three processes and a full chain database), and it still
/// leaves [`NodePorts::bands`] devnets, which is far past what anyone needs
/// side by side.
pub const NODES_PER_BAND: u16 = 16;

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
    /// Allocate the block for node `index` of the devnet in band 0.
    ///
    /// The single-devnet case, and what test fixtures want. Anything that can
    /// run alongside another devnet must use [`NodePorts::for_band`].
    pub fn for_index(index: u16) -> Self {
        Self::for_band(0, index)
    }

    /// Allocate the block for node `index` of the devnet in `band`.
    ///
    /// Out-of-range arguments are a caller bug rather than a runtime
    /// condition: [`NodePorts::max_index`] and [`NodePorts::max_band`] are
    /// checked where the plan is built, which is the only place that can say
    /// anything useful about which devnet asked for too much.
    pub fn for_band(band: u16, index: u16) -> Self {
        debug_assert!(band <= Self::max_band(), "band {band} out of range");
        debug_assert!(
            index <= Self::max_index(),
            "node index {index} out of range"
        );
        let base = BASE_PORT + (band * NODES_PER_BAND + index) * STRIDE;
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

    /// Highest node index a single devnet may use.
    pub fn max_index() -> u16 {
        NODES_PER_BAND - 1
    }

    /// How many devnets can hold ports at once.
    pub fn bands() -> u16 {
        (CEILING - BASE_PORT) / (NODES_PER_BAND * STRIDE)
    }

    /// Highest band that fits below the dynamic port range.
    pub fn max_band() -> u16 {
        Self::bands() - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// The whole point of the band: no two nodes anywhere, in any pair of
    /// devnets, may be handed the same port. Exhaustive over every band and
    /// index devnetr will ever allocate, because a collision here surfaces as a
    /// client that fails to bind long after the plan was built.
    #[test]
    fn blocks_do_not_overlap() {
        let mut seen = HashSet::new();
        for band in 0..=NodePorts::max_band() {
            for i in 0..=NodePorts::max_index() {
                for p in NodePorts::for_band(band, i).all() {
                    assert!(
                        seen.insert(p),
                        "port {p} allocated twice (band {band}, node {i})"
                    );
                }
            }
        }
    }

    /// Band 0 is the layout that existed before bands did. Every port in the
    /// README and in anyone's muscle memory assumes it, so a change here
    /// silently moves the single-devnet case out from under them.
    #[test]
    fn band_zero_is_the_original_layout() {
        for i in 0..=NodePorts::max_index() {
            assert_eq!(NodePorts::for_band(0, i).el_p2p, BASE_PORT + i * STRIDE);
        }
        assert_eq!(NodePorts::for_index(0).el_p2p, BASE_PORT);
    }

    /// Neighbouring bands must not interleave: band `s+1` starts after the last
    /// port band `s` can hand out.
    #[test]
    fn bands_are_contiguous() {
        let last_of_first = NodePorts::for_band(0, NodePorts::max_index());
        let first_of_second = NodePorts::for_band(1, 0);
        assert!(
            last_of_first.all().iter().max().unwrap() < &first_of_second.el_p2p,
            "{last_of_first:?} overlaps {first_of_second:?}"
        );
    }

    #[test]
    fn the_last_band_stays_below_the_dynamic_range() {
        let last = NodePorts::for_band(NodePorts::max_band(), NodePorts::max_index());
        assert!(last.all().iter().all(|p| *p < CEILING), "{last:?}");
    }

    /// A cap that has quietly become one or zero would make the band pointless
    /// while every other test still passed.
    #[test]
    fn there_is_room_for_several_devnets() {
        assert!(NodePorts::bands() >= 8, "only {} bands", NodePorts::bands());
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
}
