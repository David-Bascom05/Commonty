//! A script of steps, made from a seed. Steps name devices by number, taken
//! modulo those there are, so a script with steps removed still runs.
use crate::rng::Rng;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Write { device: u64, record: u64, field: u64, value: u64 },
    Delete { device: u64, record: u64 },
    Member { device: u64, record: u64, member: u64, add: bool },
    Sync { device: u64, box_: u64 },
    Checkpoint { device: u64, box_: u64 },
    /// dies after `after` more disk operations, and opens again
    Crash { device: u64, after: u32, torn: u64 },
    NewDevice,
    Remove { admin: u64, device: u64 },
    /// a removed device comes back with a new log
    Rejoin { device: u64 },
    /// a device's clock is this far out
    Skew { device: u64, by: u64 },
    BoxWipe { box_: u64 },
    BoxForget { box_: u64, pick: u64 },
    BoxFlip { box_: u64, pick: u64 },
}

#[derive(Clone, Debug)]
pub struct Config {
    pub steps: usize,
    pub records: u64,
    pub devices: u64,
    pub faults: bool,
    pub removals: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { steps: 300, records: 6, devices: 6, faults: true, removals: true }
    }
}

#[derive(Clone, Debug)]
pub struct Script {
    pub seed: u64,
    pub steps: Vec<Step>,
}

pub fn generate(seed: u64, cfg: &Config) -> Script {
    let mut r = Rng(seed);
    let mut steps = vec![Step::NewDevice, Step::NewDevice];
    while steps.len() < cfg.steps {
        let device = r.below(cfg.devices);
        let record = r.below(cfg.records);
        let box_ = r.below(2);
        steps.push(match r.below(100) {
            0..=24 => Step::Write { device, record, field: r.below(4), value: r.below(1000) },
            25..=30 => Step::Member { device, record, member: r.below(3), add: r.chance(600) },
            31..=33 => Step::Delete { device, record },
            34..=68 => Step::Sync { device, box_ },
            69..=80 => Step::Checkpoint { device, box_ },
            81..=83 => Step::NewDevice,
            84..=85 if cfg.removals => Step::Remove { admin: device, device: r.below(cfg.devices) },
            86..=88 if cfg.removals => Step::Rejoin { device },
            89..=90 => Step::Skew { device, by: r.next_u64() >> 20 },
            91..=93 if cfg.faults => Step::Crash { device, after: r.below(5) as u32, torn: r.next_u64() },
            94 if cfg.faults => Step::BoxWipe { box_ },
            95..=96 if cfg.faults => Step::BoxForget { box_, pick: r.next_u64() },
            97 if cfg.faults => Step::BoxFlip { box_, pick: r.next_u64() },
            _ => Step::Sync { device, box_ },
        });
    }
    Script { seed, steps }
}
