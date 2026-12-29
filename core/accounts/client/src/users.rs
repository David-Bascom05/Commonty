// The users Worker, from a client: every answer about who holds a name or
// speaks for an account comes from the whole log, fetched and checked here
// (service::check_more: the chain, every signature, every rule), never from
// the Worker's word. The log seen is kept (on disk too, `kept_at`), and
// each fetch must extend it.

use crate::transport::{Answer, Http, Transport};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use commonty_accounts_core::log::{last_seq, Action, Entry, Key, HEARTBEAT_GAP};
use commonty_accounts_core::signin::{self, Change, Step, Way, PASSWORD};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::allowance::Kind;
use commonty_accounts_worker::password;
use commonty_accounts_worker::service::{check_more, Failure, State, PAGE};
use commonty_accounts_worker::wire::{
    heads_part, hold_bytes, request, root_bytes, rotate_bytes, signed_bytes, way_bytes, Act, Record, Sig, Signed,
    SignedHead,
};
use commonty_accounts_worker::visibility::rule::Head;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

// a key that signs: a device's (in its key store), a way's, the recovery
// key's root, an invite's
pub trait Speaker: Send + Sync {
    fn public(&self) -> Key;
    fn sign(&self, msg: &[u8]) -> [u8; 64];
}

// how long a signed rotation stays good (its number is its last log time)
pub const ROTATION_GOOD_FOR: u64 = 24 * 3600;

impl Speaker for SigningKey {
    fn public(&self) -> Key {
        self.verifying_key().to_bytes()
    }
    fn sign(&self, msg: &[u8]) -> [u8; 64] {
        Signer::sign(self, msg).to_bytes()
    }
}

// The log as checked so far: its records, the state they build and the
// chain's head after the last. Each fetch checks only what is new.
struct Known {
    records: Vec<Record>,
    st: State,
    head: [u8; 32],
    // the newest head the Worker signed that the records reach
    signed: Option<SignedHead>,
    // proof the Worker showed two histories, said in words
    forked: Option<String>,
    // a record this device once held, when its file was damaged before it:
    // until the log read again holds it, nothing is decided (`decided`)
    floor: Option<Record>,
    // the file is still as the damage left it: the bytes and records of it
    // that are good, and whether whole records follow them. Nothing is added
    // to it until it is put right (`put_right`)
    unmended: Option<(usize, usize, bool)>,
}

// what is kept beside the records, as JSON {"signed": head, "forked": why,
// "floor": record, "sum": a hash of these}
#[derive(Default, PartialEq, Debug)]
struct Side {
    signed: Option<SignedHead>,
    forked: Option<String>,
    floor: Option<Record>,
}

impl Side {
    fn of(k: &Known) -> Side {
        Side { signed: k.signed.clone(), forked: k.forked.clone(), floor: k.floor.clone() }
    }

    // none if it is damaged. One of an earlier version has no sum
    fn read(b: &[u8]) -> Option<Side> {
        let v = serde_json::from_slice::<Value>(b).ok().filter(Value::is_object)?;
        let side = Side {
            signed: serde_json::from_value(v["signed"].clone()).ok()?,
            forked: serde_json::from_value(v["forked"].clone()).ok()?,
            floor: serde_json::from_value(v["floor"].clone()).ok()?,
        };
        (v["sum"].is_null() || v["sum"].as_str() == Some(&side.sum())).then_some(side)
    }

    fn sum(&self) -> String {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(json!([self.signed, self.forked, self.floor]).to_string()))
    }

    fn bytes(&self) -> Vec<u8> {
        json!({ "signed": self.signed, "forked": self.forked, "floor": self.floor, "sum": self.sum() }).to_string().into_bytes()
    }

    fn write(&self, log: &std::path::Path) -> std::io::Result<()> {
        let at = head_path(log);
        write_whole(&at, &at.with_extension("tmp"), &self.bytes())
    }
}

pub use commonty_accounts_worker::service::LogCopy;

// a member's mail key as last seen: its count and generation, and the key
// itself where it is known (an earlier version kept it nowhere)
type SeenKey = (u64, u64, Option<Key>);

pub struct Users {
    t: std::sync::Arc<dyn Transport>,
    owner: Key,
    admins: Vec<String>,
    // the log as last checked; never held across a call to the Worker
    known: Mutex<Known>,
    // where the checked log is kept on this device (one record a line): a
    // log shorter than it, or another history, is refused after a restart too
    file: Option<PathBuf>,
    copies: Mutex<Vec<std::sync::Arc<dyn LogCopy>>>,
    // when the Worker was last read to its end, on this device's clock
    read_at: Mutex<Option<u64>>,
    // how many reads of the Worker itself have answered
    answered: AtomicU64,
    // the newest (sequence, generation) of each member's mail key seen: an
    // older one, however well signed, is refused
    seen_keys: Mutex<std::collections::BTreeMap<Key, SeenKey>>,
    // the longest each access record was seen: a shorter one is refused (access.rs)
    pub(crate) access_seen: Mutex<std::collections::BTreeMap<Key, (u64, String)>>,
    pub(crate) content_seen: Mutex<std::collections::BTreeMap<String, commonty_accounts_worker::content::Receipt>>,
    // the users Worker's names key (fleet.json usersNamesKey): access
    // changes are taken only with its word on their place
    pub(crate) names_key: Mutex<Option<Key>>,
    // each record as checked so far: only what is new is checked again
    // how many kinds of things everybody in a record can take, as the service last said
    pub(crate) kinds_known: Mutex<std::collections::BTreeMap<Key, u8>>,
    pub(crate) access_checked: Mutex<std::collections::BTreeMap<Key, commonty_accounts_worker::orgs::Checker>>,
}

// a 200 that is not JSON
const GARBLED: &str = "the users service answered something else";

fn answer(r: crate::transport::Answer) -> Result<Value, String> {
    let text = String::from_utf8_lossy(&r.body).into_owned();
    if r.status != 200 {
        let why = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error"].as_str().map(String::from))
            .unwrap_or(text);
        return Err(format!("the users service refused ({}): {why}", r.status));
    }
    serde_json::from_str(&text).map_err(|_| GARBLED.into())
}

// an open invite as the users service shows it to admins
#[derive(Clone, Debug, PartialEq)]
pub struct OpenInvite {
    pub key: Key,
    // the address it went to
    pub email: Option<String>,
    // log time it was sent
    pub at: Option<u64>,
}

pub fn hex32(s: &str) -> Result<Key, String> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(s.trim(), &mut k).map_err(|_| format!("{s} is not a key"))?;
    Ok(k)
}

// a password's registration: the OPAQUE upload, the credential id the
// Worker gave it, and the password's way secret
pub type Registered = (Vec<u8>, String, zeroize::Zeroizing<[u8; 32]>);

impl Users {
    // `owner`: the fleet's key (fleet.json's usersOwner, no one's account);
    // `admins`: fleet.json's adminKeys, which sign the first invite for it
    pub fn new(t: Box<dyn Transport>, owner: Key, admins: Vec<String>) -> Users {
        Users {
            t: t.into(),
            owner,
            admins,
            known: Mutex::new(Known { records: Vec::new(), st: State::new(owner), head: [0; 32], signed: None, forked: None, floor: None, unmended: None }),
            file: None,
            copies: Mutex::new(Vec::new()),
            read_at: Mutex::new(None),
            answered: AtomicU64::new(0),
            seen_keys: Mutex::new(std::collections::BTreeMap::new()),
            access_seen: Mutex::new(std::collections::BTreeMap::new()),
            content_seen: Mutex::new(std::collections::BTreeMap::new()),
            kinds_known: Mutex::new(std::collections::BTreeMap::new()),
            access_checked: Mutex::new(std::collections::BTreeMap::new()),
            names_key: Mutex::new(None),
        }
    }

    pub fn http(base: &str, owner: Key, admins: Vec<String>) -> Users {
        Users::new(Box::new(Http::new(base)), owner, admins)
    }

    // fleet.json's usersNamesKey: from now on every access change must
    // carry the users Worker's signature on its place
    pub fn set_names_key(&self, k: Option<Key>) {
        let mut pinned = self.names_key.lock().unwrap_or_else(|e| e.into_inner());
        if *pinned != k {
            // A prefix checked against another anchor must be checked again.
            self.access_checked.lock().unwrap_or_else(|e| e.into_inner()).clear();
            *pinned = k;
        }
    }

    pub fn owner(&self) -> Key {
        self.owner
    }

    pub fn admins(&self) -> &[String] {
        &self.admins
    }

    // one request, waited for no longer than this thread's budget allows
    fn send(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if !crate::budget::bounded() {
            return self.t.call(method, path, body);
        }
        let t = self.t.clone();
        let (method, path, body) = (method.to_string(), path.to_string(), body.to_vec());
        crate::budget::wait(move || t.call(&method, &path, &body)).unwrap_or_else(|| Err(crate::away::no_answer("no answer in time")))
    }

    pub(crate) fn raw(&self, method: &str, path: &str, body: &[u8]) -> Result<Value, String> {
        self.call(method, path, body)
    }

    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Value, String> {
        answer(self.send(method, path, body).map_err(|e| format!("{UNREACHABLE}: {e}"))?)
    }

    // the Worker's own word on whose fleet it serves: checked, not trusted
    pub fn info(&self) -> Result<Value, String> {
        let v = self.call("GET", "/v1/info", b"")?;
        if v["owner"].as_str() != Some(hex::encode(self.owner).as_str()) {
            return Err("the users service serves another fleet".into());
        }
        Ok(v)
    }

    // The log kept at `path` from now on: what is there is read and checked
    // once, and the Worker must go on from it. The newest signed head and any
    // proof of two histories are kept beside it (`<path>.head`).
    //
    // A damaged file is copied beside (`.bad`) and cut to the records before
    // the damage; the log is read again from there. What it held after the
    // damage is written down first (`floor`), so that neither a restart nor
    // the Worker can make less of it. With no room to write that, the file
    // stays as it is and all this is known in memory: the next start finds
    // the same. A file that cannot be read now is an error: ask again (docs/design/core-data.md, Marks).
    pub fn kept_at(mut self, path: PathBuf) -> Result<Users, String> {
        let bytes = kept_file(&path)?.unwrap_or_default();
        let mut side = match kept_file(&head_path(&path))? {
            None => Side::default(),
            Some(b) => Side::read(&b).unwrap_or_else(|| {
                eprintln!("users log head kept beside {} is damaged: the log itself is gone by", path.display());
                Side::default()
            }),
        };
        let lines: Vec<&[u8]> = bytes.split_inclusive(|c| *c == b'\n').filter_map(|l| l.strip_suffix(b"\n")).collect();
        let read: Vec<Option<Record>> = lines.iter().map(|l| serde_json::from_slice(l).ok()).collect();
        let mut known = Known { records: Vec::new(), st: State::new(self.owner), head: [0; 32], signed: None, forked: None, floor: None, unmended: None };
        let up_to: Vec<Record> = read.iter().map_while(Clone::clone).collect();
        if check_more(self.owner, &self.admins, &mut known.st, &mut known.head, 0, &up_to).is_ok() {
            known.records = up_to;
        } else {
            // one at a time, up to the damaged one
            (known.st, known.head) = (State::new(self.owner), [0; 32]);
            for (i, r) in up_to.into_iter().enumerate() {
                let (mut st, mut head) = (known.st.clone(), known.head);
                if check_more(self.owner, &self.admins, &mut st, &mut head, i as u64, std::slice::from_ref(&r)).is_err() {
                    break;
                }
                (known.st, known.head) = (st, head);
                known.records.push(r);
            }
        }
        let good = known.records.len();
        let whole: usize = lines[..good].iter().map(|l| l.len() + 1).sum();
        if good < read.len() {
            // the last record that follows from the one before it: neither
            // of the two is what was damaged. One right after the damaged
            // record is left out; a signed head tells of it, if one came
            let follows = |j: &usize| match (&read[j - 1], &read[*j]) {
                (Some(a), Some(b)) => self.links(a, b),
                _ => false,
            };
            let last = (good + 1..read.len()).rev().find(follows).and_then(|j| read[j].clone());
            if last.as_ref().map(|r| r.index) > side.floor.as_ref().map(|r| r.index) {
                side.floor = last;
            }
            eprintln!("users log kept at {} is damaged after {good} records: read again from there", path.display());
        }
        (known.signed, known.forked, known.floor) = (side.signed, side.forked, side.floor);
        // a line cut short by a crash goes the same way, without a word
        known.unmended = (whole < bytes.len()).then_some((whole, good, good < read.len()));
        if let Err(e) = put_right(&path, &mut known, &[]) {
            eprintln!("users log kept at {} not put right yet: {e}", path.display());
        }
        self.known = Mutex::new(known);
        self.file = Some(path);
        Ok(self)
    }

    // whether `b` follows from `a`: its place, its signature and the hash
    // over both, whatever the rules say of it
    fn links(&self, a: &Record, b: &Record) -> bool {
        let mut head = [0u8; 32];
        if a.index.checked_add(1) != Some(b.index) || hex::decode_to_slice(&a.hash, &mut head).is_err() {
            return false;
        }
        let checked = check_more(self.owner, &self.admins, &mut State::new(self.owner), &mut head, b.index, std::slice::from_ref(b));
        !matches!(checked, Err(Failure::Corrupt(_) | Failure::BadSignature | Failure::Malformed(_)))
    }

    // Another copy of the log to read beside the Worker (the boxes', as the
    // feed brings it): taken where it goes further under a head the Worker
    // signed, and read alone while the Worker cannot be reached
    // (each copy once: the same one given again is not added twice)
    pub fn set_copy(&self, c: std::sync::Arc<dyn LogCopy>) {
        let mut cs = self.copies.lock().unwrap_or_else(|e| e.into_inner());
        if !cs.iter().any(|x| std::sync::Arc::ptr_eq(x, &c)) {
            cs.push(c);
        }
    }

    // How many reads the Worker itself has answered: `state` also answers
    // from what is held while the Worker is out of reach, and whoever waits
    // to hear from it asks here
    pub fn answered(&self) -> u64 {
        self.answered.load(Ordering::SeqCst)
    }

    // How many entries of the log were last fetched and checked
    pub fn count(&self) -> u64 {
        self.lock().records.len() as u64
    }

    // The newest head the Worker signed that this device's log reaches
    pub fn signed_head(&self) -> Option<SignedHead> {
        self.lock().signed.clone()
    }

    // Why this device stopped trusting the users service: it was shown two
    // histories, each signed by the Worker (or one that leaves the log seen
    // here). Kept, and said on every device, until the fleet's admins act.
    pub fn forked(&self) -> Option<String> {
        self.lock().forked.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    // The log, fetched from where the last fetch ended; only the new records
    // are checked, on from the state kept. Nothing is locked while the
    // Worker is asked: two callers at once each fetch, and the second to
    // finish takes what the first did not. A copy (`set_copy`) that goes
    // further under a signed head is taken too; with the Worker out of
    // reach the copy alone is read, and with neither the log held stands.
    pub fn state(&self) -> Result<State, String> {
        let names = *self.names_key.lock().unwrap_or_else(|e| e.into_inner());
        self.state_with(names)
    }

    /// The log as the Worker has it now, or an error: never what was held or
    /// copied while the Worker is out of reach. For what a day-old log would
    /// judge wrongly for good
    pub fn state_now(&self) -> Result<State, String> {
        let names = *self.names_key.lock().unwrap_or_else(|e| e.into_inner());
        self.forked().map_or(Ok(()), |why| Err(format!("{FORKED} ({why})")))?;
        let from = self.lock().records.len();
        let (new, signed) = self.fetch_worker(from)?;
        self.take(names, from, &new, signed.as_ref(), false)?;
        self.decided(names, SHORTER)?;
        *self.read_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(now());
        self.answered.fetch_add(1, Ordering::SeqCst);
        self.decided(names, SHORTER)
    }

    // `state`, with the names key a caller holds pinned for its whole check
    // (access.rs holds the lock meanwhile)
    pub(crate) fn state_with(&self, names: Option<Key>) -> Result<State, String> {
        self.forked().map_or(Ok(()), |why| Err(format!("{FORKED} ({why})")))?;
        let from = self.lock().records.len();
        let worker = self.fetch_worker(from);
        if let Ok((new, signed)) = &worker {
            self.take(names, from, new, signed.as_ref(), false)?;
        }
        let copied = self.take_copy(names);
        self.decided(names, if worker.is_ok() { SHORTER } else { MENDING })?;
        match worker {
            Ok(_) => {
                *self.read_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(now());
                self.answered.fetch_add(1, Ordering::SeqCst);
                self.decided(names, SHORTER)
            }
            // the Worker out of reach: the copy, or what was checked before,
            // while that is at most a day old (the newest signed head's time,
            // or the last read of the Worker); older, nothing is decided on it
            // (`display_state` still shows it)
            Err(e) if e.starts_with(UNREACHABLE) && (copied.unwrap_or(false) || from > 0) => {
                let at = self.fresh_at();
                if at.is_none_or(|at| now().saturating_sub(at) > HEARTBEAT_GAP) {
                    return Err(format!("{e}, and the log this device holds is more than a day old"));
                }
                self.decided(names, MENDING)
            }
            Err(e) => Err(e),
        }
    }

    // The state held, for whoever decides on it: the one way out. Not while
    // there is proof of two histories, and not while the log here is less
    // than this device has seen: the record kept from before damage to its
    // file (`floor`), and the newest head the Worker signed. `short` says why
    fn decided(&self, names: Option<Key>, short: &str) -> Result<State, String> {
        let mut k = self.lock();
        if let Some(why) = &k.forked {
            return Err(format!("{FORKED} ({why})"));
        }
        self.only_signed(&mut k, names);
        let mut parts = None;
        if let Some(f) = k.floor.clone() {
            match k.records.get(f.index as usize) {
                None => return Err(short.into()),
                Some(r) if *r == f => {
                    k.floor = None;
                    self.keep_side(&k);
                }
                Some(_) => parts = Some(f.index),
            }
        }
        if let Some(s) = k.signed.as_ref().filter(|_| names.is_some() && parts.is_none()) {
            if (k.records.len() as u64) < s.count {
                return Err(short.into());
            }
            parts = s.parts(&k.records).then_some(s.count);
        }
        let Some(at) = parts else { return Ok(k.st.clone()) };
        drop(k);
        Err(self.fork(format!("record {at} is another than this device holds proof of")))
    }

    // a kept head the names key did not sign is a damaged one, and proves
    // nothing against anybody
    fn only_signed(&self, k: &mut Known, names: Option<Key>) {
        if names.is_some_and(|n| k.signed.as_ref().is_some_and(|s| !s.valid(&self.owner, &n))) {
            eprintln!("users log: the head kept here is not one the users service signed; passed over");
            k.signed = None;
        }
    }

    // how new the log held is: the newest signed head's time, or the last
    // read of the Worker on this device's clock
    fn fresh_at(&self) -> Option<u64> {
        let signed = self.lock().signed.as_ref().map(|h| h.at);
        signed.max(*self.read_at.lock().unwrap_or_else(|e| e.into_inner()))
    }

    // The log held, for showing only (never for deciding): and whether it is
    // older than a day, so the screen says it may be out of date
    pub fn display_state(&self) -> (State, bool) {
        let stale = self.fresh_at().is_none_or(|at| now().saturating_sub(at) > HEARTBEAT_GAP);
        let k = self.lock();
        let less = k.floor.is_some() || k.signed.as_ref().is_some_and(|s| (k.records.len() as u64) < s.count);
        (k.st.clone(), stale || less)
    }

    // the Worker's records from `from` on, and the head it signed with them
    fn fetch_worker(&self, from: usize) -> Result<(Vec<Record>, Option<SignedHead>), String> {
        let mut new: Vec<Record> = Vec::new();
        let mut signed: Option<SignedHead>;
        loop {
            // fresh: past the Worker's kept answers (answers.rs), so a device
            // reads its own writes at once
            let at = from + new.len();
            let r = self
                .send("GET", &format!("/v1/log?from={at}&limit={PAGE}&fresh=1"), b"")
                .map_err(|e| format!("{UNREACHABLE}: {e}"))?;
            // the server or its edge failing says nothing about the log: no
            // answer, so the log held stands as when it is out of reach
            if r.status >= 500 {
                return Err(format!("{UNREACHABLE}: it failed ({})", r.status));
            }
            // an answer cut off, or someone else's page (a network's sign-in),
            // is no answer either
            let v = answer(r).map_err(|e| if e == GARBLED { format!("{UNREACHABLE}: {e}") } else { e })?;
            let page: Vec<Record> = serde_json::from_value(v["entries"].clone())
                .map_err(|_| "the users service's log is not a log")?;
            let count = v["count"].as_u64().unwrap_or(0);
            if count < from as u64 {
                return Err(SHORTER.into());
            }
            signed = match v.get("signed") {
                None | Some(Value::Null) => None,
                Some(h) => Some(serde_json::from_value::<SignedHead>(h.clone()).map_err(|_| "the users service's head is not one")?),
            };
            let got = page.len();
            new.extend(page);
            if got == 0 || (from + new.len()) as u64 >= count {
                break;
            }
        }
        Ok((new, signed))
    }

    // the copy's records past what is held, taken when they check under its
    // signed head; whether anything was taken
    fn take_copy(&self, names: Option<Key>) -> Result<bool, String> {
        let copies = self.copies.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut took = false;
        for c in copies {
            match self.take_one(names, c.as_ref()) {
                Ok(t) => took |= t,
                // one copy's fault is that copy's: a fork stops everything
                Err(e) if self.forked().is_some() => return Err(e),
                Err(_) => {}
            }
        }
        Ok(took)
    }

    // The log from one copy, once (the boxes' pages, read by a device the
    // Worker cannot reach): taken as any copy is, and decided on only while
    // its newest signed head is at most a day old
    pub fn read_copy(&self, c: &dyn LogCopy) -> Result<State, String> {
        let names = *self.names_key.lock().unwrap_or_else(|e| e.into_inner());
        self.take_one(names, c)?;
        self.decided(names, MENDING)?;
        if self.fresh_at().is_none_or(|at| now().saturating_sub(at) > HEARTBEAT_GAP) {
            return Err("the users service cannot be reached, and no newer log than a day old is at hand".into());
        }
        self.decided(names, MENDING)
    }

    fn take_one(&self, names: Option<Key>, c: &dyn LogCopy) -> Result<bool, String> {
        let from = self.lock().records.len();
        if c.forked() {
            return Err(self.fork("the boxes hold proof the users service signed two histories".into()));
        }
        let Some((new, signed)) = c.log_after(from as u64) else { return Ok(false) };
        if signed.count <= from as u64 {
            // nothing further; but a head that parts from the log here is a fork
            self.take(names, from, &[], Some(&signed), true)?;
            return Ok(false);
        }
        self.take(names, from, &new, Some(&signed), true)?;
        Ok(self.count() > from as u64)
    }

    // `new`, the records from `from` on, checked on from the state held and
    // taken: with a names key pinned, only up to a head it signed (`must`:
    // a copy, which counts only so). A signed head the log held parts from
    // is kept as proof of two histories.
    fn take(&self, names: Option<Key>, from: usize, new: &[Record], signed: Option<&SignedHead>, must: bool) -> Result<(), String> {
        let signed = match (names, signed) {
            (Some(n), Some(h)) if h.valid(&self.owner, &n) => Some(h.clone()),
            (Some(_), Some(_)) => return Err("the users log's head is not signed by the users service's names key".into()),
            (_, None) if must => return Ok(()),
            (None, Some(_)) if must => return Ok(()),
            _ => None,
        };
        self.only_signed(&mut self.lock(), names);
        // only what the signed head covers counts
        let end = signed.as_ref().map_or(from + new.len(), |h| (h.count as usize).clamp(from, from + new.len()));
        let new = &new[..end - from];
        if let Some(h) = &signed {
            // a copy's records count only once they reach its head
            let reaches = end as u64 == h.count && new.last().is_none_or(|r| r.hash == h.hash && r.at == h.at);
            if must && !reaches && !new.is_empty() {
                return Ok(());
            }
            if (end as u64 == h.count) && !reaches {
                return Err("the users service's records do not reach the head it signed with them".into());
            }
        }
        loop {
            let (have, mut st, mut head) = {
                let k = self.lock();
                let have = k.records.len();
                // what both hold must be the same records
                if (from..have.min(end)).any(|i| k.records[i] != new[i - from]) {
                    drop(k);
                    return Err(self.fork("two copies hold other records at one place".into()));
                }
                if have >= end || have < from {
                    break;
                }
                (have, k.st.clone(), k.head)
            };
            let rest = &new[have - from..];
            if let Err(f) = check_more(self.owner, &self.admins, &mut st, &mut head, have as u64, rest) {
                // records that do not chain onto the last held: the same
                // place as one seen here, holding another record
                if have > 0 && rest[0].index == have as u64 && self.parted_at(have - 1)? {
                    return Err(self.fork("the users service's records leave the log seen here".into()));
                }
                return Err(format!("the users service's log does not check out: {}", f.message()));
            }
            let mut k = self.lock();
            if k.records.len() == have {
                self.keep(&mut k, rest);
                k.records.extend_from_slice(rest);
                k.st = st;
                k.head = head;
                break;
            }
            // another fetch moved the log on meanwhile: compared again, from it
        }
        self.note_head(signed)
    }

    // a signed head taken: kept when newer and on the log, else proof of a fork
    fn note_head(&self, signed: Option<SignedHead>) -> Result<(), String> {
        let Some(h) = signed else { return Ok(()) };
        let mut k = self.lock();
        // the head held is let go for a newer one only when the log goes
        // through it: after damage the log was read again, and may be another
        if let Some(s) = k.signed.as_ref().filter(|s| s.parts(&k.records)) {
            let at = s.count;
            drop(k);
            return Err(self.fork(format!("record {at} is another than this device holds proof of")));
        }
        if h.parts(&k.records) || k.signed.as_ref().is_some_and(|s| heads_part(s, &h)) {
            drop(k);
            return Err(self.fork(format!("the users service signed two heads at record {}", h.count)));
        }
        if h.on(&k.records) && k.signed.as_ref().is_none_or(|s| s.count < h.count) {
            k.signed = Some(h);
            self.keep_side(&k);
        }
        Ok(())
    }

    // proof of two histories, kept: from now on nothing more is taken
    fn fork(&self, why: String) -> String {
        let mut k = self.lock();
        if k.forked.is_none() {
            k.forked = Some(why.clone());
            self.keep_side(&k);
        }
        format!("{FORKED} ({why})")
    }

    fn keep_side(&self, k: &Known) {
        let Some(path) = &self.file else { return };
        if let Err(e) = Side::of(k).write(path) {
            eprintln!("users log head not kept beside {}: {e}", path.display());
        }
    }

    // whether the Worker's record at `i` is not the one checked here
    fn parted_at(&self, i: usize) -> Result<bool, String> {
        let v = self.call("GET", &format!("/v1/log?from={i}&limit=1&fresh=1"), b"")?;
        let page: Vec<Record> = serde_json::from_value(v["entries"].clone())
            .map_err(|_| "the users service's log is not a log")?;
        let k = self.lock();
        Ok(page.first().is_some_and(|r| k.records.get(i) != Some(r)))
    }

    // records just checked, added to the file (under the log's lock, so the
    // file holds them in order)
    fn keep(&self, k: &mut Known, records: &[Record]) {
        let Some(path) = &self.file else { return };
        // a first run reads the log before anything else made the folder: a
        // record not written there leaves a gap the next start cannot replay
        let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);
        let wrote = folder.and_then(|_| {
            if k.unmended.is_some() {
                return put_right(path, k, records);
            }
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
            f.write_all(&lines_of(records))?;
            f.sync_data()
        });
        if let Err(e) = wrote {
            eprintln!("users log not kept at {}: {e}", path.display());
        }
    }

    // the mail key last seen per member, its sequence and generation first, to
    // keep across runs (the app keeps them in its data folder)
    pub fn mail_keys_seen(&self) -> Vec<(Key, u64, u64, Option<Key>)> {
        self.seen_keys
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(k, (s, g, key))| (*k, *s, *g, *key))
            .collect()
    }

    pub fn remember_mail_keys(&self, seen: &[(Key, u64, u64, Option<Key>)]) {
        let mut m = self.seen_keys.lock().unwrap_or_else(|e| e.into_inner());
        for (k, s, g, key) in seen {
            let e = m.entry(*k).or_insert((*s, *g, *key));
            // what this run saw itself is the newer of the same generation
            if *g > e.1 || (*g == e.1 && *s > e.0 && e.2.is_none()) {
                *e = (*s, *g, *key);
            }
        }
    }

    pub fn records(&self) -> Vec<Record> {
        self.lock().records.clone()
    }

    pub fn signed(&self, act: &Act, by: &dyn Speaker) -> Signed {
        let sig = by.sign(&signed_bytes(&self.owner, act, &by.public()));
        request(act, &by.public(), &Sig::Ed(sig))
    }

    // what an admin's SSH key signs for the fleet's key (`ssh-keygen -Y sign`)
    pub fn admin_bytes(&self, act: &Act) -> Vec<u8> {
        signed_bytes(&self.owner, act, &self.owner)
    }

    pub fn admin_signed(&self, act: &Act, armour: String) -> Signed {
        request(act, &self.owner, &Sig::Ssh(armour))
    }

    pub fn proof(&self, account: &Key, w: &Way, key: &dyn Speaker) -> String {
        hex::encode(key.sign(&way_bytes(&self.owner, account, w)))
    }

    pub fn root_proof(&self, account: &Key, root: &dyn Speaker) -> String {
        hex::encode(root.sign(&root_bytes(&self.owner, account, &root.public())))
    }

    pub fn submit(&self, entries: Vec<Signed>, extra: Value) -> Result<Vec<Record>, String> {
        let mut b = json!({ "entries": entries });
        if let Value::Object(m) = extra {
            for (k, v) in m {
                b[k] = v;
            }
        }
        let v = self.call("POST", "/v1/batch", b.to_string().as_bytes())?;
        serde_json::from_value(v["entries"].clone()).map_err(|_| "an odd answer".into())
    }

    pub fn next_names_seq(st: &State, account: &Key) -> u64 {
        last_seq(&st.names.counters, account) + 1
    }

    pub fn next_signin_seq(st: &State, account: &Key) -> u64 {
        signin::find(&st.signin, account).map_or(1, |i| st.signin.accounts[i].last + 1)
    }

    fn names_act(signer: Key, seq: u64, action: Action) -> Act {
        Act::Names(Entry {
            signer,
            seq,
            action,
            at: 0,
        })
    }

    // the account a key speaks for: its root or a listed way
    pub fn account_of_way(st: &State, key: &Key) -> Option<Key> {
        st.signin
            .accounts
            .iter()
            .find(|w| signin::speaks(w, key))
            .map(|w| w.account)
    }

    // Hold a name for 30 minutes with the invite's key; when it ends
    pub fn hold(&self, invite: &dyn Speaker, name: &str) -> Result<u64, String> {
        let n = Name::new(name.as_bytes()).ok_or(
            "a username is 2 to 39 lowercase letters, numbers and single hyphens, not a reserved word, and holds no word like commonty, admin, support, security or official",
        )?;
        let sig = invite.sign(&hold_bytes(&self.owner, &invite.public(), n.bytes()));
        let v = self.call(
            "POST",
            "/v1/hold",
            json!({ "invite": hex::encode(invite.public()), "name": name,
                    "signature": hex::encode(sig) })
            .to_string()
            .as_bytes(),
        )?;
        v["until"].as_u64().ok_or_else(|| "an odd answer".into())
    }

    // Sign-up: the held name claimed with the invite's key and the ways in
    // registered, at once: the recovery key's root, this device. From then
    // on the invite's key speaks for nobody.
    pub fn sign_up(
        &self,
        invite: &dyn Speaker,
        name: &str,
        root: &dyn Speaker,
        device: &dyn Speaker,
        email: Option<&str>,
    ) -> Result<Key, String> {
        let n = Name::new(name.as_bytes()).ok_or("that username is not allowed")?;
        let account = invite.public();
        let st = self.state()?;
        let claim = self.signed(
            &Self::names_act(account, Self::next_names_seq(&st, &account), Action::Claim(n)),
            invite,
        );
        let w = Way {
            key: device.public(),
            kind: signin::DEVICE,
        };
        let reg_act = Act::SignIn(Step {
            account,
            by: account,
            seq: 1,
            change: Change::Register(root.public(), w),
            proven: true,
            at: 0,
        });
        let mut reg = self.signed(&reg_act, invite);
        reg.proof = Some(self.proof(&account, &w, device));
        reg.root_proof = Some(self.root_proof(&account, root));
        let extra = match email {
            Some(e) => json!({ "email": e }),
            None => json!({}),
        };
        self.submit(vec![claim, reg], extra)?;
        Ok(account)
    }

    // a way in added by one already in, co-signed by the new way's own key
    pub fn add_way(
        &self,
        account: &Key,
        by: &dyn Speaker,
        way: &dyn Speaker,
        kind: u8,
        password: Option<(&[u8], &str)>,
    ) -> Result<(), String> {
        let st = self.state()?;
        let w = Way {
            key: way.public(),
            kind,
        };
        let act = Act::SignIn(Step {
            account: *account,
            by: by.public(),
            seq: Self::next_signin_seq(&st, account),
            change: Change::Add(w),
            proven: true,
            at: 0,
        });
        let mut s = self.signed(&act, by);
        s.proof = Some(self.proof(account, &w, way));
        let extra = match password {
            Some((up, cid)) => json!({ "password": B64.encode(up), "password_cid": cid }),
            None => json!({}),
        };
        self.submit(vec![s], extra).map(|_| ())
    }

    // A device way added, signed now against the log held (the Worker's, or
    // a copy's while it is out of reach) and not sent: the caller sends it
    // (`send_signed`) now or, with the Worker out of reach, once it is back.
    // Only the Worker orders it; nothing else does (accounts.md, Names: copies)
    pub fn add_device_signed(&self, st: &State, account: &Key, by: &dyn Speaker, way: &dyn Speaker) -> Signed {
        let w = Way { key: way.public(), kind: signin::DEVICE };
        let act = Act::SignIn(Step {
            account: *account,
            by: by.public(),
            seq: Self::next_signin_seq(st, account),
            change: Change::Add(w),
            proven: true,
            at: 0,
        });
        let mut s = self.signed(&act, by);
        s.proof = Some(self.proof(account, &w, way));
        s
    }

    // `add_way_proven`'s step, signed against the log held and not sent
    pub fn add_way_proven_signed(&self, st: &State, account: &Key, by: &dyn Speaker, w: Way, proof: String) -> Signed {
        let act = Act::SignIn(Step {
            account: *account,
            by: by.public(),
            seq: Self::next_signin_seq(st, account),
            change: Change::Add(w),
            proven: true,
            at: 0,
        });
        let mut s = self.signed(&act, by);
        s.proof = Some(proof);
        s
    }

    // whether an error is the Worker out of reach (and not its refusal)
    pub fn unreachable(e: &str) -> bool {
        e.starts_with(UNREACHABLE)
    }

    // the same with a co-signature made elsewhere (a new device's, through the mailbox)
    pub fn add_way_proven(
        &self,
        account: &Key,
        by: &dyn Speaker,
        w: Way,
        proof: String,
    ) -> Result<(), String> {
        let st = self.state()?;
        let act = Act::SignIn(Step {
            account: *account,
            by: by.public(),
            seq: Self::next_signin_seq(&st, account),
            change: Change::Add(w),
            proven: true,
            at: 0,
        });
        let mut s = self.signed(&act, by);
        s.proof = Some(proof);
        self.submit(vec![s], json!({})).map(|_| ())
    }

    // The recovery key replaced (docs/design/accounts.md, Losing things): the
    // step the root in force signs, the new root and a vouched way of this
    // account (this device) co-sign, made now and sent by `send_signed`, so
    // it can wait on the device until taken
    pub fn rotate_root_signed(
        &self,
        account: &Key,
        old: &dyn Speaker,
        new: &dyn Speaker,
        witness: &dyn Speaker,
    ) -> Result<Signed, String> {
        let st = self.state()?;
        let i = signin::find(&st.signin, account).ok_or("that account has no ways in")?;
        if st.signin.accounts[i].root != old.public() {
            return Err("that is not this account's recovery key".into());
        }
        // a rotation's number is the log time it is good until: a day from
        // now, or from the log's last time where this device's clock is behind
        let device_now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let log_now = self.records().last().map_or(0, |r| r.at);
        let seq = device_now.max(log_now) + ROTATION_GOOD_FOR;
        let act = Act::SignIn(Step {
            account: *account,
            by: old.public(),
            seq,
            change: Change::Root(new.public(), witness.public()),
            proven: true,
            at: 0,
        });
        let mut s = self.signed(&act, old);
        let msg = rotate_bytes(&self.owner, account, &old.public(), &new.public(), &witness.public(), seq);
        s.root_proof = Some(hex::encode(new.sign(&msg)));
        s.proof = Some(hex::encode(witness.sign(&msg)));
        Ok(s)
    }

    // A vouched device asks to replace a lost recovery key with `new`, which
    // co-signs; it completes after signin::WAIT (rotate_root_by_device)
    pub fn ask_root(&self, account: &Key, by: &dyn Speaker, new: &dyn Speaker) -> Result<(), String> {
        let st = self.state()?;
        let seq = Self::next_signin_seq(&st, account);
        let act = Act::SignIn(Step {
            account: *account,
            by: by.public(),
            seq,
            change: Change::AskRoot(new.public()),
            proven: true,
            at: 0,
        });
        let mut s = self.signed(&act, by);
        let msg = commonty_accounts_worker::wire::ask_root_bytes(&self.owner, account, &by.public(), &new.public(), seq);
        s.root_proof = Some(hex::encode(new.sign(&msg)));
        self.submit(vec![s], json!({})).map(|_| ())
    }

    // any device of the account, or the recovery key, calls that ask off
    pub fn cancel_root(&self, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        let st = self.state()?;
        let act = Act::SignIn(Step {
            account: *account,
            by: by.public(),
            seq: Self::next_signin_seq(&st, account),
            change: Change::CancelRoot,
            proven: true,
            at: 0,
        });
        self.submit(vec![self.signed(&act, by)], json!({})).map(|_| ())
    }

    // The ask completed by the device that made it, once the wait is over:
    // the rotation step as the root would sign it, by the device, witnessed
    // by itself, co-signed by the new key (its number as rotate_root_signed's)
    pub fn rotate_root_by_device(&self, account: &Key, me: &dyn Speaker, new: &dyn Speaker) -> Result<Signed, String> {
        let st = self.state()?;
        let i = signin::find(&st.signin, account).ok_or("that account has no ways in")?;
        match st.signin.accounts[i].root_ask {
            Some(r) if r.by == me.public() && r.new == new.public() && r.old == st.signin.accounts[i].root => {}
            _ => return Err("no replacement of the recovery key by this device is waiting".into()),
        }
        let device_now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // the Worker's own time too: the ask was a week ago, and the log may
        // hold nothing since
        let log_now = self.records().last().map_or(0, |r| r.at);
        let worker_now = self.info().ok().and_then(|v| v["now"].as_u64()).unwrap_or(0);
        let seq = device_now.max(log_now).max(worker_now) + ROTATION_GOOD_FOR;
        let act = Act::SignIn(Step {
            account: *account,
            by: me.public(),
            seq,
            change: Change::RootByDevice(new.public()),
            proven: true,
            at: 0,
        });
        let mut s = self.signed(&act, me);
        let msg = rotate_bytes(&self.owner, account, &me.public(), &new.public(), &me.public(), seq);
        s.root_proof = Some(hex::encode(new.sign(&msg)));
        Ok(s)
    }

    // a vouched way cancels every removal of a vouched way the root or an
    // unvouched way asked for
    pub fn contest(&self, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        let st = self.state()?;
        let act = Act::SignIn(Step {
            account: *account,
            by: by.public(),
            seq: Self::next_signin_seq(&st, account),
            change: Change::Contest,
            proven: true,
            at: 0,
        });
        self.submit(vec![self.signed(&act, by)], json!({})).map(|_| ())
    }

    // A record signed earlier, sent as it is; one the checked log already
    // holds counts as sent
    pub fn send_signed(&self, s: &Signed) -> Result<(), String> {
        let _ = self.state()?;
        if self.holds(s) {
            return Ok(());
        }
        match self.submit(vec![s.clone()], json!({})) {
            Ok(_) => Ok(()),
            Err(e) => {
                let _ = self.state()?;
                if self.holds(s) {
                    Ok(())
                } else {
                    Err(e)
                }
            }
        }
    }

    fn holds(&self, s: &Signed) -> bool {
        self.lock().records.iter().any(|r| r.signed == *s)
    }

    // a way cut off: the Worker refuses it from this record on, for good
    pub fn remove_way(&self, account: &Key, by: &dyn Speaker, key: &Key) -> Result<(), String> {
        let st = self.state()?;
        let act = Act::SignIn(Step {
            account: *account,
            by: by.public(),
            seq: Self::next_signin_seq(&st, account),
            change: Change::Remove(*key),
            proven: true,
            at: 0,
        });
        self.submit(vec![self.signed(&act, by)], json!({}))
            .map(|_| ())
    }

    // the recovery key calls off a removal asked of `key`
    pub fn cancel_removal(&self, account: &Key, root: &dyn Speaker, key: &Key) -> Result<(), String> {
        let st = self.state()?;
        let act = Act::SignIn(Step {
            account: *account,
            by: root.public(),
            seq: Self::next_signin_seq(&st, account),
            change: Change::Cancel(*key),
            proven: true,
            at: 0,
        });
        self.submit(vec![self.signed(&act, root)], json!({})).map(|_| ())
    }

    // a vouched way disputes another device's ask to remove `key`
    pub fn dispute_removal(&self, account: &Key, by: &dyn Speaker, key: &Key) -> Result<(), String> {
        let st = self.state()?;
        let act = Act::SignIn(Step {
            account: *account,
            by: by.public(),
            seq: Self::next_signin_seq(&st, account),
            change: Change::Dispute(*key),
            proven: true,
            at: 0,
        });
        self.submit(vec![self.signed(&act, by)], json!({})).map(|_| ())
    }

    // "signed in today", at most once a day (organisations count it as active)
    pub fn heartbeat_if_due(&self, account: &Key, by: &dyn Speaker, now: u64) -> Result<bool, String> {
        let st = self.state()?;
        let Some(i) = commonty_accounts_core::log::account_of(&st.names.accounts, account) else {
            return Ok(false);
        };
        if now < st.names.accounts[i].seen.saturating_add(HEARTBEAT_GAP) {
            return Ok(false);
        }
        let act = Self::names_act(*account, Self::next_names_seq(&st, account), Action::Heartbeat);
        self.submit(vec![self.signed(&act, by)], json!({}))?;
        Ok(true)
    }

    // an admin's invite, through one of its account's ways
    pub fn invite(
        &self,
        account: &Key,
        by: &dyn Speaker,
        invite: &Key,
        email: Option<&str>,
        code: Option<&str>,
    ) -> Result<(), String> {
        let st = self.state()?;
        let act = Self::names_act(*account, Self::next_names_seq(&st, account), Action::Invite(*invite));
        let mut extra = json!({});
        if let Some(e) = email {
            extra["email"] = json!(e);
        }
        if let Some(c) = code {
            extra["code"] = json!(c);
        }
        self.submit(vec![self.signed(&act, by)], extra).map(|_| ())
    }

    // an admin proposes `target` as an admin; the fleet's owner approves it in
    // the same submission (proposing first if nobody has). Returns whether it
    // is an admin now, not only proposed
    pub fn make_admin(&self, account: &Key, by: &dyn Speaker, target: &Key) -> Result<bool, String> {
        let st = self.state()?;
        let owner = st.names.owner == *account;
        let proposed = st.names.proposed.contains(target);
        let mut seq = Self::next_names_seq(&st, account);
        let mut entries = Vec::new();
        if !proposed {
            entries.push(self.signed(&Self::names_act(*account, seq, Action::ProposeAdmin(*target)), by));
            seq += 1;
        }
        if owner {
            entries.push(self.signed(&Self::names_act(*account, seq, Action::ApproveAdmin(*target)), by));
        }
        if entries.is_empty() {
            return Ok(false);
        }
        self.submit(entries, json!({}))?;
        Ok(owner)
    }

    // one names-log action by this admin, alone
    fn admin_act(&self, account: &Key, by: &dyn Speaker, action: Action) -> Result<(), String> {
        let st = self.state()?;
        let act = Self::names_act(*account, Self::next_names_seq(&st, account), action);
        self.submit(vec![self.signed(&act, by)], json!({})).map(|_| ())
    }

    // an admin takes back an open invite: its code stops working
    pub fn cancel_invite(&self, account: &Key, by: &dyn Speaker, invite: &Key) -> Result<(), String> {
        self.admin_act(account, by, Action::CancelInvite(*invite))
    }

    // an admin makes another admin a member again (never the owner)
    pub fn make_member(&self, account: &Key, by: &dyn Speaker, target: &Key) -> Result<(), String> {
        self.admin_act(account, by, Action::Demote(*target))
    }

    // an admin removes a member from the fleet (never the owner): its ways
    // stop working everywhere, its names stay held
    pub fn remove_member(&self, account: &Key, by: &dyn Speaker, target: &Key) -> Result<(), String> {
        self.admin_act(account, by, Action::Remove(*target))
    }

    fn policy_act(&self, account: &Key, by: &dyn Speaker, target: &Key, change: commonty_accounts_core::policy::Change) -> Result<(), String> {
        use commonty_accounts_core::policy;
        let st = self.state()?;
        let seq = policy::current(&st.policies, target).revision.checked_add(1).ok_or("policy revision exhausted")?;
        let act = Act::Policy(policy::Entry { signer: *account, target: *target, seq, change });
        self.submit(vec![self.signed(&act, by)], json!({})).map(|_| ())
    }

    pub fn ban_member(&self, account: &Key, by: &dyn Speaker, target: &Key) -> Result<(), String> {
        let at = self.info()?["now"].as_u64().ok_or("users service omitted its time")?;
        self.policy_act(account, by, target, commonty_accounts_core::policy::Change::Ban { at })
    }

    pub fn extend_export(&self, account: &Key, by: &dyn Speaker, target: &Key, deadline: u64) -> Result<(), String> {
        self.policy_act(account, by, target, commonty_accounts_core::policy::Change::Extend { deadline })
    }

    // Closing the account (docs/design/accounts.md, Closing an account):
    // signed by its recovery key, the root in force; a device's key is
    // refused. For 90 days it can be restored, then it expires
    pub fn close_account(&self, account: &Key, root: &dyn Speaker) -> Result<(), String> {
        self.closing_act(account, root, commonty_accounts_worker::closing::Change::Close)
    }

    // a closed account opened again, within its 90 days: by the recovery key
    // or any way of the account that may grant
    pub fn restore_account(&self, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        self.closing_act(account, by, commonty_accounts_worker::closing::Change::Restore)
    }

    fn closing_act(&self, account: &Key, by: &dyn Speaker, change: commonty_accounts_worker::closing::Change) -> Result<(), String> {
        let st = self.state()?;
        let seq = commonty_accounts_worker::closing::current(&st.closing, account).revision.saturating_add(1);
        let act = Act::Closing(commonty_accounts_worker::closing::Entry { account: *account, by: by.public(), seq, change, at: 0 });
        self.submit(vec![self.signed(&act, by)], json!({})).map(|_| ())
    }

    pub fn purge_member(&self, account: &Key, by: &dyn Speaker, target: &Key) -> Result<(), String> {
        let at = self.info()?["now"].as_u64().ok_or("users service omitted its time")?;
        self.policy_act(account, by, target, commonty_accounts_core::policy::Change::Purge { at })
    }

    // the open invites, with the address each went to and when, for an admin
    pub fn open_invites(&self, account: &Key, by: &dyn Speaker, now: u64) -> Result<Vec<OpenInvite>, String> {
        let sig = by.sign(&commonty_accounts_worker::wire::invites_bytes(&self.owner, account, &by.public(), now));
        let v = self.call(
            "POST",
            "/v1/invites",
            json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "at": now,
                    "signature": hex::encode(sig) })
            .to_string()
            .as_bytes(),
        )?;
        v.as_array()
            .ok_or("the users service's invites are not a list")?
            .iter()
            .map(|i| {
                Ok(OpenInvite {
                    key: hex32(i["key"].as_str().unwrap_or_default())?,
                    email: i["email"].as_str().map(String::from),
                    at: i["at"].as_u64(),
                })
            })
            .collect()
    }

    // the fleet's TMDB read token, handed to this way of a member now; none
    // when the Worker has none (movies.md, Metadata)
    pub fn tmdb_token(&self, account: &Key, by: &dyn Speaker, now: u64) -> Result<Option<String>, String> {
        let sig = by.sign(&commonty_accounts_worker::wire::tmdb_bytes(&self.owner, account, &by.public(), now));
        let body = json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "at": now,
                           "signature": hex::encode(sig) })
            .to_string();
        let r = self.send("POST", "/v1/tmdb", body.as_bytes())?;
        if r.status == 404 {
            return Ok(None);
        }
        let v = answer(r)?;
        let t = v["token"].as_str().unwrap_or_default();
        if t.is_empty() || t.len() > 4096 || !t.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("the users service's TMDB token is not one".into());
        }
        Ok(Some(t.to_string()))
    }

    // the account's outside address, changed on its own; the old one is told
    pub fn change_email(&self, account: &Key, by: &dyn Speaker, seq: u64, email: &str) -> Result<(), String> {
        let sig = by.sign(&commonty_accounts_worker::wire::email_bytes(
            &self.owner,
            account,
            &by.public(),
            seq,
            email,
        ));
        self.call(
            "POST",
            "/v1/email",
            json!({ "account": hex::encode(account), "email": email, "by": hex::encode(by.public()),
                    "seq": seq, "signature": hex::encode(sig) })
            .to_string()
            .as_bytes(),
        )
        .map(|_| ())
    }

    // the account's mail key as last published: (generation, key, sequence)
    pub fn mail_key(&self, account: &Key) -> Result<Option<(u64, Key, u64)>, String> {
        let r = self.send("GET", &format!("/v1/mail-key/{}", hex::encode(account)), b"")?;
        if r.status == 404 {
            return Ok(None);
        }
        let v = answer(r)?;
        Ok(Some((
            v["gen"].as_u64().unwrap_or(0),
            hex32(v["key"].as_str().unwrap_or_default())?,
            v["seq"].as_u64().unwrap_or(0),
        )))
    }

    // A member's mail key as its own device signed it, checked here against
    // the verified log: the publisher is the account's root or one of its
    // devices now, and the signature is over this very key. A sender seals
    // only to such a key, whatever the users or mail Worker says.
    pub fn verified_mail_key(&self, st: &State, account: &Key) -> Result<(u64, Key), String> {
        // (no answer is told apart from a no; `answered` counts reads of the log alone)
        let r = self.send("GET", &format!("/v1/mail-key/{}", hex::encode(account)), b"").map_err(|e| format!("{UNREACHABLE}: {e}"))?;
        if r.status == 404 {
            return Err("that member cannot receive mail yet".into());
        }
        let v = answer(r)?;
        let gen = v["gen"].as_u64().ok_or("an odd answer")?;
        let key = hex32(v["key"].as_str().unwrap_or_default())?;
        let seq = v["seq"].as_u64().ok_or("an odd answer")?;
        let by = hex32(v["by"].as_str().unwrap_or_default())?;
        let mut sig = [0u8; 64];
        hex::decode_to_slice(v["sig"].as_str().unwrap_or_default(), &mut sig)
            .map_err(|_| "the mail key is not signed")?;
        let i = signin::find(&st.signin, account).ok_or("that account has no ways in")?;
        let w = &st.signin.accounts[i];
        let device = w.root == by || w.ways.iter().any(|x| x.key == by && x.kind == signin::DEVICE);
        if !device {
            return Err("that mail key was not published by one of the member's devices".into());
        }
        let msg = commonty_accounts_worker::mailside::mail_key_bytes(&self.owner, account, &by, seq, gen, &key);
        let ok = ed25519_dalek::VerifyingKey::from_bytes(&by)
            .and_then(|k| k.verify_strict(&msg, &ed25519_dalek::Signature::from_bytes(&sig)))
            .is_ok();
        if !ok {
            return Err("that mail key's signature does not check out".into());
        }
        // never back: a replayed older key (an earlier generation, from a
        // device listed then) is refused once a newer one was seen. The count
        // starts again when the key goes with the device that published it: a
        // newer generation counts whatever it is, and so does the same key;
        // the count that is remembered is the one seen last
        let mut seen = self.seen_keys.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((s, g, k)) = seen.get(account) {
            let same = *k == Some(key) || seq > *s || (seq == *s && k.is_none());
            if gen < *g || (gen == *g && !same) {
                return Err("that mail key is older than one seen before: not sent".into());
            }
        }
        seen.insert(*account, (seq, gen, Some(key)));
        Ok((gen, key))
    }

    // The account's mail key (commonty-mail's keys::mail_public of its
    // current generation), for the mail Worker's names table; only when it moved
    pub fn publish_mail_key(&self, account: &Key, by: &dyn Speaker, gen: u64, key: &Key) -> Result<bool, String> {
        let seq = match self.mail_key(account)? {
            Some((g, k, _)) if g == gen && k == *key => return Ok(false),
            Some((_, _, s)) => s + 1,
            None => 1,
        };
        let sig = by.sign(&commonty_accounts_worker::mailside::mail_key_bytes(
            &self.owner,
            account,
            &by.public(),
            seq,
            gen,
            key,
        ));
        self.call(
            "POST",
            "/v1/mail-key",
            json!({ "account": hex::encode(account), "gen": gen, "key": hex::encode(key),
                    "by": hex::encode(by.public()), "seq": seq, "signature": hex::encode(sig) })
            .to_string()
            .as_bytes(),
        )?;
        Ok(true)
    }

    // A Git issue or pull request number (docs/design/git.md, Numbers): the
    // counter is asked with the repository's opaque id and the hash of the
    // record, signed by a device of the account, at the Worker's own time
    pub fn git_number(&self, account: &Key, by: &dyn Speaker, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        let time = self.info()?["now"].as_u64().ok_or("users service omitted its time")?;
        let sig = by.sign(&commonty_accounts_worker::numbers::request_bytes(rid, subject, account, time));
        let v = self.call(
            "POST",
            "/v1/git/number",
            json!({ "rid": hex::encode(rid), "subject": hex::encode(subject), "account": hex::encode(account),
                    "by": hex::encode(by.public()), "time": time, "signature": hex::encode(sig) })
            .to_string()
            .as_bytes(),
        )?;
        let n = v["number"].as_u64().ok_or("the counter gave no number")?;
        let mut t = [0u8; 64];
        hex::decode_to_slice(v["ticket"].as_str().unwrap_or(""), &mut t).map_err(|_| "the counter gave no ticket")?;
        Ok((n, t))
    }

    // The month's key for a kind of token as the Worker publishes it to
    // anyone (commonty_accounts_worker::allowance)
    pub fn token_key(&self, kind: &Kind, month: u32) -> Result<[u8; 32], String> {
        let v = self.call("GET", &format!("/v1/{}/key?month={month}", kind.path), b"")?;
        let mut k = [0u8; 32];
        hex::decode_to_slice(v["key"].as_str().unwrap_or(""), &mut k).map_err(|_| "the users service gave no key for these tokens")?;
        Ok(k)
    }

    // The account's month of tokens (or a part of it), asked with `pending`'s blinded
    // elements and signed by one of its devices. `witness` is the month's key
    // as a box of the fleet read it (commonty-storage-net allowance.rs): the
    // Worker could hand each account a key of its own and so tell its tokens
    // apart, but not without the boxes seeing another. Tokens are made only
    // when the key the Worker publishes here, the key it answers with and
    // the witness are one, and its proof shows that key made them.
    pub fn token_issue(&self, kind: &Kind, account: &Key, by: &dyn Speaker, pending: &commonty_accounts_worker::allowance::Pending, witness: &[u8; 32]) -> Result<Vec<commonty_accounts_worker::allowance::Token>, String> {
        use commonty_accounts_worker::allowance as al;
        let published = self.token_key(kind, pending.month)?;
        if &published != witness {
            return Err("the users service publishes another key for these tokens to this device than the boxes saw".into());
        }
        let v = self.timed(&|time| {
            let sig = by.sign(&al::issue_bytes(kind, account, &by.public(), time, pending.month, &pending.blinded));
            self.call(
                "POST",
                &format!("/v1/{}/issue", kind.path),
                json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "time": time, "month": pending.month,
                        "blinded": pending.blinded.iter().map(hex::encode).collect::<Vec<_>>(), "signature": hex::encode(sig) })
                .to_string()
                .as_bytes(),
            )
        })?;
        if v["key"].as_str() != Some(hex::encode(published).as_str()) {
            return Err("the users service evaluated under a key it does not publish".into());
        }
        let evaluated: Vec<[u8; 32]> = v["evaluated"]
            .as_array()
            .ok_or("no tokens in the answer")?
            .iter()
            .map(|e| {
                let mut b = [0u8; 32];
                hex::decode_to_slice(e.as_str().unwrap_or(""), &mut b).map(|_| b).map_err(|_| "a token is not hex".to_string())
            })
            .collect::<Result<_, _>>()?;
        let proof = hex::decode(v["proof"].as_str().unwrap_or("")).map_err(|_| "no proof in the answer")?;
        al::finish(pending, &published, &evaluated, &proof)
    }

    // A guest step (games.md, Guests): a member's invite link to a game
    // server they manage, a guest taking one, a revoke, a cancel, a leave.
    // Answered with what the names key signed after it, as the feed carries
    // it: the records of the servers the step was about, and for a member the
    // whole ledger first (`{"k":"guests-list","records"}`; a Worker of an
    // earlier release answers the ledger alone). The boxes and devices check
    // the signatures themselves.
    pub fn guest_step(&self, account: &Key, by: &dyn Speaker, act: &commonty_accounts_worker::guestbook::Act) -> Result<Value, String> {
        use commonty_accounts_worker::guestbook::step_bytes;
        let body = |time: u64| {
            let sig = by.sign(&step_bytes(&self.owner, account, &by.public(), act, time));
            json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "act": act, "time": time, "signature": hex::encode(sig), "servers": true })
                .to_string()
        };
        self.timed(&|t| self.call("POST", "/v1/guests", body(t).as_bytes()))
    }

    // The guests ledger as the names key last signed it, and every server's
    // record: a member's device
    // asks, signed (guests' names and grants never go out unasked)
    pub fn guests_ledger(&self, account: &Key, by: &dyn Speaker) -> Result<Value, String> {
        use commonty_accounts_worker::guestbook::read_bytes;
        let body = |time: u64| {
            let sig = by.sign(&read_bytes(&self.owner, account, &by.public(), time));
            json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "time": time, "signature": hex::encode(sig), "servers": true }).to_string()
        };
        self.timed(&|t| self.call("POST", "/v1/guests/read", body(t).as_bytes()))
    }

    // A Git repository record ordered as the repository's next (git.md,
    // Public and private): the head the Worker answers, its place checked
    // against the names key. `repo` is the opaque hash of owner and name.
    pub fn git_order(&self, account: &Key, by: &dyn Speaker, repo: &Key, seq: u64, meta: &Key, public: bool) -> Result<Head, String> {
        use commonty_accounts_worker::visibility::rule::order_bytes;
        let body = |time: u64| {
            let sig = by.sign(&order_bytes(&self.owner, account, repo, seq, meta, public, time));
            json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "repo": hex::encode(repo), "seq": seq,
                    "meta": hex::encode(meta), "public": public, "time": time, "signature": hex::encode(sig) })
            .to_string()
        };
        let v = self.timed(&|t| self.call("POST", "/v1/git/visibility", body(t).as_bytes()))?;
        let h = self.checked_head(account, repo, &v["head"])?.ok_or("the users service ordered nothing")?;
        if h.seq != seq || h.meta != *meta || h.public != public {
            return Err("the users service ordered another record".into());
        }
        Ok(h)
    }

    // The repository's current ordered record, read with a fresh nonce: an
    // answer the names key signed for this nonce, so never an old one
    // replayed. Also whether every repository of the account is ordered.
    pub fn git_current(&self, account: &Key, by: &dyn Speaker, repo: &Key) -> Result<(Option<Head>, bool), String> {
        use commonty_accounts_worker::visibility::rule::{read_bytes, view_bytes};
        let mut nonce = [0u8; 32];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        let body = |time: u64| {
            let sig = by.sign(&read_bytes(&self.owner, account, repo, &nonce, time));
            json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "repo": hex::encode(repo),
                    "nonce": hex::encode(nonce), "time": time, "signature": hex::encode(sig) })
            .to_string()
        };
        let v = self.timed(&|t| self.call("POST", "/v1/git/visibility/read", body(t).as_bytes()))?;
        let head = self.checked_head(account, repo, &v["head"])?;
        let migrated = v["migrated"].as_bool().ok_or("the users service answered oddly")?;
        let at = v["at"].as_u64().ok_or("the users service answered oddly")?;
        if v["nonce"].as_str() != Some(hex::encode(nonce).as_str()) {
            return Err("the users service answered another question".into());
        }
        let names = self.names_key()?;
        let sig = sig_of(&v["signature"])?;
        if !commonty_accounts_worker::wire::ed_ok(&names, &view_bytes(&self.owner, account, repo, head.as_ref(), migrated, &nonce, at), &sig) {
            return Err("the users service's answer is not signed by its names key".into());
        }
        Ok((head, migrated))
    }

    // Every repository of the account ordered: said by a device that saw
    // every box and ordered each one's newest record
    pub fn git_migrated(&self, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        use commonty_accounts_worker::visibility::rule::migrated_bytes;
        let body = |time: u64| {
            let sig = by.sign(&migrated_bytes(&self.owner, account, time));
            json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "time": time, "signature": hex::encode(sig) }).to_string()
        };
        self.timed(&|t| self.call("POST", "/v1/git/visibility/migrated", body(t).as_bytes())).map(|_| ())
    }

    fn names_key(&self) -> Result<Key, String> {
        self.names_key.lock().unwrap_or_else(|e| e.into_inner()).ok_or_else(|| "no names key to check the users service with".into())
    }

    // a signed request at this device's time, or at the Worker's when the
    // two are too far apart
    fn timed(&self, f: &dyn Fn(u64) -> Result<Value, String>) -> Result<Value, String> {
        let mine = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        match f(mine) {
            Err(e) if e.contains("clock") => f(self.info()?["now"].as_u64().ok_or("users service omitted its time")?),
            r => r,
        }
    }

    // a head the Worker sent, its place signed by the names key
    fn checked_head(&self, account: &Key, repo: &Key, v: &Value) -> Result<Option<Head>, String> {
        if v.is_null() {
            return Ok(None);
        }
        let j: commonty_accounts_worker::visibility::HeadJson = serde_json::from_value(v.clone()).map_err(|_| "the users service answered oddly")?;
        let h = j.head().ok_or("the users service answered oddly")?;
        let names = self.names_key()?;
        let sig = sig_of(&json!(j.attest))?;
        if !commonty_accounts_worker::wire::ed_ok(&names, &commonty_accounts_worker::visibility::rule::place_bytes(&self.owner, account, repo, &h), &sig) {
            return Err("an ordered record not signed by the users service's names key".into());
        }
        Ok(Some(h))
    }

    pub fn mailbox_put(&self, id: &str, body: &[u8]) -> Result<(), String> {
        let r = self.send("PUT", &format!("/v1/mailbox/{id}"), body)?;
        answer(r).map(|_| ())
    }

    pub fn mailbox_get(&self, id: &str) -> Result<Option<Vec<u8>>, String> {
        let r = self.send("GET", &format!("/v1/mailbox/{id}"), b"")?;
        if r.status == 404 {
            return Ok(None);
        }
        if r.status != 200 {
            return Err(format!("the mailbox: {}", r.status));
        }
        B64.decode(&r.body)
            .map(Some)
            .map_err(|_| "the mailbox answered something else".into())
    }

    pub fn mailbox_delete(&self, id: &str) -> Result<(), String> {
        answer(self.send("DELETE", &format!("/v1/mailbox/{id}"), b"")?).map(|_| ())
    }

    // A password for the account, asked for by one of its ways (`by`): the
    // OPAQUE upload, the credential id the Worker gave this registration, and
    // the password's way secret (from the export key). The caller adds the
    // way with the upload and the id.
    pub fn password_register(
        &self,
        account: &Key,
        by: &dyn Speaker,
        pw: &str,
    ) -> Result<Registered, String> {
        let mut rng = rand_core::OsRng;
        let start = password::client_register_start(&mut rng, pw.as_bytes())?;
        // milliseconds: above every earlier registration of the account
        let seq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let sig = by.sign(&commonty_accounts_worker::wire::register_bytes(
            &self.owner,
            account,
            &by.public(),
            seq,
            &start.message,
        ));
        let v = self.call(
            "POST",
            "/v1/password/register",
            json!({ "account": hex::encode(account), "request": B64.encode(&start.message),
                    "by": hex::encode(by.public()), "seq": seq, "signature": hex::encode(sig) })
                .to_string()
                .as_bytes(),
        )?;
        let cid = v["cid"].as_str().unwrap_or_default().to_string();
        let resp = B64
            .decode(v["response"].as_str().unwrap_or_default())
            .map_err(|_| "an odd answer")?;
        let (upload, export) =
            password::client_register_finish(&mut rng, &start.state, pw.as_bytes(), &resp)?;
        Ok((upload, cid, crate::ways::way_secret(PASSWORD, &export)))
    }

    // One guess: the account and the password's way secret, or why not
    // (wrong, or locked for a while after a few tries). `Legacy` when the
    // password was registered under the older key stretching: register it
    // again (password.rs)
    pub fn password_login(
        &self,
        name: &str,
        pw: &str,
    ) -> Result<(Key, zeroize::Zeroizing<[u8; 32]>, password::Stretch), String> {
        let mut rng = rand_core::OsRng;
        let start = password::client_login_start(&mut rng, pw.as_bytes())?;
        let v = self.call(
            "POST",
            "/v1/password/login",
            json!({ "name": name, "request": B64.encode(&start.message) })
                .to_string()
                .as_bytes(),
        )?;
        let resp = B64
            .decode(v["response"].as_str().unwrap_or_default())
            .map_err(|_| "an odd answer")?;
        let account = hex32(v["account"].as_str().unwrap_or_default())?;
        let (fin, export, stretch) = password::client_login_finish(&mut rng, &start.state, pw.as_bytes(), &resp)
            .map_err(|_| {
                let left = v["left"].as_u64().unwrap_or(0);
                format!("wrong password ({left} tries before it locks for a while)")
            })?;
        self.call(
            "POST",
            "/v1/password/finish",
            json!({ "id": v["id"], "finalization": B64.encode(&fin) })
                .to_string()
                .as_bytes(),
        )?;
        // the account the Worker named must be the one the log gives the name to
        let st = self.state()?;
        if st.account_named(name) != Some(account) {
            return Err("the users service named another account".into());
        }
        Ok((account, crate::ways::way_secret(PASSWORD, &export), stretch))
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

const UNREACHABLE: &str = "the users service cannot be reached";
const SHORTER: &str = "the users service's log got shorter than this device saw: it is not to be trusted";
// the log here was damaged, and what it lacks is not read again yet
const MENDING: &str = "this device's copy of the list of accounts is damaged: it is read again as soon as the users service can be reached";
const FORKED: &str = "the users service shows a different history than this device saw before: it is not to be trusted";

fn lines_of(records: &[Record]) -> Vec<u8> {
    let mut out = Vec::new();
    for line in records.iter().filter_map(|r| serde_json::to_vec(r).ok()) {
        out.extend(line);
        out.push(b'\n');
    }
    out
}

// A damaged file, in one step: what is good of it, and after that the
// records read since and `more`. What it held is written beside first
// (`floor`, and the file itself as `.bad`)
fn put_right(path: &std::path::Path, k: &mut Known, more: &[Record]) -> std::io::Result<()> {
    let Some((whole, good, damaged)) = k.unmended else { return Ok(()) };
    if damaged {
        Side::of(k).write(path)?;
        std::fs::copy(path, path.with_extension("bad"))?;
    }
    let mut bytes = std::fs::read(path)?;
    bytes.truncate(whole);
    bytes.extend(lines_of(&k.records[good..]));
    bytes.extend(lines_of(more));
    write_whole(path, &path.with_extension("tmp"), &bytes)?;
    k.unmended = None;
    Ok(())
}

// on the disk when this returns Ok, and until then the one before
fn write_whole(at: &std::path::Path, tmp: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::File::create(tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(tmp, at)?;
    #[cfg(unix)]
    if let Some(dir) = at.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

fn head_path(path: &std::path::Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".head");
    PathBuf::from(p)
}

// A kept file; none only when there is none
fn kept_file(path: &std::path::Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{} cannot be read now: {e}", path.display())),
    }
}

fn sig_of(v: &Value) -> Result<[u8; 64], String> {
    let mut sig = [0u8; 64];
    hex::decode_to_slice(v.as_str().unwrap_or(""), &mut sig).map_err(|_| "the users service answered without a signature")?;
    Ok(sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_beside_the_log_is_read_only_whole() {
        let side = Side { forked: Some("two histories".into()), ..Side::default() };
        let kept = String::from_utf8(side.bytes()).unwrap();
        assert_eq!(Side::read(kept.as_bytes()), Some(side));
        // still JSON, saying something else than was summed
        assert_eq!(Side::read(kept.replace("two histories", "two historieZ").as_bytes()), None);
    }

    #[test]
    fn a_signed_rotation_is_good_for_a_day() {
        assert_eq!(ROTATION_GOOD_FOR, 86_400);
    }
}
