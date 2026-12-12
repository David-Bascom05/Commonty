//! The controller's own brake on who asks too often (2026-12-12: a hint
//! loop between the controller and a box spent the account's daily request
//! budget in an hour). It counts each asker's client requests per minute,
//! the challenge included; past the ceiling the asker is refused with a
//! retry-after until the minute is over, and is sent no hints meanwhile. A
//! box is hinted at most once a minute however much changes for it. Kept in
//! the controller's memory only: nothing is written for it.
use std::collections::BTreeMap;

/// client requests one asker may make in a minute: a member's device or a
/// box asks a handful at most (each call is a challenge and the call itself)
pub const CEILING: u32 = 12;
/// hints one box is sent in a minute, at most
pub const HINTS: u32 = 1;
/// askers kept at once: the oldest minute's go first past it
pub const MOST: usize = 4096;

#[derive(Default, Debug)]
pub struct Pace {
    /// by asker: the minute counted, requests in it, hints sent in it
    seen: BTreeMap<String, (u64, u32, u32)>,
    /// hints a box could not be sent yet, by box: never dropped, sent
    /// together once its minute rolls over (`due`)
    pending: BTreeMap<String, std::collections::BTreeSet<&'static str>>,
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
        self.pending.entry(who.to_string()).or_default().insert(what);
        self.send(who, now)
    }

    fn send(&mut self, who: &str, now: u64) -> Vec<&'static str> {
        let s = self.at(who, now);
        if s.1 >= CEILING || s.2 >= HINTS {
            return vec![];
        }
        s.2 += 1;
        self.pending.remove(who).map(|w| w.into_iter().collect()).unwrap_or_default()
    }

    /// Hints kept for boxes that may be hinted now (the alarm sends them)
    pub fn due(&mut self, now: u64) -> Vec<(String, Vec<&'static str>)> {
        let boxes: Vec<String> = self.pending.keys().cloned().collect();
        boxes.into_iter().filter_map(|b| {
            let what = self.send(&b, now);
            (!what.is_empty()).then_some((b, what))
        }).collect()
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

    #[test]
    fn it_holds_a_bounded_number_of_askers() {
        let mut p = Pace::default();
        for i in 0..(MOST as u64 + 50) {
            let _ = p.ask(&format!("k{i}"), 1_000 + i * 60);
        }
        assert!(p.seen.len() <= MOST);
    }
}
