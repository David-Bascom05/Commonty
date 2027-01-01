//! Which box is asked for the reach book, and when again (docs/design/
//! addresses.md, Reach records). Every hour two boxes picked at random; one
//! that did not answer, or whose own record the book lacks, is asked again
//! after a few seconds, then after longer and longer pauses, on its own and
//! not every hour besides, until it answers. Boxes started together (a power
//! cut, a rollout) each ask while the others are not up yet: with one try an
//! hour all they sent each other went over the Cloudflare relay until the
//! next. Times are seconds, given by the caller.
use crate::wire::Key;
use std::collections::{BTreeMap, BTreeSet};

// Each stretched by up to half again at random, so boxes started together do
// not ask in step. A box off for days is asked ten times on the first day at
// most and four on any other, each one relay frame (relay_budget::BOX: 200)
pub const PAUSES: [u64; 6] = [5, 15, 60, 5 * 60, 60 * 60, 6 * 60 * 60];
// a box heard from is asked at once, but at most this often: one that asks
// and never answers does not get this box to ask without end
const CALLED_EVERY: u64 = 60 * 60;
const CALLED_PAUSE: usize = 2;
// a try the relay's budget held back was none
const HELD_BACK: u64 = 60;
// at most this many asked in one go
pub const AT_ONCE: usize = 4;

fn chance(n: u64) -> u64 {
    let mut r = [0u8; 8];
    let _ = getrandom::getrandom(&mut r);
    u64::from_le_bytes(r) % n.max(1)
}

fn stretched(pause: u64) -> u64 {
    pause + chance(pause / 2 + 1)
}

struct Wait {
    pause: usize,
    at: u64,
    called: Option<u64>,
}

#[derive(Default)]
pub struct Asks {
    waits: BTreeMap<Key, Wait>,
    called: BTreeSet<Key>,
}

impl Asks {
    /// An hour's round: two of `boxes` (the others on the list) at random,
    /// but none that has a time of its own
    pub fn round(&self, boxes: &[Key]) -> Vec<Key> {
        let mut left: Vec<Key> = boxes.iter().copied().filter(|k| !self.waits.contains_key(k)).collect();
        (0..2.min(left.len())).map(|_| left.swap_remove(chance(left.len() as u64) as usize)).collect()
    }

    /// What the list and the book say now: a box gone from the list is asked
    /// no more, one of it whose record is `missing` gets a time (a peer only
    /// the settings name is not asked, and would wake the asker for nothing)
    pub fn know(&mut self, boxes: &[Key], missing: &[Key], t: u64) {
        self.waits.retain(|k, _| boxes.contains(k));
        for k in missing.iter().filter(|k| boxes.contains(k)) {
            self.waits.entry(*k).or_insert_with(|| Wait { pause: 1, at: t + stretched(PAUSES[0]), called: None });
        }
        for k in std::mem::take(&mut self.called) {
            if let Some(w) = self.waits.get_mut(&k) {
                if w.called.is_none_or(|c| t.saturating_sub(c) >= CALLED_EVERY) {
                    w.called = Some(t);
                    w.at = w.at.min(t);
                    w.pause = w.pause.min(CALLED_PAUSE);
                }
            }
        }
    }

    /// Those whose time has come, the longest due first
    pub fn due(&self, t: u64) -> Vec<Key> {
        let mut due: Vec<(u64, Key)> = self.waits.iter().filter(|(_, w)| w.at <= t).map(|(k, w)| (w.at, *k)).collect();
        due.sort_unstable();
        due.into_iter().map(|(_, k)| k).take(AT_ONCE).collect()
    }

    /// When the next one is
    pub fn next(&self) -> Option<u64> {
        self.waits.values().map(|w| w.at).min()
    }

    pub fn answered(&mut self, key: &Key) {
        self.waits.remove(key);
    }

    pub fn failed(&mut self, key: Key, t: u64) {
        let w = self.waits.entry(key).or_insert(Wait { pause: 0, at: t, called: None });
        w.at = t + stretched(PAUSES[w.pause.min(PAUSES.len() - 1)]);
        w.pause += 1;
    }

    /// A box whose address was just learned: asked once more, at that address
    pub fn meet(&mut self, key: Key, t: u64) {
        self.waits.entry(key).or_insert(Wait { pause: 1, at: t + stretched(PAUSES[0]), called: None });
    }

    /// The relay's budget held it back: it was not asked
    pub fn held_back(&mut self, key: Key, t: u64) {
        self.waits.entry(key).or_insert(Wait { pause: 0, at: t, called: None }).at = t + stretched(HELD_BACK);
    }

    /// A box of the list asked this one something, so it is up; whether that
    /// matters (it has a time of its own)
    pub fn heard_from(&mut self, key: &Key) -> bool {
        self.waits.contains_key(key) && self.called.insert(*key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // asked at every time it is due, never answering: how often in a day
    fn asked(a: &mut Asks, k: Key, from: u64, to: u64, calls: bool) -> usize {
        let mut n = 0;
        for t in from..to {
            if calls {
                a.heard_from(&k);
            }
            a.know(&[k], &[k], t);
            for k in a.due(t) {
                a.failed(k, t);
                n += 1;
            }
        }
        n
    }

    #[test]
    fn an_address_just_learned_is_asked_at_once_more_and_then_left_to_the_hour() {
        let mut a = Asks::default();
        let k = [1; 32];
        a.meet(k, 100);
        assert!(a.due(100).is_empty());
        assert_eq!(a.due(100 + 2 * PAUSES[0]), vec![k]);
        a.answered(&k);
        assert!(a.next().is_none());
    }

    #[test]
    fn a_box_off_for_days_costs_a_handful_a_day() {
        const DAY: u64 = 86_400;
        let k = [1; 32];
        let mut a = Asks::default();
        let first = asked(&mut a, k, 0, DAY, false);
        assert!((5..=10).contains(&first), "{first} on the first day");
        for day in 1..5 {
            let n = asked(&mut a, k, day * DAY, (day + 1) * DAY, false);
            assert!(n <= 4, "{n} on day {day}");
        }
        assert!(a.round(&[k]).is_empty(), "nor every hour besides");
        // it is back: asked at once
        a.heard_from(&k);
        a.know(&[k], &[k], 5 * DAY);
        assert_eq!(a.due(5 * DAY), vec![k]);
        a.answered(&k);
        assert_eq!(a.next(), None);
    }

    #[test]
    fn a_box_not_on_the_list_gets_no_time() {
        let mut a = Asks::default();
        a.know(&[[1; 32]], &[[1; 32], [2; 32]], 0);
        a.failed([1; 32], 0);
        a.know(&[[1; 32]], &[[1; 32], [2; 32]], 10);
        assert_eq!(a.waits.keys().collect::<Vec<_>>(), [&[1; 32]]);
    }

    // one that asks every second and never answers itself
    #[test]
    fn threat_a_box_that_calls_all_day_is_not_asked_all_day() {
        let n = asked(&mut Asks::default(), [1; 32], 0, 86_400, true);
        assert!(n < crate::relay_budget::BOX.day as usize / 2, "{n}");
    }
}
