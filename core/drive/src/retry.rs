//! When the drive asks a store again after it said "not now" (files-drive.md,
//! Changes both ways): each root on its own, the pause growing with each
//! refusal in a row, with some chance in it so devices do not ask together,
//! up to minutes. Asked at once only when something changed that may have
//! cleared it: a sync, an unlock, the network back. A root that commits is
//! asked as soon as it has something again.
use crate::store::Root;
use std::collections::HashMap;

/// The first pause, in milliseconds
pub const FIRST_MS: u64 = 2_000;
/// The longest pause, in milliseconds
pub const MOST_MS: u64 = 5 * 60_000;

#[derive(Clone, Debug, Default)]
struct Waiting {
    // when it may be asked again, and how many refusals in a row
    until: u64,
    refusals: u32,
}

/// Each root's pause, by the clock the caller gives (milliseconds)
#[derive(Clone, Debug, Default)]
pub struct Retry {
    roots: HashMap<Root, Waiting>,
}

impl Retry {
    pub fn new() -> Retry {
        Retry::default()
    }

    /// Whether `root` is still in its pause at `now`
    pub fn waiting(&self, root: &Root, now: u64) -> bool {
        self.roots.get(root).is_some_and(|w| now < w.until)
    }

    /// The roots in their pause at `now`
    pub fn held(&self, now: u64) -> Vec<Root> {
        self.roots.iter().filter(|(_, w)| now < w.until).map(|(r, _)| r.clone()).collect()
    }

    /// `root` said "not now" at `now`: its pause, doubled from the last up to
    /// `MOST_MS`, times `chance` (0 to 1) spread over half to all of it
    pub fn refused(&mut self, root: &Root, now: u64, chance: f64) -> u64 {
        let w = self.roots.entry(root.clone()).or_default();
        let full = FIRST_MS.saturating_mul(1u64 << w.refusals.min(20)).min(MOST_MS);
        let pause = full / 2 + (full as f64 / 2.0 * chance.clamp(0.0, 1.0)) as u64;
        w.refusals = w.refusals.saturating_add(1);
        w.until = now.saturating_add(pause);
        pause
    }

    /// `root` committed: no pause
    pub fn done(&mut self, root: &Root) {
        self.roots.remove(root);
    }

    /// Something changed that may have cleared the refusals (a sync, an
    /// unlock, the network back): every root may be asked now; a refusal
    /// after it pauses as long as the last
    pub fn changed(&mut self) {
        for w in self.roots.values_mut() {
            w.until = 0;
            w.refusals = w.refusals.saturating_sub(1);
        }
    }

    /// How many refusals in a row `root` has had
    pub fn refusals(&self, root: &Root) -> u32 {
        self.roots.get(root).map_or(0, |w| w.refusals)
    }
}
