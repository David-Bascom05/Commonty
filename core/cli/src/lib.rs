//! The library: what both programs use
pub mod shared;
pub use shared::{health, release, rollout, update};

/// Where the fleet's own files are in its repository: fleet.json, boxes/,
/// secrets/, recovery/
pub const FLEET: &str = "fleet";
