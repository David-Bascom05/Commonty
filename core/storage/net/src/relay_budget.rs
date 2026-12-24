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
//! A wait for one box alone (its mailbox spent, or not connected) is here
//! too, so every store of that box in the process waits.
//!
//! Counts are in memory unless the budget is `kept` in a file: a process that
//! lasts keeps them itself, while the command line, a new process each time,
//! would otherwise start a fresh budget and ask a box that is off again with
//! every command.

use crate::backoff::{Backoff, CAP};
use crate::wire::Key;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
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
// of a box's, what only the reach book's asks may use: the book is what takes
// a box's traffic off the relay (book_asks.rs says how many it needs)
pub const BOOK: Caps = Caps { minute: 2, day: 40 };
// of a box's day, the most that goes to looking after pieces nobody misses,
// spread over it, so a loss found late finds frames
pub const CHECKS: u32 = 60;
const CHECKS_AT_ONCE: u32 = 8;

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

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct State {
    minute: u64,
    in_minute: u32,
    day: u64,
    in_day: u32,
    in_checks: u32,
    quiet_day: u32,
    quiet_until: u64,
    sent: u64,
    refused: u64,
    // the node's own wait and each box's: failures and until when
    node: (u32, u64),
    boxes: BTreeMap<String, (u32, u64)>,
}

pub struct RelayBudget {
    caps: Caps,
    st: Mutex<State>,
    file: Option<PathBuf>,
}

// more than a fleet's worth of boxes: a longer file is not ours
const MOST_KEPT: u64 = 64 << 10;

// the file locked, so commands running at once count one budget
fn open_locked(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    commonty_storage::boxes::exclusive_file_lock(file)
}

impl RelayBudget {
    pub fn new(caps: Caps) -> RelayBudget {
        RelayBudget { caps, st: Mutex::new(State::default()), file: None }
    }

    /// One whose counts and waits are in `path`, for every process that
    /// names it. A file that cannot be read starts again; one that cannot be
    /// opened leaves this process counting for itself
    pub fn kept(caps: Caps, path: PathBuf) -> RelayBudget {
        RelayBudget { file: Some(path), ..RelayBudget::new(caps) }
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut file) = self.file.as_ref().and_then(|p| open_locked(p).ok()) else {
            return f(&mut st);
        };
        let mut bytes = Vec::new();
        if (&file).take(MOST_KEPT).read_to_end(&mut bytes).is_ok() && !bytes.is_empty() {
            *st = serde_json::from_slice(&bytes).unwrap_or_default();
        }
        let out = f(&mut st);
        if let Ok(bytes) = serde_json::to_vec(&*st) {
            let _ = file.rewind().and_then(|_| file.set_len(0)).and_then(|_| file.write_all(&bytes));
        }
        out
    }

    /// Seconds the box `key` is still left alone through the relay, if any
    pub fn box_waiting(&self, key: &Key, now: u64) -> Option<u64> {
        let key = crate::wire::hex(key);
        self.with(|st| st.boxes.get(&key).and_then(|&(f, u)| Backoff::kept(f, u).waiting(now)))
    }

    /// The relay refused or failed for this box alone: the seconds it waits
    pub fn box_failed(&self, key: &Key, now: u64, retry_after: Option<u64>) -> u64 {
        let key = crate::wire::hex(key);
        self.with(|st| {
            // waits long over are forgotten, so the file stays small
            st.boxes.retain(|_, &mut (_, until)| until.saturating_add(CAP) > now);
            let (fails, until) = st.boxes.get(&key).copied().unwrap_or_default();
            let b = Backoff::kept(fails, until);
            let wait = b.failed(now, retry_after);
            st.boxes.insert(key, b.to_keep());
            wait
        })
    }

    pub fn box_ok(&self, key: &Key) {
        let key = crate::wire::hex(key);
        self.with(|st| {
            st.boxes.remove(&key);
        });
    }

    pub fn caps(&self) -> Caps {
        self.caps
    }

    // One request's place in the budget at `now`, taken when there is one;
    // else the seconds until there may be
    pub fn take(&self, urgency: Urgency, now: u64) -> Result<(), u64> {
        self.with(|st| self.taken(st, urgency, now))
    }

    fn taken(&self, st: &mut State, urgency: Urgency, now: u64) -> Result<(), u64> {
        if let Some(wait) = Backoff::kept(st.node.0, st.node.1).waiting(now) {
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
            st.in_checks = 0;
            st.quiet_day = 0;
        }
        let quiet = now < st.quiet_until;
        if quiet && urgency == Urgency::Background {
            st.refused += 1;
            return Err(st.quiet_until - now);
        }
        let work = WORK.with(|w| w.get());
        if urgency == Urgency::Background && work == Work::NoRelay {
            return Err(60 - now % 60);
        }
        let mut caps = if quiet { QUIET } else { self.caps };
        if urgency == Urgency::Background {
            let kept = self.reserved();
            caps = Caps { minute: caps.minute - kept.minute, day: caps.day - kept.day };
            if work == Work::Check && st.in_checks >= checks_by(now) {
                st.refused += 1;
                return Err(86_400 / u64::from(CHECKS));
            }
        }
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
            st.in_checks += (work == Work::Check) as u32;
        }
        st.sent += 1;
        SENT.with(|n| n.set(n.get() + 1));
        Ok(())
    }

    // what of a box's caps background work leaves alone
    fn reserved(&self) -> Caps {
        if self.caps == BOX { BOOK } else { Caps { minute: 0, day: 0 } }
    }

    // the frames background work still has today
    pub fn left(&self, now: u64) -> u32 {
        self.with(|st| {
            if now < st.quiet_until || Backoff::kept(st.node.0, st.node.1).waiting(now).is_some() {
                return 0;
            }
            let used = if st.day == now / 86_400 { st.in_day } else { 0 };
            (self.caps.day - self.reserved().day).saturating_sub(used)
        })
    }

    // whether the day's share of checks has room for one more stripe
    pub fn may_check(&self, now: u64) -> bool {
        let used = self.with(|st| if st.day == now / 86_400 { st.in_checks } else { 0 });
        used + CHECKS_AT_ONCE / 2 <= checks_by(now)
    }

    // the Worker refused (429) or failed (5xx): nothing through the relay
    // for the seconds returned
    pub fn refused(&self, now: u64, retry_after: Option<u64>) -> u64 {
        self.with(|st| {
            let b = Backoff::kept(st.node.0, st.node.1);
            let wait = b.failed(now, retry_after);
            st.node = b.to_keep();
            wait
        })
    }

    // the Worker answered: the backoff starts again from nothing
    pub fn answered(&self) {
        self.with(|st| st.node = Default::default());
    }

    // What the storage Worker said of the fleet's budget: "quiet <until>"
    // (UTC seconds). Quiet ends only at its time, never on a word without it.
    pub fn heard(&self, header: Option<&str>, now: u64) {
        let Some(until) = header.and_then(parse_quiet) else { return };
        self.with(|st| {
            if until > now && until <= now.saturating_add(QUIET_MOST) && until > st.quiet_until {
                st.quiet_until = until;
            }
        })
    }

    pub fn quiet(&self, now: u64) -> bool {
        now < self.with(|st| st.quiet_until)
    }

    // requests sent through the relay since this node started, and refused here
    pub fn counts(&self) -> (u64, u64) {
        self.with(|st| (st.sent, st.refused))
    }
}

// the checks a day may have made by `now`
fn checks_by(now: u64) -> u32 {
    (u64::from(CHECKS) * (now % 86_400) / 86_400) as u32 + CHECKS_AT_ONCE
}

/// What this thread's background frames are for (repair::Frames)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Any,
    // boxes reached some other way only: no frame is asked for
    NoRelay,
    // looking after pieces nobody misses
    Check,
    // a rebuild: a minute's cap is waited out, until the time given (wire::now)
    Rebuild(u64),
}

thread_local! {
    static WORK: Cell<Work> = const { Cell::new(Work::Any) };
    static SENT: Cell<u64> = const { Cell::new(0) };
}

/// Frames this thread sent: the budget is shared with the reach book and
/// other owners' work, which say nothing of the stripe a round looks at
pub fn sent_here() -> u64 {
    SENT.with(|n| n.get())
}

pub fn set_work(work: Work) {
    WORK.with(|w| w.set(work));
}

/// `f` with this thread's frames for `work`
pub fn working<T>(work: Work, f: impl FnOnce() -> T) -> T {
    let was = WORK.with(|w| w.replace(work));
    let out = f();
    set_work(was);
    out
}

// a rebuild's frame refused for `wait` seconds: whether it is worth waiting
// (the minute's cap, never the day's), and waited
pub fn wait_out(wait: u64) -> bool {
    let Work::Rebuild(until) = WORK.with(|w| w.get()) else { return false };
    if wait > 60 || crate::wire::now() + wait > until {
        return false;
    }
    crate::wire::pause(wait);
    true
}

fn parse_quiet(v: &str) -> Option<u64> {
    let mut parts = v.split_ascii_whitespace();
    (parts.next()? == "quiet").then_some(())?;
    parts.next()?.parse().ok()
}

static GLOBAL: OnceLock<Arc<RelayBudget>> = OnceLock::new();

static PLAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A relay over plain http is a stand-in of ours, a test's or a local Worker,
/// which bills nobody and is not counted; from here on in this process it is
/// (BoxConfig::relay_counted, a test of what a box sends in life)
pub fn count_stand_ins() {
    PLAIN.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether requests to the relay at `url` count
pub fn counted(url: &str) -> bool {
    url.starts_with("https://") || PLAIN.load(std::sync::atomic::Ordering::Relaxed)
}

// This process's budget: a box's caps unless `init` said otherwise first
pub fn global() -> Arc<RelayBudget> {
    GLOBAL.get_or_init(|| Arc::new(RelayBudget::new(BOX))).clone()
}

// The command line's: a box's caps, counted in `path` across its runs
pub fn init_kept(path: PathBuf) {
    let _ = GLOBAL.set(Arc::new(RelayBudget::kept(BOX, path)));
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
        for _ in 0..BOX.minute - BOOK.minute {
            assert!(b.take(Urgency::Background, T).is_ok());
        }
        assert_eq!(b.take(Urgency::Background, T), Err(60 - T % 60));
        for _ in 0..BOOK.minute {
            assert!(b.take(Urgency::Urgent, T).is_ok(), "the book's own frames");
        }
        assert_eq!(b.take(Urgency::Urgent, T + 59), Err(1), "urgent counts in the same minute");
        let mut t = T + 60;
        for _ in 0..BOX.day {
            for _ in 0..BOX.minute {
                let _ = b.take(Urgency::Background, t);
            }
            t += 60;
        }
        assert_eq!(b.counts().0, u64::from(BOX.day - BOOK.day), "background leaves the book its frames");
        assert_eq!(b.left(t), 0);
        for _ in 0..BOX.day {
            let _ = b.take(Urgency::Urgent, t);
            t += 60;
        }
        assert!(b.take(Urgency::Background, t).is_err());
        let (n, _) = b.counts();
        assert_eq!(n, u64::from(BOX.day), "the day's cap is the most sent");
        let wait = b.take(Urgency::Urgent, t).unwrap_err();
        assert_eq!(t + wait, (T / 86_400 + 1) * 86_400, "until midnight UTC");
        assert!(b.take(Urgency::Background, (T / 86_400 + 1) * 86_400).is_ok(), "a new day");
    }

    #[test]
    fn checks_are_spread_over_the_day_and_leave_rebuilds_their_frames() {
        let b = RelayBudget::new(BOX);
        let day = T / 86_400 * 86_400;
        let check = |t| working(Work::Check, || b.take(Urgency::Background, t).is_ok());
        let mut by_hour = [0; 24];
        for m in 0..24 * 60 {
            by_hour[m as usize / 60] += (0..5).filter(|_| check(day + m * 60)).count();
        }
        let sent: usize = by_hour.iter().sum();
        assert!(sent as u32 <= CHECKS + CHECKS_AT_ONCE && sent as u32 >= CHECKS, "{by_hour:?}");
        assert!(by_hour[1..].iter().all(|n| (2..=3).contains(n)), "{by_hour:?}");
        assert_eq!(b.left(day + 86_399) as usize, (BOX.day - BOOK.day) as usize - sent);
        assert!(working(Work::NoRelay, || b.take(Urgency::Background, day + 86_400)).is_err());
        assert!(b.take(Urgency::Background, day + 86_400).is_ok(), "and nothing counted for it");
        assert!(!wait_out(1), "only a rebuild waits");
    }

    #[test]
    fn a_thread_counts_its_own_frames_alone() {
        let b = std::sync::Arc::new(RelayBudget::new(BOX));
        let (before, other) = (sent_here(), b.clone());
        std::thread::spawn(move || assert!(other.take(Urgency::Urgent, T).is_ok())).join().unwrap();
        assert_eq!((b.counts().0, sent_here()), (1, before));
        assert!(b.take(Urgency::Background, T).is_ok());
        assert_eq!(sent_here(), before + 1);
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

#[cfg(test)]
mod kept_tests {
    use super::*;

    // The command line is a new process each time: its counts and its waits
    // are the last one's
    #[test]
    fn a_kept_budget_goes_on_where_the_last_run_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("relay-budget.json");
        let run = || RelayBudget::kept(Caps { minute: 3, day: 5 }, path.clone());
        let now = 1_000_000 * 60;
        for _ in 0..3 {
            assert!(run().take(Urgency::Urgent, now).is_ok());
        }
        assert!(run().take(Urgency::Urgent, now).is_err(), "the minute's cap, across runs");
        for i in 0..2 {
            assert!(run().take(Urgency::Urgent, now + 60 + i).is_ok());
        }
        assert!(run().take(Urgency::Urgent, now + 120).is_err(), "the day's cap, across runs");

        let off = [7; 32];
        let first = run().box_failed(&off, now, None);
        assert!(run().box_waiting(&off, now).is_some(), "a box that is off stays left alone");
        assert!(run().box_failed(&off, now + first, None) > first, "and longer each time");
        assert!(run().box_waiting(&[8; 32], now).is_none(), "another box is not");
        run().box_ok(&off);
        assert!(run().box_waiting(&off, now).is_none());

        std::fs::write(&path, b"not ours").unwrap();
        assert!(run().take(Urgency::Urgent, now + 180).is_ok(), "a damaged file starts again");
    }
}
