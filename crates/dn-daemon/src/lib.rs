//! Building, starting, and watching a devnet.

pub mod build;
pub mod discover;
pub mod observe;
pub mod proc;
pub mod supervisor;

pub use discover::NodeAddresses;
pub use proc::Process;
pub use supervisor::{NodeProcesses, BOOTSTRAP_TIMEOUT};
