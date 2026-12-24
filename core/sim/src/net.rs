use crate::{Rng, Time};
use std::collections::BTreeSet;

/// Who hears whom. The model schedules what `send` returns
#[derive(Clone, Debug, Default)]
pub struct Net {
    /// per thousand messages lost
    pub drop: u64,
    /// per thousand delivered twice
    pub repeat: u64,
    /// the shortest and longest delay
    pub delay: (Time, Time),
    cut: BTreeSet<(u32, u32)>,
}

impl Net {
    /// Everyone hears everyone, after `delay`
    pub fn new(delay: (Time, Time)) -> Net {
        Net { delay, ..Net::default() }
    }
    fn pair(a: u32, b: u32) -> (u32, u32) {
        (a.min(b), a.max(b))
    }
    pub fn cut(&mut self, a: u32, b: u32) {
        self.cut.insert(Net::pair(a, b));
    }
    pub fn heal(&mut self, a: u32, b: u32) {
        self.cut.remove(&Net::pair(a, b));
    }
    pub fn heal_all(&mut self) {
        self.cut.clear();
    }
    /// When the message arrives: never, once or twice. Unequal delays reorder
    pub fn send(&self, rng: &mut Rng, now: Time, from: u32, to: u32) -> [Option<Time>; 2] {
        if self.cut.contains(&Net::pair(from, to)) || rng.chance(self.drop) {
            return [None, None];
        }
        let (low, high) = self.delay;
        let arrive = |r: &mut Rng| now + low + r.below(high.saturating_sub(low) + 1);
        let first = arrive(rng);
        [Some(first), rng.chance(self.repeat).then(|| arrive(rng))]
    }
}

/// A box or a peer's replica of `S`: up, not listening, or wiped
#[derive(Clone, Debug, Default)]
pub struct Replica<S> {
    pub state: S,
    pub deaf_until: Time,
}

impl<S: Default> Replica<S> {
    pub fn listening(&self, now: Time) -> bool {
        now >= self.deaf_until
    }
    pub fn wipe(&mut self) {
        self.state = S::default();
    }
}
