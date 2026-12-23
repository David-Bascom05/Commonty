//! What a deterministic simulator needs that is not about what is being
//! simulated (docs/design/sim.md). A simulator is a `Model`; running,
//! shrinking, telling, seeds on every core and speed come from here.
mod disk;
mod net;
mod run;
mod time;

pub use disk::{Disk, Full};
pub use net::{Net, Replica};
pub use run::{gate_seeds, measure, run_many, run_script, run_seed, shrink, shrink_steps, story, Coverage, Fail, Model, Outcome, Run, Shrunk, Speed};
pub use time::{Clock, Schedule, Time};

/// splitmix64: the same stream on every machine
#[derive(Clone, Debug)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// 0..n (0 when n is 0)
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }
    pub fn chance(&mut self, per_thousand: u64) -> bool {
        self.below(1000) < per_thousand
    }
    /// A mix of the allowed fault bits, each on half the time (swarm)
    pub fn swarm(&mut self, allowed: u32) -> u32 {
        self.next_u64() as u32 & allowed
    }
}
