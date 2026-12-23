//! A deterministic simulator of people and devices using files
//! (docs/design/storage-sim.md), in the world of commonty-sim: a seed makes a
//! script of steps, run exactly over the real drive stage, tree, space store
//! and index merging, with simulated clock, boxes and faults. A failing
//! script is cut down to a short one and told as a story.
pub mod content;
pub mod boxes;
pub mod durable;
pub mod real;
pub mod remote;
pub mod script;
pub mod shared;
pub mod silent;
pub mod world;

pub use script::{Config, Faults, Step};
pub use world::{Kind, Shape, Storage};

pub type Outcome = commonty_sim::Outcome<Kind>;

/// The script of `seed` under `cfg`, run
pub fn run_seed(seed: u64, cfg: &Config) -> Outcome {
    commonty_sim::run_seed(&Storage { cfg: *cfg, ..Default::default() }, seed, false)
}

/// A user file operation, household traffic: the unit the speed is told in
/// (docs/design/storage-sim.md, A year of traffic)
pub const OPS_PER_YEAR: u64 = 60 * 365;
