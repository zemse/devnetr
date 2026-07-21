//! Core types shared by every devnetr crate: client identity, spec parsing,
//! port layout, chain parameters, and the contexts adapters turn into argv.

pub mod chain;
pub mod node;
pub mod paths;
pub mod ports;
pub mod spec;
pub mod types;

pub use chain::{ChainConfig, UpstreamDevnet, SLOTS_PER_EPOCH};
pub use node::{ClContext, DevnetArtifacts, ElContext, NodeContext, VcContext};
pub use ports::{NodePorts, BASE_PORT};
pub use spec::{parse_specs, PairSpec, SideSpec, Source};
pub use types::{AnyClient, ClClient, Detection, ElClient, ElGenesisFlavour, Layer, Runtime};
