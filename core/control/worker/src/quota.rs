//! Public CI minutes on other people's boxes (docs/design/ci.md, Where jobs
//! run): a plain counter per account and UTC month. Public repositories are
//! named, so nothing here is anonymous. A job holds its reserved minutes while
//! it runs; it is charged controller wall time from its start to its accepted
//! end, capped at the reservation. Lost or unverified attempts pay in full.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Minutes a month on other people's boxes, per account.
pub const MONTHLY_MINUTES: u64 = 1000;
/// The longest one job may reserve.
pub const MAX_RUNTIME: u64 = 7 * 24 * 60;
/// Jobs of one account holding minutes at once.
pub const OPEN_HOLDS: usize = 16;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    /// by "account/month"
    pub buckets: BTreeMap<String, Bucket>,
    pub holds: BTreeMap<String, Hold>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Bucket {
    pub spent: u64,
    pub reserved: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hold {
    pub bucket: String,
    pub minutes: u64,
    pub started: bool,
    pub settled: bool,
    pub started_at: Option<u64>,
    pub charged_minutes: Option<u64>,
    /// when the controller took the box's final report (candidate or failed)
    #[serde(default)]
    pub ended_at: Option<u64>,
    /// how long the box says the job ran, in seconds: it may lower the
    /// charge below what the controller saw, never raise it
    #[serde(default)]
    pub reported_seconds: Option<u64>,
}
pub fn hold_id(job: &str, attempt: u64) -> String {
    format!("{job}/{attempt}")
}

/// UTC Gregorian calendar month, encoded as year*12+(month-1).
pub fn month(seconds: u64) -> u64 {
    let days = seconds / 86400 + 719468;
    let era = days / 146097;
    let day = days - era * 146097;
    let year_of_era = (day - day / 1460 + day / 36524 - day / 146096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * day_of_year + 2) / 153;
    let month = if march_month < 10 { march_month + 3 } else { march_month - 9 };
    if month <= 2 {
        year += 1;
    }
    year * 12 + month - 1
}

impl Ledger {
    /// What `account` has left this month.
    pub fn left(&self, account: &str, now: u64) -> u64 {
        let b = self.buckets.get(&format!("{account}/{}", month(now)));
        MONTHLY_MINUTES.saturating_sub(b.map_or(0, |b| b.spent.saturating_add(b.reserved)))
    }
    pub fn reserve(&mut self, id: &str, account: &str, minutes: u64, now: u64) -> Result<(), String> {
        if minutes == 0 || minutes > MAX_RUNTIME {
            return Err("invalid execution budget".into());
        }
        let key = format!("{account}/{}", month(now));
        if let Some(old) = self.holds.get(id) {
            return if !old.settled && old.bucket == key && old.minutes == minutes {
                Ok(())
            } else {
                Err("conflicting or settled quota hold".into())
            };
        }
        if self.holds.len() >= 8192 || self.buckets.len() >= 4096 {
            return Err("quota ledger capacity".into());
        }
        let open = self.holds.values().filter(|h| !h.settled && h.bucket == key).count();
        if open >= OPEN_HOLDS {
            return Err("too many jobs of this account waiting or running on other people's boxes".into());
        }
        let bucket = self.buckets.entry(key.clone()).or_default();
        bucket.reserved = commonty_control_core::reserve_minutes(bucket.spent, bucket.reserved, minutes, MONTHLY_MINUTES)
            .ok_or("this month's public CI minutes on other people's boxes are used; run it on your own hardware")?;
        self.holds.insert(
            id.into(),
            Hold { bucket: key, minutes, started: false, settled: false, started_at: None, charged_minutes: None, ended_at: None, reported_seconds: None },
        );
        Ok(())
    }
    pub fn start(&mut self, id: &str, now: u64) -> Result<u64, String> {
        let hold = self.holds.get_mut(id).ok_or("execution has no quota hold")?;
        if hold.settled {
            return Err("quota hold already used".into());
        }
        hold.started = true;
        hold.started_at.get_or_insert(now);
        Ok(hold.minutes)
    }
    /// The box's final report: the controller's own time of it ends the
    /// window it charges; the box's own count of seconds can only lower it.
    pub fn end(&mut self, id: &str, now: u64, reported_seconds: Option<u64>) {
        if let Some(hold) = self.holds.get_mut(id) {
            if hold.started && !hold.settled && hold.ended_at.is_none() {
                hold.ended_at = Some(now);
                hold.reported_seconds = reported_seconds;
            }
        }
    }
    /// Only an accepted result settles below the full hold. Abandoned or
    /// canceled started attempts pass None and pay the full bound; attempts
    /// never started pay nothing.
    pub fn settle(&mut self, id: &str, verified_minutes: Option<u64>) -> Result<(), String> {
        let hold = self.holds.get_mut(id).ok_or("quota hold missing")?;
        if hold.settled {
            return Ok(());
        }
        let spent = if hold.started { verified_minutes.unwrap_or(hold.minutes) } else { 0 };
        if spent > hold.minutes {
            return Err("usage exceeds grant".into());
        }
        let bucket = self.buckets.get_mut(&hold.bucket).ok_or("quota bucket missing")?;
        bucket.reserved = bucket.reserved.checked_sub(hold.minutes).ok_or("quota ledger underflow")?;
        bucket.spent = bucket.spent.checked_add(spent).ok_or("quota ledger overflow")?;
        hold.settled = true;
        hold.charged_minutes = Some(spent);
        Ok(())
    }
    /// Settled holds no assignment names go (their minutes are in the
    /// bucket), and buckets of months gone.
    pub fn prune(&mut self, now: u64, referenced: &std::collections::BTreeSet<String>) {
        let current = month(now);
        let old = |bucket: &str| bucket.rsplit_once('/').and_then(|(_, m)| m.parse::<u64>().ok()).is_some_and(|m| m < current);
        self.holds.retain(|id, h| !(h.settled && !referenced.contains(id)));
        let live: std::collections::BTreeSet<String> = self.holds.values().map(|h| h.bucket.clone()).collect();
        self.buckets.retain(|b, _| !old(b) || live.contains(b));
    }
}

/// What a job is charged (ci.md, Where jobs run: "charged wall time"): the
/// controller's own window, from placement to the box's final report (or to
/// now when it never reported), in started minutes, capped by the hold; the
/// box's own count of seconds lowers it when smaller, never raises it.
pub fn terminal_minutes(hold: &Hold, now: u64) -> Result<u64, String> {
    let start = hold.started_at.ok_or("attempt has no accepted execution start")?;
    let end = hold.ended_at.unwrap_or(now).max(start);
    let seen = commonty_control_core::wall_minutes(start, end, hold.minutes)
        .ok_or_else(|| "invalid reservation or controller clock moved backwards".to_string())?;
    Ok(match hold.reported_seconds {
        Some(s) => seen.min(s.div_ceil(60).max(1)),
        None => seen,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_month_is_utc_and_handles_leap_days() {
        assert_eq!(month(0), 1970 * 12);
        assert_eq!(month(1709251199), 2024 * 12 + 1);
        assert_eq!(month(1709251200), 2024 * 12 + 2);
        assert_eq!(month(1735689600), 2025 * 12);
    }
    #[test]
    fn a_month_holds_a_thousand_minutes_per_account() {
        let mut l = Ledger::default();
        let now = 1_800_000_000;
        l.reserve("a/1", "ann", 600, now).unwrap();
        assert!(l.reserve("a/2", "ann", 600, now).is_err(), "past the month's thousand");
        l.reserve("b/1", "bob", 600, now).unwrap();
        l.start("a/1", now).unwrap();
        l.settle("a/1", Some(10)).unwrap();
        assert_eq!(l.left("ann", now), 990);
        l.reserve("a/2", "ann", 600, now).unwrap();
        // never started: nothing charged
        l.settle("a/2", None).unwrap();
        assert_eq!(l.left("ann", now), 990);
        // started and lost: the whole hold
        l.reserve("a/3", "ann", 100, now).unwrap();
        l.start("a/3", now).unwrap();
        l.settle("a/3", None).unwrap();
        assert_eq!(l.left("ann", now), 890);
        // placed at now, finished seven minutes on, approved an hour later:
        // seven minutes, the rest of the thirty back
        l.reserve("a/4", "ann", 30, now).unwrap();
        l.start("a/4", now).unwrap();
        l.end("a/4", now + 7 * 60 - 5, None);
        let m = terminal_minutes(&l.holds["a/4"], now + 3600).unwrap();
        assert_eq!(m, 7);
        l.settle("a/4", Some(m)).unwrap();
        assert_eq!(l.left("ann", now), 883);
        // the box says it ran less: that counts; more: it does not
        l.reserve("a/5", "ann", 30, now).unwrap();
        l.start("a/5", now).unwrap();
        l.end("a/5", now + 600, Some(90));
        assert_eq!(terminal_minutes(&l.holds["a/5"], now + 600).unwrap(), 2);
        l.reserve("a/6", "ann", 30, now).unwrap();
        l.start("a/6", now).unwrap();
        l.end("a/6", now + 120, Some(99_999));
        assert_eq!(terminal_minutes(&l.holds["a/6"], now + 120).unwrap(), 2);
        // never reported: the controller's time so far, capped at the hold
        l.reserve("a/7", "ann", 30, now).unwrap();
        l.start("a/7", now).unwrap();
        assert_eq!(terminal_minutes(&l.holds["a/7"], now + 11 * 60).unwrap(), 11);
        assert_eq!(terminal_minutes(&l.holds["a/7"], now + 99 * 60).unwrap(), 30);
        // a new month starts again
        assert_eq!(l.left("ann", now + 31 * 86400), MONTHLY_MINUTES);
    }
}
