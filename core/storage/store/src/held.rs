//! How long what was deleted is held before it goes for good: one rule for
//! every app and for Backups (the counting is the core's `waiting.rs`).
//!
//! A device keeps, for each deletion it knows of, how long it has watched it
//! wait, and looks again at every sync. A deletion goes once that is over, the
//! date it carries is as long ago, and the sync just before heard every box
//! and every other device (`SyncReport::whole`): any of them may have put the
//! thing back. What still needs the thing is the caller's to know.

use commonty_storage_core::waiting;
pub use commonty_storage_core::waiting::{Watch, KEPT};
use std::collections::{BTreeMap, BTreeSet};

/// What a look found: what to keep for the next one, and what may go.
pub struct Look<K> {
    /// The deletions watched, each for how long; one no longer there is
    /// dropped, so a thing deleted again waits its whole time again
    pub watched: BTreeMap<K, Watch>,
    /// Whether that says something new, to be written down: a look within the
    /// hour of the one before says nothing
    pub news: bool,
    over: BTreeSet<K>,
}

/// One more look, by this device's clock at `now`, at what is `deleted`: each
/// deletion, by what names it and not the thing deleted, with the date it
/// carries. `before`: what the last look left, nothing when it does not read
pub fn look<K: Ord + Clone>(before: &BTreeMap<K, Watch>, deleted: &BTreeMap<K, u64>, now: u64) -> Look<K> {
    let watched: BTreeMap<K, Watch> = deleted.keys().map(|k| (k.clone(), before.get(k).map_or(waiting::first_look(now), |w| waiting::look(w, now)))).collect();
    // an hour more is little of 30 days, and a device that syncs all day
    // writes no more than that
    let news = !watched.keys().eq(before.keys()) || watched.iter().any(|(k, w)| before.get(k).is_none_or(|b| w.last < b.last || w.last - b.last >= 3600));
    let over = watched.iter().filter(|(k, w)| waiting::goes(w, deleted[*k], now)).map(|(k, _)| k.clone()).collect();
    Look { watched, news, over }
}

impl<K> Look<K> {
    /// The deletions that may go. `heard`: a sync just before took in what
    /// every other device wrote, `SyncReport::whole`; not known is not heard,
    /// and nothing goes
    pub fn goes(self, heard: bool) -> BTreeSet<K> {
        if heard { self.over } else { BTreeSet::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage_core::history::DAY;

    const T: u64 = 1_800_000_000;

    // looked at every day from the deletion on, for how many days it stays;
    // None if it never goes
    fn stays(date: u64, heard: impl Fn(u64) -> bool) -> Option<u64> {
        let deleted = BTreeMap::from([("a", date)]);
        let mut watched = BTreeMap::new();
        for day in 0..100 {
            let l = look(&watched, &deleted, T + day * DAY);
            watched = l.watched.clone();
            if l.goes(heard(day)).contains("a") { return Some(day); }
        }
        None
    }

    #[test]
    fn a_deletion_goes_after_its_time_and_only_with_every_device_heard() {
        assert_eq!(stays(T, |_| true), Some(33));
        assert_eq!(stays(T, |_| false), None);
        assert_eq!(stays(T, |day| day == 60), Some(60));
        // by a clock years behind, and one ahead
        assert_eq!(stays(T - 1000 * DAY, |_| true), Some(33));
        assert_eq!(stays(T + 40 * DAY, |_| true), Some(70));
    }

    #[test]
    fn a_deletion_first_seen_or_made_again_waits_its_whole_time() {
        let of = |at: u64| BTreeMap::from([(("a", at), at)]);
        let mut watched = BTreeMap::new();
        for day in 0..40 { watched = look(&watched, &of(T), T + day * DAY).watched; }
        assert_eq!(look(&watched, &of(T), T + 40 * DAY).goes(true).len(), 1);
        // put back and deleted again: another deletion
        let again = look(&watched, &of(T + 40 * DAY), T + 40 * DAY);
        assert_eq!(again.watched[&("a", T + 40 * DAY)].waited, 0);
        assert!(again.goes(true).is_empty());
        // what was kept of the looks does not read: counted anew
        assert!(look(&BTreeMap::new(), &of(T), T + 400 * DAY).goes(true).is_empty());
        const { assert!(KEPT >= 30 * DAY) };
    }

    #[test]
    fn a_look_within_the_hour_says_nothing_new() {
        let deleted = BTreeMap::from([("a", T)]);
        let first = look(&BTreeMap::new(), &deleted, T);
        assert!(first.news);
        assert!(!look(&first.watched, &deleted, T + 3599).news);
        assert!(look(&first.watched, &deleted, T + 3600).news);
        assert!(look(&first.watched, &deleted, T - 1).news, "the clock was set back");
        assert!(look(&first.watched, &BTreeMap::new(), T + 1).news, "it is there no more");
    }
}
