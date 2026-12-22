//! A deterministic simulator of people and devices using files
//! (docs/design/storage-sim.md). A seed makes a script of steps; a script is
//! run exactly, byte for byte, over the real drive stage, tree, space store
//! and index merging, with simulated clock, network and faults. A failing
//! script is cut down to a short one and told as a story.
pub mod content;
pub mod real;
pub mod remote;
pub mod rng;
pub mod script;
pub mod shared;
pub mod shrink;
pub mod world;

pub use script::{Config, Faults, Script, Step};
pub use world::{run, Coverage, Failure, Kind, Outcome};

/// The script of `seed` under `cfg`, run
pub fn run_seed(seed: u64, cfg: &Config) -> Outcome {
    run(&script::generate(seed, cfg), cfg, false)
}

/// A user file operation, household traffic: the unit the speed is told in
/// (docs/design/storage-sim.md, A year of traffic)
pub const OPS_PER_YEAR: u64 = 60 * 365;

/// Every seed of `seeds` run, one thread a core; each outcome to `each`
pub fn run_many(seeds: std::ops::Range<u64>, cfg: &Config, each: impl Fn(u64, Outcome) + Sync) {
    let next = std::sync::atomic::AtomicU64::new(seeds.start);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..cores {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seed >= seeds.end {
                    break;
                }
                each(seed, run_seed(seed, cfg));
            });
        }
    });
}
