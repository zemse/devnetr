//! Run Ethereum devnets from local client binaries.
//!
//! The crate is one library plus a thin CLI on top of it. The modules are the
//! stages a devnet passes through, in order:
//!
//! - [`core`] shared types, spec grammar, port layout, chain config, contexts
//! - [`adapters`] per-client detection, build commands, argv
//! - [`genesis`] EL genesis rendering, JWT, the Go toolchain bootstrap
//! - [`daemon`] building, supervising, bootnode discovery, chain observation
//! - [`tui`] the dashboard

pub mod adapters;
pub mod core;
pub mod daemon;
pub mod genesis;
pub mod tui;
