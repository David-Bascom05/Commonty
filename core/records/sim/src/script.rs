//! A script of steps, made from a seed. Steps name devices by number, taken
//! modulo those there are, so a script with steps removed still runs.
use crate::rng::Rng;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Write { device: u64, record: u64, field: u64, value: u64 },
    Delete { device: u64, record: u64 },
    /// a deleted record is put back, with all the device has of it
    Restore { device: u64, record: u64 },
    Member { device: u64, record: u64, member: u64, add: bool },
    /// more plays of a record, on this device's own total
    Count { device: u64, record: u64, by: u64 },
    Sync { device: u64, box_: u64 },
    /// takes in what a box has; the box is gone before anything is sent
    Hear { device: u64, box_: u64 },
    Checkpoint { device: u64, box_: u64 },
    /// dies after `after` more disk operations, and opens again
    Crash { device: u64, after: u32, torn: u64 },
    /// one of its next disk operations fails, or all from there on until the
    /// app is opened again; the app syncs on meanwhile
    DiskFails { device: u64, after: u32, on: bool },
    NewDevice,
    Remove { admin: u64, device: u64 },
    /// a removed device comes back with a new log
    Rejoin { device: u64 },
    /// a device's clock is this far out
    Skew { device: u64, by: u64 },
    BoxWipe { box_: u64 },
    BoxForget { box_: u64, pick: u64 },
    BoxFlip { box_: u64, pick: u64 },
    /// a page of the settled checkpoint goes bad on a box
    PageFlip { box_: u64, pick: u64 },
    /// a member with the keys and no rules writes a batch
    Lie { box_: u64, pick: u64 },
}

#[derive(Clone, Debug)]
pub struct Config {
    pub steps: usize,
    pub records: u64,
    pub devices: u64,
    pub faults: bool,
    pub removals: bool,
    /// disks that fail and go on
    pub errors: bool,
    /// one member that keeps to no rule, but never says two things under one
    /// number
    pub hostile: bool,
    /// ... and writes to no record that was deleted: once forgotten, that is a
    /// new record, as any member may make
    pub known: bool,
    /// deleted records are put back
    pub restores: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { steps: 300, records: 6, devices: 6, faults: true, removals: true, errors: false, hostile: false, known: false, restores: false }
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
            // drawn as a write, so that other scripts stay as they are
            18..=20 if cfg.restores => Step::Restore { device, record },
            0..=20 => Step::Write { device, record, field: r.below(4), value: r.below(1000) },
            21..=24 => Step::Count { device, record, by: 1 + r.below(9) },
            25..=30 => Step::Member { device, record, member: r.below(3), add: r.chance(600) },
            31..=33 => Step::Delete { device, record },
            34..=62 => Step::Sync { device, box_ },
            63..=68 => Step::Hear { device, box_ },
            69..=80 => Step::Checkpoint { device, box_ },
            81..=82 => Step::NewDevice,
            83 if cfg.hostile => Step::Lie { box_, pick: r.next_u64() },
            84..=85 if cfg.removals => Step::Remove { admin: device, device: r.below(cfg.devices) },
            86..=88 if cfg.removals => Step::Rejoin { device },
            89 => Step::Skew { device, by: r.next_u64() >> 20 },
            90..=92 if cfg.faults => Step::Crash { device, after: r.below(9) as u32, torn: r.next_u64() },
            93 if cfg.errors => Step::DiskFails { device, after: r.below(12) as u32, on: r.chance(400) },
            94 if cfg.faults => Step::BoxWipe { box_ },
            95..=96 if cfg.faults => Step::BoxForget { box_, pick: r.next_u64() },
            97 if cfg.faults => Step::BoxFlip { box_, pick: r.next_u64() },
            98 if cfg.faults => Step::PageFlip { box_, pick: r.next_u64() },
            _ => Step::Sync { device, box_ },
        });
    }
    Script { seed, steps }
}
