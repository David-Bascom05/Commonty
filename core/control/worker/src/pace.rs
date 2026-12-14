//! The controller's own brake on who asks too often (2026-12-12: a hint
//! loop between the controller and a box spent the account's daily request
//! budget in an hour). It counts each asker's client requests per minute,
//! the challenge included; past the ceiling the asker is refused with a
//! retry-after until the minute is over, and is sent no hints meanwhile. A
//! box is hinted at most once a minute however much changes for it. The
//! counts live in the controller's memory only; a hint kept for a box is
//! also written to the object's storage (`changes`, `restore`): an object
//! evicted or restarted before its alarm sends it lost it otherwise
//! (2026-12-14, a create order waited 12 minutes and a purge 45 on home3).
use std::collections::{BTreeMap, BTreeSet};

/// client requests one asker may make in a minute: a member's device or a
/// box asks a handful at most (each call is a challenge and the call itself)
pub const CEILING: u32 = 12;
/// hints one box is sent in a minute, at most
pub const HINTS: u32 = 1;
/// askers kept at once: the oldest minute's go first past it
pub const MOST: usize = 4096;
/// the hints a box may be kept, by name (`restore` reads only these)
pub const KINDS: &[&str] = &["net-v2", "compute-v1"];
/// A kept hint as stored: the box, its hints joined by commas, and the
/// minute it was held in (it waits for the next)
pub type Row = (String, String, u64);

#[derive(Default, Debug)]
pub struct Pace {
    /// by asker: the minute counted, requests in it, hints sent in it
    seen: BTreeMap<String, (u64, u32, u32)>,
    /// hints a box could not be sent yet, by box: never dropped, sent
    /// together once its minute rolls over (`due`)
    pending: BTreeMap<String, (BTreeSet<&'static str>, u64)>,
    /// boxes whose kept hints changed since storage was last told
    dirty: BTreeSet<String>,
}

impl Pace {
    fn at(&mut self, who: &str, now: u64) -> &mut (u64, u32, u32) {
        let minute = now / 60;
        if self.seen.len() >= MOST && !self.seen.contains_key(who) {
            self.seen.retain(|_, s| s.0 == minute);
            if self.seen.len() >= MOST {
                // every asker is in this minute: the newest waits
                self.seen.pop_last();
            }
        }
        let s = self.seen.entry(who.to_string()).or_insert((minute, 0, 0));
        if s.0 != minute {
            *s = (minute, 0, 0);
        }
        s
    }

    /// One client request from `who`: Ok, or the seconds to wait before
    /// asking again
    pub fn ask(&mut self, who: &str, now: u64) -> Result<(), u64> {
        let s = self.at(who, now);
        if s.1 >= CEILING {
            return Err(60 - now % 60);
        }
        s.1 += 1;
        Ok(())
    }

    /// The hints to send `who` now (`what` and any kept for it), or none
    /// when it was hinted this minute or is past its ceiling: then `what`
    /// is kept for it, to go when its minute rolls over (`due`), so a
    /// change (a revocation, a removal) is never lost, only paced
    pub fn hint(&mut self, who: &str, what: &'static str, now: u64) -> Vec<&'static str> {
        let before = self.pending.get(who).map(|p| p.0.clone());
        self.pending.entry(who.to_string()).or_insert_with(|| (BTreeSet::new(), now / 60)).0.insert(what);
        let sent = self.send(who, now);
        if let Some(p) = self.pending.get_mut(who) {
            if Some(&p.0) != before.as_ref() {
                // held in this minute: the brake's minute after a restart
                p.1 = now / 60;
                self.dirty.insert(who.to_string());
            }
        } else if before.is_some() {
            self.dirty.insert(who.to_string());
        }
        sent
    }

    fn send(&mut self, who: &str, now: u64) -> Vec<&'static str> {
        let s = self.at(who, now);
        if s.1 >= CEILING || s.2 >= HINTS {
            return vec![];
        }
        s.2 += 1;
        self.pending.remove(who).map(|w| w.0.into_iter().collect()).unwrap_or_default()
    }

    /// Hints kept for boxes that may be hinted now (the alarm sends them)
    pub fn due(&mut self, now: u64) -> Vec<(String, Vec<&'static str>)> {
        let boxes: Vec<String> = self.pending.keys().cloned().collect();
        boxes.into_iter().filter_map(|b| {
            let what = self.send(&b, now);
            if what.is_empty() {
                return None;
            }
            self.dirty.insert(b.clone());
            Some((b, what))
        }).collect()
    }

    /// What storage must be told since it was last: a box's kept hints to
    /// write (`Some`), or to delete (`None`). Nothing is written for a hint
    /// sent at once, only for one kept
    pub fn changes(&mut self) -> Vec<(String, Option<Row>)> {
        std::mem::take(&mut self.dirty).into_iter().map(|b| {
            let row = self.pending.get(&b).map(|(what, held)| {
                (b.clone(), what.iter().copied().collect::<Vec<_>>().join(","), *held)
            });
            (b, row)
        }).collect()
    }

    /// The hints kept in storage, read by an object that starts: each box
    /// counts as hinted in the minute its hints were held in, so the brake
    /// holds across a restart, and the alarm sends them when it rolls over
    pub fn restore(&mut self, rows: impl IntoIterator<Item = Row>) {
        for (b, what, held) in rows.into_iter().take(MOST) {
            let what: BTreeSet<&'static str> = what.split(',').filter_map(|w| KINDS.iter().copied().find(|k| *k == w)).collect();
            if what.is_empty() {
                // nothing this controller knows: storage drops the row
                self.dirty.insert(b);
                continue;
            }
            let p = self.pending.entry(b.clone()).or_insert_with(|| (BTreeSet::new(), held));
            p.0.extend(what);
            self.seen.entry(b).or_insert((held, 0, HINTS));
        }
    }

    /// Whether some hint waits: the alarm is wanted within a minute
    pub fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a box that asks the moment it is hinted, and is hinted after each of
    // its asks (the loop of 2026-12-12): within a minute the loop stops, and
    // in any minute it makes at most CEILING requests
    #[test]
    fn a_hint_loop_is_cut_off_within_a_minute() {
        let mut p = Pace::default();
        let start = 29_950_000 * 60;
        let mut requests: BTreeMap<u64, u32> = BTreeMap::new();
        let mut hinted = true;
        let mut stopped = None;
        // as fast as a round trip, ten a second, for five minutes
        for tenth in 0..3000u64 {
            let now = start + tenth / 10;
            if hinted {
                // the box's challenge and its ask
                if p.ask("box3", now).is_ok() && p.ask("box3", now).is_ok() {
                    *requests.entry(now / 60).or_default() += 2;
                    hinted = !p.hint("box3", "compute-v1", now).is_empty();
                } else {
                    hinted = false;
                }
                if !hinted {
                    stopped.get_or_insert(now);
                }
            }
            // once a minute something new for the box: hinted again
            if tenth % 600 == 599 {
                hinted = !p.hint("box3", "compute-v1", now).is_empty();
            }
        }
        let stopped = stopped.expect("the loop stops");
        assert!(stopped - start < 60, "stopped within a minute, at {}s", stopped - start);
        assert!(requests.values().all(|&n| n <= CEILING), "{requests:?}");
        assert!(requests.values().sum::<u32>() <= 5 * CEILING);
    }

    // an asker that keeps asking whatever it is told (no hint needed):
    // refused within a minute, at most CEILING requests a minute taken
    #[test]
    fn an_asker_in_a_loop_is_refused_within_a_minute() {
        let mut p = Pace::default();
        let start = 29_950_000 * 60;
        let mut taken: BTreeMap<u64, u32> = BTreeMap::new();
        let mut refused = None;
        for tenth in 0..3000u64 {
            let now = start + tenth / 10;
            match p.ask("box3", now) {
                Ok(()) => *taken.entry(now / 60).or_default() += 1,
                Err(wait) => {
                    refused.get_or_insert(now);
                    assert!(wait <= 60);
                }
            }
        }
        assert!(refused.expect("refused") - start < 60);
        assert!(taken.values().all(|&n| n <= CEILING), "{taken:?}");
    }

    // a member revoked while their box was hinted this minute already: the
    // revocation's hint is kept, coalesced, and sent when the minute rolls
    // over, at the alarm (every 30 s while one waits)
    #[test]
    fn a_revocation_in_a_paced_minute_reaches_the_box_within_a_minute() {
        let mut p = Pace::default();
        let start = 29_950_000 * 60;
        assert_eq!(p.hint("box3", "compute-v1", start + 5), vec!["compute-v1"]);
        assert!(p.hint("box3", "net-v2", start + 20).is_empty(), "paced");
        assert!(p.hint("box3", "compute-v1", start + 21).is_empty());
        assert!(p.waiting());
        let mut reached = None;
        for t in (start + 30..start + 180).step_by(30) {
            for (b, what) in p.due(t) {
                assert_eq!(b, "box3");
                assert_eq!(what, vec!["compute-v1", "net-v2"], "coalesced");
                reached.get_or_insert(t);
            }
        }
        let reached = reached.expect("the revocation reaches the box");
        assert!(reached - (start + 20) <= 60, "{}s after", reached - (start + 20));
        assert!(!p.waiting());
    }

    #[test]
    fn a_member_using_the_app_is_never_refused() {
        let mut p = Pace::default();
        let start = 29_950_000 * 60;
        // the Computers page's list once a minute, and a start and a stop
        // clicked in the same minute: four calls, eight requests
        for i in 0..8 {
            assert!(p.ask("device", start + i).is_ok());
        }
        assert!(p.ask("device", start + 60).is_ok(), "a new minute");
    }

    #[test]
    fn past_the_ceiling_it_waits_for_the_minute() {
        let mut p = Pace::default();
        let start = 29_950_000 * 60;
        for _ in 0..CEILING {
            p.ask("a", start + 10).unwrap();
        }
        assert_eq!(p.ask("a", start + 10), Err(50));
        assert!(p.hint("a", "net-v2", start + 10).is_empty(), "no hint past the ceiling");
        assert!(p.ask("b", start + 10).is_ok(), "others go on");
        assert!(p.ask("a", start + 60).is_ok());
        assert_eq!(p.hint("a", "net-v2", start + 60), vec!["net-v2"], "kept from before, sent now");
        assert!(p.hint("a", "compute-v1", start + 61).is_empty(), "one hint a minute");
        assert_eq!(p.due(start + 120), vec![("a".to_string(), vec!["compute-v1"])]);
        assert!(!p.waiting());
    }

    // storage as the object's SQLite keeps it: the rows `changes` says
    fn write(store: &mut BTreeMap<String, Row>, p: &mut Pace) {
        for (b, row) in p.changes() {
            match row {
                Some(r) => store.insert(b, r),
                None => store.remove(&b),
            };
        }
    }

    // home3, 2026-12-14: a purge given within a minute of other orders was
    // kept, and the object was evicted (hibernation, a deploy) before its
    // alarm: the hint went with its memory. Kept in storage, a fresh
    // object reads it and the alarm sends it in the next minute
    #[test]
    fn a_kept_hint_survives_eviction_and_is_sent_by_the_alarm() {
        let start = 29_950_000 * 60;
        let mut store = BTreeMap::new();
        let mut p = Pace::default();
        assert_eq!(p.hint("home3", "compute-v1", start + 5), vec!["compute-v1"]);
        write(&mut store, &mut p);
        assert!(store.is_empty(), "a hint sent at once writes nothing");
        assert!(p.hint("home3", "compute-v1", start + 40).is_empty(), "paced");
        write(&mut store, &mut p);
        assert_eq!(store.len(), 1, "the kept hint is written");
        drop(p);
        // a fresh object: the same minute keeps the brake, the alarm in
        // the next sends what was kept
        let mut p = Pace::default();
        p.restore(store.values().cloned());
        assert!(p.waiting(), "the alarm is wanted");
        assert!(p.hint("home3", "net-v2", start + 50).is_empty(), "still one hint a minute");
        assert!(p.due(start + 55).is_empty());
        write(&mut store, &mut p);
        assert_eq!(store["home3"].1, "compute-v1,net-v2", "coalesced and written");
        drop(p);
        let mut p = Pace::default();
        p.restore(store.values().cloned());
        assert_eq!(p.due(start + 70), vec![("home3".to_string(), vec!["compute-v1", "net-v2"])]);
        write(&mut store, &mut p);
        assert!(store.is_empty(), "sent: the row goes");
        assert!(!p.waiting());
        // and a restart after that finds nothing to send twice
        let mut p = Pace::default();
        p.restore(store.values().cloned());
        assert!(p.due(start + 130).is_empty());
    }

    // evicted at any step of a kept hint's life: the hint reaches the box
    // within two minutes of being kept, exactly once
    #[test]
    fn a_kept_hint_is_sent_once_whenever_the_object_restarts() {
        let start = 29_950_000 * 60;
        for evict in 0..12u64 {
            let mut store = BTreeMap::new();
            let mut p = Pace::default();
            p.hint("home3", "net-v2", start + 1);
            assert!(p.hint("home3", "compute-v1", start + 2).is_empty());
            write(&mut store, &mut p);
            let mut sent = Vec::new();
            // the alarm every 30 s while one waits
            for (i, t) in (start + 10..start + 370).step_by(30).enumerate() {
                if i as u64 == evict {
                    p = Pace::default();
                    p.restore(store.values().cloned());
                }
                for (b, what) in p.due(t) {
                    sent.push((b, what, t));
                }
                write(&mut store, &mut p);
            }
            assert_eq!(sent.len(), 1, "evicted at step {evict}: {sent:?}");
            assert_eq!(sent[0].1, vec!["compute-v1"]);
            assert!(sent[0].2 - (start + 2) <= 120, "evicted at step {evict}: {sent:?}");
            assert!(store.is_empty());
        }
    }

    // what a kept hint costs in rows (cost.rs): every change a box's kept
    // hints can go through in a minute, counted as storage is told
    #[test]
    fn a_kept_hint_costs_at_most_its_rows() {
        let start = 29_950_000 * 60;
        let mut p = Pace::default();
        let mut rows = 0;
        p.hint("home3", "compute-v1", start + 1);
        rows += p.changes().len();
        for (i, what) in ["compute-v1", "net-v2"].iter().cycle().take(40).enumerate() {
            p.hint("home3", what, start + 2 + i as u64);
            rows += p.changes().len();
        }
        assert_eq!(p.due(start + 61).len(), 1);
        rows += p.changes().len();
        assert!(rows as u64 <= crate::cost::ROWS_PER_KEPT_HINT, "{rows} rows");
    }

    #[test]
    fn an_unknown_kept_hint_is_dropped() {
        let mut p = Pace::default();
        p.restore([("b".to_string(), "gone-v9".to_string(), 7)]);
        assert!(!p.waiting());
        assert_eq!(p.changes(), vec![("b".to_string(), None)]);
    }

    #[test]
    fn it_holds_a_bounded_number_of_askers() {
        let mut p = Pace::default();
        for i in 0..(MOST as u64 + 50) {
            let _ = p.ask(&format!("k{i}"), 1_000 + i * 60);
        }
        assert!(p.seen.len() <= MOST);
    }
}
