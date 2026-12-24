//! The Cloudflare relay's budget (docs/internal/cloudflare-budget.md, Per
//! path caps). Every request through the storage Worker's relay is a Worker
//! request and a Durable Object request; on 2026-12-20 one box whose reach
//! book stayed empty sent 144,295 in an hour and took the account's free
//! plan down until midnight. So each node holds itself to a hard cap, a
//! minute's and a day's, counted here before anything is sent; the storage
//! Worker holds every sender and every box to its own caps besides.
//!
//! - A refusal from the Worker (429, or a 5xx) stops every relay request of
//!   this node for a while, doubling to half an hour (backoff.rs), never
//!   shorter than the Retry-After it gave.
//! - The fleet's quiet mode (the alerts Worker, past 60% of the day's Worker
//!   or Durable Object requests): the storage Worker says it on its answers
//!   (`x-commonty-budget: quiet <until>`); until then only urgent requests
//!   go, at the quiet caps, and background work (repair, sync) waits.
//! - A refusal here costs nothing: no request leaves, and the caller sees a
//!   `WouldBlock` error marked as not asked (boxes::NotAsked): out of reach
//!   for now, and no word about the box. Repair neither starts nor ends a
//!   clock by it.
//!
//! Counts are in memory: a restart starts the minute and the day again, which
//! the Worker's own count of the box does not.

use crate::backoff::Backoff;
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    pub minute: u32,
    pub day: u32,
}

// a box: repair and the reach book's first contact are all it sends
pub const BOX: Caps = Caps { minute: 10, day: 200 };
// a member's device, away from its boxes with no box relay to go through
pub const DEVICE: Caps = Caps { minute: 10, day: 100 };
// any node while the fleet is quiet, urgent requests only
pub const QUIET: Caps = Caps { minute: 2, day: 30 };

// what the storage Worker says of the fleet's budget, on its answers
pub const HEADER: &str = "x-commonty-budget";
// what a node says of a request it sends through the relay
pub const URGENT_HEADER: &str = "x-commonty-urgent";
// on a refusal about one box alone (its mailbox spent): "box" or "sender"
pub const SPENT_HEADER: &str = "x-commonty-spent";
// the longest a quiet word is believed for: it ends at the next midnight UTC
const QUIET_MOST: u64 = 2 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    // repair, sync, spot checks: anything that can wait for a better path
    Background,
    // what a person is waiting on now, and first contact for the reach book
    Urgent,
}

#[derive(Default)]
struct State {
    minute: u64,
    in_minute: u32,
    day: u64,
    in_day: u32,
    quiet_day: u32,
    quiet_until: u64,
    sent: u64,
    refused: u64,
}

pub struct RelayBudget {
    caps: Caps,
    st: Mutex<State>,
    backoff: Backoff,
    // seconds `take` counts ahead of the time it is told (skip_to_next_minute)
    ahead: AtomicU64,
}

impl RelayBudget {
    pub fn new(caps: Caps) -> RelayBudget {
        RelayBudget { caps, st: Mutex::new(State::default()), backoff: Backoff::new(), ahead: AtomicU64::new(0) }
    }

    pub fn caps(&self) -> Caps {
        self.caps
    }

    // For tests: this budget's time moved on from `now` to just past the
    // start of the next minute, instead of waiting for it
    #[doc(hidden)]
    pub fn skip_to_next_minute(&self, now: u64) {
        let at = now + self.ahead.load(Ordering::SeqCst);
        self.ahead.fetch_add(61 - at % 60, Ordering::SeqCst);
    }

    // One request's place in the budget at `now`, taken when there is one;
    // else the seconds until there may be
    pub fn take(&self, urgency: Urgency, now: u64) -> Result<(), u64> {
        let now = now + self.ahead.load(Ordering::SeqCst);
        let mut st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(wait) = self.backoff.waiting(now) {
            st.refused += 1;
            return Err(wait);
        }
        let (minute, day) = (now / 60, now / 86_400);
        if st.minute != minute {
            st.minute = minute;
            st.in_minute = 0;
        }
        if st.day != day {
            st.day = day;
            st.in_day = 0;
            st.quiet_day = 0;
        }
        let quiet = now < st.quiet_until;
        if quiet && urgency == Urgency::Background {
            st.refused += 1;
            return Err(st.quiet_until - now);
        }
        let caps = if quiet { QUIET } else { self.caps };
        let used_day = if quiet { st.quiet_day } else { st.in_day };
        let minute_cap = caps.minute.min(self.caps.minute);
        if used_day >= caps.day {
            st.refused += 1;
            return Err((day + 1) * 86_400 - now);
        }
        if st.in_minute >= minute_cap {
            st.refused += 1;
            return Err((minute + 1) * 60 - now);
        }
        st.in_minute += 1;
        if quiet {
            st.quiet_day += 1;
        } else {
            st.in_day += 1;
        }
        st.sent += 1;
        Ok(())
    }

    // the Worker refused (429) or failed (5xx): nothing through the relay
    // for the seconds returned
    pub fn refused(&self, now: u64, retry_after: Option<u64>) -> u64 {
        self.backoff.failed(now, retry_after)
    }

    // the Worker answered: the backoff starts again from nothing
    pub fn answered(&self) {
        self.backoff.ok();
    }

    // What the storage Worker said of the fleet's budget: "quiet <until>"
    // (UTC seconds). Quiet ends only at its time, never on a word without it.
    pub fn heard(&self, header: Option<&str>, now: u64) {
        let Some(until) = header.and_then(parse_quiet) else { return };
        let mut st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        if until > now && until <= now.saturating_add(QUIET_MOST) && until > st.quiet_until {
            st.quiet_until = until;
        }
    }

    pub fn quiet(&self, now: u64) -> bool {
        now < self.st.lock().unwrap_or_else(|e| e.into_inner()).quiet_until
    }

    // requests sent through the relay since this node started, and refused here
    pub fn counts(&self) -> (u64, u64) {
        let st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        (st.sent, st.refused)
    }
}

fn parse_quiet(v: &str) -> Option<u64> {
    let mut parts = v.split_ascii_whitespace();
    (parts.next()? == "quiet").then_some(())?;
    parts.next()?.parse().ok()
}

static GLOBAL: OnceLock<Arc<RelayBudget>> = OnceLock::new();

// This process's budget: a box's caps unless `init` said otherwise first
pub fn global() -> Arc<RelayBudget> {
    GLOBAL.get_or_init(|| Arc::new(RelayBudget::new(BOX))).clone()
}

// A device's app sets its caps at start, before any relay request
pub fn init(caps: Caps) {
    let _ = GLOBAL.set(Arc::new(RelayBudget::new(caps)));
}

// how urgent a store's relay requests are unless said otherwise: a
// device's are what a person waits on (its sync runs as `background`), a
// box's are repair
pub fn default_urgency() -> Urgency {
    if global().caps() == DEVICE {
        Urgency::Urgent
    } else {
        Urgency::Background
    }
}

// whether the fleet is quiet now, by what this process last heard
pub fn quiet_now() -> bool {
    global().quiet(crate::wire::now())
}

// how long to wait between rounds of background work: `every`, or six times
// it (at least half an hour) while the fleet is quiet
pub fn stretch(every: u64, quiet: bool) -> u64 {
    if quiet {
        every.saturating_mul(6).max(30 * 60)
    } else {
        every
    }
}

thread_local! {
    static BACKGROUND: Cell<bool> = const { Cell::new(false) };
}

// `f` run as background work: every relay request it makes counts as
// Background, whatever its store says (a device's sync)
pub fn background<T>(f: impl FnOnce() -> T) -> T {
    let was = BACKGROUND.with(|b| b.replace(true));
    let out = f();
    BACKGROUND.with(|b| b.set(was));
    out
}

// a store's urgency as this thread runs it now
pub fn effective(store: Urgency) -> Urgency {
    if BACKGROUND.with(|b| b.get()) {
        Urgency::Background
    } else {
        store
    }
}

pub fn refusal(wait: u64) -> std::io::Error {
    commonty_storage::boxes::unasked(format!("relay budget: not before {wait} s"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_800_000_000 / 86_400 * 86_400 + 3_600;

    #[test]
    fn a_minute_and_a_day_are_capped() {
        let b = RelayBudget::new(BOX);
        for _ in 0..BOX.minute {
            assert!(b.take(Urgency::Background, T).is_ok());
        }
        assert_eq!(b.take(Urgency::Background, T), Err(60 - T % 60));
        assert_eq!(b.take(Urgency::Urgent, T + 59), Err(1), "urgent counts in the same minute");
        let mut t = T + 60;
        while b.counts().0 < u64::from(BOX.day) {
            for _ in 0..BOX.minute {
                let _ = b.take(Urgency::Background, t);
            }
            t += 60;
            assert!(t < T + 80_000, "never reached the day's cap");
        }
        assert!(b.take(Urgency::Background, t).is_err());
        let (n, _) = b.counts();
        assert_eq!(n, u64::from(BOX.day), "the day's cap is the most sent");
        let wait = b.take(Urgency::Urgent, t).unwrap_err();
        assert_eq!(t + wait, (T / 86_400 + 1) * 86_400, "until midnight UTC");
        assert!(b.take(Urgency::Background, (T / 86_400 + 1) * 86_400).is_ok(), "a new day");
    }

    #[test]
    fn quiet_lets_only_urgent_requests_through_at_the_quiet_caps() {
        let b = RelayBudget::new(DEVICE);
        let until = T + 7_200;
        b.heard(Some(&format!("quiet {until}")), T);
        assert!(b.quiet(T));
        assert_eq!(b.take(Urgency::Background, T), Err(7_200));
        assert!(b.take(Urgency::Urgent, T).is_ok());
        assert!(b.take(Urgency::Urgent, T).is_ok());
        assert!(b.take(Urgency::Urgent, T).is_err(), "QUIET.minute");
        let mut ok = 2;
        for m in 1..100 {
            if b.take(Urgency::Urgent, T + m * 60).is_ok() {
                ok += 1;
            }
        }
        assert_eq!(ok, QUIET.day);
        // over at its time; a word without one, or from far ahead, is not taken
        assert!(!b.quiet(until) && b.take(Urgency::Background, until).is_ok());
        b.heard(Some("quiet"), until);
        b.heard(Some(&format!("quiet {}", until + QUIET_MOST + 60)), until);
        b.heard(Some("normal"), until);
        assert!(!b.quiet(until));
        assert_eq!(background(|| effective(Urgency::Urgent)), Urgency::Background);
        assert_eq!(effective(Urgency::Urgent), Urgency::Urgent);
        assert_eq!(stretch(300, true), 1_800);
        assert_eq!(stretch(300, false), 300);
    }

    #[test]
    fn a_refusal_from_the_worker_stops_everything_and_backs_off() {
        let b = RelayBudget::new(BOX);
        let w1 = b.refused(T, None);
        assert!(w1 >= crate::backoff::BASE);
        assert!(b.take(Urgency::Urgent, T + 1).is_err());
        let w2 = b.refused(T + w1, None);
        assert!(w2 >= 2 * crate::backoff::BASE, "doubled: {w2}");
        assert!(b.refused(T, Some(600)) >= 600, "Retry-After honoured");
        b.answered();
        assert!(b.take(Urgency::Background, T).is_ok());
    }
}
