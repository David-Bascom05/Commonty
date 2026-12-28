//! This app on a TV (docs/design/tv.md, On the TV): the code it shows, the
//! letter that lets it in, its list, and clearing itself once it is removed.
//! What the list says is for the apps to read (Movies' movies_on_tv.rs).
//!
//! Nothing here is the account's: a TV has its own key, and what the letter
//! gave it. What it keeps can all be had again by letting it in again, so
//! where something of it does not read, the TV shows a code.
use crate::devkey::{HeldKey, KEY_GONE};
use crate::signin::{self, Mailbox, Users};
use crate::tv_lock::{self, Tries};
use crate::tvs::{Letter, Listed};
use commonty_app_keystore::KeyStore;
use commonty_storage::adding::{self, tv, Ask, Offer};
use commonty_storage::keys::{seal_to, DeviceKey, KeySigner};
use commonty_storage::kept;
use commonty_storage::shelf::{ShelfKey, LIST};
use commonty_storage_net::tv_watch::{News, Watching};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const KEY: &str = "tv-key";
const LETTER: &str = "letter";
const ITEMS: &str = "items";
const NOTE: &str = "note";
const TRIES: &str = "tries";
/// The users service's mailbox forgets what is in it after 15 minutes: a code
/// is changed before that
const CODE_FOR: Duration = Duration::from_secs(12 * 60);

const NOT_LET_IN: &str = "This TV was not let in. Try again with this new code.";
const REMOVED: &str = "This TV was removed, and what it kept is gone.";

/// What the TV's screen shows
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Shows {
    /// "code", "check" (the digits to compare), "locked" (its PIN is asked
    /// for) or "in"
    pub state: &'static str,
    pub code: String,
    pub qr: Vec<String>,
    /// whose TV it is, or whose device is letting it in
    pub name: String,
    pub check: String,
    /// why it is as it is, in words a person reads; often empty
    pub said: String,
    /// seconds until the PIN may be tried again
    pub wait: u64,
}

/// The list as last read
#[derive(Clone)]
pub struct Shelf {
    pub number: u64,
    pub list: Arc<Listed>,
}

struct Asking {
    code: String,
    ask: Ask,
    offer: Option<Offer>,
    check: String,
    since: Instant,
}

struct Let {
    name: String,
    key: ShelfKey,
    watching: Arc<Watching>,
    shelf: Option<Shelf>,
    /// what this TV leaves for the person's devices, by app
    note: BTreeMap<String, Value>,
    /// no box has it as it is now
    unsent: bool,
    /// the PIN that was typed, by its salt: a new one locks at once
    opened: Option<[u8; 16]>,
    tries: Tries,
    /// no try before this
    until: Option<Instant>,
}

impl Let {
    fn locked(&self) -> bool {
        self.shelf.as_ref().and_then(|s| s.list.lock.as_ref()).is_some_and(|l| self.opened != Some(l.salt))
    }

    // whole seconds, rounded up: 0 is now. Only for the PIN they were at
    fn wait(&self) -> u64 {
        let at = self.shelf.as_ref().and_then(|s| s.list.lock.as_ref()).is_some_and(|l| self.tries.of == l.salt);
        let left = self.until.filter(|_| at).map_or(Duration::ZERO, |u| u.saturating_duration_since(Instant::now()));
        left.as_millis().div_ceil(1000) as u64
    }
}

#[derive(Default)]
struct Now {
    key: Option<Arc<HeldKey>>,
    asking: Option<Asking>,
    let_in: Option<Let>,
    said: String,
}

type FindUsers = Box<dyn Fn() -> Result<Arc<Users>, String> + Send + Sync>;

pub struct OnTv {
    dir: PathBuf,
    store: Box<dyn KeyStore>,
    users: FindUsers,
    now: Mutex<Now>,
    // one step at a time; the screen never waits for it
    stepping: Mutex<()>,
    // one note on its way at a time, so that an older one never lands last
    leaving: Mutex<()>,
    // one try at the PIN at a time, or many at once would count as few
    trying: Mutex<()>,
}

fn plain(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl OnTv {
    /// `dir`: the TV's own folder; `store`: where its key is kept, which must
    /// open with no person there
    pub fn new(dir: PathBuf, store: Box<dyn KeyStore>, users: FindUsers) -> OnTv {
        OnTv { dir, store, users, now: Mutex::default(), stepping: Mutex::default(), leaving: Mutex::default(), trying: Mutex::default() }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What to show, from memory
    pub fn shows(&self) -> Shows {
        let now = self.now();
        let said = now.said.clone();
        match (&now.let_in, &now.asking) {
            (Some(l), _) if l.locked() => Shows { state: "locked", wait: l.wait(), said, ..Shows::default() },
            (Some(l), _) => Shows { state: "in", name: l.name.clone(), said, ..Shows::default() },
            (_, Some(Asking { offer: Some(o), check, .. })) if !check.is_empty() => {
                Shows { state: "check", name: o.name.clone(), check: check.clone(), said, ..Shows::default() }
            }
            (_, Some(a)) => Shows { state: "code", qr: signin::qr(&a.code), code: a.code.clone(), said, ..Shows::default() },
            _ => Shows { state: "code", said, ..Shows::default() },
        }
    }

    /// The list, once there is one. While the TV is locked there is none, nor
    /// anything else of the person's
    pub fn shelf(&self) -> Option<Shelf> {
        self.now().let_in.as_ref().filter(|l| !l.locked())?.shelf.clone()
    }

    pub fn watching(&self) -> Option<Arc<Watching>> {
        Some(self.now().let_in.as_ref().filter(|l| !l.locked())?.watching.clone())
    }

    /// From here on the PIN is asked for, where there is one
    pub fn lock(&self) {
        if let Some(l) = &mut self.now().let_in {
            l.opened = None;
        }
    }

    /// The PIN typed; whether it was right. A try is counted, on the disk too,
    /// before it is looked at: ending the app in the middle of one gains
    /// nothing. Nor does the TV's clock, which anyone may set: a wait is
    /// measured while the app runs, and starts over with it
    pub fn unlock(&self, pin: &str) -> Result<bool, String> {
        let _one = self.trying.lock().unwrap_or_else(|e| e.into_inner());
        let lock = {
            let mut now = self.now();
            let l = now.let_in.as_mut().ok_or("this TV is not let in")?;
            if !l.locked() {
                return Ok(true);
            }
            if l.wait() > 0 {
                return Ok(false);
            }
            let lock = l.shelf.as_ref().and_then(|s| s.list.lock.clone()).ok_or("this TV has no PIN")?;
            let wrong = l.tries.at(&lock).saturating_add(1);
            self.keep_tries(l, Tries { of: lock.salt, wrong })?;
            l.until = Instant::now().checked_add(tv_lock::wait(wrong));
            lock
        };
        if !lock.opens(pin)? {
            return Ok(false);
        }
        let mut now = self.now();
        let l = now.let_in.as_mut().ok_or("this TV is not let in")?;
        l.opened = Some(lock.salt);
        l.until = None;
        // the count is only lower than it might be: it opened all the same
        if let Err(e) = self.keep_tries(l, Tries { of: lock.salt, wrong: 0 }) {
            eprintln!("tv: the tries at its PIN are not set back: {e}");
        }
        Ok(!l.locked())
    }

    fn keep_tries(&self, l: &mut Let, tries: Tries) -> Result<(), String> {
        kept::write(&self.dir.join(TRIES), &serde_json::to_vec(&tries).map_err(plain)?).map_err(plain)?;
        l.tries = tries;
        Ok(())
    }

    /// How long until the next `step`
    pub fn pause(&self) -> Duration {
        match &self.now().let_in {
            // let in, and the films on their way
            Some(Let { shelf: None, .. }) => Duration::from_secs(5),
            Some(_) => Duration::from_secs(60),
            None => Duration::from_secs(2),
        }
    }

    /// One step on: a code shown, the digits, let in, the list as it is now.
    /// It asks over the network. On an error all stays as it was, and the
    /// next step tries again
    pub fn step(&self) -> Result<(), String> {
        let Ok(_one) = self.stepping.try_lock() else { return Ok(()) };
        let done = self.step_now();
        if let Err(e) = &done {
            eprintln!("tv: {e}");
        }
        done
    }

    fn step_now(&self) -> Result<(), String> {
        let key = self.key()?;
        if self.now().let_in.is_none() {
            self.open(&key)?;
        }
        if self.now().let_in.is_some() {
            self.refresh()?;
            return self.send_note();
        }
        let users = (self.users)()?;
        self.ask(&key, &Mailbox(users))
    }

    fn key(&self) -> Result<Arc<HeldKey>, String> {
        if let Some(k) = self.now().key.clone() {
            return Ok(k);
        }
        let k = match HeldKey::load_named(self.store.as_ref(), KEY, None) {
            // what was sealed to it is lost with it: a new one, and a code
            Err(e) if e == KEY_GONE => HeldKey::make(self.store.as_ref(), KEY, None)?,
            k => k?,
        };
        let k = Arc::new(k);
        self.now().key = Some(k.clone());
        Ok(k)
    }

    // let in before: the letter kept, and the list as it was, so that the
    // titles show at once
    fn open(&self, key: &Arc<HeldKey>) -> Result<(), String> {
        let read = |b: &[u8]| serde_json::from_slice::<Letter>(&key.unseal(b).ok()?).ok();
        match kept::read_twice(&self.dir.join(LETTER), read) {
            Ok(Some(letter)) => self.let_in(key, letter)?,
            Ok(None) => {}
            // it does not open: it was for another key, or is damaged
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {}
            Err(e) => return Err(plain(e)),
        }
        Ok(())
    }

    fn let_in(&self, key: &Arc<HeldKey>, letter: Letter) -> Result<(), String> {
        let signer: Arc<dyn KeySigner> = key.clone();
        let stores = letter.boxes.iter().filter_map(|b| Some((b.place, crate::account::reach_at(&b.path, signer.clone(), Some(letter.owner))?)));
        let shelf = ShelfKey::from_bytes(letter.shelf);
        let watching = Arc::new(Watching::new(letter.owner, &key.public(), shelf.clone(), stores.collect()));
        // its number keeps an older list out: a disk that fails is no empty one
        let list = kept::read(&self.dir.join(LIST)).map_err(plain)?.and_then(|b| shelf.open_list(&b, 0).ok()).and_then(|(n, l)| Some((n, Listed::decode(&l).ok()?)));
        // not known to have reached a box: sent once more. One that does not
        // open was another letter's
        let note = kept::read(&self.dir.join(NOTE)).map_err(plain)?.and_then(|b| serde_json::from_slice(&shelf.open_note(&b).ok()?).ok());
        let (unsent, note) = (note.is_some(), note.unwrap_or_default());
        let tries: Tries = kept::read(&self.dir.join(TRIES)).map_err(plain)?.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let until = Instant::now().checked_add(tv_lock::wait(tries.wrong));
        let mut now = self.now();
        now.asking = None;
        now.said.clear();
        now.let_in = Some(Let { note, unsent, opened: None, tries, until, name: letter.name, key: shelf, watching, shelf: list.map(|(number, l)| Shelf { number, list: Arc::new(l) }) });
        Ok(())
    }

    // shows a code, and takes the exchange as far as the mailbox allows
    fn ask(&self, key: &Arc<HeldKey>, mailbox: &Mailbox) -> Result<(), String> {
        let held = {
            let now = self.now();
            now.asking.as_ref().map(|a| (a.code.clone(), a.ask.clone(), a.offer.clone(), a.check.clone(), a.since))
        };
        let Some((code, ask, had, check, since)) = held else { return self.new_code(key, mailbox, "") };
        if since.elapsed() > CODE_FOR {
            tv::withdraw(&code, mailbox);
            return self.new_code(key, mailbox, "");
        }
        let turn = || -> Result<Option<(Offer, String)>, commonty_storage::Error> {
            let seen = tv::read_offer(&code, mailbox)?;
            let Some(offer) = had.clone().or_else(|| seen.clone()) else { return Ok(None) };
            if let Some(letter) = tv::letter(&ask, &offer, key.as_ref(), mailbox)? {
                self.take(key, &offer, &letter).map_err(commonty_storage::Error::Refused)?;
                return Ok(None);
            }
            // the other device took its word back: it said no
            if seen.is_none() {
                return Err(commonty_storage::Error::Refused(NOT_LET_IN.into()));
            }
            let check = if check.is_empty() { adding::answer(&ask, &offer, mailbox)?.unwrap_or_default() } else { check.clone() };
            Ok(Some((offer, check)))
        };
        match turn() {
            Ok(Some((offer, check))) => {
                if let Some(a) = &mut self.now().asking {
                    (a.offer, a.check) = (Some(offer), check);
                }
                Ok(())
            }
            Ok(None) => Ok(()),
            // the network: the same code goes on
            Err(e @ commonty_storage::Error::Io(_)) => Err(plain(e)),
            // someone else is at this code, or no was said
            Err(e) => {
                eprintln!("tv: a new code: {e}");
                self.new_code(key, mailbox, NOT_LET_IN)
            }
        }
    }

    fn new_code(&self, key: &Arc<HeldKey>, mailbox: &Mailbox, said: &str) -> Result<(), String> {
        self.now().asking = None;
        let code = tv::new_code().map_err(plain)?;
        let ask = tv::ask(&self.dir, &code, &signin::device_name(), key.as_ref(), mailbox).map_err(plain)?;
        let mut now = self.now();
        now.asking = Some(Asking { code, ask, offer: None, check: String::new(), since: Instant::now() });
        if !said.is_empty() || now.said != REMOVED {
            now.said = said.into();
        }
        Ok(())
    }

    fn take(&self, key: &Arc<HeldKey>, offer: &Offer, letter: &[u8]) -> Result<(), String> {
        let letter: Letter = serde_json::from_slice(letter).map_err(plain)?;
        // whoever's digits were compared, and no one else
        if letter.owner != offer.owner {
            return Err("the letter is another account's".into());
        }
        let bytes = serde_json::to_vec(&letter).map_err(plain)?;
        // nothing of an earlier one stays beside it
        self.forget_files()?;
        std::fs::create_dir_all(&self.dir).map_err(plain)?;
        kept::write_twice(&self.dir.join(LETTER), &seal_to(&key.seal_public(), &bytes).map_err(plain)?).map_err(plain)?;
        self.let_in(key, letter)
    }

    fn refresh(&self) -> Result<(), String> {
        let (watching, shelf_key, seen) = {
            let now = self.now();
            let Some(l) = &now.let_in else { return Ok(()) };
            (l.watching.clone(), l.key.clone(), l.shelf.as_ref().map_or(0, |s| s.number))
        };
        match watching.list(seen)? {
            News::Removed => self.clear(),
            News::Nothing => Ok(()),
            News::List { number, .. } if number == seen && seen > 0 => Ok(()),
            News::List { number, list } => {
                let sealed = shelf_key.seal_list(number, &list).map_err(plain)?;
                // one that does not read, its PIN with it, changes nothing
                let list = Listed::decode(&list)?;
                if let Some(l) = &mut self.now().let_in {
                    l.shelf = Some(Shelf { number, list: Arc::new(list) });
                }
                kept::write(&self.dir.join(LIST), &sealed).map_err(plain)
            }
        }
    }

    /// What this TV has left for `app`
    pub fn note(&self, app: &str) -> Option<Value> {
        self.now().let_in.as_ref().filter(|l| !l.locked())?.note.get(app).cloned()
    }

    /// Changes what this TV leaves for `app`: kept here at once, sealed, and
    /// brought to the boxes with `send_note` or the next step
    pub fn write_note(&self, app: &str, change: impl FnOnce(Option<Value>) -> Value) -> Result<(), String> {
        let mut now = self.now();
        let l = now.let_in.as_mut().filter(|l| !l.locked()).ok_or("this TV is locked, or not let in")?;
        let left = change(l.note.remove(app));
        l.note.insert(app.to_string(), left);
        l.unsent = true;
        let sealed = l.key.seal_note(&serde_json::to_vec(&l.note).map_err(plain)?).map_err(plain)?;
        // under the lock: a TV cleared meanwhile has nothing put back
        kept::write(&self.dir.join(NOTE), &sealed).map_err(plain)
    }

    /// The note to the boxes, where none has it yet. It asks over the network
    pub fn send_note(&self) -> Result<(), String> {
        let _one = self.leaving.lock().unwrap_or_else(|e| e.into_inner());
        let (watching, sealed) = {
            let mut now = self.now();
            let Some(l) = now.let_in.as_mut().filter(|l| l.unsent) else { return Ok(()) };
            // a change from here on is another to send
            l.unsent = false;
            (l.watching.clone(), l.key.seal_note(&serde_json::to_vec(&l.note).map_err(plain)?).map_err(plain)?)
        };
        watching.leave(&sealed).inspect_err(|_| {
            if let Some(l) = &mut self.now().let_in {
                l.unsent = true;
            }
        })
    }

    /// The same, where a later step may bring it as well
    pub fn send_note_or_later(&self) {
        if let Err(e) = self.send_note() {
            eprintln!("tv: what it leaves goes later: {e}");
        }
    }

    /// Everything of the person's goes, and the key with it: a TV let in again
    /// is a new one to the boxes
    pub fn clear(&self) -> Result<(), String> {
        *self.now() = Now { said: REMOVED.into(), ..Now::default() };
        let key = HeldKey::make(self.store.as_ref(), KEY, None).map(Arc::new)?;
        self.now().key = Some(key);
        self.forget_files()
    }

    // known here: each was made from the person's boxes for this TV, which
    // they removed or are letting in anew; their own copies are elsewhere
    fn forget_files(&self) -> Result<(), String> {
        let gone = |r: std::io::Result<()>| match r {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(plain(e)),
            _ => Ok(()),
        };
        for f in kept::twins(&self.dir.join(LETTER)) {
            gone(std::fs::remove_file(f))?;
        }
        gone(std::fs::remove_file(self.dir.join(LIST)))?;
        gone(std::fs::remove_file(self.dir.join(NOTE)))?;
        gone(std::fs::remove_file(self.dir.join(TRIES)))?;
        // the last code shown (adding::ask leaves it for a device's join)
        gone(std::fs::remove_file(self.dir.join("joining")))?;
        gone(std::fs::remove_dir_all(self.dir.join(ITEMS)))
    }

    /// An item the list names, opened. `keep`: it stays on this TV, sealed, for
    /// the next time (a picture); what plays a film does not
    pub fn item(&self, name: &str, keep: bool) -> Result<Vec<u8>, String> {
        let watching = self.watching().ok_or("this TV is locked, or not let in")?;
        // it names a file
        if name.len() != 64 || !name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err("not an item of a list".into());
        }
        let path = self.dir.join(ITEMS).join(name);
        match kept::read(&path) {
            Ok(Some(b)) => {
                if let Ok(plain) = watching.open(name, &b) {
                    return Ok(plain);
                }
            }
            Ok(None) => {}
            Err(e) => eprintln!("tv: a picture kept here is asked for again: {e}"),
        }
        let sealed = watching.item(name)?;
        let opened = watching.open(name, &sealed)?;
        // cleared meanwhile: nothing is put back
        let now = self.now();
        if keep && now.let_in.as_ref().is_some_and(|l| Arc::ptr_eq(&l.watching, &watching)) {
            let kept = std::fs::create_dir_all(self.dir.join(ITEMS)).and_then(|_| kept::write(&path, &sealed));
            if let Err(e) = kept {
                eprintln!("tv: a picture not kept: {e}");
            }
        }
        Ok(opened)
    }

    /// The pictures kept that the list no longer names go
    pub fn keep_only(&self, names: &BTreeSet<String>) {
        let files = match std::fs::read_dir(self.dir.join(ITEMS)) {
            Ok(f) => f,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("tv: the pictures kept are not looked through: {e}");
                }
                return;
            }
        };
        for f in files.flatten() {
            if !f.file_name().to_str().is_some_and(|n| names.contains(n)) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}
