//! Members an admin removed (docs/design/storage.md, Removing a member). A
//! box reads the users Worker's whole log and checks it as every client does
//! (commonty-accounts-worker's `check_log`: the chain, every signature, every
//! rule), and takes as removed the storage owner key (root) of each account
//! the log says an admin removed, never the Worker's word. From then on it
//! serves that owner nothing; after the grace period, counted on its own
//! clock from when it first saw the removal, it erases the owner's space.
//! What it has seen is kept on disk and only grows: the log never takes a
//! removal back, and a log that drops one fails its check.
use crate::wire::{hex, unhex32, Key};
use commonty_accounts_core::policy::{self, Purpose};
use commonty_accounts_worker::removed::{removed_roots, roots_by_storage};
use commonty_accounts_worker::service::{check_more, State, PAGE};
use commonty_accounts_worker::wire::Record;
#[cfg(test)]
use commonty_storage::boxes::owner_prefix;
use commonty_storage::kept;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};
use std::time::Duration;

// a removed member's pieces stay this long before they go: as long as a
// closed account's (docs/design/accounts.md, Closing an account)
pub const GRACE: u64 = 30 * 24 * 60 * 60;
pub const FILE: &str = "removed.json";
// the roots a box knows (`RootGate::kept_in`), beside the older releases' lists
const ROOTS_KEPT: &str = "roots-kept";
/// seconds a fetch of the users log stands (docs/internal/cloudflare-budget.md)
pub const LOG_EVERY: u64 = 300;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    // when this box first saw the removal, on its own clock
    pub at: u64,
    // its space here is gone
    #[serde(default)]
    pub erased: bool,
}

// The owners this box has seen removed, kept in the piece store's root
// (never served: no request reaches outside an owner's space but joins).
pub struct Removed {
    path: Option<PathBuf>,
    pub grace: u64,
    seen: RwLock<BTreeMap<Key, Seen>>,
}

impl Removed {
    // nobody removed, kept nowhere: a box with no users service
    pub fn none() -> Removed {
        Removed {
            path: None,
            grace: GRACE,
            seen: RwLock::new(BTreeMap::new()),
        }
    }

    pub fn load(data: &Path, grace: u64) -> io::Result<Removed> {
        let path = data.join(FILE);
        let seen = match fs::read(&path) {
            Ok(b) => {
                let m: BTreeMap<String, Seen> = serde_json::from_slice(&b)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))?;
                m.into_iter()
                    .map(|(k, v)| {
                        unhex32(&k)
                            .map(|k| (k, v))
                            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not an owner key"))
                    })
                    .collect::<io::Result<_>>()?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        Ok(Removed {
            path: Some(path),
            grace,
            seen: RwLock::new(seen),
        })
    }

    pub fn has(&self, owner: &Key) -> bool {
        self.seen.read().unwrap_or_else(|e| e.into_inner()).contains_key(owner)
    }

    pub fn all(&self) -> BTreeMap<Key, Seen> {
        self.seen.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn save(&self, seen: &BTreeMap<Key, Seen>) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let m: BTreeMap<String, Seen> = seen.iter().map(|(k, v)| (hex(k), *v)).collect();
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec(&m).map_err(io::Error::other)?)?;
        fs::File::open(&tmp)?.sync_all()?;
        fs::rename(&tmp, path)
    }

    // the removed roots the checked log names: the new ones are noted at
    // `now`, never forgotten (every member is one a box may serve)
    pub fn note(&self, roots: &[Key], now: u64) -> io::Result<Vec<Key>> {
        let mut seen = self.seen.write().unwrap_or_else(|e| e.into_inner());
        let new: Vec<Key> = roots
            .iter()
            .filter(|r| !seen.contains_key(*r))
            .copied()
            .collect();
        if new.is_empty() {
            return Ok(new);
        }
        let mut next = seen.clone();
        for r in &new {
            next.insert(*r, Seen { at: now, erased: false });
        }
        self.save(&next)?;
        *seen = next;
        Ok(new)
    }

    // the removed owners whose grace has passed and whose space is still here
    pub fn due(&self, now: u64) -> Vec<Key> {
        self.seen
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, s)| !s.erased && now >= s.at.saturating_add(self.grace))
            .map(|(k, _)| *k)
            .collect()
    }

    // Legacy erasure entry point. A passed grace only makes the request due;
    // it cannot authorize physical deletion without retention expiry evidence.
    // Currently due requests fail closed and no bytes are freed.
    pub fn erase(&self, data: &Path, owner: &Key, now: u64) -> io::Result<u64> {
        let s = self.seen.read().unwrap_or_else(|e| e.into_inner()).get(owner).copied();
        match s {
            Some(s) if !s.erased && now >= s.at.saturating_add(self.grace) => {}
            _ => return Ok(0),
        }
        self.erase_space(data, owner)
    }

    pub fn erase_decision(&self, data: &Path, decision: &PurgeDecision) -> io::Result<u64> {
        self.note(&[decision.storage], 0)?;
        if self.seen.read().unwrap_or_else(|e| e.into_inner()).get(&decision.storage).is_some_and(|s| s.erased) {
            return Ok(0);
        }
        self.erase_space(data, &decision.storage)
    }

    fn erase_space(&self, _data: &Path, _owner: &Key) -> io::Result<u64> {
        // An account removal or elapsed local grace is not evidence that every
        // recovery dependency has completed the mandatory retention period.
        // Until the independently verified expiry protocol is implemented,
        // retain the files and report blocked reclamation, never bytes freed.
        Err(io::Error::new(io::ErrorKind::PermissionDenied,
            "retention blocks account erasure: no verified retirement/expiry evidence"))
    }
}

// The users Worker's log, as a box reads it: fetched from where the last
// fetch ended, checked whole against the fleet's key and admin keys
// (fleet.json's usersOwner and adminKeys), never taken on the Worker's word.
pub struct UsersLog {
    base: String,
    owner: Key,
    admins: Vec<String>,
    // the log checked so far: its state, its head and how many records
    known: Mutex<(State, [u8; 32], u64)>,
    // when the log was last read to its end
    read_at: Mutex<Option<u64>>,
    // when it was last fetched, and how long a fetch stands
    fetched: Mutex<Option<std::time::Instant>>,
    every: Duration,
    early: Mutex<Early>,
    early_floor: Duration,
    // the next fetch asks past the Worker's kept answers
    fresh: std::sync::atomic::AtomicBool,
    agent: ureq::Agent,
    // after a failed read, nothing is asked until the wait is out: every
    // request's check, the roots, removals and purges all come here
    backoff: crate::backoff::Backoff,
    clock: fn() -> u64,
    // the box's own copy of the log (the network keeper's, which the feed
    // keeps up to the newest head the Worker signed): read while the Worker
    // cannot be, so chains, roots and removals still go by a checked log
    copy: std::sync::OnceLock<std::sync::Arc<dyn commonty_accounts_worker::service::LogCopy>>,
    // the time of the newest signed head taken from the copy
    copy_at: Mutex<Option<u64>>,
}

// where the log a box goes by was read: the Worker, or its own copy (the
// time of the newest signed head read from it, and whether it moved the log on)
enum From {
    Worker,
    Copy { at: u64, moved: bool },
}

// A name the log does not hold yet (a member who just signed up) reads it
// sooner than `every`. Anyone can send a box a name it does not know, so such
// reads are few: none within EARLY_FLOOR of the last read, EARLY_BURST saved
// up, then one each EARLY_REFILL
const EARLY_FLOOR: Duration = Duration::from_secs(5);
const EARLY_BURST: u32 = 6;
const EARLY_REFILL: Duration = Duration::from_secs(60);

struct Early {
    left: u32,
    refilled: std::time::Instant,
}

// how old the boxes' copy may be for taking chains at the roots it holds
pub const ROOTS_FROM_COPY: u64 = 24 * 60 * 60;

// why a read of the log failed, and the Retry-After the Worker gave
pub type Failed = (String, Option<u64>);

// Constructed only from a signature-checked accepted terminal log action.
// There is deliberately no constructor from a local clock or removed list.
pub struct PurgeDecision { storage: Key }

impl UsersLog {
    pub fn new(base: &str, owner: Key, admins: Vec<String>) -> UsersLog {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        UsersLog {
            base: base.trim_end_matches('/').to_string(),
            owner,
            admins,
            known: Mutex::new((State::new(owner), [0; 32], 0)),
            read_at: Mutex::new(None),
            fetched: Mutex::new(None),
            every: Duration::from_secs(LOG_EVERY),
            early: Mutex::new(Early { left: EARLY_BURST, refilled: std::time::Instant::now() }),
            early_floor: EARLY_FLOOR,
            fresh: Default::default(),
            agent,
            backoff: crate::backoff::Backoff::new(),
            clock: crate::wire::now,
            copy: std::sync::OnceLock::new(),
            copy_at: Mutex::new(None),
        }
    }

    /// The seconds a wait after a failure is measured in (tests)
    pub fn clock(mut self, clock: fn() -> u64) -> UsersLog {
        self.clock = clock;
        self
    }

    /// The box's own copy of the log, read while the Worker cannot be (set
    /// once, when the box's keeper is up)
    pub fn set_copy(&self, c: std::sync::Arc<dyn commonty_accounts_worker::service::LogCopy>) {
        let _ = self.copy.set(c);
    }

    // The copy's records past what is checked here, checked on. The copy
    // only ever moves the log forward, never stands in for a read of the
    // Worker: none is read once it holds proof of a fork. Returns the time
    // of the newest signed head it was read up to (its records' own age,
    // which callers hold to their limits), or None when it cannot be read.
    fn read_copy(&self, known: &mut (State, [u8; 32], u64)) -> Option<u64> {
        let c = self.copy.get()?;
        if c.forked() {
            return None;
        }
        let (new, head) = c.log_after(known.2)?;
        if head.count > known.2 {
            let (mut st, mut h, n) = known.clone();
            let end = head.count - n;
            if (new.len() as u64) < end
                || !new.get(end as usize - 1).is_some_and(|r| r.hash == head.hash && r.at == head.at)
                || check_more(self.owner, &self.admins, &mut st, &mut h, n, &new[..end as usize]).is_err()
            {
                return None;
            }
            *known = (st, h, head.count);
            *self.copy_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(head.at);
        }
        // at or behind what is held: as old as the newest head taken from it
        *self.copy_at.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Seconds a fetch of the log stands before the next asks again
    pub fn every(mut self, seconds: u64) -> UsersLog {
        self.every = Duration::from_secs(seconds);
        self
    }

    /// How soon after a read a name not known may ask again (tests)
    pub fn early_floor(mut self, floor: Duration) -> UsersLog {
        self.early_floor = floor;
        self
    }

    // The next read goes to the Worker, within the bounds above. Never waits:
    // a read under way is new enough
    fn read_sooner(&self) {
        let Ok(mut fetched) = self.fetched.try_lock() else { return };
        if !fetched.is_some_and(|t| t.elapsed() >= self.early_floor) {
            return;
        }
        let mut early = self.early.lock().unwrap_or_else(|e| e.into_inner());
        let gained = (early.refilled.elapsed().as_nanos() / EARLY_REFILL.as_nanos()) as u32;
        if gained > 0 {
            early.left = early.left.saturating_add(gained).min(EARLY_BURST);
            early.refilled = std::time::Instant::now();
        }
        if early.left > 0 {
            early.left -= 1;
            *fetched = None;
            self.fresh.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    // a page, or why not and the Retry-After given
    fn page(&self, from: usize) -> Result<(Vec<Record>, u64), Failed> {
        let mut url = format!("{}/v1/log?from={from}&limit={PAGE}", self.base);
        if self.fresh.swap(false, std::sync::atomic::Ordering::AcqRel) {
            url.push_str("&fresh=1");
        }
        let mut r = self.agent.get(&url).call().map_err(|e| (format!("the users service: {e}"), None))?;
        let status = r.status().as_u16();
        let after = crate::backoff::retry_after(&r);
        let body = r
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_vec()
            .map_err(|e| (format!("the users service's log: {e}"), None))?;
        if status != 200 {
            return Err((format!("the users service answered {status}"), after));
        }
        let v: serde_json::Value =
            serde_json::from_slice(&body).map_err(|_| ("the users service's log is not JSON".to_string(), None))?;
        let page: Vec<Record> = serde_json::from_value(v["entries"].clone())
            .map_err(|_| ("the users service's log is not a log".to_string(), None))?;
        Ok((page, v["count"].as_u64().unwrap_or(0)))
    }

    // the roots of every removed account, from the whole log checked
    pub fn removed(&self) -> Result<Vec<Key>, String> {
        self.checked().map(|st| removed_roots(&st))
    }

    /// Every account not removed, from the checked log: (account, storage
    /// name), what a box needs to take each member's mail into their space
    pub fn members(&self) -> Result<Vec<(Key, Key)>, String> {
        self.checked().map(|st| {
            st.signin
                .accounts
                .iter()
                .filter(|a| !commonty_accounts_core::log::is_removed(&st.names, &a.account))
                .map(|a| (a.account, a.storage))
                .collect()
        })
    }

    // the whole log, fetched from where the last fetch ended and checked on
    // from the state kept: each record is checked once
    fn checked(&self) -> Result<State, String> {
        self.checked_state()
    }

    pub fn checked_state(&self) -> Result<State, String> {
        self.read().and_then(|(st, from)| match from {
            From::Worker => Ok(st),
            // the copy, only when it brought the log on
            From::Copy { moved: true, .. } => Ok(st),
            From::Copy { .. } => Err("the users service cannot be read, and the boxes' copy has nothing newer".into()),
        })
    }

    // the log, and where it was last read from
    fn read(&self) -> Result<(State, From), String> {
        let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        let mut fetched = self.fetched.lock().unwrap_or_else(|e| e.into_inner());
        if fetched.is_some_and(|t| t.elapsed() < self.every) {
            return Ok((known.0.clone(), From::Worker));
        }
        let now = (self.clock)();
        let copy = |known: &mut (State, [u8; 32], u64), e: String| {
            let n = known.2;
            match self.read_copy(known) {
                Some(at) => Ok((known.0.clone(), From::Copy { at, moved: known.2 > n })),
                None => Err(e),
            }
        };
        if let Some(left) = self.backoff.waiting(now) {
            return copy(&mut known, format!("the users service failed: asked again in {left} s"));
        }
        match self.fetch_on(&mut known) {
            Ok(st) => {
                self.backoff.ok();
                *fetched = Some(std::time::Instant::now());
                Ok((st, From::Worker))
            }
            Err((e, after)) => {
                let wait = self.backoff.failed(now, after);
                // the Worker out of reach: the box's own checked copy
                copy(&mut known, format!("{e} (asked again in {wait} s)"))
            }
        }
    }

    /// The roots by storage name, for taking chains (RootSource): from the
    /// Worker, or with it out of reach from the box's copy while the newest
    /// head the copy was read up to is at most a day old (a root moves only
    /// through the Worker, so none moved meanwhile that the copy lacks)
    fn roots_now(&self) -> Result<BTreeMap<Key, Key>, String> {
        let (st, from) = self.read()?;
        if let From::Copy { at, .. } = from {
            if (self.clock)().saturating_sub(at) > ROOTS_FROM_COPY {
                return Err("the users service cannot be read, and the boxes' copy is more than a day old".into());
            }
        }
        Ok(roots_by_storage(&st))
    }

    /// Accounts their owners closed, from the whole log checked: each one's
    /// space, its close's place in the log and whether it expired (closed.rs)
    pub fn closures(&self) -> Result<Vec<crate::closed::Closed>, String> {
        use commonty_accounts_worker::closing::Status;
        let st = self.checked_state()?;
        Ok(st.closing.iter().filter_map(|c| {
            let (index, expired) = match c.status {
                Status::Open => return None,
                Status::Closed { index, .. } => (index, false),
                Status::Expired { index, .. } => (index, true),
            };
            let i = commonty_accounts_core::signin::find(&st.signin, &c.account)?;
            Some(crate::closed::Closed { storage: st.signin.accounts[i].storage, index, expired })
        }).collect())
    }

    pub fn purges(&self) -> Result<Vec<PurgeDecision>, String> {
        let st = self.checked_state()?;
        Ok(st.signin.accounts.iter().filter_map(|w| {
            match policy::current(&st.policies, &w.account).status {
                policy::Status::Purged { .. } => Some(PurgeDecision { storage: w.storage }),
                _ => None,
            }
        }).collect())
    }

    /// A ban, from the signed log this box checks itself. With the users
    /// Worker out of reach the log last read holds: for an upload or a change
    /// if it was read in the last five minutes, for reading if in the last
    /// day. Keeping and repairing an account's own chain is always open.
    pub fn allows(&self, storage: &Key, purpose: Purpose, now: u64) -> Result<bool, String> {
        if purpose == Purpose::CredentialMaintenance {
            return Ok(true);
        }
        let limit = if purpose == Purpose::ReadExisting { 86400 } else { 300 };
        let st = match self.read() {
            Ok((st, From::Worker)) => {
                *self.read_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
                st
            }
            // the copy, or the log last read: never fresher than the newest
            // head it holds or the last read of the Worker, whichever is newer
            other => {
                let copied = match &other {
                    Ok((_, From::Copy { at, .. })) => Some(*at),
                    _ => None,
                };
                let read = *self.read_at.lock().unwrap_or_else(|e| e.into_inner());
                let at = read.max(copied).ok_or_else(|| other.as_ref().err().cloned().unwrap_or_default())?;
                if now.saturating_sub(at) > limit {
                    return Err(match other {
                        Err(e) => e,
                        Ok(_) => "the users service cannot be read, and the boxes' copy is too old for this".into(),
                    });
                }
                match other {
                    Ok((st, _)) => st,
                    Err(_) => self.known.lock().unwrap_or_else(|e| e.into_inner()).0.clone(),
                }
            }
        };
        // The caller's existing membership gate separately handles legacy
        // sealed owners absent from the users log; no new membership here.
        Ok(st.signin.accounts.iter().find(|w| &w.storage == storage)
            .is_none_or(|w| st.access(&w.account, purpose, now)))
    }

    fn fetch_on(&self, known: &mut (State, [u8; 32], u64)) -> Result<State, Failed> {
        let (mut st, mut head, mut n) = known.clone();
        loop {
            let (page, count) = self.page(n as usize)?;
            // an answer older than one already checked (the Worker keeps
            // answers a little while, per isolate): what is known stands;
            // nothing that was checked is ever taken back
            if count < n {
                return Ok(known.0.clone());
            }
            let got = page.len() as u64;
            check_more(self.owner, &self.admins, &mut st, &mut head, n, &page)
                .map_err(|f| (format!("the users service's log does not check out: {}", f.message()), None))?;
            n += got;
            if got == 0 || n >= count {
                break;
            }
        }
        *known = (st.clone(), head, n);
        Ok(st)
    }
}

// Where a box learns each account's root in force, by storage name.
pub trait RootSource: Send + Sync {
    fn roots(&self) -> Result<BTreeMap<Key, Key>, String>;
    fn allows(&self, _storage: &Key, _purpose: Purpose, _now: u64) -> Result<bool, String> {
        Err("this root source cannot verify operation policy".into())
    }
    /// A name not known was asked about: read again sooner, if the source may
    fn sooner(&self) {}
}

impl RootSource for UsersLog {
    fn sooner(&self) {
        self.read_sooner()
    }
    fn allows(&self, storage: &Key, purpose: Purpose, now: u64) -> Result<bool, String> {
        UsersLog::allows(self, storage, purpose, now)
    }
    // waits for a fetch the removal pass has under way rather than failing:
    // a busy log is not an unreadable one (the gate reads one at a time, and
    // other requests meanwhile go by the last table)
    fn roots(&self) -> Result<BTreeMap<Key, Key>, String> {
        self.roots_now()
    }
}

impl RootSource for std::sync::Arc<UsersLog> {
    fn allows(&self, storage: &Key, purpose: Purpose, now: u64) -> Result<bool, String> {
        self.as_ref().allows(storage, purpose, now)
    }
    fn roots(&self) -> Result<BTreeMap<Key, Key>, String> {
        self.as_ref().roots()
    }
}

// The users log's word on roots (docs/design/storage.md, Replacing the
// recovery key): a box takes a chain only when its root in force is the root
// the checked log holds for that storage name. An answer is used for `every`
// seconds, then the log is fetched again (so a mismatch waits at most that
// long); a log that cannot be read takes no new chain, and the chain held
// stays.
// how soon a mismatch, or a log that could not be read, asks the log again
pub const RETRY: u64 = 2;

// What the users log says of a chain's root
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootSays {
    // the log's root for the account
    Holds,
    // another root
    Not,
    // the account is not in the log (a box's owner set up without the users
    // service): only its first root is taken, no hand-over
    Absent,
    // the log cannot be read now: no new chain
    Unread,
}

// Both lists as they are kept (`RootGate::kept_in`): for each root one byte,
// 1 for one held and 0 for one gone, the storage name, then the root
fn listed(g: &Gate) -> Vec<u8> {
    let rows = |set: &std::collections::BTreeSet<(Key, Key)>, held: u8| set.iter().flat_map(|(s, r)| [&[held][..], s, r].concat()).collect::<Vec<u8>>();
    [rows(&g.gone, 0), rows(&g.held, 1)].concat()
}

// (held, storage name, root) of each row; none if any part does not read
fn rows(bytes: &[u8]) -> Option<Vec<(bool, Key, Key)>> {
    let row = |r: &[u8]| Some((matches!(r[0], 0 | 1).then_some(r[0] == 1)?, r[1..33].try_into().ok()?, r[33..].try_into().ok()?));
    (bytes.len() % 65 == 0).then(|| bytes.chunks_exact(65).map(row).collect::<Option<Vec<_>>>())?
}

struct Gate {
    // when the roots were read, and them
    at: u64,
    roots: Option<BTreeMap<Key, Key>>,
    // when a read last failed
    failed: Option<u64>,
    // roots the log held, and those it then moved on from: a root it moved
    // on from never comes back (a root it never held may come later)
    held: std::collections::BTreeSet<(Key, Key)>,
    gone: std::collections::BTreeSet<(Key, Key)>,
    // when membership was first asked of this gate: the roots held count for
    // members only until PROVISIONAL after it, while no read has come
    since: Option<u64>,
    // what the disk keeps of `held` and `gone` is not taken in yet: it could
    // not be read. Until the log is read nobody's word is taken
    owed: bool,
    // `held` and `gone` here are not on the disk yet
    unkept: bool,
}

// how long after a start the roots held on disk stand for members while the
// log cannot be read: past it, nobody is served until a read comes
pub const PROVISIONAL: u64 = 10 * 60;

pub struct RootGate {
    source: Box<dyn RootSource>,
    every: u64,
    gate: Mutex<Gate>,
    reading: std::sync::atomic::AtomicBool,
    // where the roots the log moved on from are kept across restarts
    file: Option<std::path::PathBuf>,
}

impl RootGate {
    // New effects need current policy, not the provisional root cache. An
    // unreadable policy fails closed; credential and export privileges are
    // decided by the same checked account state as writes.
    pub fn allows(&self, storage: &Key, purpose: Purpose, now: u64) -> bool {
        // keeping an account's own chain is open in every standing, and
        // needs no policy (the chain is checked at its root as ever)
        purpose == Purpose::CredentialMaintenance || self.source.allows(storage, purpose, now).unwrap_or(false)
    }
    pub fn new(source: Box<dyn RootSource>, every: u64) -> RootGate {
        RootGate {
            source,
            every,
            gate: Mutex::new(Gate {
                at: 0,
                roots: None,
                failed: None,
                held: std::collections::BTreeSet::new(),
                gone: std::collections::BTreeSet::new(),
                since: None,
                owed: false,
                unkept: false,
            }),
            reading: std::sync::atomic::AtomicBool::new(false),
            file: None,
        }
    }

    // the roots the log held and those it moved on from, kept beside `file`
    // and read back at start, as the storage Worker keeps roots-held and
    // roots-gone. Lists that do not read are not empty ones: until the log is
    // read, no root is taken (`owed`).
    //
    // `file` and `file`.held are the lists of releases up to 0.46, 64 bytes a
    // root and no hash. This one keeps its own (`roots-kept`, twice, with a
    // hash) and writes theirs too, so a box that goes back a release finds
    // what is known now. What that release then adds is found here on coming
    // forward: anything in its lists that is not in ours owes a read of the
    // log, as a box's first start on this release does
    pub fn kept_in(mut self, file: std::path::PathBuf) -> RootGate {
        self.file = Some(file);
        {
            let mut g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = self.take_kept(&mut g) {
                g.owed = true;
                eprintln!("roots: {e}: no root is taken until the users log is read");
            }
        }
        self
    }

    // what the disk keeps, taken in. An error, and all that did read taken in
    // still, when that may not be all this box knew
    fn take_kept(&self, g: &mut Gate) -> io::Result<()> {
        let Some(f) = &self.file else { return Ok(()) };
        let ours = kept::read_twice(&f.with_file_name(ROOTS_KEPT), rows);
        for (held, s, r) in ours.as_ref().ok().and_then(|o| o.as_ref()).into_iter().flatten() {
            if *held { g.held.insert((*s, *r)) } else { g.gone.insert((*s, *r)) };
        }
        let mut more = false;
        for held in [false, true] {
            let path = if held { f.with_extension("held") } else { f.clone() };
            let bytes = kept::read(&path)?.unwrap_or_default();
            more |= bytes.len() % 64 != 0;
            for p in bytes.chunks_exact(64) {
                let pair = (Key::try_from(&p[..32]).unwrap_or_default(), Key::try_from(&p[32..]).unwrap_or_default());
                more |= if held { g.held.insert(pair) } else { g.gone.insert(pair) };
            }
        }
        ours?;
        if more {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the kept roots are another release's"));
        }
        Ok(())
    }

    // both lists on the disk, once the log was read: over what was there,
    // taken in first, or set aside where it is damaged
    fn keep(&self, g: &mut Gate) {
        let Some(f) = &self.file else { return };
        let ours = f.with_file_name(ROOTS_KEPT);
        let mut go = || -> io::Result<()> {
            if g.owed {
                match self.take_kept(g) {
                    Err(e) if e.kind() == io::ErrorKind::InvalidData => kept::give_up_damaged(&ours, rows)?,
                    other => other?,
                }
            }
            kept::write_twice(&ours, &listed(g))?;
            g.owed = false;
            let plain = |set: &std::collections::BTreeSet<(Key, Key)>| set.iter().flat_map(|(s, r)| [&s[..], r].concat()).collect::<Vec<u8>>();
            kept::write(f, &plain(&g.gone))?;
            kept::write(&f.with_extension("held"), &plain(&g.held))
        };
        let kept = go();
        g.unkept = kept.is_err();
        if let Err(e) = kept {
            eprintln!("roots: not kept beside {}: {e}", f.display());
        }
    }

    // a table read within `every`: the cached word may stand for it
    pub fn fresh(&self, now: u64) -> bool {
        let g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        g.roots.is_some() && now < g.at.saturating_add(self.every.max(1))
    }

    // Check before spawning a refresh thread, including the same failure
    // backoff as check(). A stale failed cache must not create a thread for
    // every request merely to discover that its retry is not due.
    pub fn refresh_due(&self, now: u64) -> bool {
        if self.reading.load(std::sync::atomic::Ordering::Acquire) { return false; }
        let g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        !g.failed.is_some_and(|at| now < at.saturating_add(self.every.min(RETRY)))
            && !(g.roots.is_some() && now < g.at.saturating_add(self.every.max(1)))
    }

    // Whether `storage` names a current member, by what is known now: the
    // last table read (a removed account's root is all zeros there), or with
    // none read since a start, the roots held as kept on disk. None: not known
    fn member_known(g: &Gate, storage: &Key) -> Option<bool> {
        match &g.roots {
            Some(t) => Some(t.get(storage).is_some_and(|r| *r != [0; 32] && !g.gone.contains(&(*storage, *r)))),
            None if g.owed => None,
            None => {
                let mut held = g.held.range((*storage, [0; 32])..=(*storage, [0xff; 32])).map(|(_, r)| r);
                let first = held.next()?;
                Some(
                    *first != [0; 32]
                        && !g.gone.contains(&(*storage, *first))
                        && held.all(|r| *r != [0; 32] && !g.gone.contains(&(*storage, *r))),
                )
            }
        }
    }

    // A current member: the users log holds an account by this storage name
    // with a root in force (docs/design/storage.md, Placement). A member
    // known is served by the table known, which every read moves on (root
    // checks, records, and each repair round: `refresh`), so no request
    // starts a read for it. A name not known asks the log again once the
    // table is RETRY seconds old (one read at a time); never a member when no
    // word was ever had.
    //
    // Until a read comes after a start, nothing is taken from the roots held
    // on disk without trying the log first (a member removed while the box
    // was off is refused as soon as the log answers), and they stand alone
    // only for PROVISIONAL, for members they already named: never a new one.
    pub fn member(&self, storage: &Key, now: u64) -> bool {
        {
            let mut g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            g.since.get_or_insert(now);
            if g.roots.is_some() {
                match Self::member_known(&g, storage) {
                    Some(true) => return true,
                    _ if now < g.at.saturating_add(self.every.min(RETRY)) => return false,
                    _ => {}
                }
            }
        }
        self.source.sooner();
        // As in `refresh`, ask about no account. The original root may
        // already be in `gone` after recovery, which would short-circuit
        // `check(storage, storage)` before reading current membership.
        let _ = self.check(&[0; 32], &[0; 32], now);
        let g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        if g.roots.is_none() && now >= g.since.unwrap_or(now).saturating_add(PROVISIONAL) {
            return false;
        }
        Self::member_known(&g, storage) == Some(true)
    }

    // The log read again when the table is older than `every`: members
    // removed, roots moved on
    pub fn refresh(&self, now: u64) {
        if !self.fresh(now) {
            let _ = self.check(&[0; 32], &[0; 32], now);
        }
    }

    // The members known now, without reading the log
    pub fn members(&self) -> Vec<Key> {
        let g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        match &g.roots {
            Some(t) => t.keys().filter(|s| Self::member_known(&g, s) == Some(true)).copied().collect(),
            None => {
                let mut out: Vec<Key> = g.held.iter().map(|(s, _)| *s).collect();
                out.dedup();
                out.retain(|s| Self::member_known(&g, s) == Some(true));
                out
            }
        }
    }

    fn says(roots: &BTreeMap<Key, Key>, storage: &Key, root: &Key) -> RootSays {
        match roots.get(storage) {
            Some(r) if r == root => RootSays::Holds,
            Some(_) => RootSays::Not,
            None => RootSays::Absent,
        }
    }

    // An answer is used for `every` seconds when it holds the root, RETRY
    // when it does not; then the log is read again, one read at a time and
    // never under a lock a request waits on. A read that fails answers Unread
    // for RETRY.
    // Whether a request signed by `root` for `storage` is refused: the log has
    // moved on from it (now, or ever: a root never comes back), or, the log
    // unreadable or busy, the last table read says so
    pub fn refuses(&self, storage: &Key, root: &Key, now: u64) -> bool {
        match self.check(storage, root, now) {
            RootSays::Not => true,
            // an account the log does not name has its first root only
            RootSays::Absent => root != storage,
            // the log unreadable or busy: the last table read decides, and
            // with none (or an account it does not name) the first root only
            RootSays::Unread => {
                let g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
                Self::refused_by(&g, storage, root)
            }
            _ => false,
        }
    }

    // As `refuses`, from what is known now, never reading the log: for the
    // paths every request takes
    pub fn refuses_cached(&self, storage: &Key, root: &Key) -> bool {
        Self::refused_by(&self.gate.lock().unwrap_or_else(|e| e.into_inner()), storage, root)
    }

    fn refused_by(g: &Gate, storage: &Key, root: &Key) -> bool {
        if g.gone.contains(&(*storage, *root)) {
            return true;
        }
        match g.roots.as_ref().map(|t| Self::says(t, storage, root)) {
            Some(RootSays::Not) => true,
            Some(RootSays::Holds) => false,
            Some(_) => root != storage,
            // no table read since the start: the first root only, and not
            // where the log is known to have moved on from it, or where what
            // is known cannot be read
            None => {
                let mut held = g.held.range((*storage, [0; 32])..=(*storage, [0xff; 32])).peekable();
                root != storage || g.owed || (held.peek().is_some() && !held.any(|(_, r)| r == root))
            }
        }
    }

    pub fn check(&self, storage: &Key, root: &Key, now: u64) -> RootSays {
        {
            let g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            if g.gone.contains(&(*storage, *root)) {
                return RootSays::Not;
            }
            if let Some(f) = g.failed {
                if now < f.saturating_add(self.every.min(RETRY)) {
                    return RootSays::Unread;
                }
            }
            if let Some(roots) = &g.roots {
                let says = Self::says(roots, storage, root);
                let good = if says == RootSays::Holds { self.every } else { self.every.min(RETRY) };
                if now < g.at.saturating_add(good) {
                    return says;
                }
            }
        }
        if self.reading.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return RootSays::Unread;
        }
        // cleared however the read ends, a panic included
        struct Done<'a>(&'a std::sync::atomic::AtomicBool);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                self.0.store(false, std::sync::atomic::Ordering::Release);
            }
        }
        // Keep the single-reader guard until the table is published too.
        // Otherwise another reader can publish a newer table while this
        // result is waiting for `gate`, then this result rolls it back.
        let _done = Done(&self.reading);
        let read = self.source.roots();
        let mut g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        match read {
            Ok(roots) => {
                let says = Self::says(&roots, storage, root);
                // every root this table moves on from, of any account, is gone
                let moved: Vec<(Key, Key)> =
                    g.held.iter().filter(|(s, r)| roots.get(s).is_some_and(|now| now != r)).copied().collect();
                let mut changed = !moved.is_empty();
                for m in moved {
                    g.held.remove(&m);
                    g.gone.insert(m);
                }
                for (s, r) in &roots {
                    changed |= g.held.insert((*s, *r));
                }
                // a name the log no longer lists is held for nobody
                let before = g.held.len();
                g.held.retain(|(s, _)| roots.contains_key(s));
                changed |= g.held.len() != before;
                if changed || g.owed || g.unkept {
                    self.keep(&mut g);
                }
                g.at = now;
                g.roots = Some(roots);
                g.failed = None;
                says
            }
            Err(e) => {
                eprintln!("roots: {e}");
                g.failed = Some(now);
                RootSays::Unread
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removals_only_grow_survive_a_restart_and_wait_out_the_grace() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        let r = Removed::load(dir.path(), 100).unwrap();
        // every removed root is noted: any member is one this box may serve
        assert_eq!(r.note(&[a, c], 1000).unwrap(), vec![a, c]);
        assert!(r.has(&a) && !r.has(&b) && r.has(&c));
        // seen again later: the first sight stands
        assert!(r.note(&[a], 5000).unwrap().is_empty());
        let again = Removed::load(dir.path(), 100).unwrap();
        assert_eq!(again.all()[&a], Seen { at: 1000, erased: false });
        // a log without it later takes nothing back
        assert!(again.note(&[], 2000).unwrap().is_empty());
        assert!(again.has(&a));
        assert!(again.due(1099).is_empty());
        assert_eq!(again.due(1100), vec![a, c]);
    }

    #[test]
    fn account_removal_and_local_grace_cannot_bypass_retention() {
        let dir = tempfile::tempdir().unwrap();
        let (gone, kept) = ([7u8; 32], [8u8; 32]);
        for o in [gone, kept] {
            let p = dir.path().join(owner_prefix(&o)).join("pieces/ab");
            fs::create_dir_all(&p).unwrap();
            fs::write(p.join("x.2-1.0"), vec![1u8; 1000]).unwrap();
        }
        fs::create_dir_all(dir.path().join("incoming")).unwrap();
        let staged = |o: &Key| dir.path().join("incoming").join(format!("{}pieces_ab_y.2-1.1", owner_prefix(o).replace('/', "_")));
        fs::write(staged(&gone), vec![2u8; 10]).unwrap();
        fs::write(staged(&kept), vec![2u8; 10]).unwrap();
        let r = Removed::load(dir.path(), 100).unwrap();
        // not removed, or not yet past the grace: nothing goes
        assert_eq!(r.erase(dir.path(), &gone, 5000).unwrap(), 0);
        r.note(&[gone], 1000).unwrap();
        assert_eq!(r.erase(dir.path(), &gone, 1050).unwrap(), 0);
        assert!(dir.path().join(owner_prefix(&gone)).exists());
        assert_eq!(r.erase(dir.path(), &gone, 1100).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(dir.path().join(owner_prefix(&gone)).exists());
        assert!(staged(&gone).exists());
        // the other owner's space and waiting pieces are as they were
        assert!(dir.path().join(owner_prefix(&kept)).join("pieces/ab/x.2-1.0").exists());
        assert!(staged(&kept).exists());
        // A clock jump and restart cannot authorize erasure either.
        assert_eq!(r.due(5000), vec![gone]);
        assert!(r.erase(dir.path(), &gone, u64::MAX).is_err());
        assert!(!Removed::load(dir.path(), 100).unwrap().all()[&gone].erased);
    }

    // a real users log (the Worker's logic in process), signed heads and all
    fn a_log() -> (commonty_accounts::Users, Key, Vec<String>) {
        use commonty_accounts::transport::Local;
        use commonty_accounts::Speaker;
        use commonty_accounts_core::log::{Action, Entry};
        use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
        let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
        let admins = vec![admin.public_key().to_openssh().unwrap()];
        let k = |i: u8| ed25519_dalek::SigningKey::from_bytes(&[i; 32]);
        let fleet = Speaker::public(&k(200));
        let local = Local::new(commonty_accounts_worker::service::Service::new(fleet, admins.clone()));
        *local.now.lock().unwrap() = crate::wire::now();
        local.service.lock().unwrap().set_names_key(k(77));
        let u = commonty_accounts::Users::new(Box::new(local), fleet, admins.clone());
        u.set_names_key(Some(Speaker::public(&k(77))));
        let st = u.state().unwrap();
        let act = Act::Names(Entry { signer: fleet, seq: commonty_accounts::Users::next_names_seq(&st, &fleet), action: Action::Invite(Speaker::public(&k(1))), at: 0 });
        let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
        u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], serde_json::json!({})).unwrap();
        u.sign_up(&k(1), "david", &k(2), &k(3), None).unwrap();
        // read back: the log held, and its head, after the sign-up
        u.state().unwrap();
        (u, fleet, admins)
    }

    struct Copy(Option<(Vec<Record>, commonty_accounts_worker::wire::SignedHead)>, bool);

    impl commonty_accounts_worker::service::LogCopy for Copy {
        fn log_after(&self, from: u64) -> Option<(Vec<Record>, commonty_accounts_worker::wire::SignedHead)> {
            let (r, h) = self.0.clone()?;
            Some((r.get(from as usize..).unwrap_or_default().to_vec(), h))
        }
        fn forked(&self) -> bool {
            self.1
        }
    }

    // The box's own copy of the log, with the Worker out of reach (accounts.md,
    // Names: copies): it only ever moves the log on, never stands in for a
    // read of the Worker, its head's own time holds it to the limits, and a
    // copy holding proof of a fork is never read
    #[test]
    fn the_boxes_copy_only_moves_the_log_on_and_is_as_old_as_its_head() {
        let (u, fleet, admins) = a_log();
        let records = u.records();
        let head = u.signed_head().unwrap();
        let storage = commonty_accounts_core::signin::find(&u.state().unwrap().signin, &commonty_accounts::Speaker::public(&ed25519_dalek::SigningKey::from_bytes(&[1; 32])))
            .map(|i| u.state().unwrap().signin.accounts[i].storage)
            .unwrap();
        let now = crate::wire::now();
        // nothing listens there: the Worker is out of reach
        let log = |copy: Copy| {
            let l = UsersLog::new("http://127.0.0.1:9", fleet, admins.clone());
            l.set_copy(std::sync::Arc::new(copy));
            l
        };
        // a copy that holds nothing past what was read: no read at all
        let l = log(Copy(None, false));
        assert!(l.checked_state().is_err() && l.roots().is_err());
        assert!(l.allows(&storage, Purpose::ReadExisting, now).is_err());
        // a copy that moves the log on: taken, and as old as its head
        let l = log(Copy(Some((records.clone(), head.clone())), false));
        assert!(l.checked_state().is_ok());
        assert_eq!(l.roots().unwrap().len(), 1);
        assert_eq!(l.allows(&storage, Purpose::ReadExisting, now), Ok(true));
        assert!(l.allows(&storage, Purpose::ContentWrite, head.at + 301).is_err(), "an upload goes by a head at most five minutes old");
        assert!(l.allows(&storage, Purpose::ReadExisting, head.at + 86_401).is_err());
        // read again, holding nothing newer: not a fresh read
        assert!(l.checked_state().is_err());
        assert!(l.read_at.lock().unwrap().is_none(), "the copy never counts as a read of the Worker");
        // records past the head, or restamped: never taken
        let mut restamped = records.clone();
        let last = restamped.len() - 1;
        restamped[last].at += 7 * 86_400;
        assert!(log(Copy(Some((restamped, head.clone())), false)).checked_state().is_err());
        assert!(log(Copy(Some((records[..last].to_vec(), head.clone())), false)).checked_state().is_err());
        // a copy holding proof of a fork: never read
        let l = log(Copy(Some((records, head)), true));
        assert!(l.checked_state().is_err() && l.roots().is_err());
    }

    // A member who signed up after the box last read the log is served at
    // once, not up to `every` later; strangers' names cause only a few reads
    #[test]
    fn a_new_member_is_served_without_waiting_for_the_next_read() {
        use std::io::{Read, Write};
        let (u, fleet, admins) = a_log();
        let storage = commonty_accounts_core::signin::find(&u.state().unwrap().signin, &commonty_accounts::Speaker::public(&ed25519_dalek::SigningKey::from_bytes(&[1; 32])))
            .map(|i| u.state().unwrap().signin.accounts[i].storage)
            .unwrap();
        // the users service: nothing in its log until the sign-up is published
        let served = std::sync::Arc::new(Mutex::new(Vec::<Record>::new()));
        let asked = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (log, seen) = (served.clone(), asked.clone());
        std::thread::spawn(move || {
            for c in listener.incoming() {
                let Ok(mut c) = c else { continue };
                let mut buf = [0u8; 4096];
                let n = c.read(&mut buf).unwrap_or(0);
                let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_string();
                let from: usize = line.split("from=").nth(1).and_then(|r| r.split('&').next()?.parse().ok()).unwrap_or(0);
                seen.lock().unwrap().push(line);
                let all = log.lock().unwrap().clone();
                let body = serde_json::json!({ "entries": all.get(from..).unwrap_or_default(), "count": all.len() }).to_string();
                let _ = write!(c, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });
        let now = crate::wire::now();
        let gate = RootGate::new(Box::new(UsersLog::new(&base, fleet, admins).early_floor(Duration::ZERO)), LOG_EVERY);
        assert!(!gate.member(&storage, now));
        *served.lock().unwrap() = u.records();
        assert!(gate.member(&storage, now + RETRY), "the new member waits for the box's next read");
        assert!(asked.lock().unwrap().last().unwrap().contains("fresh=1"), "past the service's kept answers");
        // names nobody has, one every few seconds for ten minutes
        let before = asked.lock().unwrap().len();
        for i in 0..200u64 {
            assert!(!gate.member(&[i as u8; 32], now + 10 + i * 3));
        }
        let reads = asked.lock().unwrap().len() - before;
        assert!(reads <= EARLY_BURST as usize + 1, "strangers made the box read {reads} times");
    }

    struct Table(std::sync::Arc<std::sync::Mutex<Option<BTreeMap<Key, Key>>>>);

    impl RootSource for Table {
        fn roots(&self) -> Result<BTreeMap<Key, Key>, String> {
            self.0.lock().unwrap().clone().ok_or_else(|| "unreadable".to_string())
        }
    }

    #[test]
    fn failed_or_running_root_refresh_does_not_spawn_redundant_work() {
        let g = RootGate::new(Box::new(Table(std::sync::Arc::new(std::sync::Mutex::new(None)))), 10);
        assert!(g.refresh_due(100));
        assert_eq!(g.check(&[1;32], &[1;32], 100), RootSays::Unread);
        assert!(!g.refresh_due(101));
        assert!(g.refresh_due(110));
        g.reading.store(true, std::sync::atomic::Ordering::Release);
        assert!(!g.refresh_due(110));
    }

    // A root the log moved on from stays refused for requests, the log
    // unreadable included; a root the log never held is not taken for gone
    #[test]
    fn a_root_moved_on_from_stays_refused() {
        let t = std::sync::Arc::new(std::sync::Mutex::new(Some(BTreeMap::from([([1; 32], [2; 32])]))));
        let g = RootGate::new(Box::new(Table(t.clone())), 10);
        assert_eq!(g.check(&[1; 32], &[2; 32], 100), RootSays::Holds);
        assert!(!g.refuses(&[1; 32], &[2; 32], 100));
        // a later root, before the log has it: not taken, never gone
        assert_eq!(g.check(&[1; 32], &[3; 32], 100), RootSays::Not);
        *t.lock().unwrap() = Some(BTreeMap::from([([1; 32], [3; 32])]));
        assert_eq!(g.check(&[1; 32], &[3; 32], 200), RootSays::Holds);
        assert!(g.refuses(&[1; 32], &[2; 32], 200));
        // the log unreadable: the moved-on root is still refused
        *t.lock().unwrap() = None;
        assert!(g.refuses(&[1; 32], &[2; 32], 400));
        assert!(!g.refuses(&[1; 32], &[3; 32], 400));
    }

    // A box serves the members the log holds with a root in force: a new one
    // from the next read, a removed one (its root all zeros) never; with no
    // table read since a start, the roots held as kept on disk decide
    #[test]
    fn members_are_the_accounts_the_log_holds_with_a_root() {
        let dir = std::env::temp_dir().join(format!("roots-members-{}", std::process::id()));
        let (ann, bob, eve) = ([1; 32], [2; 32], [3; 32]);
        let t = std::sync::Arc::new(std::sync::Mutex::new(Some(BTreeMap::from([(ann, ann)]))));
        let g = std::sync::Arc::new(RootGate::new(Box::new(Table(t.clone())), 10).kept_in(dir.clone()));
        assert!(g.member(&ann, 100));
        assert!(!g.member(&bob, 100));
        // bob signs up: not yet within the retry, served from the next read
        *t.lock().unwrap() = Some(BTreeMap::from([(ann, ann), (bob, bob)]));
        assert!(!g.member(&bob, 101));
        assert!(g.member(&bob, 102));
        assert_eq!(g.members(), vec![ann, bob]);
        // a hand-over keeps the member: the storage name stays
        *t.lock().unwrap() = Some(BTreeMap::from([(ann, ann), (bob, eve)]));
        assert!(g.member(&bob, 200));
        // removed: the log's root for bob is no key at all
        *t.lock().unwrap() = Some(BTreeMap::from([(ann, ann), (bob, [0; 32])]));
        assert_eq!(g.check(&bob, &eve, 300), RootSays::Not);
        assert!(!g.member(&bob, 300));
        assert!(!g.member(&eve, 300));
        assert_eq!(g.members(), vec![ann]);
        // restarted with the log unreadable: what was held decides
        *t.lock().unwrap() = None;
        let again = std::sync::Arc::new(RootGate::new(Box::new(Table(t.clone())), 10).kept_in(dir.clone()));
        assert!(again.member(&ann, 400));
        assert!(!again.member(&bob, 400));
        assert!(!again.member(&eve, 400));
        assert_eq!(again.members(), vec![ann]);
        // only for a while: past it, nobody until the log answers
        assert!(!again.member(&ann, 400 + PROVISIONAL));
        *t.lock().unwrap() = Some(BTreeMap::from([(ann, ann)]));
        assert!(again.member(&ann, 401 + PROVISIONAL + RETRY));
        // a box that never read the log serves no one
        *t.lock().unwrap() = None;
        let none = std::sync::Arc::new(RootGate::new(Box::new(Table(t.clone())), 10));
        assert!(!none.member(&ann, 500));
        assert!(none.members().is_empty());
        let _ = std::fs::write(&dir, b"");
    }

    // A member removed while the box was off is refused at the first read
    // after the start, before the roots held are used; a name the log no
    // longer lists is dropped from what is held
    #[test]
    fn a_member_removed_while_the_box_was_off_is_not_served() {
        let dir = std::env::temp_dir().join(format!("roots-off-{}", std::process::id()));
        let (ann, bob) = ([1; 32], [2; 32]);
        let t = std::sync::Arc::new(std::sync::Mutex::new(Some(BTreeMap::from([(ann, ann), (bob, bob)]))));
        let before = RootGate::new(Box::new(Table(t.clone())), 10).kept_in(dir.clone());
        assert!(before.member(&ann, 100) && before.member(&bob, 100));
        // Bob recovered before going offline. His original root is now
        // permanently refused, but checking membership must still read
        // the log rather than short-circuit on that old root.
        *t.lock().unwrap() = Some(BTreeMap::from([(ann, ann), (bob, [4; 32])]));
        assert_eq!(before.check(&bob, &[4; 32], 110), RootSays::Holds);
        drop(before);
        // off: bob removed, and ann no longer listed at all
        *t.lock().unwrap() = Some(BTreeMap::from([(bob, [0; 32])]));
        let after = RootGate::new(Box::new(Table(t.clone())), 10).kept_in(dir.clone());
        assert!(!after.member(&bob, 200));
        assert!(!after.member(&ann, 200));
        // restarted again with the log down: what was held no longer names either
        *t.lock().unwrap() = None;
        let down = RootGate::new(Box::new(Table(t.clone())), 10).kept_in(dir.clone());
        assert!(!down.member(&ann, 300));
        assert!(!down.member(&bob, 300));
        assert!(down.members().is_empty());
        let _ = std::fs::write(&dir, b"");
    }

    // A valid old prefix cannot revive a root this box already retired,
    // even across restarts before the separate removal pass has run.
    #[test]
    fn a_stale_log_cannot_readmit_a_removed_member_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("roots");
        let ann = [1; 32];
        let t = std::sync::Arc::new(std::sync::Mutex::new(Some(BTreeMap::from([(ann, ann)]))));
        let before = RootGate::new(Box::new(Table(t.clone())), 10).kept_in(file.clone());
        assert!(before.member(&ann, 100));
        *t.lock().unwrap() = Some(BTreeMap::from([(ann, [0; 32])]));
        before.refresh(110);
        assert!(!before.member(&ann, 110));
        drop(before);

        *t.lock().unwrap() = Some(BTreeMap::from([(ann, ann)]));
        let stale = RootGate::new(Box::new(Table(t.clone())), 10).kept_in(file.clone());
        assert!(!stale.member(&ann, 200));
        assert!(stale.members().is_empty());
        assert!(stale.refuses_cached(&ann, &ann));
        drop(stale);

        *t.lock().unwrap() = None;
        let down = RootGate::new(Box::new(Table(t.clone())), 10).kept_in(file);
        assert!(!down.member(&ann, 300));
        assert!(down.members().is_empty());
    }

    // what the log moved on from is kept across a restart
    #[test]
    fn a_root_moved_on_from_is_kept_across_a_restart() {
        let dir = std::env::temp_dir().join(format!("roots-gone-{}", std::process::id()));
        let t = std::sync::Arc::new(std::sync::Mutex::new(Some(BTreeMap::from([([1; 32], [2; 32])]))));
        let g = RootGate::new(Box::new(Table(t.clone())), 10).kept_in(dir.clone());
        assert_eq!(g.check(&[1; 32], &[2; 32], 100), RootSays::Holds);
        *t.lock().unwrap() = Some(BTreeMap::from([([1; 32], [3; 32])]));
        assert_eq!(g.check(&[1; 32], &[3; 32], 200), RootSays::Holds);
        *t.lock().unwrap() = None;
        let again = RootGate::new(Box::new(Table(t.clone())), 10).kept_in(dir.clone());
        assert!(again.refuses_cached(&[1; 32], &[2; 32]));
        assert!(!again.fresh(300));
        // what it held is kept too: a move while it was down is seen at the next read
        *t.lock().unwrap() = Some(BTreeMap::from([([1; 32], [4; 32])]));
        let third = RootGate::new(Box::new(Table(t.clone())), 10).kept_in(dir.clone());
        assert_eq!(third.check(&[1; 32], &[3; 32], 500), RootSays::Not);
        *t.lock().unwrap() = None;
        assert!(third.refuses_cached(&[1; 32], &[3; 32]), "the root held before the restart is gone after it");
        let _ = std::fs::write(&dir, b"");
    }

    // A users Worker that answers 500 to everything is asked a few times an
    // hour, however many requests the box checks meanwhile (2026-12-12: no
    // wait at all, about 3,400 asks a minute across the boxes)
    #[test]
    fn a_failing_users_worker_is_asked_a_few_times_an_hour() {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        static CLOCK: AtomicU64 = AtomicU64::new(0);
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in listener.incoming() {
                let Ok(mut c) = c else { continue };
                let mut buf = [0u8; 4096];
                let _ = c.read(&mut buf);
                ASKED.fetch_add(1, Ordering::SeqCst);
                let _ = c.write_all(b"HTTP/1.1 500 Internal Server Error\r\ncontent-length: 6\r\nconnection: close\r\n\r\nfailed");
            }
        });
        let log = UsersLog::new(&base, [1; 32], vec![]).clock(|| CLOCK.load(Ordering::SeqCst));
        let mut hours = [0usize; 3];
        for t in 0..3 * 3600u64 {
            CLOCK.store(t, Ordering::SeqCst);
            let before = ASKED.load(Ordering::SeqCst);
            // what each request and each round asks of the log
            let _ = log.allows(&[2; 32], Purpose::ReadExisting, t);
            let _ = log.removed();
            let _ = log.purges();
            let _ = RootSource::roots(&log);
            hours[(t / 3600) as usize] += ASKED.load(Ordering::SeqCst) - before;
        }
        assert!(hours[0] <= 8, "first hour: {hours:?}");
        assert!(hours[1] <= 3 && hours[2] <= 3, "later hours: {hours:?}");
        assert!(hours[0] >= 2, "it does ask again: {hours:?}");
    }

    struct Table(std::sync::Arc<Mutex<Option<BTreeMap<Key, Key>>>>);
    impl RootSource for Table {
        fn roots(&self) -> Result<BTreeMap<Key, Key>, String> {
            self.0.lock().unwrap().clone().ok_or_else(|| "away".into())
        }
    }
    // an account whose root the log moved on from, its roots, and another account
    const MOVED: Key = [1; 32];
    const SECOND: Key = [2; 32];
    const OTHER: Key = [9; 32];
    fn table(r: Key) -> Option<BTreeMap<Key, Key>> {
        Some(BTreeMap::from([(MOVED, r), (OTHER, OTHER)]))
    }
    type Said = std::sync::Arc<Mutex<Option<BTreeMap<Key, Key>>>>;
    fn gate(log: &Said, file: &Path) -> RootGate {
        RootGate::new(Box::new(Table(log.clone())), 10).kept_in(file.to_path_buf())
    }
    // a box that saw the log move on, its users service then away
    fn moved_on(dir: &Path) -> (Said, PathBuf) {
        let file = dir.join("roots-gone");
        let log: Said = std::sync::Arc::new(Mutex::new(table(MOVED)));
        let g = gate(&log, &file);
        assert!(!g.refuses(&MOVED, &MOVED, 100));
        *log.lock().unwrap() = table(SECOND);
        assert!(g.refuses(&MOVED, &MOVED, 200) && !g.refuses(&MOVED, &SECOND, 201));
        *log.lock().unwrap() = None;
        (log, file)
    }

    // However the kept roots are damaged, with the users log away: the root
    // the log moved on from is never taken again, and a read of the log puts
    // everything right
    #[test]
    fn kept_roots_that_are_damaged_are_not_no_roots() {
        let dir = tempfile::tempdir().unwrap();
        let (log, file) = moved_on(dir.path());
        let ours = kept::twins(&dir.path().join(ROOTS_KEPT));
        let whole = std::fs::read(&ours[0]).unwrap();
        for bad in kept::every_damage(&whole) {
            for (one, two) in [(&bad, &whole), (&whole, &bad), (&bad, &bad)] {
                std::fs::write(&ours[0], one).unwrap();
                std::fs::write(&ours[1], two).unwrap();
                let g = gate(&log, &file);
                assert!(g.refuses_cached(&MOVED, &MOVED) && !g.member(&MOVED, 300));
                // another account's first root stands only where all is known
                assert_eq!(g.refuses_cached(&OTHER, &OTHER), one == two);
            }
        }
        *log.lock().unwrap() = table(SECOND);
        let g = gate(&log, &file);
        g.refresh(400);
        assert!(!g.refuses(&OTHER, &OTHER, 401) && g.refuses(&MOVED, &MOVED, 401));
        *log.lock().unwrap() = None;
        let g = gate(&log, &file);
        assert!(g.refuses_cached(&MOVED, &MOVED) && !g.refuses_cached(&OTHER, &OTHER));
    }

    // The lists of a release up to 0.46 have no hash: whatever is there, whole
    // or cut or empty, no root is taken on them until the log is read
    #[test]
    fn an_older_releases_lists_owe_a_read_of_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let (log, file) = moved_on(dir.path());
        let whole = std::fs::read(&file).unwrap();
        assert_eq!(whole, [MOVED, MOVED].concat(), "as that release reads and writes it");
        for bad in kept::every_damage(&whole).chain([whole.clone()]) {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("roots-gone");
            std::fs::write(&file, &bad).unwrap();
            let g = gate(&log, &file);
            assert!(g.refuses_cached(&MOVED, &MOVED) || bad.is_empty());
        }
        // back a release: it finds the lists as they are now, and adds to them
        let third = [3; 32];
        let gone = [whole, [MOVED, SECOND].concat()].concat();
        std::fs::write(&file, &gone).unwrap();
        std::fs::write(file.with_extension("held"), [MOVED, third, OTHER, OTHER].concat()).unwrap();
        // forward again: what it added is known, and owes a read
        let g = gate(&log, &file);
        assert!(g.refuses_cached(&MOVED, &SECOND) && g.refuses_cached(&OTHER, &OTHER));
        *log.lock().unwrap() = table(third);
        g.refresh(500);
        *log.lock().unwrap() = None;
        let g = gate(&log, &file);
        assert!(g.refuses_cached(&MOVED, &MOVED) && g.refuses_cached(&MOVED, &SECOND) && !g.refuses_cached(&OTHER, &OTHER));
    }

    #[test]
    fn kept_roots_that_cannot_be_read_now_are_left_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let (log, file) = moved_on(dir.path());
        let ours = &kept::twins(&dir.path().join(ROOTS_KEPT))[0];
        let held = dir.path().join("held-back");
        std::fs::rename(ours, &held).unwrap();
        std::fs::create_dir(ours).unwrap();
        *log.lock().unwrap() = table(SECOND);
        let g = gate(&log, &file);
        assert!(g.refuses_cached(&OTHER, &OTHER));
        g.refresh(300);
        assert!(ours.is_dir(), "not written over");
        assert!(!g.refuses(&OTHER, &OTHER, 301), "the log was read");
        std::fs::remove_dir(ours).unwrap();
        std::fs::rename(&held, ours).unwrap();
        g.refresh(400);
        *log.lock().unwrap() = None;
        let g = gate(&log, &file);
        assert!(g.refuses_cached(&MOVED, &MOVED) && !g.refuses_cached(&OTHER, &OTHER));
    }
}
