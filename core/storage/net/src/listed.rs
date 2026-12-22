//! The fleet's storing boxes as the storage Worker last signed them
//! (arbiter::boxes_signed): boxes are data, so a box's settings name no
//! peers, and this list is how its repair reaches the others and how its
//! piece server knows them as boxes. Replaced whole on each refresh: a box
//! the Worker no longer lists is no peer from then on.
//!
//! The list counts only for FRESH_FOR after this box last heard and checked
//! it, by its own clock (the Worker signs each entry, not the list's age:
//! trusted time will): a box the Worker dropped while refreshes fail is no
//! peer a day later. The newest list is kept on disk with when it was heard,
//! checked again when read back, so a restart neither forgets it nor makes it
//! young again.
//!
//! Beside it, the reach book (reach.rs): where each box answers and its
//! relay, as the boxes themselves signed them. The Worker's list names keys
//! only; the book fills in the rest, and is kept on disk too, so the boxes
//! find each other while Cloudflare is down.
use crate::arbiter::{list_dated, list_mark, parse_boxes, FleetBox};
use crate::reach::Book;
use crate::wire::{now, Key};
use std::path::PathBuf;
use std::sync::RwLock;

pub const FRESH_FOR: u64 = 24 * 60 * 60;

pub const FILE: &str = "boxes-list";

#[derive(Default)]
pub struct Listed {
    // the boxes, and when the list was heard
    heard: RwLock<(Vec<FleetBox>, u64)>,
    // where it is kept, when it is
    kept: Option<PathBuf>,
    // the reach book, and where it is kept beside the list
    book: RwLock<Book>,
    // this box's own key, whose record the book keeps before the list names it
    own: RwLock<Option<Key>>,
    // the boxes this box's settings name as its peers (offline fleets, tests):
    // boxes of the fleet as much as the list's
    peers: RwLock<Vec<Key>>,
    // which owners' names for homes count: those a device of the fleet's
    // owner signed (server.rs, PieceServer::fleet_named_ok); none without it
    names_ok: RwLock<Option<NameCheck>>,
    // when the storage Worker made the list held, when it said, and the
    // list's word (arbiter::list_mark)
    made: RwLock<(u64, Option<String>)>,
    // told when the list no longer names a box it named (Gone)
    gone: RwLock<Vec<Gone>>,
    // the Worker's word for its list now, as a repair report was answered,
    // until the reading loop takes it (Reads)
    word: std::sync::Mutex<Option<(String, u64)>>,
}

// Called with the keys the list no longer names, once it does not
pub type Gone = std::sync::Arc<dyn Fn(&[Key]) + Send + Sync>;

// When the signed boxes list is read again (docs/design/transport.md, The
// boxes list). Every `every` seconds, always, whatever else happened; and
// sooner, never on anyone's word but the storage Worker's own:
// - the Worker says, in its answer to each repair report, what the list is
//   now in one word (arbiter::list_mark), and this box's differs;
// - this box is missing from the list, as one that has just joined is;
// - from a Worker that says that word, none was heard for UNHEARD: a long
//   round, or quiet mode, which stretches them to half an hour.
// The word only says "read again": the box goes by the signed list. A read
// that does not settle it (a deploy under way, a wrong word, an entry never
// listed) is made again after EARLY, doubling to `every`, each reason on its
// own, so no Worker is asked in a loop.
pub const EARLY: u64 = 30;
pub const UNHEARD: u64 = 15 * 60;

#[derive(Clone, Copy)]
struct Early {
    on: bool,
    wait: u64,
}

impl Early {
    // after a read that left it as it was, or settled it
    fn read(&mut self, on: bool, every: u64) {
        self.wait = if on && self.on { self.wait.saturating_mul(2).min(every) } else { EARLY.min(every) };
        self.on = on;
    }
}

pub struct Reads {
    every: u64,
    last: u64,
    missing: Early,
    differs: Early,
    // the Worker's last word, and when it was heard
    word: Option<(String, u64)>,
}

impl Reads {
    pub fn new(every: u64) -> Reads {
        let e = Early { on: false, wait: EARLY.min(every) };
        Reads { every, last: 0, missing: e, differs: e, word: None }
    }

    // the Worker's word heard at `now`; `mine` is this box's own list's
    pub fn heard(&mut self, now: u64, word: &str, mine: Option<&str>) {
        let differs = mine != Some(word);
        if !differs {
            self.differs = Early { on: false, wait: EARLY.min(self.every) };
        } else if self.word.as_ref().is_none_or(|(w, _)| w != word) {
            // a new word: the list changed, so what the last one was refused
            // for says nothing
            self.differs = Early { on: true, wait: EARLY.min(self.every) };
        } else {
            self.differs.on = true;
        }
        self.word = Some((word.to_string(), now));
    }

    pub fn due(&self, now: u64) -> bool {
        // a clock set back never holds a read off
        let since = now.checked_sub(self.last).unwrap_or(u64::MAX);
        let unheard = self.word.as_ref().is_some_and(|(_, at)| now.saturating_sub(*at) >= UNHEARD && since >= UNHEARD);
        since >= self.every || unheard || [self.missing, self.differs].iter().any(|e| e.on && since >= e.wait)
    }

    // a read made at `now`, good or not: whether this box is missing from
    // the list it goes by now, and that list's word
    pub fn made(&mut self, now: u64, missing: bool, mine: Option<&str>) {
        self.last = now;
        self.missing.read(missing, self.every);
        let differs = self.differs.on && self.word.as_ref().is_some_and(|(w, _)| mine != Some(w.as_str()));
        self.differs.read(differs, self.every);
    }
}

pub type NameCheck = std::sync::Arc<dyn Fn(&commonty_storage::locate::Named) -> bool + Send + Sync>;

impl Listed {
    pub fn new(boxes: Vec<FleetBox>) -> Listed {
        Listed { heard: RwLock::new((boxes, now())), kept: None, book: RwLock::default(), own: RwLock::default(), peers: RwLock::default(), names_ok: RwLock::default(), made: RwLock::default(), gone: RwLock::default(), word: Default::default() }
    }

    // the list kept at `path`, when it is there and still checks out against
    // the Worker's key; kept there from now on. The book beside it too.
    pub fn kept_at(path: PathBuf, worker_key: &Key) -> Listed {
        let heard = read_kept(&path, worker_key).unwrap_or_default();
        // its date too: a restart takes no older list than it had
        let made = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| t.split_once('\n').map(|(_, l)| (list_dated(l, worker_key).ok().flatten().unwrap_or(0), list_mark(l))))
            .unwrap_or_default();
        let book = std::fs::read(path.with_file_name(crate::reach::FILE))
            .map(|b| Book::parse(&b, worker_key))
            .unwrap_or_default();
        Listed { heard: RwLock::new(heard), kept: Some(path), book: RwLock::new(book), own: RwLock::default(), peers: RwLock::default(), names_ok: RwLock::default(), made: RwLock::new(made), gone: RwLock::default(), word: Default::default() }
    }

    // which names for homes the book keeps (NameCheck)
    pub fn set_names_ok(&self, check: NameCheck) {
        *self.names_ok.write().unwrap_or_else(|e| e.into_inner()) = Some(check);
    }

    fn names_allowed(&self, named: &mut Vec<commonty_storage::locate::Named>) {
        match self.names_ok.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(ok) => named.retain(|n| ok(n)),
            None => named.clear(),
        }
    }

    // the keys a record may be kept for: the boxes the list names now, and
    // this box itself
    fn known(&self) -> Vec<Key> {
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        let mut keys: Vec<Key> = if fresh(h.1, now()) { h.0.iter().map(|b| b.key).collect() } else { Vec::new() };
        keys.extend(*self.own.read().unwrap_or_else(|e| e.into_inner()));
        for k in self.peers.read().unwrap_or_else(|e| e.into_inner()).iter() {
            if !keys.contains(k) {
                keys.push(*k);
            }
        }
        keys
    }

    // the peers this box's settings name (BoxConfig::peers)
    pub fn set_peers(&self, keys: Vec<Key>) {
        *self.peers.write().unwrap_or_else(|e| e.into_inner()) = keys;
    }

    // records newer than the book's, from another box: only of boxes the
    // signed list names, so no box can fill the book with keys of its own
    // making; how many were newer
    pub fn take_book(&self, mut other: Book) -> usize {
        let known = self.known();
        other.keep_only(&known);
        // names only of the fleet owner's devices: an invented signer fills nothing
        self.names_allowed(&mut other.named);
        let taken = {
            let mut book = self.book.write().unwrap_or_else(|e| e.into_inner());
            let n = book.merge(other);
            book.keep_only(&known);
            n
        };
        if taken > 0 {
            self.keep_book();
        }
        taken
    }

    // what this box saw of others (observe.rs), or a name an owner's device
    // gave it: into the book, of listed boxes only
    pub fn take_statements(&self, statements: Vec<commonty_storage::homes::Statement>, named: Vec<commonty_storage::locate::Named>) -> usize {
        let mut b = Book::default();
        b.take_statements(statements, named);
        self.take_book(b)
    }

    // each listed box's home, as every node works it out from the book's
    // statements (commonty_storage::homes); and the owners' names for homes
    pub fn homes(&self) -> (std::collections::BTreeMap<Key, String>, Vec<commonty_storage::locate::Named>) {
        let keys = self.known();
        let book = self.book();
        // trusted observers: the boxes of the Worker's signed list, each
        // bound by a TPM key the fleet's admin named (the boxes list holds
        // no one else's boxes); a box that is not on it vouches for no one
        (book.homes_of(&keys, &keys, now()), book.named)
    }

    // this box's own record, as it signed it now: it replaces whatever was
    // held for it, and is kept whether the list names it yet or not
    pub fn take_own(&self, mut own: crate::reach::Record) {
        *self.own.write().unwrap_or_else(|e| e.into_inner()) = Some(own.key);
        {
            let mut book = self.book.write().unwrap_or_else(|e| e.into_inner());
            // the room is signed on its own (copies.rs): a new binding keeps it
            if own.room.is_none() {
                own.room = book.records.get(&own.key).and_then(|r| r.room.clone());
            }
            book.put(own);
        }
        self.keep_book();
    }

    // this box's room for copies, as it signed it now (copies.rs): into its
    // own record, whatever else that holds; kept on disk at most hourly
    pub fn take_own_room(&self, key: Key, room: crate::copies::Room) {
        *self.own.write().unwrap_or_else(|e| e.into_inner()) = Some(key);
        let write = {
            let mut book = self.book.write().unwrap_or_else(|e| e.into_inner());
            let held = book.records.get(&key).cloned();
            let last = held.as_ref().and_then(|r| r.room.as_ref()).map_or(0, |r| r.at);
            let mut r = held.unwrap_or(crate::reach::Record {
                key, addrs: Vec::new(), addrs_at: 0, addrs_sig: None, relay: None, room: None,
            });
            r.room = Some(room.clone());
            book.put(r);
            room.at.saturating_sub(last) >= 3600
        };
        if write {
            self.keep_book();
        }
    }

    // a box's own word that it will not run a copy (copies.rs), into the book
    pub fn take_declines(&self, declines: Vec<crate::copies::Decline>) -> usize {
        self.take_book(Book { declines, ..Book::default() })
    }

    fn keep_book(&self) {
        let Some(path) = &self.kept else { return };
        let path = path.with_file_name(crate::reach::FILE);
        let mut book = self.book.read().unwrap_or_else(|e| e.into_inner()).clone();
        book.keep_only(&self.known());
        let text = serde_json::to_vec(&book.to_json()).unwrap_or_default();
        let tmp = path.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)) {
            eprintln!("reach book: not kept: {e}");
        }
    }

    // the book, of the boxes the list names now
    pub fn book(&self) -> Book {
        let keys = self.known();
        let mut book = self.book.read().unwrap_or_else(|e| e.into_inner()).current(now());
        book.keep_only(&keys);
        // names checked again: an owner removed or a device revoked since
        self.names_allowed(&mut book.named);
        book
    }

    pub fn replace(&self, boxes: Vec<FleetBox>) {
        self.replace_at(boxes, now());
    }

    pub fn replace_at(&self, boxes: Vec<FleetBox>, at: u64) {
        *self.heard.write().unwrap_or_else(|e| e.into_inner()) = (boxes, at);
    }

    // a list as the storage Worker answered it, checked and taken whole; one
    // the Worker dated before the one held is refused, whoever handed it over
    pub fn take(&self, text: &str, worker_key: &Key) -> Result<(), String> {
        let boxes = parse_boxes(text, worker_key)?;
        let at = list_dated(text, worker_key)?;
        {
            let mut made = self.made.write().unwrap_or_else(|e| e.into_inner());
            if at.is_some_and(|at| at < made.0) {
                return Err("boxes: older than the list held".into());
            }
            *made = (at.unwrap_or(made.0), list_mark(text));
        }
        let before: Vec<Key> = self.heard.read().unwrap_or_else(|e| e.into_inner()).0.iter().map(|b| b.key).collect();
        self.heard(text, boxes);
        let gone: Vec<Key> = before.into_iter().filter(|k| !self.has(k)).collect();
        if !gone.is_empty() {
            // out of the book on disk as well: its addresses, room and word
            self.keep_book();
            for f in self.gone.read().unwrap_or_else(|e| e.into_inner()).iter() {
                f(&gone);
            }
        }
        Ok(())
    }

    pub fn on_gone(&self, f: Gone) {
        self.gone.write().unwrap_or_else(|e| e.into_inner()).push(f);
    }

    pub fn told(&self, word: String) {
        *self.word.lock().unwrap_or_else(|e| e.into_inner()) = Some((word, now()));
    }

    pub fn word(&self) -> Option<(String, u64)> {
        self.word.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    // the word of the list held (arbiter::list_mark)
    pub fn mark(&self) -> Option<String> {
        self.made.read().unwrap_or_else(|e| e.into_inner()).1.clone()
    }

    // a list heard now, as the Worker sent it: kept on disk too
    pub fn heard(&self, text: &str, boxes: Vec<FleetBox>) {
        let at = now();
        if let Some(path) = &self.kept {
            let tmp = path.with_extension("tmp");
            let done = std::fs::write(&tmp, format!("{at}\n{text}")).and_then(|_| std::fs::rename(&tmp, path));
            if let Err(e) = done {
                eprintln!("boxes list: not kept: {e}");
            }
        }
        let legacy = boxes.iter().any(|b| !b.addrs.is_empty());
        self.replace_at(boxes, at);
        // the boxes' own signed addresses an old Worker still lists, into the
        // book: handed on to whoever asks this box, as any record is
        if legacy {
            self.take_book(Book::from_legacy_list(text, at));
        }
    }

    // the boxes while the list is fresh, with where each answers from the
    // book; none once it is not
    pub fn boxes(&self) -> Vec<FleetBox> {
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        if fresh(h.1, now()) {
            let mut boxes = h.0.clone();
            self.book.read().unwrap_or_else(|e| e.into_inner()).apply(&mut boxes);
            boxes
        } else {
            Vec::new()
        }
    }

    // a box of the signed list while it is fresh, or a peer the settings name
    pub fn has(&self, key: &Key) -> bool {
        if self.peers.read().unwrap_or_else(|e| e.into_inner()).contains(key) {
            return true;
        }
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        fresh(h.1, now()) && h.0.iter().any(|b| &b.key == key)
    }
}

fn fresh(at: u64, t: u64) -> bool {
    at > 0 && t.saturating_sub(at) < FRESH_FOR
}

pub fn read_kept(path: &PathBuf, worker_key: &Key) -> Option<(Vec<FleetBox>, u64)> {
    let text = std::fs::read_to_string(path).ok()?;
    let (at, list) = text.split_once('\n')?;
    Some((parse_boxes(list, worker_key).ok()?, at.parse().ok()?))
}

// The box's status: whether the kept list is too old to count at `t` (or
// missing), and how many other boxes it names while it counts
pub fn kept_status(path: &PathBuf, worker_key: &Key, me: &str, t: u64) -> (bool, usize) {
    match read_kept(path, worker_key) {
        Some((boxes, at)) if fresh(at, t) => (false, boxes.iter().filter(|b| b.name != me).count()),
        _ => (true, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arbiter::box_message;
    use crate::wire::hex;
    use ed25519_dalek::{Signer, SigningKey};

    fn signed_list(worker: &SigningKey, names: &[(&str, [u8; 32])]) -> String {
        let boxes: Vec<_> = names
            .iter()
            .map(|(name, key)| {
                let sig = worker.sign(box_message(name, key, 10).as_bytes());
                serde_json::json!({ "name": name, "key": hex(key), "at": 10, "sig": hex(&sig.to_bytes()) })
            })
            .collect();
        serde_json::json!({ "boxes": boxes }).to_string()
    }

    // A list heard within a day counts, kept across a restart with when it was
    // heard; one older than a day grants no box anything, nor does a kept one
    // whose signatures do not check out; a refresh without a box drops it
    #[test]
    fn a_list_counts_for_a_day_after_it_was_heard_and_a_restart_keeps_its_age() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let worker = SigningKey::from_bytes(&[9; 32]);
        let wk = worker.verifying_key().to_bytes();
        let text = signed_list(&worker, &[("home1", [1; 32]), ("home2", [2; 32])]);
        let l = Listed::kept_at(path.clone(), &wk);
        assert!(!l.has(&[1; 32]) && l.boxes().is_empty(), "nothing heard yet");
        l.heard(&text, parse_boxes(&text, &wk).unwrap());
        assert!(l.has(&[1; 32]) && l.has(&[2; 32]));
        assert_eq!(kept_status(&path, &wk, "home1", now()), (false, 1));

        // restarted: the kept list, with its age
        let again = Listed::kept_at(path.clone(), &wk);
        assert!(again.has(&[2; 32]));
        let old = now() - FRESH_FOR - 1;
        std::fs::write(&path, format!("{old}\n{text}")).unwrap();
        let aged = Listed::kept_at(path.clone(), &wk);
        assert!(!aged.has(&[2; 32]) && aged.boxes().is_empty(), "a list older than a day still counts");
        assert_eq!(kept_status(&path, &wk, "home1", now()), (true, 0));

        // a kept list another key signed is not taken
        let forged = signed_list(&SigningKey::from_bytes(&[7; 32]), &[("home9", [9; 32])]);
        std::fs::write(&path, format!("{}\n{forged}", now())).unwrap();
        assert!(!Listed::kept_at(path.clone(), &wk).has(&[9; 32]));

        // in memory too: aged out, then a refresh without home2 drops it
        l.replace_at(l.boxes(), old);
        assert!(!l.has(&[1; 32]));
        let fewer = signed_list(&worker, &[("home1", [1; 32])]);
        l.heard(&fewer, parse_boxes(&fewer, &wk).unwrap());
        assert!(l.has(&[1; 32]) && !l.has(&[2; 32]));
    }
}

#[cfg(test)]
mod read_tests {
    use super::*;
    use crate::arbiter::{box_message, list_message};
    use crate::wire::hex;
    use ed25519_dalek::{Signer, SigningKey};

    const START: u64 = 1_000_000;
    const HOUR: u64 = 3600;

    // the seconds after START a read is made at, over `for_` seconds: each
    // round the Worker says `word(t)` (None: it says none), `list(t)` is the
    // word of the list a read gives, `missing(t)` whether that names this box
    fn run(for_: u64, round: u64, word: impl Fn(u64) -> Option<&'static str>, list: impl Fn(u64) -> &'static str, missing: impl Fn(u64) -> bool) -> Vec<u64> {
        let mut r = Reads::new(HOUR);
        let (mut mine, mut at) = (None, Vec::new());
        for t in 0..for_ {
            if t > 0 && t % round == 0 {
                if let Some(w) = word(t) {
                    r.heard(START + t, w, mine);
                }
            }
            if r.due(START + t) {
                mine = Some(list(t));
                r.made(START + t, missing(t), mine);
                at.push(t);
            }
        }
        at
    }

    // a box that joined between its first read and its binding finds itself
    // within the minute, not at the next hourly read; then it is hourly again
    #[test]
    fn a_box_missing_from_the_list_reads_again_soon_and_then_hourly() {
        assert_eq!(run(7300, 300, |_| None, |_| "a", |t| t < 20), vec![0, 30, 3630, 7230]);
    }

    // a Worker of 0.46 says no word: a box is hourly, as it was
    #[test]
    fn without_the_workers_word_a_box_reads_hourly_as_before() {
        assert_eq!(run(3 * HOUR + 10, 300, |_| None, |_| "a", |_| false), vec![0, HOUR, 2 * HOUR, 3 * HOUR]);
    }

    // a change is read in the round that hears of it, and nothing more is
    // asked while nothing changes
    #[test]
    fn a_changed_list_is_read_at_the_next_round() {
        let now = |t: u64| if t < 1000 { "a" } else { "b" };
        assert_eq!(run(4700, 300, |t| Some(now(t)), now, |_| false), vec![0, 1200]);
    }

    // rounds stretched (quiet mode, a long repair): the list is still read
    // within UNHEARD, and no more often than that
    #[test]
    fn in_quiet_mode_a_change_is_read_within_fifteen_minutes() {
        let now = |t: u64| if t < 2000 { "a" } else { "b" };
        let at = run(4 * HOUR, 1800, |t| Some(now(t)), now, |_| false);
        assert!(at.iter().any(|t| (2000..2000 + UNHEARD).contains(t)), "{at:?}");
        assert!(at.windows(2).skip(1).all(|w| w[1] - w[0] >= UNHEARD), "{at:?}");
    }

    // a word that never matches what is read (a deploy under way, a wrong
    // word, a cache), and a box the Worker never lists: a handful of reads,
    // then the hour, never one a round
    #[test]
    fn a_word_or_a_place_never_settled_does_not_hammer_the_worker() {
        let day = 24 * HOUR;
        for at in [run(day, 300, |_| Some("b"), |_| "a", |_| false), run(day, 300, |_| None, |_| "a", |_| true), run(day, 300, |_| Some("b"), |_| "a", |_| true)] {
            assert!(at.len() <= 24 + 10, "{} reads in a day: {at:?}", at.len());
            assert!(at.windows(2).all(|w| w[1] - w[0] <= HOUR), "the hourly read was put off: {at:?}");
        }
        // settled late, it is read once more and is hourly again
        let at = run(day, 300, |_| Some("b"), |t| if t < 700 { "a" } else { "b" }, |_| false);
        assert!(at.iter().filter(|t| **t > 0 && **t < HOUR).count() <= 6, "{at:?}");
        // nor does a clock set back put it off
        let mut r = Reads::new(HOUR);
        r.made(START, false, None);
        assert!(r.due(1));
    }

    fn dated(worker: &SigningKey, at: u64, names: &[(&str, [u8; 32])]) -> String {
        let boxes: Vec<_> = names
            .iter()
            .map(|(n, k)| serde_json::json!({ "name": n, "key": hex(k), "at": 10, "tpm_sig": null, "sig": hex(&worker.sign(box_message(n, k, 10).as_bytes()).to_bytes()) }))
            .collect();
        let mark = list_mark(&serde_json::json!({ "boxes": boxes }).to_string()).unwrap();
        serde_json::json!({ "boxes": boxes, "at": at, "mark": mark, "sig": hex(&worker.sign(list_message(at, &mark).as_bytes()).to_bytes()) }).to_string()
    }

    // the Worker makes the same word of the same list (worker.test.mjs)
    #[test]
    fn the_lists_word_is_the_workers() {
        let e = |n: &str, k: u8, at: u64| serde_json::json!({ "name": n, "key": hex(&[k; 32]), "at": at });
        let text = serde_json::json!({ "boxes": [e("home2", 2, 20), e("home1", 1, 10)] }).to_string();
        assert_eq!(list_mark(&text).as_deref(), Some("938fedcacc3ad44f"));
    }

    // a dated list is never followed by an older one, across a restart too;
    // one whose date does not check out is none; one of 0.46 has no date and
    // is taken as before
    #[test]
    fn a_box_never_goes_back_to_an_older_list() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let worker = SigningKey::from_bytes(&[9; 32]);
        let wk = worker.verifying_key().to_bytes();
        let (one, two) = (("home1", [1; 32]), ("home2", [2; 32]));
        let with = dated(&worker, 100, &[one, two]);
        let without = dated(&worker, 200, &[one]);
        let l = Listed::kept_at(path.clone(), &wk);
        l.take(&with, &wk).unwrap();
        assert!(l.has(&[2; 32]));
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let t = told.clone();
        l.on_gone(std::sync::Arc::new(move |k| t.lock().unwrap().extend_from_slice(k)));
        l.take(&without, &wk).unwrap();
        assert!(l.has(&[1; 32]) && !l.has(&[2; 32]));
        assert_eq!(*told.lock().unwrap(), vec![[2; 32]]);
        assert!(l.take(&with, &wk).is_err() && !l.has(&[2; 32]), "an older list brought a removed box back");
        assert_eq!(l.mark(), list_mark(&without));
        let again = Listed::kept_at(path, &wk);
        assert!(again.take(&with, &wk).is_err() && !again.has(&[2; 32]), "after a restart");
        // its date moved on by someone else, and another key's list
        let mut forged: serde_json::Value = serde_json::from_str(&with).unwrap();
        forged["at"] = serde_json::json!(300);
        assert!(l.take(&forged.to_string(), &wk).is_err());
        // a box put into a dated list by its signed entry alone
        let mut added: serde_json::Value = serde_json::from_str(&without).unwrap();
        added["boxes"] = serde_json::from_str::<serde_json::Value>(&with).unwrap()["boxes"].clone();
        assert!(l.take(&added.to_string(), &wk).is_err() && !l.has(&[2; 32]));
        // a Worker of 0.46
        let mut plain: serde_json::Value = serde_json::from_str(&with).unwrap();
        for k in ["at", "mark", "sig"] {
            plain.as_object_mut().unwrap().remove(k);
        }
        l.take(&plain.to_string(), &wk).unwrap();
        assert!(l.has(&[2; 32]));
    }
}

#[cfg(test)]
mod peer_tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    // a box with no signed list yet (or none at all) still counts the peers
    // its settings name: their records and what it saw of them stay in its
    // book, written beside the list
    #[test]
    fn the_settings_peers_are_boxes_of_the_book() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (me, peer) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]));
        let l = Listed::kept_at(path.clone(), &[9; 32]);
        let pk = peer.verifying_key().to_bytes();
        assert!(!l.has(&pk));
        l.set_peers(vec![pk]);
        assert!(l.has(&pk));
        let mk = me.verifying_key().to_bytes();
        l.take_own_room(mk, crate::copies::Room::signed(&me, 1, 1, true, vec![], now()));
        let o = crate::observe::Observer::new(mk);
        o.note(pk, "10.1.0.12:7480".parse().unwrap(), now());
        let n = l.take_statements(o.statements(now(), &|m| ed25519_dalek::Signer::sign(&me, m).to_bytes()), vec![]);
        assert!(n > 0);
        let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(path.with_file_name(crate::reach::FILE)).unwrap()).unwrap();
        assert!(!kept["homes"].as_array().unwrap().is_empty());
    }
}

#[cfg(test)]
mod book_tests {
    use super::*;
    use crate::arbiter::addrs_message;
    use crate::reach::Record;
    use ed25519_dalek::{Signer, SigningKey};

    fn record(k: &SigningKey, at: u64) -> Record {
        let key = k.verifying_key().to_bytes();
        let addrs = vec!["http://192.168.1.21:7480".to_string()];
        Record { key, addrs_sig: Some(k.sign(addrs_message(&key, at, &addrs).as_bytes()).to_bytes()), addrs, addrs_at: at, relay: None, room: None }
    }

    fn listed_box(k: &SigningKey) -> FleetBox {
        FleetBox { name: "b".into(), key: k.verifying_key().to_bytes(), at: 1, tpm_sig: None, addrs: vec![], relay: None }
    }

    // a book takes records only of boxes the list names (and the box's own),
    // and a box dropped from the list goes from the book and its file
    #[test]
    fn a_book_holds_only_the_listed_boxes_and_this_one() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let worker = SigningKey::from_bytes(&[9; 32]).verifying_key().to_bytes();
        let (a, b, me, stranger) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]), SigningKey::from_bytes(&[3; 32]), SigningKey::from_bytes(&[4; 32]));
        let l = Listed::kept_at(path.clone(), &worker);
        l.replace(vec![listed_box(&a), listed_box(&b)]);
        let mut got = Book::default();
        for k in [&a, &b, &stranger] {
            got.take(record(k, now()));
        }
        assert_eq!(l.take_book(got), 2, "the stranger's record is not taken");
        l.take_own(record(&me, now()));
        let held: Vec<Key> = l.book.read().unwrap().records.keys().copied().collect();
        assert_eq!(held.len(), 3);
        assert!(!held.contains(&stranger.verifying_key().to_bytes()));
        // b leaves the list: gone from the book at the next change, and from the file
        l.replace(vec![listed_box(&a)]);
        let mut again = Book::default();
        again.take(record(&a, now() + 1));
        assert_eq!(l.take_book(again), 1);
        let file = std::fs::read_to_string(path.with_file_name(crate::reach::FILE)).unwrap();
        assert!(!file.contains(&crate::wire::hex(&b.verifying_key().to_bytes())));
        assert!(file.contains(&crate::wire::hex(&me.verifying_key().to_bytes())));
    }

    // A rollout (2026-12-20): a Worker from before the reach book lists the
    // boxes' own signed addresses, and boxes of the old release answer no
    // Op::Reach. A box of the new release takes those addresses (into its
    // book too, so it hands them on), and the book's newer word wins
    #[test]
    fn an_old_workers_list_fills_the_book_until_the_book_says_newer() {
        use crate::arbiter::{box_message, parse_boxes};
        use crate::wire::hex;
        let worker = SigningKey::from_bytes(&[9; 32]);
        let wk = worker.verifying_key().to_bytes();
        let old = SigningKey::from_bytes(&[1; 32]);
        let ok = old.verifying_key().to_bytes();
        let t = now();
        let addrs = vec!["http://192.168.1.21:7480".to_string(), "udp://192.168.1.21:7481".to_string()];
        let entry = |with: bool| {
            let mut e = serde_json::json!({ "name": "home1", "key": hex(&ok), "at": 10,
                "sig": hex(&worker.sign(box_message("home1", &ok, 10).as_bytes()).to_bytes()) });
            if with {
                e["addrs"] = serde_json::json!(addrs);
                e["addrs_at"] = serde_json::json!(t - 60);
                e["addrs_sig"] = serde_json::json!(hex(&old.sign(addrs_message(&ok, t - 60, &addrs).as_bytes()).to_bytes()));
            }
            serde_json::json!({ "boxes": [e] }).to_string()
        };
        let l = Listed::default();
        let text = entry(true);
        l.heard(&text, parse_boxes(&text, &wk).unwrap());
        assert_eq!(l.boxes()[0].addrs, addrs, "the old box's addresses, from the old Worker's list");
        let book = l.book();
        assert_eq!(book.records[&ok].addrs, addrs, "and in the book, handed to whoever asks");
        assert_eq!(book.records[&ok].addrs_at, t - 60);
        // the box's own newer record wins over what the list carries
        let newer = vec!["http://192.168.1.30:7480".to_string()];
        let mut b = Book::default();
        b.take(Record { key: ok, addrs_sig: Some(old.sign(addrs_message(&ok, t, &newer).as_bytes()).to_bytes()), addrs: newer.clone(), addrs_at: t, relay: None, room: None });
        assert_eq!(l.take_book(b), 1);
        assert_eq!(l.boxes()[0].addrs, newer);
        // heard again, the old list's older word changes nothing
        l.heard(&text, parse_boxes(&text, &wk).unwrap());
        assert_eq!(l.boxes()[0].addrs, newer);
        // a Worker of the reach book: keys only
        let bare = entry(false);
        l.heard(&bare, parse_boxes(&bare, &wk).unwrap());
        assert_eq!(l.boxes()[0].addrs, newer, "the book still says where it is");
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;
    use commonty_storage::locate::{home_message, Named};
    use ed25519_dalek::{Signer, SigningKey};

    // names in the book only as the check allows (the fleet owner's devices):
    // none without a check, and an invented signer's never, so they cannot
    // fill the book's room
    #[test]
    fn only_allowed_signers_names_are_kept() {
        let (fleet_dev, invented) = (SigningKey::from_bytes(&[5; 32]), SigningKey::from_bytes(&[6; 32]));
        let b = SigningKey::from_bytes(&[1; 32]).verifying_key().to_bytes();
        let n = |k: &SigningKey| Named {
            box_key: b,
            home: "ab".repeat(16),
            at: now() * 1000,
            signer: k.verifying_key().to_bytes(),
            sig: k.sign(home_message(&b, &"ab".repeat(16), now() * 1000).as_bytes()).to_bytes(),
        };
        let l = Listed::new(vec![FleetBox { name: "b".into(), key: b, at: 1, tpm_sig: None, addrs: vec![], relay: None }]);
        l.take_statements(vec![], vec![n(&fleet_dev)]);
        assert!(l.homes().1.is_empty(), "taken with no check set");
        let allowed = fleet_dev.verifying_key().to_bytes();
        l.set_names_ok(std::sync::Arc::new(move |x| x.signer == allowed));
        l.take_statements(vec![], vec![n(&invented), n(&fleet_dev)]);
        let names = l.homes().1;
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].signer, allowed);
    }
}
