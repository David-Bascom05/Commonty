//! A server's planned stops (games.md, Schedule): restarts at a time of day,
//! downtime from one moment until another, and when players are warned before.
//! Nothing here reads a clock; times are Unix seconds.
use serde::{Deserialize, Serialize};

const DAY: i64 = 86_400;
const MOST_RESTARTS: usize = 14;
const MOST_DOWN: usize = 20;
const MOST_WARN: usize = 5;
const MOST_WHY: usize = 100;
/// a stop missed by more than this (the box was off) is not made up for
pub const LATE: u64 = 600;

fn warn() -> Vec<u32> {
    vec![30, 10, 1]
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    #[serde(default)]
    pub restarts: Vec<Restart>,
    #[serde(default)]
    pub down: Vec<Down>,
    /// minutes before a stop at which players are told
    #[serde(default = "warn")]
    pub warn: Vec<u32>,
    /// the owner's clock: from when on, how many seconds east of UTC. The
    /// device writes the next years' changes, so that no box needs a table of
    /// the world's time zones
    #[serde(default)]
    pub zone: Vec<(u64, i32)>,
}

impl Default for Plan {
    fn default() -> Self {
        Plan { restarts: vec![], down: vec![], warn: warn(), zone: vec![] }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Restart {
    /// 0 is Monday; none: every day
    #[serde(default)]
    pub days: Vec<u8>,
    /// minutes after midnight on the owner's clock
    pub at: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Down {
    pub from: u64,
    pub until: u64,
    #[serde(default)]
    pub why: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Restart,
    Down,
    /// the box itself restarts: the server comes back with it
    Box,
}

/// One planned stop
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Stop {
    pub kind: Kind,
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// What the box keeps of a plan beside it
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Mark {
    /// the last stop carried out, or passed over, was at this time
    pub done: u64,
    /// players were told of the stop at `.0` this many minutes before
    pub told: Option<(u64, u32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    Wait,
    /// tell players of the stop, this many minutes away
    Warn(Stop, u32),
    Do(Stop),
}

impl Plan {
    pub fn check(&self) -> Result<(), String> {
        if self.restarts.len() > MOST_RESTARTS || self.down.len() > MOST_DOWN {
            return Err("too many planned stops".into());
        }
        if self.restarts.iter().any(|r| r.at >= 1440 || r.days.len() > 7 || r.days.iter().any(|d| *d > 6)) {
            return Err("not a time of the week".into());
        }
        if self.down.iter().any(|d| d.until <= d.from) {
            return Err("downtime ends after it begins".into());
        }
        if self.down.iter().any(|d| d.why.chars().count() > MOST_WHY || d.why.chars().any(char::is_control)) {
            return Err(format!("a reason is one line of at most {MOST_WHY} characters"));
        }
        if self.warn.len() > MOST_WARN || self.warn.iter().any(|m| !(1..=1440).contains(m)) {
            return Err("players are warned at most a day before".into());
        }
        if self.zone.len() > 40 || self.zone.iter().any(|(_, o)| o.abs() > 15 * 3600) || !self.zone.is_sorted_by_key(|z| z.0) {
            return Err("not a clock".into());
        }
        Ok(())
    }

    fn offset(&self, t: i64) -> i64 {
        self.zone.iter().rev().find(|(from, _)| *from as i64 <= t).or(self.zone.first()).map_or(0, |(_, o)| i64::from(*o))
    }

    // the moment the owner's clock shows `local`: the first of two where it is
    // put back, and where it is put forward past it, as if it had not been
    fn moment(&self, local: i64) -> i64 {
        let mut found: Vec<i64> = self.zone.iter().map(|(_, o)| local - i64::from(*o)).filter(|t| self.offset(*t) == local - *t).collect();
        found.sort_unstable();
        found.first().copied().unwrap_or_else(|| local - self.offset(local - DAY))
    }

    /// The downtime that holds at `now`
    pub fn down_at(&self, now: u64) -> Option<&Down> {
        self.down.iter().filter(|d| d.from <= now && now < d.until).max_by_key(|d| d.until)
    }

    /// The first stop after `after`; a restart during downtime is none
    pub fn next(&self, after: u64) -> Option<Stop> {
        let a = after as i64;
        let today = (a + self.offset(a)).div_euclid(DAY);
        let restarts = self.restarts.iter().filter_map(|r| {
            (today - 1..=today + 8)
                // day 0 of the count was a Thursday
                .filter(|d| r.days.is_empty() || r.days.contains(&((d + 3).rem_euclid(7) as u8)))
                .map(|d| self.moment(d * DAY + i64::from(r.at) * 60))
                .find(|t| *t > a && self.down_at(*t as u64).is_none())
                .map(|t| Stop { kind: Kind::Restart, at: t as u64, until: None, why: String::new() })
        });
        let down = self.down.iter().filter(|d| d.from > after).map(|d| Stop { kind: Kind::Down, at: d.from, until: Some(d.until), why: d.why.clone() });
        restarts.chain(down).min_by_key(|s| s.at)
    }

    /// What is to be done now, `restarts_at` being when the box itself
    /// restarts, if it has said
    pub fn look(&self, mark: &Mark, restarts_at: Option<u64>, now: u64) -> Next {
        // what a box that was off missed: a restart is let go, downtime that
        // still holds is not
        let missed = self.down_at(now).filter(|d| d.from > mark.done);
        let since = mark.done.max(now.saturating_sub(LATE));
        let own = missed.map(|d| Stop { kind: Kind::Down, at: d.from, until: Some(d.until), why: d.why.clone() }).or_else(|| self.next(since));
        if let Some(s) = own.as_ref().filter(|s| s.at <= now) {
            return Next::Do(s.clone());
        }
        let boxs = restarts_at.filter(|t| *t > now).map(|at| Stop { kind: Kind::Box, at, until: None, why: String::new() });
        // each of the two is told of by itself, the nearer first
        let Some(s) = [own, boxs].into_iter().flatten().min_by_key(|s| s.at) else { return Next::Wait };
        let left = (s.at - now).div_ceil(60) as u32;
        let Some(step) = self.warn.iter().copied().filter(|m| left <= *m).min() else { return Next::Wait };
        if mark.told.is_some_and(|(at, m)| at == s.at && m <= step) {
            return Next::Wait;
        }
        Next::Warn(s, left)
    }
}

/// How long until something, as it is said to players
pub fn spoken(minutes: u32) -> String {
    let (n, unit) = if minutes >= 60 && minutes % 60 == 0 { (minutes / 60, "hour") } else { (minutes, "minute") };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// What players read in the game
pub fn words(s: &Stop, minutes: u32) -> String {
    let what = match s.kind {
        Kind::Restart | Kind::Box => "restarts",
        Kind::Down => "goes down",
    };
    let why = if s.why.is_empty() { String::new() } else { format!(" {}", s.why) };
    format!("This server {what} in {}.{why}", spoken(minutes))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Monday 2026-03-23 00:00 UTC
    const MON: u64 = 1_774_224_000;
    // Berlin: an hour east until Sunday 2026-03-29 01:00 UTC, then two
    fn berlin() -> Vec<(u64, i32)> {
        vec![(0, 3600), (MON + 6 * 86_400 + 3600, 7200)]
    }
    fn daily(at: u16) -> Plan {
        Plan { restarts: vec![Restart { days: vec![], at }], zone: berlin(), ..Plan::default() }
    }

    #[test]
    fn a_restart_keeps_the_owners_clock_over_summer_time() {
        let p = daily(5 * 60);
        assert_eq!(p.next(MON).unwrap().at, MON + 4 * 3600);
        assert_eq!(p.next(MON + 4 * 3600).unwrap().at, MON + 28 * 3600, "never the same one twice");
        // the day the clock goes forward, 5:00 is 3:00 UTC
        let sunday = MON + 6 * 86_400;
        assert_eq!(p.next(sunday).unwrap().at, sunday + 3 * 3600);
        // 2:30 does not exist that day: once, half an hour past the change
        let gap = daily(150);
        assert_eq!(gap.next(sunday).unwrap().at, sunday + 5400);
        assert_eq!(gap.next(sunday + 5400).unwrap().at, sunday + 86_400 + 1800);
    }

    #[test]
    fn chosen_weekdays_only() {
        let p = Plan { restarts: vec![Restart { days: vec![2, 6], at: 60 }], ..Plan::default() };
        assert_eq!(p.next(MON).unwrap().at, MON + 2 * 86_400 + 3600);
        assert_eq!(p.next(MON + 3 * 86_400).unwrap().at, MON + 6 * 86_400 + 3600);
        assert_eq!(p.next(MON + 7 * 86_400).unwrap().at, MON + 9 * 86_400 + 3600);
        assert_eq!(Plan::default().next(MON), None);
    }

    #[test]
    fn players_are_told_once_at_each_step() {
        let p = Plan { zone: vec![], ..daily(60) };
        let at = MON + 3600;
        let mut mark = Mark { done: MON - 86_400 + 3600, told: None };
        let mut said = vec![];
        for t in (MON..at).step_by(5) {
            if let Next::Warn(s, m) = p.look(&mark, None, t) {
                assert_eq!(s.at, at);
                said.push(m);
                mark.told = Some((s.at, m));
            }
        }
        assert_eq!(said, [30, 10, 1]);
        assert!(matches!(p.look(&mark, None, at), Next::Do(Stop { kind: Kind::Restart, .. })));
        mark.done = at;
        assert_eq!(p.look(&mark, None, at), Next::Wait);
        // a plan made four minutes before says the time that is left
        assert!(matches!(p.look(&Mark { done: at - 86_400, told: None }, None, at - 240), Next::Warn(_, 4)));
    }

    #[test]
    fn a_box_that_was_off() {
        let p = Plan { zone: vec![], down: vec![Down { from: MON + 7200, until: MON + 14_400, why: "New map".into() }], ..daily(60) };
        let mark = Mark::default();
        assert_eq!(p.look(&mark, None, MON + 3600 + LATE + 1), Next::Wait, "a restart missed long ago is let go");
        assert!(matches!(p.look(&mark, None, MON + 3600 + 60), Next::Do(Stop { kind: Kind::Restart, .. })));
        assert!(matches!(p.look(&mark, None, MON + 14_000), Next::Do(Stop { kind: Kind::Down, until: Some(_), .. })), "downtime that still holds is not");
        assert!(!matches!(p.look(&mark, None, MON + 14_400), Next::Do(Stop { kind: Kind::Down, .. })));
    }

    #[test]
    fn no_restart_during_downtime() {
        let p = Plan { zone: vec![], down: vec![Down { from: MON, until: MON + 7200, why: String::new() }], ..daily(60) };
        assert_eq!(p.next(MON).unwrap().at, MON + 86_400 + 3600);
        assert_eq!(p.next(MON - 1).unwrap().kind, Kind::Down);
    }

    #[test]
    fn the_boxs_own_restart_is_told_too_and_never_carried_out() {
        let p = Plan::default();
        let at = MON + 600;
        assert!(matches!(p.look(&Mark::default(), Some(at), MON), Next::Warn(Stop { kind: Kind::Box, .. }, 10)));
        assert_eq!(p.look(&Mark { told: Some((at, 10)), done: 0 }, Some(at), MON + 60), Next::Wait);
        assert_eq!(p.look(&Mark::default(), Some(at), at), Next::Wait);
    }

    #[test]
    fn what_players_read() {
        let s = Stop { kind: Kind::Down, at: 0, until: Some(1), why: "New map.".into() };
        assert_eq!(words(&s, 10), "This server goes down in 10 minutes. New map.");
        assert_eq!(words(&Stop { kind: Kind::Box, why: String::new(), ..s }, 1), "This server restarts in 1 minute.");
        assert_eq!((spoken(60), spoken(120), spoken(90)), ("1 hour".into(), "2 hours".into(), "90 minutes".into()));
    }

    #[test]
    fn a_plan_is_checked() {
        let ok = Plan { down: vec![Down { from: 1, until: 2, why: "x".into() }], ..daily(1439) };
        assert_eq!(ok.check(), Ok(()));
        for bad in [
            Plan { restarts: vec![Restart { days: vec![7], at: 0 }], ..Plan::default() },
            daily(1440),
            Plan { down: vec![Down { from: 2, until: 2, why: String::new() }], ..Plan::default() },
            Plan { down: vec![Down { from: 1, until: 2, why: "a\nb".into() }], ..Plan::default() },
            Plan { warn: vec![0], ..Plan::default() },
            Plan { zone: vec![(5, 0), (1, 0)], ..Plan::default() },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        let p: Plan = serde_json::from_str("{}").unwrap();
        assert_eq!(p, Plan::default());
    }
}
