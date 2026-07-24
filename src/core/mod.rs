//! Core types shared by every devnetr crate: client identity, spec parsing,
//! port layout, chain parameters, observed state, and the contexts adapters
//! turn into argv.

pub mod build_info;
pub mod chain;
pub mod node;
pub mod paths;
pub mod ports;
pub mod snapshot;
pub mod spec;
pub mod types;

pub use build_info::{BuildInfo, Compatibility, PROTOCOL_VERSION};
pub use chain::{ChainConfig, UpstreamDevnet, SLOTS_PER_EPOCH};
pub use node::{ClContext, DevnetArtifacts, ElContext, NodeContext, VcContext};
pub use ports::{NodePorts, BASE_PORT};
pub use snapshot::{
    DevnetSnapshot, DevnetSummary, EpochRow, ForkStatus, NodeSnapshot, ProcessSnapshot,
    ProcessState, SlotRow, SlotStatus,
};
pub use spec::{parse_specs, total_nodes, RawPair, RawSide, Source};
pub use types::{AnyClient, ClClient, Detection, ElClient, ElGenesisFlavour, Layer, Runtime};
