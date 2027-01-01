//! Closed accounts' storage, erased after their 90 days (docs/design/accounts.md,
//! Closing an account). Two things must both hold before a box erases one
//! owner's space on a disk:
//!
//! - the users log, checked whole here, holds the account's expiry: the users
//!   Worker took no restore before the deadline and never will (closing.rs);
//! - signed time from independent operators (Roughtime, time_evidence.rs)
//!   says at least CLOSE_SECONDS passed since this box first saw the close.
//!
//! The box's own clock is never asked. When it first sees a close it writes
//! it down, then makes a fresh challenge and asks the operators: their
//! answer's upper bound is when it starts counting, which is no earlier than
//! the close itself. Erasing needs a second, fresh answer whose lower bound
//! is 90 days past that. No answer, a short quorum or answers that disagree
//! erase nothing: the space waits. A restore before the expiry leaves the
//! close's note inert; a later close starts its own.
//!
//! With home-loss protection (storage's protection.rs) the retention service
//! holds the files and its root custodian the snapshots. Each goes by both by
//! itself, with its own copy of the log and its own 90 days, and takes away
//! what is its own (`watch`; storage's closing.rs, retention/custodian.rs): the
//! piece server erases nothing, and neither takes another's word.
use crate::wire::{hex, unhex32, Key};
use commonty_storage::boxes::PieceStore;
use commonty_storage::time_evidence::{self as time, Evidence, Policy};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub use commonty_accounts_worker::closing::CLOSE_SECONDS;

pub const FILE: &str = "closed.json";

/// A closed account as the checked users log says: its space's name, the
/// close's place in the log, and whether that close has expired
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closed {
    pub storage: Key,
    pub index: u64,
    pub expired: bool,
}

/// Where signed time comes from: the pinned operators, over the network
pub trait TimeSource: Send + Sync {
    fn evidence(&self, policy: &Policy, nonce: &[u8; 32]) -> io::Result<Evidence>;
}

pub struct Roughtime;

impl TimeSource for Roughtime {
    fn evidence(&self, policy: &Policy, nonce: &[u8; 32]) -> io::Result<Evidence> {
        time::collect(policy, nonce)
    }
}

// what this disk noted of one close
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    storage: String,
    index: u64,
    // the challenge made after the close was written down, and the signed
    // answer to it: the start, never replaced once taken
    nonce: String,
    #[serde(default)]
    start: Option<Evidence>,
    // the policy the start was taken under: a later settings change cannot
    // shorten a close already counting
    policy: Policy,
    #[serde(default)]
    erased: bool,
}

pub struct Closures {
    path: PathBuf,
    policy: Policy,
    time: Box<dyn TimeSource>,
    notes: Mutex<BTreeMap<String, Note>>,
}

fn id(storage: &Key, index: u64) -> String {
    format!("{}:{index}", hex(storage))
}

fn bad(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m.to_string())
}

fn nonce() -> io::Result<[u8; 32]> {
    commonty_storage::crypto::random_bytes::<32>().map_err(|_| bad("no randomness for a time challenge"))
}

impl Closures {
    /// The notes kept in the piece store's root at `data`
    pub fn load(data: &Path, policy: Policy, time: Box<dyn TimeSource>) -> io::Result<Closures> {
        policy.validate()?;
        let path = data.join(FILE);
        let notes = match fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| bad(&format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        Ok(Closures { path, policy, time, notes: Mutex::new(notes) })
    }

    fn save(&self, notes: &BTreeMap<String, Note>) -> io::Result<()> {
        let tmp = self.path.with_extension("json.tmp");
        {
            use std::io::Write;
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&serde_json::to_vec(notes).map_err(io::Error::other)?)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &self.path)?;
        if let Some(dir) = self.path.parent() {
            fs::File::open(dir)?.sync_all()?;
        }
        Ok(())
    }

    /// whether this disk erased the space of `storage`'s close at `index`
    pub fn erased(&self, storage: &Key, index: u64) -> bool {
        self.notes.lock().unwrap_or_else(|e| e.into_inner()).get(&id(storage, index)).is_some_and(|n| n.erased)
    }

    /// whether the close is noted and its start taken
    pub fn started(&self, storage: &Key, index: u64) -> bool {
        self.notes.lock().unwrap_or_else(|e| e.into_inner()).get(&id(storage, index)).is_some_and(|n| n.start.is_some())
    }

    /// One pass over what the checked log says is closed (`closed`, the
    /// whole list): new closes noted and their start asked for; an expired
    /// one erased from `store` once its signed 90 days are over. With
    /// home-loss protection that is refused: it is the retention service's
    /// (the module's note). How many files went.
    pub fn pass(&self, store: &dyn PieceStore, closed: &[Closed]) -> io::Result<usize> {
        self.pass_with(closed, &mut |owner| crate::removed::erase_space(store, owner))
    }

    /// The same, and `erase` takes the space away
    pub fn pass_with(&self, closed: &[Closed], erase: &mut dyn FnMut(&Key) -> io::Result<usize>) -> io::Result<usize> {
        let mut notes = self.notes.lock().unwrap_or_else(|e| e.into_inner());
        // a close no longer in the log as closed or expired was restored:
        // its note goes (a later close is a new one)
        let live: Vec<String> = closed.iter().map(|c| id(&c.storage, c.index)).collect();
        let before = notes.len();
        notes.retain(|k, n| n.erased || live.contains(k));
        let mut changed = notes.len() != before;
        // written down before any challenge is made for it
        for c in closed {
            if let std::collections::btree_map::Entry::Vacant(v) = notes.entry(id(&c.storage, c.index)) {
                v.insert(Note {
                    storage: hex(&c.storage),
                    index: c.index,
                    nonce: hex(&nonce()?),
                    start: None,
                    policy: self.policy.clone(),
                    erased: false,
                });
                changed = true;
            }
        }
        if changed {
            self.save(&notes)?;
        }
        // the start of each close not yet counting
        for n in notes.values_mut().filter(|n| n.start.is_none() && !n.erased) {
            let challenge: [u8; 32] = unhex32(&n.nonce).ok_or_else(|| bad("a note's challenge is not hex"))?;
            match self.time.evidence(&n.policy, &challenge).and_then(|e| time::verify(&n.policy, &challenge, &e).map(|_| e)) {
                Ok(e) => {
                    n.start = Some(e);
                    changed = true;
                }
                Err(e) => eprintln!("closed: no signed time to start counting from: {e}"),
            }
        }
        if changed {
            self.save(&notes)?;
        }
        // the expired, once signed time says their 90 days are over here
        let mut gone = 0;
        for c in closed.iter().filter(|c| c.expired) {
            let k = id(&c.storage, c.index);
            let Some(n) = notes.get(&k) else { continue };
            if n.erased {
                continue;
            }
            let Some(start) = &n.start else { continue };
            let challenge: [u8; 32] = unhex32(&n.nonce).ok_or_else(|| bad("a note's challenge is not hex"))?;
            let from = time::verify(&n.policy, &challenge, start)?.upper;
            let fresh = nonce()?;
            if fresh == challenge {
                return Err(bad("a repeated time challenge"));
            }
            let now = match self.time.evidence(&n.policy, &fresh).and_then(|e| time::verify(&n.policy, &fresh, &e)) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("closed: no signed time to erase by: {e}");
                    continue;
                }
            };
            if now.lower < from.saturating_add(CLOSE_SECONDS) {
                continue;
            }
            gone += erase(&c.storage)?;
            if let Some(n) = notes.get_mut(&k) {
                n.erased = true;
            }
            self.save(&notes)?;
        }
        Ok(gone)
    }
}

/// Erases what ended by the log from one disk of the retention service, once
/// signed time says that its 90 days are over here. Counted among its own
/// records, where the piece server cannot write.
#[cfg(target_os = "linux")]
pub fn erase_ended(store: &commonty_storage::boxes::DirStore, ended: &[Closed], policy: Policy, time: Box<dyn TimeSource>) -> io::Result<usize> {
    let closures = Closures::load(&store.root().join(".retained-v1"), policy, time)?;
    // between turns whoever is served goes first
    let gone = closures.pass_with(ended, &mut |owner| commonty_storage::closing::erase(store, owner, &mut || std::thread::sleep(std::time::Duration::from_millis(5))))?;
    if gone > 0 {
        eprintln!("closed: a closed account's space erased, {gone} files");
    }
    Ok(gone)
}

/// How often the retention service and its custodian read the log for this
const WATCH: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

/// Every account that ended, by the log read through `log`, given to `pass`
/// for as long as the process runs
pub fn watch(log: crate::removed::UsersLog, pass: impl Fn(&[Closed]) + Send + 'static) {
    std::thread::spawn(move || loop {
        match log.ended() {
            Ok(ended) => pass(&ended),
            Err(e) => eprintln!("closed: the users log, not read: {e}"),
        }
        std::thread::sleep(WATCH);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::boxes::{owner_prefix, DirStore};
    use commonty_storage::protection;
    use commonty_storage::time_evidence::fake;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    // signed time as the stand-in operators give it, at a time the test sets
    struct Clock(Arc<AtomicU64>, u8);

    impl TimeSource for Clock {
        fn evidence(&self, _: &Policy, nonce: &[u8; 32]) -> io::Result<Evidence> {
            match self.0.load(Ordering::SeqCst) {
                0 => Err(io::Error::other("no operator answers")),
                t => Ok(fake::evidence(self.1, nonce, t)),
            }
        }
    }

    fn space(data: &Path, owner: &Key) -> DirStore {
        let s = DirStore::create(data).unwrap();
        s.put(&format!("{}pieces/ab/x.2-1.0", owner_prefix(owner)), &[1; 1000]).unwrap();
        s.put(&format!("incoming/{}x", owner_prefix(owner).replace('/', "_")), &[2; 10]).unwrap();
        s
    }

    const GONE: Key = [7; 32];
    const KEPT: Key = [8; 32];

    #[test]
    fn erased_only_once_expired_and_ninety_days_of_signed_time_passed() {
        let dir = tempfile::tempdir().unwrap();
        space(dir.path(), &GONE);
        let disk = space(dir.path(), &KEPT);
        let t = Arc::new(AtomicU64::new(1_000_000));
        let c = Closures::load(dir.path(), fake::policy(40), Box::new(Clock(t.clone(), 40))).unwrap();
        let closed = Closed { storage: GONE, index: 12, expired: false };
        assert_eq!(c.pass(&disk, &[closed]).unwrap(), 0);
        assert!(c.started(&GONE, 12));
        // the log says expired, but signed time is short of 90 days
        let expired = Closed { expired: true, ..closed };
        t.store(1_000_001 + CLOSE_SECONDS, Ordering::SeqCst);
        assert_eq!(c.pass(&disk, &[expired]).unwrap(), 0);
        assert!(dir.path().join(owner_prefix(&GONE)).exists());
        // and past them: due
        t.store(1_000_002 + CLOSE_SECONDS, Ordering::SeqCst);
        let r = c.pass(&disk, &[expired]);
        assert!(dir.path().join(owner_prefix(&KEPT)).join("pieces/ab/x.2-1.0").exists());
        if protection::ON {
            // the piece server erases nothing; the retention service does,
            // after the same log and 90 days of its own
            assert!(r.unwrap_err().to_string().contains("retention service"));
            assert!(dir.path().join(owner_prefix(&GONE)).join("pieces/ab/x.2-1.0").exists());
            assert_eq!(fs::read_dir(dir.path().join("incoming")).unwrap().count(), 2);
            #[cfg(target_os = "linux")]
            {
                let pass = |ended: &[Closed]| erase_ended(&disk, ended, fake::policy(40), Box::new(Clock(t.clone(), 40))).unwrap();
                let there = || dir.path().join(owner_prefix(&GONE)).exists();
                assert_eq!(pass(&[expired]), 0, "its own ninety days start now");
                t.store(1_000_003 + 2 * CLOSE_SECONDS, Ordering::SeqCst);
                assert!(pass(&[expired]) == 0 && there());
                t.store(1_000_005 + 2 * CLOSE_SECONDS, Ordering::SeqCst);
                assert!(pass(&[closed]) == 0 && there(), "still to be restored");
                assert!(pass(&[expired]) >= 2 && !there());
                assert_eq!(disk.list("incoming/").unwrap().len(), 1, "the other owner's waits on");
                assert!(dir.path().join(owner_prefix(&KEPT)).join("pieces/ab/x.2-1.0").exists());
                assert_eq!(pass(&[expired]), 0, "once");
            }
        } else {
            assert_eq!(r.unwrap(), 2, "its piece, and the one that waited for a record");
            assert_eq!(disk.list(&owner_prefix(&GONE)).unwrap(), Vec::<String>::new());
            assert_eq!(disk.list("incoming/").unwrap().len(), 1, "the other owner's waits on");
            assert_eq!(c.pass(&disk, &[expired]).unwrap(), 0, "once");
        }
        let again = Closures::load(dir.path(), fake::policy(40), Box::new(Clock(t, 40))).unwrap();
        assert!(again.erased(&GONE, 12) != protection::ON && again.started(&GONE, 12));
    }

    #[test]
    fn signed_time_alone_never_erases_a_close_the_log_has_not_expired() {
        let dir = tempfile::tempdir().unwrap();
        let disk = space(dir.path(), &GONE);
        let t = Arc::new(AtomicU64::new(1_000_000));
        let c = Closures::load(dir.path(), fake::policy(41), Box::new(Clock(t.clone(), 41))).unwrap();
        let closed = Closed { storage: GONE, index: 3, expired: false };
        c.pass(&disk, &[closed]).unwrap();
        t.store(u64::MAX / 2, Ordering::SeqCst);
        assert_eq!(c.pass(&disk, &[closed]).unwrap(), 0);
        // restored: the note goes; closed again later, it counts from then
        assert_eq!(c.pass(&disk, &[]).unwrap(), 0);
        assert!(!c.started(&GONE, 3));
        assert!(dir.path().join(owner_prefix(&GONE)).exists());
    }

    #[test]
    fn no_operators_or_the_wrong_ones_erase_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let disk = space(dir.path(), &GONE);
        let t = Arc::new(AtomicU64::new(0));
        // nobody answers: no start, so nothing counts
        let c = Closures::load(dir.path(), fake::policy(42), Box::new(Clock(t.clone(), 42))).unwrap();
        let expired = Closed { storage: GONE, index: 5, expired: true };
        assert_eq!(c.pass(&disk, &[expired]).unwrap(), 0);
        assert!(!c.started(&GONE, 5));
        // operators the policy does not pin: refused, however late they say it is
        let wrong = Closures::load(dir.path(), fake::policy(42), Box::new(Clock(Arc::new(AtomicU64::new(u64::MAX / 2)), 43))).unwrap();
        assert_eq!(wrong.pass(&disk, &[expired]).unwrap(), 0);
        assert!(!wrong.started(&GONE, 5));
        assert!(dir.path().join(owner_prefix(&GONE)).exists());
    }

    // The start is when this box first saw the close, by signed time: a box
    // that sees it late counts from then, and its own clock is never asked
    #[test]
    fn counted_from_when_this_box_first_saw_the_close_by_signed_time() {
        let dir = tempfile::tempdir().unwrap();
        let disk = space(dir.path(), &GONE);
        let t = Arc::new(AtomicU64::new(5_000_000));
        let c = Closures::load(dir.path(), fake::policy(44), Box::new(Clock(t.clone(), 44))).unwrap();
        // first seen already expired (the box was away): it still waits 90 days from now
        let expired = Closed { storage: GONE, index: 9, expired: true };
        assert_eq!(c.pass(&disk, &[expired]).unwrap(), 0);
        t.store(5_000_000 + CLOSE_SECONDS, Ordering::SeqCst);
        assert_eq!(c.pass(&disk, &[expired]).unwrap(), 0);
        t.store(5_000_002 + CLOSE_SECONDS, Ordering::SeqCst);
        assert_eq!(c.pass(&disk, &[expired]).is_err(), protection::ON, "due now (and left to the retention service)");
    }
}
