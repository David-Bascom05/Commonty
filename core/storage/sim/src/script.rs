//! A run is a script of steps made from a seed. Each step names what it acts
//! on by a number taken modulo what is there when it runs, so a script with
//! steps cut out still runs: that is what shrinking relies on.
use commonty_sim::Rng;

/// Which faults a run may have. Each seed turns on its own mix (swarm)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Faults {
    /// calls refused partway through a commit
    pub down: bool,
    /// calls that land with their answer lost
    pub lost: bool,
    pub crash: bool,
    /// boxes that drop, delay, repeat and reorder what is sent, or are wiped
    pub boxes: bool,
    pub clocks: bool,
    /// other devices' changes arriving while this one's wait
    pub midway: bool,
}

impl Faults {
    pub const NONE: Faults = Faults { down: false, lost: false, crash: false, boxes: false, clocks: false, midway: false };
    pub const ALL: Faults = Faults { down: true, lost: true, crash: true, boxes: true, clocks: true, midway: true };
    fn mix(self, r: &mut Rng) -> Faults {
        let mut on = |allowed: bool| r.chance(500) && allowed;
        Faults { down: on(self.down), lost: on(self.lost), crash: on(self.crash), boxes: on(self.boxes), clocks: on(self.clocks), midway: on(self.midway) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub devices: u8,
    pub steps: u32,
    /// file names to draw from: few make collisions, many make big folders
    pub names: u32,
    pub dirs: u32,
    pub space: bool,
    /// renames of files and folders, saves through a temporary file among them
    pub renames: bool,
    /// the most files a step may drop into a folder at once; 0 for never.
    /// Over guard::MOST, deleting them asks first
    pub bulk: u32,
    /// members of the space lose and regain their rung
    pub share: bool,
    /// the most any seed may have; each picks a mix of these
    pub faults: Faults,
    /// stop at the first failure of any kind, or only at data loss
    pub only_loss: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config { devices: 3, steps: 200, names: 6, dirs: 3, space: true, renames: true, bulk: 0, share: false, faults: Faults::ALL, only_loss: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Down(u8),
    Lost(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Save { dev: u8, name: u32, space: bool },
    /// a temporary file written and renamed over the file
    EditorSave { dev: u8, file: u32 },
    Rename { dev: u8, file: u32, name: u32, space: bool },
    RenameDir { dev: u8, dir: u32, to: u32 },
    Delete { dev: u8, file: u32 },
    DeleteDir { dev: u8, dir: u32 },
    MakeDir { dev: u8, dir: u32, space: bool },
    /// the folder quiet for `secs`, then the worker commits
    Settle { dev: u8, secs: u8 },
    Sync { dev: u8 },
    Trouble { dev: u8, what: Trouble },
    /// the program ends after `calls` calls of a commit, and starts again
    Crash { dev: u8, calls: u8 },
    Box { which: u8, what: u8 },
    Skew { dev: u8, by: i16 },
    Thin { dev: u8 },
    /// a program holds the file open for writing, then closes it
    Open { dev: u8, file: u32 },
    Close { dev: u8 },
    /// a file taken back out of Trash
    Restore { dev: u8, which: u32 },
    /// a program fills a folder with many files at once
    Bulk { dev: u8, dir: u32, count: u32 },
    /// how the person answers when next asked about many deletions
    Answer { dev: u8, delete: bool },
    /// the device's rung in the space: 0 none, 1 read, 2 write
    Share { dev: u8, rung: u8 },
}

impl Step {
    pub fn is_user_op(&self) -> bool {
        matches!(self, Step::Restore { .. } | Step::Save { .. } | Step::EditorSave { .. } | Step::Rename { .. } | Step::RenameDir { .. } | Step::Delete { .. } | Step::DeleteDir { .. } | Step::MakeDir { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    pub seed: u64,
    pub devices: u8,
    pub names: u32,
    pub dirs: u32,
    pub steps: Vec<Step>,
}

pub fn generate(seed: u64, cfg: &Config) -> Script {
    let mut r = Rng(seed);
    let faults = cfg.faults.mix(&mut r);
    let devices = 1 + r.below(cfg.devices as u64) as u8;
    let names = 2 + r.below(cfg.names.saturating_sub(1) as u64) as u32;
    let dirs = 1 + r.below(cfg.dirs as u64) as u32;
    let space = cfg.space && r.chance(600);
    let mut steps = Vec::with_capacity(cfg.steps as usize);
    let mut dev = 0;
    while steps.len() < cfg.steps as usize {
        // a device is used for a while before another is picked up
        if r.chance(80) {
            dev = r.below(devices as u64) as u8;
        }
        let (a, b) = (r.next_u64() as u32, r.next_u64() as u32);
        let in_space = space && r.chance(300);
        let step = match r.below(112) {
            22..=52 if !cfg.renames => continue,
            0..=21 => Step::Save { dev, name: a, space: in_space },
            22..=27 => Step::EditorSave { dev, file: a },
            28..=44 => Step::Rename { dev, file: a, name: b, space: in_space },
            45..=52 => Step::RenameDir { dev, dir: a, to: b },
            53..=60 => Step::Delete { dev, file: a },
            61..=62 => Step::DeleteDir { dev, dir: a },
            63..=65 => Step::MakeDir { dev, dir: a, space: in_space },
            66..=77 => Step::Settle { dev, secs: [3, 3, 31, 61][r.below(4) as usize] },
            78..=85 => Step::Sync { dev },
            86..=88 if faults.down => Step::Trouble { dev, what: Trouble::Down((a % 4) as u8) },
            89..=91 if faults.lost => Step::Trouble { dev, what: Trouble::Lost((a % 4) as u8) },
            92..=93 if faults.crash => Step::Crash { dev, calls: (a % 4) as u8 },
            94..=95 if faults.boxes => Step::Box { which: (a % 3) as u8, what: (b % 4) as u8 },
            96 if faults.clocks => Step::Skew { dev, by: a as i16 },
            97 => Step::Thin { dev },
            98 => Step::Open { dev, file: a },
            99 => Step::Close { dev },
            100..=103 => Step::Restore { dev, which: a },
            104..=105 if cfg.bulk > 0 => Step::Bulk { dev, dir: a, count: 1 + b % cfg.bulk },
            106..=107 if cfg.bulk > 0 => Step::Answer { dev, delete: a % 2 == 0 },
            108..=111 if cfg.share && space => Step::Share { dev, rung: [0, 1, 2, 2][b as usize % 4] },
            _ => continue,
        };
        // other devices' changes arrive between sessions, and mid-session
        // only when the run has that fault
        if let Step::Sync { .. } = step {
            if !faults.midway {
                steps.push(Step::Settle { dev, secs: 61 });
            }
        }
        steps.push(step);
    }
    Script { seed, devices, names, dirs, steps }
}
