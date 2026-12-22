//! The fleet's storing boxes as the storage Worker last signed them
//! (arbiter::boxes_signed): boxes are data, so a box's settings name no
//! peers, and this list is how its repair reaches the others and how its
//! piece server knows them as boxes. Replaced whole on each refresh: a box
//! the Worker no longer lists is no peer from then on.
//!
//! The list counts only for FRESH_FOR after the Worker made it, as the Worker
//! signed it (each answer is dated anew): a box the Worker dropped while
//! refreshes fail is no peer a day later, however often an old list is said
//! again. The newest list is kept on disk and checked again when read back,
//! and the newest date beside it in a file of its own (DATED): a restart, or
//! a lost list, takes none older. From then on a list without a date, as a
//! Worker of 0.46 gives, is refused: whoever answers in the Worker's place
//! could otherwise leave the date out. A box that never saw a dated one takes
//! 0.46's as before, by when it heard it.
//!
//! A box whose clock is more than SKEW off is refused by the Worker and the
//! other boxes as it is. A list dated ahead of its clock by more is not taken,
//! and one it holds does not count; nothing it keeps is changed by that, and
//! it reads again as soon as its clock is moved (Reads), so it is back with
//! the clock, not with a restart.
//!
//! Beside it, the reach book (reach.rs): where each box answers and its
//! relay, as the boxes themselves signed them. The Worker's list names keys
//! only; the book fills in the rest, and is kept on disk too, so the boxes
//! find each other while Cloudflare is down.
use crate::arbiter::{list_mark, parse_list, FleetBox};
use crate::server::SKEW;
use crate::reach::Book;
use crate::wire::{now, Key};
use std::path::PathBuf;
use std::sync::RwLock;
use std::time::{Duration, Instant};

pub const FRESH_FOR: u64 = 24 * 60 * 60;

pub const FILE: &str = "boxes-list";
pub const DATED: &str = "boxes-list-date";

// The newest date of the Worker's any list taken had (0: none ever), and the
// latest this box's clock has shown since; both in the file DATED. A newer
// date starts the second anew: a clock once far ahead costs a box its list at
// a restart, and not the next one
#[derive(Clone, Copy, Default)]
struct Dated {
    at: u64,
    seen: u64,
}

// how far the clock moves on before it is noted again (Listed::note_time)
const NOTE_EVERY: u64 = 600;

#[derive(Default)]
struct Heard {
    boxes: Vec<FleetBox>,
    // when the Worker made it, else when it was heard; 0: none held
    at: u64,
    // FRESH_FOR from then by the clock that only runs forward: setting this
    // box's clock back does not lengthen a list's day
    until: Option<Instant>,
}

impl Heard {
    // `seen`: a time this box's clock has shown since the list was made; a
    // clock behind it was set back, and the list is as old as it was then
    fn new(boxes: Vec<FleetBox>, at: u64, seen: u64) -> Heard {
        let left = FRESH_FOR.saturating_sub(now().max(seen).saturating_sub(at)).min(FRESH_FOR);
        Heard { boxes, at, until: Instant::now().checked_add(Duration::from_secs(left)) }
    }

    // whether the list counts now
    fn counts(&self) -> bool {
        fresh(self.at, now()) && self.until.is_some_and(|u| Instant::now() < u)
    }

    fn names(&self, key: &Key) -> bool {
        self.boxes.iter().any(|b| &b.key == key)
    }
}

#[derive(Default)]
pub struct Listed {
    // the boxes, and when the list was heard
    heard: RwLock<Heard>,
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
    dated: RwLock<Dated>,
    // the Worker's word for its list now, as a repair report was answered,
    // until the reading loop takes it (Reads)
    word: std::sync::Mutex<Option<String>>,
}

// When the signed boxes list is read again (docs/design/transport.md, The
// boxes list). Every `every` seconds, always, whatever else happened; and
// sooner, never on anyone's word but the storage Worker's own:
// - the Worker says, in its answer to each repair report, what the list is
//   now in one word (arbiter::list_mark), and this box's differs;
// - this box is missing from the list, as one that has just joined is;
// - this box's clock was set, which may be why the last list was refused, and
//   never sooner than EARLY after a read, however often it is set;
// - from a Worker that says that word, none was heard for UNHEARD: a long
//   round, or quiet mode, which stretches them to half an hour.
// The word only says "read again": the box goes by the signed list. A read
// that does not settle it (a deploy under way, a wrong word, an entry never
// listed) is made again after EARLY, doubling to `every`, each reason on its
// own, so no Worker is asked in a loop. Times here are of a clock that only
// runs forward (seconds since the start): setting the box's clock neither
// puts a read off nor brings more of them on.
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
    // whether any read was made
    read: bool,
    // how far the box's clock was ahead of the forward one when last asked,
    // and whether it was set since the last read
    ahead: Option<i128>,
    moved: bool,
}

impl Reads {
    pub fn new(every: u64) -> Reads {
        let e = Early { on: false, wait: EARLY.min(every) };
        Reads { every, last: 0, missing: e, differs: e, word: None, read: false, ahead: None, moved: false }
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

    // `wall`: this box's clock, only to see it being set
    pub fn due(&mut self, now: u64, wall: u64) -> bool {
        let ahead = i128::from(wall) - i128::from(now);
        self.moved |= self.ahead.replace(ahead).is_some_and(|a| ahead.abs_diff(a) > u128::from(SKEW));
        let since = now.saturating_sub(self.last);
        let unheard = self.word.as_ref().is_some_and(|(_, at)| now.saturating_sub(*at) >= UNHEARD && since >= UNHEARD);
        !self.read || since >= self.every || unheard || (self.moved && since >= EARLY.min(self.every)) || [self.missing, self.differs].iter().any(|e| e.on && since >= e.wait)
    }

    // a read made at `now`, good or not: whether this box is missing from
    // the list it goes by now, and that list's word
    pub fn made(&mut self, now: u64, missing: bool, mine: Option<&str>) {
        self.last = now;
        self.read = true;
        self.moved = false;
        self.missing.read(missing, self.every);
        let differs = self.differs.on && self.word.as_ref().is_some_and(|(w, _)| mine != Some(w.as_str()));
        self.differs.read(differs, self.every);
    }
}

// What the transport goes by, kept to what the list says now: run on every
// pass of the reading loop, whether a read was made and came to anything or
// not, so a box the list drops is cut off as soon as the list is taken, and
// every box is once the list counts no more (FRESH_FOR without the storage
// Worker). With the first good read they are back, and nothing is restarted.
#[derive(Default)]
pub struct Enforced {
    named: Vec<(String, Key)>,
    now: Option<Vec<(String, Key)>>,
}

impl Enforced {
    // `named`: the peers this box's settings name, whatever the list says
    pub fn new(named: Vec<(String, Key)>) -> Enforced {
        Enforced { named, now: None }
    }

    // how many boxes were let go and how many of their connections closed,
    // when who counts has changed
    pub fn pass(&mut self, listed: &Listed, roster: &commonty_transport::Roster, transport: Option<&dyn commonty_transport::Transport>) -> Option<(usize, usize)> {
        let mut all = self.named.clone();
        all.extend(listed.boxes().into_iter().map(|b| (b.name, b.key)));
        if self.now.as_ref() == Some(&all) {
            return None;
        }
        let gone: Vec<Key> = self.now.iter().flatten().map(|b| b.1).filter(|k| !all.iter().any(|b| b.1 == *k)).collect();
        // refused first, then closed: none gets in between (Transport::drop_key)
        roster.replace(crate::link::roster_of(&all));
        let closed = gone.iter().map(|k| transport.map_or(0, |t| t.drop_key(&commonty_transport::NodeKey(*k)))).sum();
        self.now = Some(all);
        Some((gone.len(), closed))
    }
}

pub type NameCheck = std::sync::Arc<dyn Fn(&commonty_storage::locate::Named) -> bool + Send + Sync>;

impl Listed {
    pub fn new(boxes: Vec<FleetBox>) -> Listed {
        Listed { heard: RwLock::new(Heard::new(boxes, now(), 0)), kept: None, book: RwLock::default(), own: RwLock::default(), peers: RwLock::default(), names_ok: RwLock::default(), dated: RwLock::default(), word: Default::default() }
    }

    // the list kept at `path`, when it is there and still checks out against
    // the Worker's key; kept there from now on. The book beside it too.
    pub fn kept_at(path: PathBuf, worker_key: &Key) -> Listed {
        // the list's own date counts too, should the other file be lost
        let list = std::fs::read_to_string(&path).ok().and_then(|t| parse_list(t.split_once('\n')?.1, worker_key).ok()?.1);
        // no such file: no dated list was ever taken. One that is there and
        // does not read says one was, and not which: no kept list is then
        // known to be the newest
        let alone = match std::fs::read_to_string(path.with_file_name(DATED)) {
            Ok(t) => {
                let mut n = t.split_whitespace().map(|n| n.parse::<u64>().ok());
                match (n.next(), n.next()) {
                    (Some(Some(at)), Some(Some(seen))) => Some(Dated { at, seen }),
                    _ => None,
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Dated::default()),
            Err(_) => None,
        };
        let mut dated = alone.unwrap_or(Dated { at: 1, seen: 0 });
        if let Some(at) = list.filter(|at| *at > dated.at) {
            dated = Dated { at, seen: 0 };
        }
        // a list that is not the newest taken (one not written, an older file
        // put back, one without a date after dated ones) is none: this box
        // starts without, and reads one at once
        let heard = if alone.is_some() && list.unwrap_or(0) == dated.at { read_kept(&path, worker_key) } else { None };
        let heard = heard.map_or_else(Heard::default, |(boxes, at)| Heard::new(boxes, at, dated.seen));
        let book = std::fs::read(path.with_file_name(crate::reach::FILE))
            .map(|b| Book::parse(&b, worker_key))
            .unwrap_or_default();
        Listed { heard: RwLock::new(heard), kept: Some(path), book: RwLock::new(book), own: RwLock::default(), peers: RwLock::default(), names_ok: RwLock::default(), dated: RwLock::new(dated), word: Default::default() }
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
        let keys: Vec<Key> = if h.counts() { h.boxes.iter().map(|b| b.key).collect() } else { Vec::new() };
        drop(h);
        self.and_ours(keys)
    }

    // whose records are kept: the boxes the list held names, whether it counts
    // now or not, so a day without the Worker costs this box no address. What
    // is used and handed out goes by `known`
    fn members(&self) -> Vec<Key> {
        let keys = self.heard.read().unwrap_or_else(|e| e.into_inner()).boxes.iter().map(|b| b.key).collect();
        self.and_ours(keys)
    }

    fn and_ours(&self, mut keys: Vec<Key>) -> Vec<Key> {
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
        other.keep_only(&self.known());
        // names only of the fleet owner's devices: an invented signer fills nothing
        self.names_allowed(&mut other.named);
        let taken = {
            let mut book = self.book.write().unwrap_or_else(|e| e.into_inner());
            let n = book.merge(other);
            book.keep_only(&self.members());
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
        book.keep_only(&self.members());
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
        *self.heard.write().unwrap_or_else(|e| e.into_inner()) = Heard::new(boxes, at, 0);
    }

    // a list as the storage Worker answered it, checked and taken whole:
    // never one older than any taken before, nor one without a date once a
    // dated one was taken, whoever handed it over. One that checks out counts
    // from now on even when it cannot be kept on disk, which is an error all
    // the same: a full disk must not leave a removed box trusted
    pub fn take(&self, text: &str, worker_key: &Key) -> Result<(), String> {
        let (boxes, at) = parse_list(text, worker_key)?;
        let t = now();
        let mut date_kept = Ok(());
        let seen = {
            let mut dated = self.dated.write().unwrap_or_else(|e| e.into_inner());
            match at {
                None if dated.at > 0 => return Err("boxes: a list without the Worker's date, after dated ones".into()),
                None => {}
                Some(at) if at < dated.at => return Err("boxes: older than one taken before".into()),
                Some(at) if at > t.saturating_add(SKEW) => return Err("boxes: dated ahead of this box's clock".into()),
                // the same again has no new day
                Some(at) if at == dated.at => dated.seen = dated.seen.max(t),
                Some(at) => {
                    *dated = Dated { at, seen: t };
                    date_kept = self.keep_date(*dated);
                }
            }
            dated.seen
        };
        let fewer = {
            let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
            h.boxes.iter().any(|b| !boxes.iter().any(|n| n.key == b.key))
        };
        // one the Worker dated has its day from that date; of the one held,
        // said again, whatever is left of it
        let mut new = Heard::new(boxes, at.unwrap_or(t), if at.is_some() { seen } else { 0 });
        {
            let held = self.heard.read().unwrap_or_else(|e| e.into_inner());
            if at.is_some_and(|at| at == held.at) {
                new.until = new.until.min(held.until);
            }
        }
        let mut list_kept = self.heard_as(text, new);
        if let Err(why) = &list_kept {
            // the list on disk is an older one: a restart must not go by it,
            // with a box in it that is gone. (When the date alone is not kept,
            // the list on disk is this one, and says its date itself.)
            if let Err(e) = self.forget_kept() {
                list_kept = Err(format!("{why}; {e}"));
            }
        }
        if fewer {
            // a box no longer named leaves the book on disk as well: its
            // addresses, room and word
            self.keep_book();
        }
        list_kept.and(date_kept)
    }

    // The time, noted as it goes on (each pass of the reading loop): a list's
    // age at a restart is counted from the latest this box's clock has shown,
    // to within NOTE_EVERY, should it be set back meanwhile
    pub fn note_time(&self) {
        let t = now();
        let mut dated = self.dated.write().unwrap_or_else(|e| e.into_inner());
        if dated.at > 0 && t >= dated.seen.saturating_add(NOTE_EVERY) {
            dated.seen = t;
            if let Err(e) = self.keep_date(*dated) {
                eprintln!("{e}");
            }
        }
    }

    // on disk before the list is: a date lost would let an older list in
    fn keep_date(&self, d: Dated) -> Result<(), String> {
        let Some(path) = &self.kept else { return Ok(()) };
        put_down(&path.with_file_name(DATED), format!("{} {}", d.at, d.seen).as_bytes()).map_err(|e| format!("boxes: the list's date is not kept: {e}"))
    }

    // the list on disk is no list from now on: emptied in place, or taken
    // away, neither of which needs room
    fn forget_kept(&self) -> Result<(), String> {
        let Some(path) = &self.kept else { return Ok(()) };
        let emptied = std::fs::OpenOptions::new().write(true).truncate(true).open(path).and_then(|f| f.sync_all());
        match emptied {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => std::fs::remove_file(path).and_then(|_| settle(path)).map_err(|_| format!("boxes: the older list on disk could not be put away: {e}")),
        }
    }

    // this box goes by the Worker's list and has none that counts: it ran out
    // (FRESH_FOR, a clock that is off), or a dated one was taken once and none
    // is held (a restart that refused the kept one). It does not know who its
    // siblings are. A box that never used a Worker's list is not
    pub fn lapsed(&self) -> bool {
        let dated = self.dated.read().unwrap_or_else(|e| e.into_inner()).at > 0;
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        (dated || h.at > 0) && !h.counts()
    }

    pub fn told(&self, word: String) {
        *self.word.lock().unwrap_or_else(|e| e.into_inner()) = Some(word);
    }

    pub fn word(&self) -> Option<String> {
        self.word.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    // the word of the list held (arbiter::list_mark)
    pub fn mark(&self) -> Option<String> {
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        (h.at > 0).then(|| list_mark(&h.boxes))
    }

    // a list heard now, as the Worker sent it: kept on disk too
    pub fn heard(&self, text: &str, boxes: Vec<FleetBox>) {
        if let Err(e) = self.heard_as(text, Heard::new(boxes, now(), 0)) {
            eprintln!("{e}");
        }
    }

    fn heard_as(&self, text: &str, new: Heard) -> Result<(), String> {
        let at = new.at;
        let mut kept = Ok(());
        if let Some(path) = &self.kept {
            let done = put_down(path, format!("{at}\n{text}").as_bytes());
            kept = done.map_err(|e| format!("boxes: the list is not kept: {e}"));
        }
        let legacy = new.boxes.iter().any(|b| !b.addrs.is_empty());
        *self.heard.write().unwrap_or_else(|e| e.into_inner()) = new;
        // the boxes' own signed addresses an old Worker still lists, into the
        // book: handed on to whoever asks this box, as any record is
        if legacy {
            self.take_book(Book::from_legacy_list(text, now()));
        }
        kept
    }

    // the boxes while the list is fresh, with where each answers from the
    // book; none once it is not
    pub fn boxes(&self) -> Vec<FleetBox> {
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        if h.counts() {
            let mut boxes = h.boxes.clone();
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
        h.counts() && h.names(key)
    }
}

// Written whole and on the disk before this says so: with the power cut a
// moment later the file is this one, not the one before
fn put_down(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)?;
    settle(path)
}

// a file's name, put or gone, on the disk
fn settle(path: &std::path::Path) -> std::io::Result<()> {
    match path.parent() {
        #[cfg(unix)]
        Some(dir) => std::fs::File::open(dir)?.sync_all(),
        _ => Ok(()),
    }
}

fn fresh(at: u64, t: u64) -> bool {
    at > 0 && at <= t.saturating_add(SKEW) && t.saturating_sub(at) < FRESH_FOR
}

pub fn read_kept(path: &PathBuf, worker_key: &Key) -> Option<(Vec<FleetBox>, u64)> {
    let text = std::fs::read_to_string(path).ok()?;
    let (at, list) = text.split_once('\n')?;
    let (boxes, dated) = parse_list(list, worker_key).ok()?;
    Some((boxes, dated.or(at.parse().ok())?))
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
    use crate::arbiter::{box_message, parse_boxes};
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
            if r.due(START + t, 2 * START + t) {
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
        // a clock set again and again, forward and back: a read each EARLY at
        // the most, and none put off
        let mut r = Reads::new(HOUR);
        let mut n = 0;
        for t in (0..HOUR).step_by(5) {
            if r.due(t, if t % 10 == 0 { START } else { 5 * START }) {
                r.made(t, false, None);
                n += 1;
            }
        }
        assert!((2..=HOUR / EARLY).contains(&n), "{n} reads in an hour");
    }

    fn entry(worker: &SigningKey, n: &str, k: [u8; 32]) -> serde_json::Value {
        serde_json::json!({ "name": n, "key": hex(&k), "at": 10, "tpm_sig": null, "sig": hex(&worker.sign(box_message(n, &k, 10).as_bytes()).to_bytes()) })
    }

    // as the Worker answers, the whole signed over `named` (its own entries,
    // unless a test says otherwise)
    fn signed(worker: &SigningKey, at: u64, entries: Vec<serde_json::Value>, named: &[(&str, [u8; 32])]) -> String {
        let of: Vec<FleetBox> = named.iter().map(|(n, k)| FleetBox { name: n.to_string(), key: *k, at: 10, tpm_sig: None, addrs: vec![], relay: None }).collect();
        let mark = list_mark(&of);
        serde_json::json!({ "boxes": entries, "at": at, "mark": mark, "sig": hex(&worker.sign(list_message(at, &mark).as_bytes()).to_bytes()) }).to_string()
    }

    fn dated(worker: &SigningKey, at: u64, names: &[(&str, [u8; 32])]) -> String {
        signed(worker, at, names.iter().map(|(n, k)| entry(worker, n, *k)).collect(), names)
    }

    fn undated(text: &str) -> String {
        let mut v: serde_json::Value = serde_json::from_str(text).unwrap();
        for k in ["at", "mark", "sig"] {
            v.as_object_mut().unwrap().remove(k);
        }
        v.to_string()
    }

    const ONE: (&str, [u8; 32]) = ("home1", [1; 32]);
    const TWO: (&str, [u8; 32]) = ("home2", [2; 32]);

    fn worker() -> (SigningKey, [u8; 32]) {
        let w = SigningKey::from_bytes(&[9; 32]);
        let k = w.verifying_key().to_bytes();
        (w, k)
    }

    // the Worker makes the same word of the same list (worker.test.mjs)
    #[test]
    fn the_lists_word_is_the_workers() {
        let b = |n: &str, k: u8, at: u64| FleetBox { name: n.into(), key: [k; 32], at, tpm_sig: None, addrs: vec![], relay: None };
        assert_eq!(list_mark(&[b("home2", 2, 20), b("home1", 1, 10)]), "938fedcacc3ad44f");
    }

    // never an older list, across a restart too, and with the list itself
    // lost: the date is kept in a file of its own
    #[test]
    fn a_box_never_goes_back_to_an_older_list() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (w, wk) = worker();
        let t = now();
        let with = dated(&w, t - 100, &[ONE, TWO]);
        let without = dated(&w, t - 50, &[ONE]);
        let l = Listed::kept_at(path.clone(), &wk);
        l.take(&with, &wk).unwrap();
        assert!(l.has(&TWO.1));
        l.take(&without, &wk).unwrap();
        assert!(l.has(&ONE.1) && !l.has(&TWO.1));
        assert!(l.take(&with, &wk).is_err() && !l.has(&TWO.1), "an older list brought a removed box back");
        assert_eq!(l.mark().unwrap(), list_mark(&l.boxes()));
        let again = Listed::kept_at(path.clone(), &wk);
        assert!(again.take(&with, &wk).is_err() && !again.has(&TWO.1), "after a restart");
        std::fs::write(&path, "").unwrap();
        let lost = Listed::kept_at(path, &wk);
        assert!(lost.boxes().is_empty() && lost.take(&with, &wk).is_err(), "with the list lost");
        lost.take(&without, &wk).unwrap();
    }

    // what is on disk beside a newer date is no list: one that could not be
    // written, an older file put back, one without a date
    #[test]
    fn a_kept_list_that_is_not_the_newest_taken_is_none() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (w, wk) = worker();
        let t = now();
        let with = dated(&w, t - 100, &[ONE, TWO]);
        let l = Listed::kept_at(path.clone(), &wk);
        l.take(&with, &wk).unwrap();
        let older = std::fs::read(&path).unwrap();
        l.take(&dated(&w, t - 50, &[ONE]), &wk).unwrap();
        for (why, file) in [("an older file", older), ("no date", format!("{t}\n{}", undated(&with)).into_bytes())] {
            std::fs::write(&path, file).unwrap();
            let again = Listed::kept_at(path.clone(), &wk);
            assert!(again.boxes().is_empty() && !again.has(&TWO.1), "{why} was taken");
            // and it is not stuck: the next read gives it one
            again.take(&dated(&w, t - 40, &[ONE]), &wk).unwrap();
            assert!(again.has(&ONE.1));
        }
    }

    // a list that cannot be written is said, and counts all the same: the box
    // it drops is out now, and after a restart
    #[test]
    fn a_list_that_cannot_be_kept_still_drops_a_box() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (w, wk) = worker();
        let l = Listed::kept_at(path.clone(), &wk);
        l.take(&dated(&w, now() - 100, &[ONE, TWO]), &wk).unwrap();
        // its temporary file is a folder: the write fails, whoever runs this
        std::fs::create_dir(path.with_extension("tmp")).unwrap();
        assert_ne!(path.with_extension("tmp"), path.with_file_name(DATED).with_extension("tmp"));
        let said = l.take(&dated(&w, now() - 50, &[ONE]), &wk).unwrap_err();
        assert!(said.contains("not kept"), "{said}");
        assert!(l.has(&ONE.1) && !l.has(&TWO.1), "a removed box stayed trusted");
        let again = Listed::kept_at(path, &wk);
        assert!(!again.has(&TWO.1) && again.boxes().is_empty(), "the older list on disk was taken");
    }

    // Neither the date nor the list can be written (a full disk): the older
    // list on disk, with a box in it that is gone, is put away, which needs no
    // room, and a restart starts without one
    #[test]
    fn a_full_disk_and_a_restart_do_not_bring_a_removed_box_back() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (w, wk) = worker();
        let l = Listed::kept_at(path.clone(), &wk);
        l.take(&dated(&w, now() - 100, &[ONE, TWO]), &wk).unwrap();
        for f in [path.clone(), path.with_file_name(DATED)] {
            let _ = std::fs::create_dir(f.with_extension("tmp"));
        }
        let newer = dated(&w, now() - 50, &[ONE]);
        assert!(l.take(&newer, &wk).is_err());
        assert!(l.has(&ONE.1) && !l.has(&TWO.1));
        let again = Listed::kept_at(path.clone(), &wk);
        assert!(again.boxes().is_empty() && !again.has(&TWO.1), "the removed box is back after a restart");
        assert!(again.lapsed(), "it does not know its siblings, and must not think it has none");
        // room again: the next list is kept, and all is as before
        for f in [path.clone(), path.with_file_name(DATED)] {
            let _ = std::fs::remove_dir(f.with_extension("tmp"));
        }
        again.take(&newer, &wk).unwrap();
        assert!(Listed::kept_at(path, &wk).has(&ONE.1));
    }

    // a date that is there and does not read: some dated list was taken, and
    // which is not known, so the kept one is none and one without a date too
    #[test]
    fn a_date_that_does_not_read_is_not_no_date() {
        let (w, wk) = worker();
        for bad in ["", "soon", "-1", "5", "5 x"] {
            let dir = tempfile::TempDir::new().unwrap();
            let path = dir.path().join(FILE);
            let with = dated(&w, now() - 100, &[ONE, TWO]);
            Listed::kept_at(path.clone(), &wk).take(&with, &wk).unwrap();
            std::fs::write(path.with_file_name(DATED), bad).unwrap();
            let l = Listed::kept_at(path, &wk);
            assert!(l.boxes().is_empty() && l.lapsed(), "{bad:?}");
            assert!(l.take(&undated(&with), &wk).is_err(), "{bad:?}");
            l.take(&dated(&w, now(), &[ONE]), &wk).unwrap();
        }
    }

    // when a box counts as not knowing its siblings
    #[test]
    fn a_box_without_a_list_it_goes_by_has_lapsed() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (w, wk) = worker();
        // one that never used a Worker's list, and one new to it
        assert!(!Listed::default().lapsed() && !Listed::kept_at(path.clone(), &wk).lapsed());
        let l = Listed::kept_at(path.clone(), &wk);
        l.take(&dated(&w, now() - 10, &[ONE]), &wk).unwrap();
        assert!(!l.lapsed());
        std::fs::remove_file(&path).unwrap();
        let again = Listed::kept_at(path, &wk);
        assert!(again.boxes().is_empty() && again.lapsed());
    }

    // The clock set back does not make a list's day longer: it also ends by
    // the clock that only runs forward
    #[test]
    fn a_clock_set_back_does_not_keep_a_list_alive() {
        let mut h = Heard::new(vec![], now() - FRESH_FOR + 2, 0);
        assert!(h.counts());
        // as with the box's clock put back to when the list was made
        h.at = now();
        std::thread::sleep(Duration::from_millis(2100));
        assert!(!h.counts());
        // and a list from ahead of the clock has a day at the most
        assert!(Heard::new(vec![], now() + 10 * FRESH_FOR, 0).until.unwrap() <= Instant::now() + Duration::from_secs(FRESH_FOR));
    }

    // The same list said again has what is left of its day and no new one, with
    // the clock held back too, and also once it is over; a strictly newer one
    // starts a day
    #[test]
    fn the_same_date_again_has_no_new_day() {
        let dir = tempfile::TempDir::new().unwrap();
        let (w, wk) = worker();
        let l = Listed::kept_at(dir.path().join(FILE), &wk);
        let t = now();
        let list = dated(&w, t - 10, &[ONE, TWO]);
        l.take(&list, &wk).unwrap();
        for left in [Duration::from_secs(5), Duration::ZERO] {
            // as after most of a day by the forward clock, this box's clock
            // held where it was
            let until = Instant::now() + left;
            l.heard.write().unwrap().until = Some(until);
            l.take(&list, &wk).unwrap();
            assert!(l.heard.read().unwrap().until.unwrap() <= until, "a new day for the same date");
            assert_eq!(l.has(&TWO.1), !left.is_zero());
        }
        l.take(&dated(&w, t - 9, &[ONE]), &wk).unwrap();
        assert!(l.has(&ONE.1) && !l.has(&TWO.1));
    }

    // over a restart a list is as old as this box's clock has ever shown
    // since, not as the clock says now; and a clock that was far ahead once
    // does not cost it the next list
    #[test]
    fn a_clock_set_back_over_a_restart_does_not_keep_a_list_alive() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let file = path.with_file_name(DATED);
        let (w, wk) = worker();
        let t = now();
        let l = Listed::kept_at(path.clone(), &wk);
        let list = dated(&w, t - 10, &[ONE, TWO]);
        l.take(&list, &wk).unwrap();
        assert!(Listed::kept_at(path.clone(), &wk).has(&TWO.1));
        // noted as time goes on, and no more often than that
        l.dated.write().unwrap().seen = t - NOTE_EVERY - 1;
        l.note_time();
        assert!(l.dated.read().unwrap().seen >= t);
        let before = std::fs::read_to_string(&file).unwrap();
        l.note_time();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        // the clock was a day on, then set back, and the box restarted
        std::fs::write(&file, format!("{} {}", t - 10, t + FRESH_FOR)).unwrap();
        let again = Listed::kept_at(path.clone(), &wk);
        assert!(!again.has(&TWO.1) && again.lapsed());
        again.take(&list, &wk).unwrap();
        assert!(!again.has(&TWO.1), "said again after the restart");
        // the Worker's next date is as good as any
        again.take(&dated(&w, t - 5, &[ONE]), &wk).unwrap();
        assert!(again.has(&ONE.1) && Listed::kept_at(path, &wk).has(&ONE.1));
    }

    // the date alone cannot be written: the list on disk is the new one and
    // says its date itself, so it stays, and so does the floor
    #[test]
    fn a_date_that_cannot_be_kept_does_not_cost_the_new_list() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (w, wk) = worker();
        let l = Listed::kept_at(path.clone(), &wk);
        let with = dated(&w, now() - 100, &[ONE, TWO]);
        l.take(&with, &wk).unwrap();
        std::fs::create_dir(path.with_file_name(DATED).with_extension("tmp")).unwrap();
        let said = l.take(&dated(&w, now() - 50, &[ONE]), &wk).unwrap_err();
        assert!(said.contains("date is not kept"), "{said}");
        let again = Listed::kept_at(path, &wk);
        assert!(again.has(&ONE.1) && !again.has(&TWO.1), "the new list was thrown away");
        assert!(again.take(&with, &wk).is_err(), "and the floor with it");
    }

    // a day without the Worker costs no address: the book is as it was once
    // the list counts again, whatever this box noted meanwhile
    #[test]
    fn what_is_known_of_the_others_outlasts_a_lapse() {
        use crate::arbiter::addrs_message;
        let (k1, k2) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]));
        let (one, two) = (k1.verifying_key().to_bytes(), k2.verifying_key().to_bytes());
        let of = |k: &[Key]| -> Vec<FleetBox> { k.iter().enumerate().map(|(i, k)| FleetBox { name: format!("b{i}"), key: *k, at: 1, tpm_sig: None, addrs: vec![], relay: None }).collect() };
        let record = |k: &SigningKey| {
            let (key, at, addrs) = (k.verifying_key().to_bytes(), now(), vec!["http://192.168.1.21:7480".to_string()]);
            crate::reach::Record { key, addrs_sig: Some(k.sign(addrs_message(&key, at, &addrs).as_bytes()).to_bytes()), addrs, addrs_at: at, relay: None, room: None }
        };
        let l = Listed::default();
        l.replace(of(&[one, two]));
        let mut b = Book::default();
        b.take(record(&k1));
        assert_eq!(l.take_book(b), 1);
        l.replace_at(of(&[one, two]), now() - FRESH_FOR - 1);
        assert!(l.book().records.is_empty(), "handed out or used while the list does not count");
        let mut b = Book::default();
        b.take(record(&k2));
        assert_eq!(l.take_book(b), 0, "nothing is taken of a box while it does not");
        l.replace(of(&[one, two]));
        assert_eq!(l.boxes()[0].addrs.len(), 1, "its address was thrown away");
        // one the list no longer names goes, for good
        l.replace(of(&[two]));
        l.take_book(Book::default());
        l.replace(of(&[one, two]));
        assert!(l.book().records.is_empty());
    }

    // The transport goes by the list on every pass: a dropped box is cut off,
    // every box is when the list has run out (no storage Worker for a day),
    // peers of the settings stay, and the first good read brings them back
    #[tokio::test]
    async fn the_transport_lets_go_when_the_list_does_and_comes_back_with_it() {
        use commonty_transport::{mem::Hub, NodeAddr, NodeKey, Roster, Transport};
        const ALPN: &[u8] = b"commonty/test/1";
        let me = NodeKey([7; 32]);
        let (hub, roster, theirs) = (Hub::new(), Roster::new(), Roster::new());
        theirs.replace(crate::link::roster_of(&[("me".into(), me.0)]));
        let node = |k: Key, r: &std::sync::Arc<Roster>| hub.node(NodeKey(k), r.clone(), vec![ALPN.to_vec()]);
        let (t, one, two, set) = (node(me.0, &roster), node(ONE.1, &theirs), node(TWO.1, &theirs), node([5; 32], &theirs));
        let to = NodeAddr::new(me);
        let of = |boxes: &[(&str, Key)]| -> Vec<FleetBox> {
            boxes.iter().map(|(n, k)| FleetBox { name: n.to_string(), key: *k, at: 1, tpm_sig: None, addrs: vec![], relay: None }).collect()
        };
        let l = Listed::default();
        let mut e = Enforced::new(vec![("settings".into(), [5; 32])]);
        l.replace(of(&[ONE, TWO]));
        assert_eq!(e.pass(&l, &roster, Some(t.as_ref())), Some((0, 0)));
        assert_eq!(e.pass(&l, &roster, Some(t.as_ref())), None, "nothing changed");
        let (c1, c2, c5) = (one.dial(&to, ALPN).await.unwrap(), two.dial(&to, ALPN).await.unwrap(), set.dial(&to, ALPN).await.unwrap());
        let here: Vec<_> = [t.accept().await.unwrap(), t.accept().await.unwrap(), t.accept().await.unwrap()].into();
        let soon = std::time::Duration::from_secs(5);
        l.replace(of(&[ONE]));
        assert_eq!(e.pass(&l, &roster, Some(t.as_ref())), Some((1, 1)));
        tokio::time::timeout(soon, c2.closed()).await.expect("a dropped box stayed connected");
        assert!(two.dial(&to, ALPN).await.is_err());
        // no read for a day: the list held counts no more
        l.replace_at(of(&[ONE]), now() - FRESH_FOR - 1);
        assert!(l.lapsed());
        assert_eq!(e.pass(&l, &roster, Some(t.as_ref())), Some((1, 1)));
        tokio::time::timeout(soon, c1.closed()).await.expect("a list that ran out kept a box connected");
        assert!(one.dial(&to, ALPN).await.is_err() && t.dial(&NodeAddr::new(NodeKey(ONE.1)), ALPN).await.is_err());
        // the settings' own peer was never the list's to drop
        assert!(tokio::time::timeout(std::time::Duration::from_millis(50), c5.closed()).await.is_err());
        // a good read again
        l.replace(of(&[ONE]));
        assert!(!l.lapsed());
        assert_eq!(e.pass(&l, &roster, Some(t.as_ref())), Some((0, 0)));
        one.dial(&to, ALPN).await.unwrap();
        drop(here);
    }

    // a list without a date: 0.46's, taken by a box that never saw a dated
    // one; from then on refused, a restart later too, since whoever answers in
    // the Worker's place could leave the date out
    #[test]
    fn a_date_once_seen_cannot_be_left_out() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (w, wk) = worker();
        let with = dated(&w, now() - 100, &[ONE, TWO]);
        let l = Listed::kept_at(path.clone(), &wk);
        l.take(&undated(&with), &wk).unwrap();
        assert!(l.has(&TWO.1), "a Worker of 0.46");
        // some of the three left out is no list at all, before that too
        for k in ["at", "sig"] {
            let mut v: serde_json::Value = serde_json::from_str(&with).unwrap();
            v.as_object_mut().unwrap().remove(k);
            assert!(l.take(&v.to_string(), &wk).is_err(), "without its {k}");
        }
        l.take(&dated(&w, now() - 50, &[ONE]), &wk).unwrap();
        assert!(l.take(&undated(&with), &wk).is_err() && !l.has(&TWO.1));
        let again = Listed::kept_at(path, &wk);
        assert!(again.take(&undated(&with), &wk).is_err() && !again.has(&TWO.1), "after a restart");
    }

    // what is used is what was signed: a list with an entry this box would
    // leave out, or one added, taken away or moved on, is refused whole
    #[test]
    fn a_dated_list_is_taken_whole_or_not_at_all() {
        let (w, wk) = worker();
        let t = now() - 10;
        let good = [entry(&w, "home1", ONE.1), entry(&w, "home2", TWO.1)];
        let mut unsigned = good[1].clone();
        unsigned["sig"] = serde_json::json!(hex(&[0; 64]));
        let both = [ONE, TWO];
        for (why, text) in [
            ("an entry with no good signature", signed(&w, t, vec![good[0].clone(), unsigned], &both)),
            ("a name no box has", signed(&w, t, vec![good[0].clone(), entry(&w, "home 2", TWO.1)], &[ONE, ("home 2", TWO.1)])),
            ("a line end in a name", signed(&w, t, vec![good[0].clone(), entry(&w, "home2\nx", TWO.1)], &[ONE, ("home2\nx", TWO.1)])),
            ("a key twice", signed(&w, t, vec![good[0].clone(), entry(&w, "other", ONE.1)], &[ONE, ("other", ONE.1)])),
            ("one left out", signed(&w, t, vec![good[0].clone()], &both)),
            ("one put in", signed(&w, t, good.to_vec(), &[ONE])),
            ("another key's", signed(&SigningKey::from_bytes(&[8; 32]), t, good.to_vec(), &both)),
        ] {
            let l = Listed::default();
            assert!(l.take(&text, &wk).is_err() && l.boxes().is_empty(), "{why}");
        }
        let mut later: serde_json::Value = serde_json::from_str(&dated(&w, t, &both)).unwrap();
        later["at"] = serde_json::json!(t + 5);
        assert!(Listed::default().take(&later.to_string(), &wk).is_err(), "its date moved on");
        Listed::default().take(&dated(&w, t, &both), &wk).unwrap();
    }

    // a day from when the Worker made it, however often it is said again
    #[test]
    fn an_old_list_said_again_grows_no_younger() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (w, wk) = worker();
        let l = Listed::kept_at(path.clone(), &wk);
        let nearly = dated(&w, now() - FRESH_FOR + 3, &[ONE, TWO]);
        l.take(&nearly, &wk).unwrap();
        assert!(l.has(&TWO.1));
        while now() < serde_json::from_str::<serde_json::Value>(&nearly).unwrap()["at"].as_u64().unwrap() + FRESH_FOR {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        l.take(&nearly, &wk).unwrap();
        assert!(!l.has(&TWO.1) && l.boxes().is_empty(), "the same list again made it young");
        assert!(!Listed::kept_at(path, &wk).has(&TWO.1), "a restart made it young");
    }

    // A box whose clock is wrong has no siblings until it is right (they and
    // the Worker refuse it as it is), keeps what it knew, and is back with the
    // next read, which the clock being set brings on at once
    #[test]
    fn a_wrong_clock_takes_no_box_out_for_good() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (w, wk) = worker();
        let true_now = now();
        let list = dated(&w, true_now, &[ONE, TWO]);
        // as it counts at any clock: what the box holds is the same
        for (off, counts) in [(0i64, true), (-100, true), (-3600, false), (-86_400 * 365, false), (3600, true), (86_400 * 3, false)] {
            assert_eq!(fresh(true_now, true_now.saturating_add_signed(off)), counts, "a clock {off} s off");
        }
        // behind: the Worker's list is from its future, and is not taken
        let ahead = dated(&w, true_now + SKEW + 60, &[ONE]);
        let l = Listed::kept_at(path.clone(), &wk);
        l.take(&list, &wk).unwrap();
        assert!(l.take(&ahead, &wk).is_err());
        assert!(l.has(&TWO.1), "a refused list changed the one held");
        assert!(std::fs::read_to_string(path.with_file_name(DATED)).unwrap().starts_with(&format!("{true_now} ")), "a date refused was kept");
        // the clock set, by a little or by years, either way: read at once
        for step in [SKEW as i64 + 1, -(SKEW as i64) - 1, 86_400 * 365, -86_400 * 365] {
            let mut r = Reads::new(HOUR);
            assert!(r.due(0, true_now));
            r.made(0, false, None);
            assert!(!r.due(EARLY + 5, true_now + EARLY + 5));
            assert!(r.due(EARLY + 10, (true_now + EARLY + 10).saturating_add_signed(step)), "a step of {step} s");
        }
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
