//! A box's half of recovery contacts (docs/design/recovery-contacts.md): its
//! share of the key to what a contact may one day open, the door and the
//! lists beside it, and its own count of the wait.
//!
//! A share is given, and a listed file read, only when all of these hold:
//!
//! - the users log, checked whole here, says open, for the naming the share
//!   was made for;
//! - whoever asks is a device of the account that naming means, a member's;
//! - no device of the person told this box straight that it is over;
//! - unless the person opened it themselves: signed time from independent
//!   operators says the whole wait passed since this box first saw the ask.
//!
//! The wait is counted as a closed account's 90 days are (closed.rs): the ask
//! is written down, then a fresh challenge is made; the latest the answer
//! allows is the start, and a second answer's earliest must be past it by the
//! wait. This box's own clock and the log's time are never asked.
use crate::closed::{bad, nonce, TimeSource};
use crate::wire::{hex, unhex32, Answer, Key, Op, Request, Status};
pub use commonty_accounts_contacts::deal::Deal as Kept;
use commonty_accounts_contacts::space;
use commonty_accounts_core::signin;
use commonty_accounts_worker::recovery_contacts::{Change, Named, Phase, Proof};
use commonty_accounts_worker::service::State;
use commonty_accounts_worker::wire::{self as log, Act};
use commonty_storage::codec::{Reader, Writer};
use commonty_storage::time_evidence::{self as time, Evidence, Policy};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub const DIR: &str = "contacts";
/// The name a request is made on, in the person's space
pub const NAME: &str = "contact/space";
const NOTES: &str = "notes.json";
/// apps are ours, and few
const MOST_APPS: usize = 32;
/// how many of the contact's devices a box keeps at hand
const MOST_READERS: usize = 1024;
/// a told step's number is the log's next, or a few on if this box's log is
/// behind: a device can't bar every later ask with one huge number
const AHEAD: u64 = 64;

/// What a request asks, in `a`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum Ask {
    /// the person's device: a space as it is now, with this box's share
    Put = 1,
    /// the person's device: the signed step that stops a contact
    Told = 2,
    /// the person's device: what this box holds
    Holds = 3,
    /// the contact's device: the share, the door and the order
    Take = 4,
    /// the person's device: an app is out
    Out = 5,
}

/// Where this box learns the users log, checked whole.
pub trait Log: Send + Sync {
    fn state(&self) -> Result<State, String>;
}

impl Log for crate::removed::UsersLog {
    fn state(&self) -> Result<State, String> {
        self.checked_state()
    }
}

/// A put's body: the space, and the lists this box may not have yet.
pub fn put_body(k: &Kept, lists: &[Vec<u8>]) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(&k.encode());
    w.u64(lists.len() as u64);
    for l in lists {
        w.bytes(l);
    }
    w.buf
}

/// Who a contact's device is, for one naming: shown to each box, kept in no
/// log. The same for every ask, and worth nothing without the device's key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    pub naming: u64,
    pub proof: Proof,
    /// of `shown_bytes` by the key the contact accepted with, hex
    pub signature: String,
}

const SHOWN: &[u8] = b"commonty-storage-contact-reader/v1\0";

/// What the contact's own key signs, and their device inside its proof.
pub fn shown_bytes(fleet: &Key, account: &Key, naming: u64, device: &Key) -> Vec<u8> {
    let mut b = SHOWN.to_vec();
    b.extend_from_slice(fleet);
    b.extend_from_slice(account);
    b.extend_from_slice(&naming.to_be_bytes());
    b.extend_from_slice(device);
    b
}

// what this disk noted of one ask
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Note {
    nonce: String,
    policy: Policy,
    start: Option<Evidence>,
    /// signed time said the whole wait is over
    over: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Notes {
    asks: BTreeMap<String, Note>,
    /// the newest stopping step told straight, for each naming
    told: BTreeMap<String, u64>,
    /// the number each app went out with, for each naming: no order up to it
    /// counts again
    #[serde(default)]
    out: BTreeMap<String, u64>,
}

struct Space {
    kept: Kept,
    lists: Vec<Vec<u8>>,
}

pub struct Contacts {
    dir: PathBuf,
    log: Arc<dyn Log>,
    policy: Policy,
    time: Box<dyn TimeSource>,
    notes: Mutex<Notes>,
    // by the person's storage name, then the app
    spaces: Mutex<BTreeMap<Key, BTreeMap<String, Space>>>,
    // the contact's devices that showed who they are since this box started
    readers: Mutex<HashMap<(Key, Key), Shown>>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn refused(why: &str) -> Answer {
    Answer::status(Status::Refused, why)
}

fn naming_id(storage: &Key, naming: u64) -> String {
    format!("{}:{naming}", hex(storage))
}

fn ask_id(storage: &Key, naming: u64, k: u64) -> String {
    format!("{}:{k}", naming_id(storage, naming))
}

fn out_id(storage: &Key, naming: u64, app: &str) -> String {
    format!("{}:{app}", naming_id(storage, naming))
}

// an app's folder in this box's
fn app_name(storage: &Key, app: &str) -> String {
    format!("{}/{}", hex(storage), hex(app.as_bytes()))
}

fn account_of(st: &State, storage: &Key) -> Option<Key> {
    st.signin.accounts.iter().find(|a| a.storage == *storage).map(|a| a.account)
}

fn write(root: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    commonty_storage::boxes::atomic_write(root, name, bytes, None)
}

impl Contacts {
    /// What is kept in this box's own state, `data`.
    pub fn load(data: &Path, log: Arc<dyn Log>, policy: Policy, time: Box<dyn TimeSource>) -> io::Result<Contacts> {
        policy.validate()?;
        let dir = data.join(DIR);
        fs::create_dir_all(&dir)?;
        // what a write a crash cut short left: it may hold a share
        gone(&dir.join("tmp"))?;
        let notes = match fs::read(dir.join(NOTES)) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| bad(&format!("{NOTES}: {e}")))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Notes::default(),
            Err(e) => return Err(e),
        };
        let mut spaces: BTreeMap<Key, BTreeMap<String, Space>> = BTreeMap::new();
        for d in fs::read_dir(&dir)? {
            let d = d?;
            let Some(storage) = d.file_name().to_str().and_then(unhex32) else { continue };
            for a in fs::read_dir(d.path())? {
                let a = a?;
                match read_space(&a.path()) {
                    Ok(s) => {
                        spaces.entry(storage).or_default().insert(s.kept.order.of.app.clone(), s);
                    }
                    // the person's device puts it again: until then this box gives nothing of it
                    Err(e) => eprintln!("contacts: {}: {e}", a.path().display()),
                }
            }
        }
        Ok(Contacts { dir, log, policy, time, notes: Mutex::new(notes), spaces: Mutex::new(spaces), readers: Mutex::default() })
    }

    fn save(&self, notes: &Notes) -> io::Result<()> {
        write(&self.dir, NOTES, &serde_json::to_vec(notes).map_err(io::Error::other)?)
    }

    fn app_dir(&self, storage: &Key, app: &str) -> PathBuf {
        self.dir.join(app_name(storage, app))
    }

    /// A request on `NAME` in `storage`'s space; `owner`: from one of the
    /// person's own devices.
    pub fn answer(&self, storage: &Key, owner: bool, req: &Request, now: u64) -> Answer {
        let st = match self.log.state() {
            Ok(st) => st,
            Err(e) => return Answer::status(Status::Failed, &format!("the users log, not read: {e}")),
        };
        let r = match (req.a, owner) {
            (a, true) if a == Ask::Put as u64 => self.put(&st, storage, &req.body),
            (a, true) if a == Ask::Told as u64 => self.told(&st, storage, &req.body),
            (a, true) if a == Ask::Holds as u64 => self.holds(&st, storage),
            (a, true) if a == Ask::Out as u64 => self.out(&st, storage, &req.from, &req.body),
            (a, false) if a == Ask::Take as u64 => self.take(&st, storage, req, now),
            _ => Err(refused("not yours to ask")),
        };
        r.map_or_else(|a| a, Answer::ok)
    }

    fn named(&self, st: &State, storage: &Key) -> Result<(Key, Named), Answer> {
        let account = account_of(st, storage).ok_or_else(|| refused("no such account"))?;
        Ok((account, st.contact(&account).named.ok_or_else(|| refused("no contact is named"))?))
    }

    fn put(&self, st: &State, storage: &Key, body: &[u8]) -> Result<Vec<u8>, Answer> {
        let wrong = |e: String| Answer::status(Status::Bad, &e);
        let (account, d) = self.named(st, storage)?;
        let mut r = Reader::new(body);
        let kept = Kept::read(&mut r).map_err(wrong)?;
        let n = r.count(4).map_err(|e| wrong(e.to_string()))?;
        let mut given: BTreeMap<Key, Vec<u8>> = BTreeMap::new();
        for _ in 0..n {
            let l = r.bytes().map_err(|e| wrong(e.to_string()))?;
            if !space::is_list(l) {
                return Err(wrong("not a list".into()));
            }
            given.insert(space::list_hash(l), l.to_vec());
        }
        if !r.done() {
            return Err(wrong("bytes after it".into()));
        }
        let o = &kept.order;
        if o.of.fleet != st.fleet || o.of.account != account || o.of.naming != d.m {
            return Err(refused("an order of another space or naming"));
        }
        self.may_order(st, &account, &o.by)?;
        if !commonty_accounts_worker::contact_parts::app_name(&o.of.app) {
            return Err(wrong("no app".into()));
        }
        let mut spaces = held(&self.spaces);
        let mine = spaces.entry(*storage).or_default();
        let old = mine.get(&o.of.app).filter(|s| s.kept.order.of.naming == d.m);
        if let Some(s) = old {
            // the same again is the same answer: the reply was lost
            if s.kept == kept {
                return Ok(Vec::new());
            }
            if o.number <= s.kept.order.number {
                return Err(refused("an older order"));
            }
        } else if mine.len() >= MOST_APPS {
            return Err(refused("too many apps"));
        }
        if held(&self.notes).out.get(&out_id(storage, d.m, &o.of.app)).is_some_and(|n| o.number <= *n) {
            return Err(refused("an older order"));
        }
        let mut lists = Vec::with_capacity(o.lists.len());
        for h in &o.lists {
            let l = given.get(h).or_else(|| old.and_then(|s| s.lists.iter().find(|l| space::list_hash(l) == *h)));
            // asked again with every list
            lists.push(l.cloned().ok_or_else(|| Answer::status(Status::NotFound, "a list this box does not hold"))?);
        }
        let s = Space { kept, lists };
        write_space(&self.dir, &app_name(storage, &s.kept.order.of.app), &s).map_err(|e| Answer::status(Status::Failed, &e.to_string()))?;
        mine.insert(s.kept.order.of.app.clone(), s);
        Ok(Vec::new())
    }

    // a way of the account that may grant now: none being removed
    fn may_order(&self, st: &State, account: &Key, by: &Key) -> Result<(), Answer> {
        let speaks = signin::find(&st.signin, account).is_some_and(|i| signin::speaks(&st.signin.accounts[i], by));
        if !speaks || signin::may_in(&st.signin, account, &[], by, signin::Power::Grant).is_err() {
            return Err(refused("not a device that may say so"));
        }
        Ok(())
    }

    // an app is out as of a number: its share, door and lists go
    fn out(&self, st: &State, storage: &Key, by: &Key, body: &[u8]) -> Result<Vec<u8>, Answer> {
        let (account, d) = self.named(st, storage)?;
        self.may_order(st, &account, by)?;
        let o: AppOut = serde_json::from_slice(body).map_err(|_| Answer::status(Status::Bad, "no app"))?;
        if o.naming != d.m || !commonty_accounts_worker::contact_parts::app_name(&o.app) {
            return Err(refused("no app of this naming"));
        }
        let failed = |e: io::Error| Answer::status(Status::Failed, &e.to_string());
        let mut spaces = held(&self.spaces);
        let mine = spaces.entry(*storage).or_default();
        if mine.get(&o.app).is_some_and(|s| s.kept.order.of.naming == d.m && s.kept.order.number > o.number) {
            return Err(refused("an older number"));
        }
        {
            let mut notes = held(&self.notes);
            let prefix = format!("{}:", naming_id(storage, d.m));
            let id = out_id(storage, d.m, &o.app);
            if !notes.out.contains_key(&id) && notes.out.keys().filter(|k| k.starts_with(&prefix)).count() >= MOST_APPS {
                return Err(refused("too many apps"));
            }
            if notes.out.get(&id).is_none_or(|n| *n < o.number) {
                notes.out.insert(id, o.number);
                self.save(&notes).map_err(failed)?;
            }
        }
        if mine.contains_key(&o.app) {
            gone(&self.app_dir(storage, &o.app)).map_err(failed)?;
            mine.remove(&o.app);
        }
        Ok(Vec::new())
    }

    fn holds(&self, st: &State, storage: &Key) -> Result<Vec<u8>, Answer> {
        let (_, d) = self.named(st, storage)?;
        let spaces = held(&self.spaces);
        let mut all: BTreeMap<String, Holds> = BTreeMap::new();
        let prefix = format!("{}:", naming_id(storage, d.m));
        for (k, number) in &held(&self.notes).out {
            if let Some(app) = k.strip_prefix(&prefix) {
                all.insert(app.into(), Holds { app: app.into(), naming: d.m, number: *number, order: None });
            }
        }
        for s in spaces.get(storage).into_iter().flat_map(|m| m.values()) {
            let o = &s.kept.order;
            all.insert(o.of.app.clone(), Holds { app: o.of.app.clone(), naming: o.of.naming, number: o.number, order: Some(hex(&space::hash(&o.bytes()))) });
        }
        serde_json::to_vec(&all.into_values().collect::<Vec<_>>()).map_err(|e| Answer::status(Status::Failed, &e.to_string()))
    }

    // a "no", a close or an end, straight from a device: the very step it
    // signs for the log. From then nothing is given for what came before it,
    // whether or not the log ever shows it
    fn told(&self, st: &State, storage: &Key, body: &[u8]) -> Result<Vec<u8>, Answer> {
        let (account, d) = self.named(st, storage)?;
        let (_, p) = log::parse(&st.fleet, body, 0).map_err(|_| Answer::status(Status::Bad, "not a step"))?;
        let Act::Contact(e) = &p.act else { return Err(Answer::status(Status::Bad, "not a contact's step")) };
        if !e.change.stops() || e.account != account || !log::verify(&st.fleet, &[], &p) {
            return Err(refused("not a step that stops a contact"));
        }
        if !signin::find(&st.signin, &account).is_some_and(|i| signin::speaks(&st.signin.accounts[i], &p.by)) {
            return Err(refused("not a device of this account"));
        }
        if e.seq <= d.m || e.seq > st.contact(&account).revision.saturating_add(AHEAD) {
            return Err(refused("not a step of now"));
        }
        let failed = |e: io::Error| Answer::status(Status::Failed, &e.to_string());
        {
            let mut notes = held(&self.notes);
            let id = naming_id(storage, d.m);
            let was = notes.told.get(&id).copied().unwrap_or(0);
            // an end is for good: no later ask of this naming counts
            let to = if e.change == Change::End { u64::MAX } else { e.seq };
            if to > was {
                notes.told.insert(id, to);
                self.save(&notes).map_err(failed)?;
            }
        }
        if e.change == Change::End {
            self.forget(storage).map_err(failed)?;
        }
        Ok(Vec::new())
    }

    fn forget(&self, storage: &Key) -> io::Result<()> {
        gone(&self.dir.join(hex(storage)))?;
        held(&self.spaces).remove(storage);
        held(&self.readers).retain(|(s, _), _| s != storage);
        Ok(())
    }

    // whether this box may give anything of this naming now
    fn open(&self, storage: &Key, d: &Named) -> Result<(), &'static str> {
        let (k, by_person) = d.opened().ok_or("it is not open")?;
        let notes = held(&self.notes);
        if notes.told.get(&naming_id(storage, d.m)).is_some_and(|told| k <= *told) {
            return Err("the person said no");
        }
        if !by_person && !notes.asks.get(&ask_id(storage, d.m, k)).is_some_and(|n| n.over) {
            return Err("this box still waits");
        }
        Ok(())
    }

    // whether `s` shows the device `from` to be the contact's, now
    fn is_contact(&self, st: &State, account: &Key, d: &Named, s: &Shown, from: &Key, now: u64) -> bool {
        let Some(key) = d.contact().filter(|_| s.naming == d.m && s.proof.by == *from) else { return false };
        let msg = shown_bytes(&st.fleet, account, d.m, from);
        let mut signature = [0u8; 64];
        hex::decode_to_slice(&s.signature, &mut signature).is_ok()
            && log::ed_ok(&key, &msg, &signature)
            && st.is_contact(account, d, &s.proof, &msg, now).is_ok()
    }

    // the share, the door and the order of one app. Body: the app's name and
    // who asks
    fn take(&self, st: &State, storage: &Key, req: &Request, now: u64) -> Result<Vec<u8>, Answer> {
        #[derive(Deserialize)]
        struct Body {
            app: String,
            shown: Shown,
        }
        let b: Body = serde_json::from_slice(&req.body).map_err(|_| Answer::status(Status::Bad, "not an ask"))?;
        let (account, d) = self.named(st, storage)?;
        if !self.is_contact(st, &account, &d, &b.shown, &req.from, now) {
            return Err(refused("not the contact"));
        }
        self.open(storage, &d).map_err(refused)?;
        let spaces = held(&self.spaces);
        let s = spaces.get(storage).and_then(|m| m.get(&b.app)).filter(|s| s.kept.order.of.naming == d.m);
        let s = s.ok_or_else(|| Answer::status(Status::NotFound, "nothing of this app"))?;
        let mut readers = held(&self.readers);
        if readers.len() >= MOST_READERS {
            readers.clear();
        }
        readers.insert((*storage, req.from), b.shown);
        Ok(s.kept.encode())
    }

    /// Whether the key `from` may read `inner` of `storage`'s space now: the
    /// contact's device, while it is open, a piece or the record of a bundle
    /// the lists in force name. Nothing else, and nothing written.
    pub fn reads(&self, storage: &Key, op: Op, inner: &str, from: &Key, now: u64) -> bool {
        if !matches!(op, Op::Get | Op::Range | Op::Exists) {
            return false;
        }
        // most keys showed nothing here: no log is read for them
        let Some(shown) = held(&self.readers).get(&(*storage, *from)).cloned() else { return false };
        let Some(bundle) = crate::shared::referenced_bundle(inner) else { return false };
        let Ok(st) = self.log.state() else { return false };
        let Ok((account, d)) = self.named(&st, storage) else { return false };
        if !self.is_contact(&st, &account, &d, &shown, from, now) || self.open(storage, &d).is_err() {
            return false;
        }
        held(&self.spaces).get(storage).is_some_and(|m| {
            m.values().any(|s| s.kept.order.of.naming == d.m && s.lists.iter().any(|l| space::lists(l, &bundle)))
        })
    }

    /// One pass over the checked log, for the accounts this box `serves`:
    /// asks noted and their wait begun, a wait found to be over, and what was
    /// kept for a naming that is no more, gone.
    pub fn pass(&self, serves: &dyn Fn(&Key) -> bool) -> io::Result<()> {
        let st = self.log.state().map_err(io::Error::other)?;
        // (note's name, the wait, whether the log says open)
        let mut live: BTreeMap<String, (u64, bool)> = BTreeMap::new();
        let mut namings: BTreeMap<Key, u64> = BTreeMap::new();
        for a in &st.signin.accounts {
            let Some(d) = st.contact(&a.account).named else { continue };
            namings.insert(a.storage, d.m);
            if !serves(&a.storage) {
                continue;
            }
            match d.phase {
                Phase::Asked { ask, .. } => live.insert(ask_id(&a.storage, d.m, ask), (d.wait(), false)),
                Phase::Opened { k, by_person: false, .. } => live.insert(ask_id(&a.storage, d.m, k), (d.wait(), true)),
                _ => None,
            };
        }
        let old: Vec<Key> = held(&self.spaces)
            .iter()
            .filter(|(s, m)| m.values().any(|x| namings.get(*s) != Some(&x.kept.order.of.naming)))
            .map(|(s, _)| *s)
            .collect();
        for s in old {
            self.forget(&s)?;
        }
        // what is to be asked of the signed clocks, decided with the notes
        // held and asked with nothing held: an answer may take seconds
        let mut asks: Vec<(String, Note, u64, bool)> = Vec::new();
        {
            let mut notes = held(&self.notes);
            let before = (notes.asks.len(), notes.told.len(), notes.out.len());
            notes.asks.retain(|k, _| live.contains_key(k));
            let current: Vec<String> = namings.iter().map(|(s, m)| naming_id(s, *m)).collect();
            notes.told.retain(|k, _| current.contains(k));
            notes.out.retain(|k, _| k.rsplit_once(':').is_some_and(|(n, _)| current.iter().any(|c| c == n)));
            let mut changed = before != (notes.asks.len(), notes.told.len(), notes.out.len());
            for (k, (wait, opened)) in &live {
                if !notes.asks.contains_key(k) {
                    notes.asks.insert(k.clone(), Note { nonce: hex(&nonce()?), policy: self.policy.clone(), start: None, over: false });
                    changed = true;
                }
                let n = &notes.asks[k];
                if !n.over && (n.start.is_none() || *opened) {
                    asks.push((k.clone(), n.clone(), *wait, *opened));
                }
            }
            // on the disk before any challenge is sent for it
            if changed {
                self.save(&notes)?;
            }
        }
        for (k, n, wait, opened) in asks {
            let first: [u8; 32] = unhex32(&n.nonce).ok_or_else(|| bad("a note's challenge is not hex"))?;
            let Some(start) = &n.start else {
                match self.time.evidence(&n.policy, &first).and_then(|e| time::verify(&n.policy, &first, &e).map(|_| e)) {
                    Ok(e) => self.change(&k, &n.nonce, |n| n.start = Some(e))?,
                    Err(e) => eprintln!("contacts: no signed time to start counting from: {e}"),
                }
                continue;
            };
            if !opened {
                continue;
            }
            let from = time::verify(&n.policy, &first, start)?.upper;
            let fresh = nonce()?;
            if fresh == first {
                return Err(bad("a repeated time challenge"));
            }
            match self.time.evidence(&n.policy, &fresh).and_then(|e| time::verify(&n.policy, &fresh, &e)) {
                Ok(t) if t.lower >= from.saturating_add(wait) => self.change(&k, &n.nonce, |n| n.over = true)?,
                Ok(_) => {}
                Err(e) => eprintln!("contacts: no signed time to open by: {e}"),
            }
        }
        Ok(())
    }

    // a note changed if it is still the one that was read
    fn change(&self, k: &str, nonce: &str, f: impl FnOnce(&mut Note)) -> io::Result<()> {
        let mut notes = held(&self.notes);
        if let Some(n) = notes.asks.get_mut(k).filter(|n| n.nonce == nonce) {
            f(n);
            self.save(&notes)?;
        }
        Ok(())
    }
}

/// What a box says it holds of one app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holds {
    pub app: String,
    pub naming: u64,
    /// of its newest order, or of its going out
    pub number: u64,
    /// the hash of the order's bytes, hex; none: the app is out
    pub order: Option<String>,
}

/// The body of `Ask::Out`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppOut {
    pub app: String,
    pub naming: u64,
    pub number: u64,
}

fn gone(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

// the lists first, then the space that names them, in one step; what neither
// names goes after
fn write_space(root: &Path, at: &str, s: &Space) -> io::Result<()> {
    let dir = root.join(at);
    let mut names = vec!["space".to_string()];
    for l in &s.lists {
        let name = hex(&space::list_hash(l));
        if !dir.join(&name).exists() {
            write(root, &format!("{at}/{name}"), l)?;
        }
        names.push(name);
    }
    write(root, &format!("{at}/space"), &s.kept.encode())?;
    for f in fs::read_dir(&dir)? {
        let f = f?;
        if !f.file_name().to_str().is_some_and(|n| names.iter().any(|x| x == n)) {
            fs::remove_file(f.path())?;
        }
    }
    Ok(())
}

fn read_space(dir: &Path) -> Result<Space, String> {
    let b = fs::read(dir.join("space")).map_err(|e| e.to_string())?;
    let mut r = Reader::new(&b);
    let kept = Kept::read(&mut r)?;
    if !r.done() {
        return Err("bytes after a space".into());
    }
    let mut lists = Vec::with_capacity(kept.order.lists.len());
    for h in &kept.order.lists {
        let l = fs::read(dir.join(hex(h))).map_err(|e| e.to_string())?;
        if space::list_hash(&l) != *h || !space::is_list(&l) {
            return Err("a list that is not the one named".into());
        }
        lists.push(l);
    }
    Ok(Space { kept, lists })
}
