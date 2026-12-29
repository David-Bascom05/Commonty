//! Devices that act in the middle of each other's syncs: at any call to the
//! box, others join, write, count, offer checkpoints and sync; the connection
//! goes at any call; apps are closed, and folders put back from a copy. A
//! device always shows its own and takes what is written, notes, a page it
//! rewrites and what it deletes, and in the end all show the same. A third have two copies
//! of each folder. `BETWEEN_FROM` and `BETWEEN_SEEDS` choose the histories.
use commonty_records_store::app::{Counter, Db, Indexes, Kept, Latest, Set, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const COPY: [&str; 2] = ["copy", "other"];
const T: Table = Table::new("notes", 1);
const PAGES: Table = Table::new("pages", 1);
const TEXT: Text = Text::new("text");
const PLAYS: Counter = Counter::new("plays");
/// one record of all, each adding and removing in its set, and writing a field
/// that keeps every value written apart and one that shows the latest
const SHARED: Table = Table::new("shared", 1);
const TAGS: Set = Set::new("tags");
const CODE: Kept = Kept::new("code");
const WHERE: Latest = Latest::new("where");
/// one that all rename, delete and bring back
const HALL: [u8; 16] = [9; 16];
const SONG: [u8; 16] = [7; 16];
const NOW: u64 = 1_800_000_000_000;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        (z ^ (z >> 31)) % n
    }
}

type Act<'a> = Box<dyn FnOnce() + 'a>;

/// The box as one sync reaches it
struct Line<'a> {
    to: &'a dyn PieceStore,
    calls: Cell<u64>,
    /// at which call others act, and what they do
    then: (u64, RefCell<Option<Act<'a>>>),
    /// from which call on it answers no more; that one is still done
    cut: u64,
}

// one sync uses it, on the thread that runs the history
unsafe impl Sync for Line<'_> {}
unsafe impl Send for Line<'_> {}

impl Line<'_> {
    fn call<T>(&self, call: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let n = self.calls.replace(self.calls.get() + 1);
        if n == self.then.0 {
            if let Some(act) = self.then.1.take() {
                act();
            }
        }
        match n.cmp(&self.cut) {
            std::cmp::Ordering::Less => call(),
            std::cmp::Ordering::Equal => call().and_then(|_| Err(io::ErrorKind::NotConnected.into())),
            std::cmp::Ordering::Greater => Err(io::ErrorKind::NotConnected.into()),
        }
    }
}

impl PieceStore for Line<'_> {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.call(|| match self.to.get(name) {
            // each name once
            Ok(held) if held == bytes => Ok(()),
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => self.to.put(name, bytes).inspect(|()| STOOD.with(|s| { s.borrow_mut().insert(bytes.to_vec()); })),
        })
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.call(|| self.to.get(name))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.call(|| self.to.get_range(name, offset, len))
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.call(|| self.to.exists(name))
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.call(|| self.to.delete(name))
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.call(|| self.to.list(prefix))
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn free(&self) -> io::Result<u64> {
        Ok(1 << 40)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        Ok((1 << 40, 0))
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(Vec::new())
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        Ok(true)
    }
    fn takes_records(&self) -> io::Result<bool> {
        self.call(|| Ok(true))
    }
    commonty_storage::no_retention!();
}

/// Who left the account, and which devices have heard of it
type Left = Arc<Mutex<BTreeSet<(u8, u8)>>>;

/// By this in the place of who left, one is a guest, who may only read
const READS: u8 = 100;

/// With the keys up to `most`: a change of keys keeps the naming key
fn open(dir: &Path, who: u8, most: u64, left: &Left) -> Db {
    let mut ring = Ring::default();
    for g in 0..=most {
        ring.gens.insert(g, GenKeys::from_secret([5; 32], &[6 + g as u8; 32]));
    }
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    let left = left.clone();
    let signers: Vec<[u8; 32]> = (11..15).map(|n| SigningKey::from_bytes(&[n; 32]).verifying_key().to_bytes()).collect();
    let accepts = move |signer: &[u8; 32]| match signers.iter().position(|s| s == signer) {
        Some(n) if left.lock().unwrap().contains(&(who, 11 + n as u8)) => Standing::Before,
        Some(n) if left.lock().unwrap().contains(&(who, READS + n as u8)) => Standing::Reads,
        _ => Standing::Now,
    };
    let db = Db::open(dir, keys, Box::new(accepts), Indexes::default()).unwrap_or_else(|e| panic!("device {who} does not open: {e}"));
    let mut store = db.store().unwrap();
    store.replica.flush_at = 3;
    store.replica.spare_pages = 0;
    drop(store);
    db
}

fn copy_dir(from: &Path, to: &Path) {
    let _ = fs::remove_dir_all(to);
    fs::create_dir_all(to).unwrap();
    for f in fs::read_dir(from).unwrap().flatten() {
        match f.path().is_dir() {
            true => copy_dir(&f.path(), &to.join(f.file_name())),
            false => drop(fs::copy(f.path(), to.join(f.file_name())).unwrap()),
        }
    }
}

struct Device {
    home: PathBuf,
    who: u8,
    /// it left: what it shows and writes from then on is not looked at
    gone: bool,
    /// it is a guest now and then, whose own writes come and go with that: they
    /// are not looked at
    guest: bool,
    /// the newest keys it holds
    keys: u64,
    db: Option<Db>,
    /// what it must show, and all it ever wrote
    shows: BTreeSet<String>,
    wrote: BTreeSet<String>,
    /// what it showed once all its batches had stood on a box: it is there in
    /// the end, though the folder was put back since
    sent: BTreeSet<String>,
    counted: u64,
    /// what its own page says, rewritten again and again, each time with more;
    /// or something later, where the folder was put back since
    page: u64,
    later: bool,
    /// what a later self of this folder wrote there: made apart from what is
    /// written since the folder was put back, the higher stamp shows
    apart: BTreeSet<u64>,
    pages: BTreeSet<u64>,
    /// notes it deleted, and those it did ever: a folder put back may have sent
    /// that before
    deleted: BTreeSet<String>,
    ever: BTreeSet<String>,
    ids: BTreeMap<String, [u8; 16]>,
    /// how often this self of the folder counted, and the pages it wrote
    line: u64,
    known: BTreeSet<u64>,
    kinds: Kinds,
    kinds_sent: BTreeSet<Named>,
    /// one copy of the folder, or two
    copied: [Option<Copied>; 2],
}

/// What a device showed as its folder was copied
#[derive(Clone)]
struct Copied {
    shows: BTreeSet<String>,
    page: u64,
    deleted: BTreeSet<String>,
    line: u64,
    known: BTreeSet<u64>,
    kinds: Kinds,
}

/// A name in the set (true) or a value of the field that keeps all
type Named = (bool, String);

/// What this self of a folder put in the shared record, and what it took out:
/// removed from the set, or replaced where it showed
#[derive(Clone, Default)]
struct Kinds {
    put: BTreeSet<Named>,
    out: BTreeSet<Named>,
}

/// What both shared records show: the names, where one is, and the title of the
/// other where that is listed
type Shows = (BTreeSet<Named>, Option<String>, Option<Option<String>>);

/// What the shared record shows
fn shared(db: &Db) -> BTreeSet<Named> {
    let tags = db.members(&SHARED, SONG, TAGS).into_iter().map(|t| (true, t));
    tags.chain(db.kept(&SHARED, SONG, CODE).into_iter().map(|t| (false, t))).collect()
}

impl Device {
    fn db(&mut self) -> &mut Db {
        self.db.as_mut().unwrap()
    }
    fn look(&mut self, did: &str) {
        follows(self.db());
        if self.gone || self.guest {
            return;
        }
        let shows = self.shows.clone();
        let db = self.db();
        let there = texts(db);
        // what it could not make again by itself it asks about, in full
        let unsent = db.unsent();
        let undeleted: BTreeSet<[u8; 16]> = unsent.iter().filter(|u| u.field == "deleted" || u.value.is_none()).map(|u| u.record).collect();
        let asked: BTreeSet<Vec<u8>> = unsent.into_iter().filter_map(|u| u.value).collect();
        let lacks: Vec<&String> = shows.difference(&there).filter(|n| !asked.contains(n.as_bytes())).collect();
        assert!(lacks.is_empty(), "own gone after {did}: {lacks:?}; asked {asked:?}");
        let back: Vec<&String> = self.deleted.intersection(&there).filter(|n| !self.ids.get(*n).is_some_and(|id| undeleted.contains(id))).collect();
        assert!(back.is_empty(), "deleted and back after {did}: {back:?}");
        let page = page(self.db.as_ref().unwrap(), self.who);
        // or about the later one that self wrote over it
        let theirs = self.apart.iter().any(|p| *p > self.page && asked.contains(p.to_string().as_bytes()));
        assert!(page == self.page || self.later && page > self.page || self.apart.contains(&page) || asked.contains(self.page.to_string().as_bytes()) || theirs, "own page says {page} after {did}, not {}; asked {asked:?}", self.page);
    }
}

/// What the page of `who` says
fn page(db: &Db, who: u8) -> u64 {
    db.text(&PAGES, [who; 16], TEXT).and_then(|t| t.parse().ok()).unwrap_or(0)
}

/// The app's copy shows what the merged records give, record by record
fn follows(db: &Db) {
    for (table, name) in [(&T, "notes"), (&PAGES, "pages"), (&SHARED, "shared")] {
        let gives: BTreeMap<[u8; 16], (Option<commonty_records::view::Record>, usize)> = {
            let store = db.store().unwrap();
            let cells = store.replica.cells();
            let mut ids = BTreeSet::new();
            cells.each(|k, _| if *k.table == *name { ids.insert(k.record); });
            let tags = |id| cells.record(name, id).iter().filter(|(k, v)| &*k.field == "tags" && !v.is_empty()).count();
            ids.iter().map(|id| (*id, (commonty_records::view::record(cells, name, id), tags(id)))).collect()
        };
        let lists: Vec<[u8; 16]> = gives.iter().filter(|(_, g)| g.0.is_some()).map(|(id, _)| *id).collect();
        assert_eq!(db.list(table, usize::MAX), lists, "the app's copy of {name} lists others than the records");
        for (id, (gives, tags)) in gives {
            let there = gives.is_some();
            let gives = gives.unwrap_or_default();
            let text = |f: &str| gives.get(f).filter(|v| !v.is_empty()).map(|v| String::from_utf8_lossy(v).into_owned());
            assert_eq!((db.text(table, id, TEXT), db.text(table, id, WHERE)), (text("text"), text("where")), "the app's copy of {name} says otherwise than the records");
            let total = gives.get("plays").and_then(|v| v.as_slice().try_into().ok()).map_or(0, u64::from_le_bytes);
            assert_eq!(db.total(table, id, PLAYS), total, "the app's copy of {name} counts otherwise than the records");
            assert_eq!(db.members(table, id, TAGS).len(), if there { tags } else { 0 }, "the app's copy of {name} has another set than the records");
        }
    }
}

fn texts(db: &Db) -> BTreeSet<String> {
    db.list(&T, usize::MAX).into_iter().filter_map(|id| db.text(&T, id, TEXT)).collect()
}

#[derive(Clone, Default)]
struct Less {
    out: BTreeSet<u64>,
    holds: BTreeSet<u64>,
}

struct World<'a> {
    place: &'a DirStore,
    /// a second box, in half the histories
    second: Option<&'a DirStore>,
    devices: Vec<RefCell<Device>>,
    /// the steps left out, and those whose connection holds, as a history is
    /// made smaller; and every step there was
    less: &'a Less,
    steps: RefCell<Vec<u64>>,
    did: RefCell<Vec<String>>,
    /// each device has two copies of its folder
    two: bool,
    step: Cell<u64>,
    wrong: RefCell<Option<Box<dyn std::any::Any + Send>>>,
    /// folders are put back in this one
    copies: bool,
    /// one leaves the account in this one, and is it so already
    leaves: bool,
    left: Left,
    /// one is made a guest and a writer again, and whether it is one now
    guest: Option<u8>,
    reads: Cell<bool>,
    /// the shared record is written in this one; what a folder took out before
    /// it was put back, whose folder that was, and the last that was written
    /// where the latest shows
    kinds: bool,
    unsure: RefCell<BTreeSet<Named>>,
    put_back: RefCell<BTreeSet<usize>>,
    last: RefCell<String>,
    /// titles written over by one who saw them, and whether it was ever brought
    /// back: that writes again what it said
    old: RefCell<BTreeSet<String>>,
    back: Cell<bool>,
    /// syncs find the first box away and the second there, one in four
    away: bool,
    /// the clock of all; in some histories weeks go by between syncs, and who
    /// is silent too long is taken off the list
    now: Cell<u64>,
    days: bool,
    /// the keys change in this one, and which are the newest
    changes: bool,
    keys: Cell<u64>,
}

impl World<'_> {
    fn tell(&self, deep: usize, what: String) {
        self.did.borrow_mut().push(format!("{}{what}", "    ".repeat(deep)));
    }
    /// One thing done by a device that is not in the middle of something
    fn act(&self, deep: usize, id: u64) {
        self.steps.borrow_mut().push(id);
        if self.less.out.contains(&id) {
            return;
        }
        // each step draws its own, so that another can be left out
        let mut rng = Rng(id);
        let free: Vec<usize> = (0..self.devices.len()).filter(|i| self.devices[*i].try_borrow_mut().is_ok()).collect();
        if free.is_empty() {
            return;
        }
        let i = free[rng.below(free.len() as u64) as usize];
        let mut d = self.devices[i].borrow_mut();
        let step = self.step.replace(self.step.get() + 1);
        if self.kinds && (id >> 40) % 4 == 0 {
            return self.share(deep, i, &mut d, step, rng.below(14));
        }
        match rng.below(100) {
            0..=11 => {
                let next = step + 1;
                let who = d.who;
                self.tell(deep, format!("{i} makes its page say {next}"));
                // what it shows now is replaced by this one, for good
                let was = page(d.db(), who);
                if d.apart.contains(&was) {
                    d.apart.remove(&was);
                }
                let done = d.db().edit(&PAGES, |e| e.put([who; 16], TEXT, next.to_string()));
                assert!(done.is_ok() || d.gone || d.guest, "device {i} may not rewrite: {done:?}");
                (d.page, d.later) = (next, false);
                d.pages.insert(next);
                d.known.insert(next);
                d.look("rewriting");
            }
            12..=15 if !d.shows.is_empty() => {
                let shows: Vec<String> = d.shows.iter().cloned().collect();
                let note = shows[rng.below(shows.len() as u64) as usize].clone();
                self.tell(deep, format!("{i} deletes {note}"));
                let id = d.ids[&note];
                let done = d.db().edit(&T, |e| e.delete(id));
                assert!(done.is_ok() || d.gone || d.guest, "device {i} may not delete: {done:?}");
                d.shows.remove(&note);
                d.ever.insert(note.clone());
                d.deleted.insert(note);
                d.look("deleting");
            }
            16..=29 => {
                let text = format!("{i}:{step}");
                self.tell(deep, format!("{i} writes {step}"));
                let done = d.db().edit(&T, |e| {
                    let id = e.new_record();
                    e.put(id, TEXT, &text);
                    id
                });
                assert!(done.is_ok() || d.gone || d.guest, "device {i} may not write: {done:?}");
                let Ok(id) = done else { return };
                d.ids.insert(text.clone(), id);
                d.shows.insert(text.clone());
                d.wrote.insert(text);
                d.look("writing");
            }
            30..=37 => {
                self.tell(deep, format!("{i} counts"));
                let done = d.db().edit(&T, |e| e.count(SONG, PLAYS, 1));
                assert!(done.is_ok() || d.gone || d.guest, "device {i} may not count: {done:?}");
                d.counted += 1;
                d.line += 1;
            }
            38..=40 if self.guest.is_some() => {
                // each hears of it by itself, the guest too
                if rng.below(3) == 0 {
                    self.reads.set(!self.reads.get());
                }
                let (who, reads) = (self.guest.unwrap() - 11, self.reads.get());
                self.tell(deep, format!("{i} hears that {who} {}", if reads { "is a guest" } else { "writes" }));
                let mut left = self.left.lock().unwrap();
                match reads {
                    true => left.insert((d.who, READS + who)),
                    false => left.remove(&(d.who, READS + who)),
                };
            }
            38..=40 if self.leaves && !d.gone => {
                // the others hear of it one by one, the one who left never
                let who = self.left.lock().unwrap().first().map(|l| l.1);
                let who = who.or_else(|| {
                    let other = free[rng.below(free.len() as u64) as usize];
                    let mut other = self.devices[other].try_borrow_mut().ok()?;
                    other.gone = true;
                    Some(other.who)
                });
                if let Some(who) = who {
                    self.tell(deep, format!("{i} hears that {} left", who - 11));
                    self.left.lock().unwrap().insert((d.who, who));
                }
            }
            38..=43 => {
                // one who left gets no new keys
                if self.changes && !d.gone && rng.below(2) == 0 {
                    self.keys.set(self.keys.get() + u64::from(rng.below(3) == 0));
                    d.keys = self.keys.get();
                    self.tell(deep, format!("{i} has the keys {}", d.keys));
                }
                DID.with(|t| t.borrow_mut()[5] += 1);
                self.tell(deep, format!("{i} opens again"));
                drop(d.db.take());
                d.db = Some(open(&d.home, d.who, d.keys, &self.left));
                d.look("opening again");
            }
            44..=47 if self.copies => {
                let to = if self.two { rng.below(2) as usize } else { 0 };
                self.tell(deep, format!("{i} is copied{}", ["", " to a second place"][to]));
                drop(d.db.take());
                copy_dir(&d.home, &d.home.with_extension(COPY[to]));
                d.copied[to] = Some(Copied { shows: d.shows.clone(), page: d.page, deleted: d.deleted.clone(), line: d.line, known: d.known.clone(), kinds: d.kinds.clone() });
                d.db = Some(open(&d.home, d.who, d.keys, &self.left));
            }
            48..=50 if d.copied.iter().any(Option::is_some) => {
                let from = if d.copied.iter().all(Option::is_some) { rng.below(2) as usize } else { usize::from(d.copied[0].is_none()) };
                self.tell(deep, format!("{i} is put back from the {}copy", ["", "second "][from]));
                drop(d.db.take());
                copy_dir(&d.home.with_extension(COPY[from]), &d.home);
                DID.with(|t| t.borrow_mut()[4] += 1);
                let was = d.copied[from].clone().unwrap();
                self.put_back.borrow_mut().insert(i);
                let was_out = std::mem::replace(&mut d.kinds, was.kinds).out;
                self.unsure.borrow_mut().extend(was_out);
                (d.shows, d.page, d.deleted, d.line, d.known) = (was.shows, was.page, was.deleted, was.line, was.known);
                let ever = d.ever.clone();
                d.shows.retain(|n| !ever.contains(n));
                d.later = true;
                d.apart = d.pages.difference(&d.known).copied().collect();
                d.db = Some(open(&d.home, d.who, d.keys, &self.left));
                d.look("being put back");
            }
            what => {
                let (then, cut) = (rng.below(40), if rng.below(3) == 0 { rng.below(50) } else { u64::MAX });
                let holds = self.less.holds.contains(&id);
                let cut = if holds { u64::MAX } else { cut };
                let others = if deep < 2 && rng.below(2) == 0 { 1 + rng.below(6) } else { 0 };
                let offers = what >= 90;
                if self.days && deep == 0 && id % 5 == 0 {
                    let days = 1 + id / 5 % 60;
                    self.now.set(self.now.get() + days * 24 * 3600 * 1000);
                    DID.with(|t| t.borrow_mut()[6] += days);
                    self.tell(deep, format!("{days} days go by"));
                }
                let line = Line {
                    to: self.place,
                    calls: Cell::new(0),
                    then: (then, RefCell::new((others > 0).then(|| -> Act { Box::new(move || {
                        // what goes wrong in there is said once the store is let go
                        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (0..others).for_each(|n| self.act(deep + 1, Rng(id + 1 + n).below(u64::MAX)))));
                        if let Err(e) = done {
                            *self.wrong.borrow_mut() = Some(e);
                        }
                    }) }))),
                    cut,
                };
                // now and then the first box is away from the start, and the second not
                let cut = if self.away && !holds && id % 4 == 0 { 0 } else { cut };
                let line = Line { cut, ..line };
                DID.with(|t| {
                    let mut t = t.borrow_mut();
                    t[0] += 1;
                    t[1] += u64::from(cut != u64::MAX);
                    t[2] += u64::from(others > 0);
                });
                self.tell(deep, format!("{i} {} (others at {then}: {others}, cut at {cut})", if offers { "offers" } else { "syncs" }));
                // the second box may be out of reach, from the start or from some call on
                let cut = if self.second.is_some() && rng.below(3) == 0 { rng.below(50).saturating_sub(15) } else { u64::MAX };
                let cut = if holds { u64::MAX } else { cut };
                let other = self.second.map(|to| Line { to, calls: Cell::new(0), then: (0, RefCell::new(None)), cut });
                let boxes: Vec<&dyn PieceStore> = [&line as &dyn PieceStore].into_iter().chain(other.iter().map(|o| o as &dyn PieceStore)).collect();
                if self.second.is_some() {
                    DID.with(|t| t.borrow_mut()[3] += u64::from(cut != u64::MAX));
                    self.tell(deep, format!("the second box is cut at {cut}"));
                }
                let said = match offers {
                    true => d.db().checkpoint(&boxes),
                    false => d.db().syncer().and_then(|s| s.sync_at(&boxes, self.now.get())),
                };
                if let Some(e) = self.wrong.take() {
                    std::panic::resume_unwind(e);
                }
                self.tell(deep, format!("{i} done after {} calls: {:?}", line.calls.get(), said.err().map(|e| e.to_string())));
                d.db().refresh().unwrap();
                follows(d.db());
                if !d.gone && !d.guest && stood(d.db()) {
                    // not what it only asks the person about
                    let there = texts(d.db());
                    let shows: Vec<String> = d.shows.intersection(&there).cloned().collect();
                    d.sent.extend(shows);
                    let shows = shared(d.db());
                    let sent: Vec<Named> = d.kinds.put.intersection(&shows).cloned().collect();
                    d.kinds_sent.extend(sent);
                }
                d.look("a sync");
            }
        }
    }
}

impl World<'_> {
    /// Something written in the record all share
    fn share(&self, deep: usize, i: usize, d: &mut Device, step: u64, what: u64) {
        d.db().refresh().unwrap();
        follows(d.db());
        let there = shared(d.db());
        let name = format!("{i}:{step}");
        if what >= 10 {
            return self.share_hall(deep, i, d, name, what);
        }
        let tag = there.iter().filter(|n| n.0).nth(step as usize % there.iter().filter(|n| n.0).count().max(1)).cloned();
        let mut kinds = d.kinds.clone();
        let done = match (what, tag) {
            (0..=2, Some((_, tag))) => {
                self.tell(deep, format!("{i} takes {tag} out"));
                kinds.out.insert((true, tag.clone()));
                d.db().edit(&SHARED, |e| e.remove(SONG, TAGS, &tag))
            }
            (0..=5, _) => {
                self.tell(deep, format!("{i} adds {step}"));
                kinds.put.insert((true, name.clone()));
                d.db().edit(&SHARED, |e| e.add(SONG, TAGS, &name))
            }
            (6..=7, _) => {
                self.tell(deep, format!("{i} makes the code {step}, seeing {:?}", there.iter().filter(|n| !n.0).map(|n| &n.1).collect::<Vec<_>>()));
                kinds.out.extend(there.iter().filter(|n| !n.0).cloned());
                kinds.put.insert((false, name.clone()));
                d.db().edit(&SHARED, |e| e.put(SONG, CODE, &name))
            }
            _ => {
                self.tell(deep, format!("{i} is at {step}"));
                // the clock goes on between two of these
                std::thread::sleep(std::time::Duration::from_millis(2));
                *self.last.borrow_mut() = name.clone();
                d.db().edit(&SHARED, |e| e.put(SONG, WHERE, &name))
            }
        };
        assert!(done.is_ok() || d.gone || d.guest, "device {i} may not share: {done:?}");
        d.kinds = kinds;
        let there = shared(d.db());
        let lacks: Vec<&Named> = d.kinds.put.iter().filter(|n| n.1 == name && !there.contains(n)).collect();
        assert!(lacks.is_empty() || d.gone || d.guest, "own gone after sharing: {lacks:?}");
    }

    fn share_hall(&self, deep: usize, i: usize, d: &mut Device, name: String, what: u64) {
        let title = |db: &Db| (db.list(&SHARED, 9).contains(&HALL), db.text(&SHARED, HALL, TEXT));
        let (listed, was) = title(d.db());
        let (done, now) = match (what, listed) {
            (10..=11, _) => {
                self.tell(deep, format!("{i} names it {name}, seeing {was:?}"));
                self.old.borrow_mut().extend(was);
                (d.db().edit(&SHARED, |e| e.put(HALL, TEXT, &name)), (listed, Some(name)))
            }
            (_, true) => {
                self.tell(deep, format!("{i} deletes it, seeing {was:?}"));
                (d.db().edit(&SHARED, |e| e.delete(HALL)), (false, None))
            }
            _ => {
                self.back.set(true);
                self.tell(deep, format!("{i} brings it back, seeing {was:?}"));
                (d.db().edit(&SHARED, |e| e.restore(HALL)), (false, None))
            }
        };
        assert!(done.is_ok() || d.gone || d.guest, "device {i} may not share: {done:?}");
        let there = title(d.db());
        // one that was not there may be by being named, or it is deleted; one
        // brought back is there, if it ever was
        let may = match (what, listed) {
            (10..=11, false) => there.1 == now.1 && there.0 || there == (false, None),
            (12.., false) => there.0 || there.1.is_none(),
            _ => false,
        };
        assert!(there == now || may || d.gone || d.guest, "after its own change it shows {there:?}, not {now:?}");
    }

    /// The shared record in the end: the same for all, with what was put there
    /// and nobody took out
    fn check_shared(&self, stay: &[usize], said: &[String]) {
        let mut unsure = self.unsure.borrow().clone();
        let (mut must, mut out) = (BTreeSet::new(), BTreeSet::new());
        let mut asked = BTreeSet::new();
        for (i, d) in self.devices.iter().enumerate() {
            let mut d = d.borrow_mut();
            if d.guest || d.gone || !stay.contains(&i) {
                unsure.extend(d.kinds.out.iter().cloned());
                continue;
            }
            must.extend(d.kinds.put.union(&d.kinds_sent).cloned());
            out.extend(d.kinds.out.iter().cloned());
            for u in d.db().unsent() {
                asked.extend(String::from_utf8(u.member).map(|m| (true, m)));
                asked.extend(u.value.and_then(|v| String::from_utf8(v).ok()).map(|v| (false, v)));
            }
        }
        let shows: Vec<Shows> = stay.iter().map(|i| { let mut d = self.devices[*i].borrow_mut(); let db = d.db(); (shared(db), db.text(&SHARED, SONG, WHERE), db.list(&SHARED, 9).contains(&HALL).then(|| db.text(&SHARED, HALL, TEXT))) }).collect();
        assert!(shows.iter().all(|s| *s == shows[0]), "in the end the shared record differs: {shows:?}; {said:?}");
        let there = &shows[0].0;
        let lacks: Vec<&Named> = must.iter().filter(|n| !there.contains(n) && !out.contains(n) && !unsure.contains(n) && !asked.contains(n)).collect();
        assert!(lacks.is_empty(), "in the end the shared record lacks {lacks:?}; {said:?}");
        // what was made again may be there again, and what one who was away for
        // long is asked about is not written yet
        let asks = self.devices.iter().any(|d| d.borrow_mut().db().unsent().iter().any(|u| u.table == "shared"));
        let again = |n: &Named| self.put_back.borrow().iter().any(|i| n.1.starts_with(&format!("{i}:")));
        let back: Vec<&Named> = out.iter().filter(|n| there.contains(n) && !again(n)).collect();
        assert!(back.is_empty() || asks, "in the end the shared record has again {back:?}; {said:?}");
        let title = shows[0].2.clone().flatten();
        let old = title.as_ref().is_some_and(|t| self.old.borrow().contains(t));
        assert!(!old || self.back.get() || asks || !self.put_back.borrow().is_empty() || self.guest.is_some() || stay.len() < self.devices.len(), "in the end it has an old name {title:?}; {said:?}");
        let last = self.last.borrow().clone();
        let plain = !asks && self.put_back.borrow().is_empty() && self.guest.is_none() && stay.len() == self.devices.len();
        assert!(!plain || last.is_empty() || shows[0].1.as_ref() == Some(&last), "in the end it is at {:?}, not {last}; {said:?}", shows[0].1);
    }
}

thread_local! {
    /// for a test of one history: what would be in the environment
    static SET: RefCell<Vec<(&'static str, u64)>> = const { RefCell::new(Vec::new()) };
}

/// One history found by the long search, as it was found
fn found(seed: u64, set: &[(&'static str, u64)]) {
    SET.with(|s| *s.borrow_mut() = [set, &[("BETWEEN_KEYS", 1), ("BETWEEN_DAYS", 1), ("BETWEEN_STEPS", 40)]].concat());
    history(seed, false, &Less::default());
}

/// Two devices each play once, and the folder of one is put back from a copy
/// made before it met a box. Weeks went by, another had the new keys first, and
/// checkpoints were offered meanwhile: one play is counted twice, nobody asked
#[test]
fn a_play_is_counted_once_over_weeks_and_new_keys() {
    found(601827, &[("BETWEEN_KINDS", 0), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0)]);
}

/// A device writes two notes and syncs without an error in the middle of
/// another's sync, which has the new keys. Its folder is put back from a copy
/// made shortly before: the notes are gone everywhere, nobody asked
#[test]
fn notes_sent_while_another_syncs_under_new_keys_outlast_a_folder_put_back() {
    found(600916, &[("BETWEEN_KINDS", 0), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0)]);
}

/// A device that has the new keys first offers a checkpoint. What one without
/// them wrote weeks later, sent without an error, shows on that one too
#[test]
fn what_one_without_the_new_keys_wrote_shows_to_who_had_them_first() {
    found(704464, &[("BETWEEN_KINDS", 1), ("BETWEEN_BOXES", 1)]);
}

/// A folder is put back while others sync. After each sync the app's copy counts
/// as many plays as the records do
#[test]
fn the_apps_copy_counts_as_the_records_do_after_a_folder_is_put_back() {
    found(712182, &[("BETWEEN_DAYS", 0), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0)]);
}

/// Folders put back, whose plays are made again in new logs more than once: each
/// counts once, also where only the checkpoint they stood on tells what counts
#[test]
fn plays_made_again_over_and_over_count_once() {
    let of = |keys, days| [("BETWEEN_STEPS", 80), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_KEYS", keys), ("BETWEEN_DAYS", days)];
    found(800533, &of(1, 0));
    found(830982, &of(0, 1));
}

/// Notes of a folder put back, over weeks and with new keys, that no longer show
/// to who wrote them, nobody asked. In the third a checkpoint counted what a
/// later self had sent under the number of the note; in the last the note went up
/// past where its log was closed, and is read back from the box
#[test]
fn own_notes_outlast_long_histories_with_new_keys() {
    let of = |days, kinds| [("BETWEEN_STEPS", 80), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_DAYS", days), ("BETWEEN_KINDS", kinds)];
    let wrong: Vec<String> = [(900702, of(0, 1)), (920217, of(1, 0)), (921999, of(1, 0)), (1020419, of(1, 0))].iter().filter_map(|(seed, set)| {
        let said = std::panic::catch_unwind(|| found(*seed, set)).err()?;
        Some(format!("{seed}: {}", said.downcast_ref::<String>().cloned().unwrap_or_default()))
    }).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same: in the first a device no longer shows its own notes, in the second
/// one never gets a note of another
#[test]
fn notes_reach_all_and_stay_over_long_histories_with_new_keys() {
    let set = [("BETWEEN_STEPS", 80), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_KEYS", 1), ("BETWEEN_DAYS", 1), ("BETWEEN_KINDS", 0)];
    let wrong: Vec<String> = [7600084, 7200216].iter().filter_map(|seed| {
        let said = std::panic::catch_unwind(|| found(*seed, &set)).err()?;
        Some(format!("{seed}: {}", said.downcast_ref::<String>().cloned().unwrap_or_default()))
    }).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// With two boxes, a folder put back and new keys: once another batch counts under
/// a number, that a box holds this device's own there proves nothing. Its notes
/// stay
#[test]
fn own_notes_outlast_a_long_history_with_two_boxes() {
    found(13200496, &ONE_BOX);
}

const ONE_BOX: [(&str, u64); 7] = [("BETWEEN_STEPS", 80), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_KEYS", 1), ("BETWEEN_DAYS", 1), ("BETWEEN_KINDS", 1), ("BETWEEN_BOXES", 1)];

/// A value kept beside others in a shared record stays, or is asked about
#[test]
fn a_kept_value_outlasts_a_long_history_with_new_keys() {
    found(13201244, &ONE_BOX);
}

/// Plays made again under the new keys, and counted later by a checkpoint of
/// those who lack them, are counted once
#[test]
fn a_play_made_again_and_settled_after_that_is_counted_once() {
    found(13700965, &ONE_BOX);
}

/// The app's copy shows what the records give as a device opens with new keys
#[test]
fn the_apps_copy_follows_as_new_keys_come() {
    found(13600047, &[("BETWEEN_STEPS", 80), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_KEYS", 1), ("BETWEEN_DAYS", 1), ("BETWEEN_KINDS", 0)]);
}

/// Plays, over weeks and with new keys, are not counted twice
#[test]
fn plays_are_counted_once_over_a_long_history_with_new_keys() {
    for _ in 0..4 {
        found(920912, &[("BETWEEN_STEPS", 80), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_KINDS", 0)]);
    }
    // a checkpoint counts the first play past where the log was closed, and the
    // new log adds both
    for seed in [4100666, 4100699] {
        found(seed, &[("BETWEEN_STEPS", 80), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_KINDS", 0), ("BETWEEN_KEYS", 1), ("BETWEEN_DAYS", 1)]);
    }
}

/// A folder is put back twice. What it wrote in between went out under a log that
/// a checkpoint of the others then shut out, and that nobody closed
#[test]
fn what_was_written_between_two_times_put_back_is_made_again() {
    found(84002434, &[("BETWEEN_KINDS", 0), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_BOXES", 1)]);
}

/// A batch of another self of this folder is missing: what counts of its plays is
/// then not known, and adding them again could count them twice
#[test]
fn plays_of_another_self_with_a_batch_missing_are_not_added_blindly() {
    for seed in [2000089, 2000142, 2000246, 2000385, 2000387] {
        found(seed, &[("BETWEEN_STEPS", 80), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_KINDS", 0)]);
    }
}

fn env(name: &str, or: u64) -> u64 {
    if let Some(set) = SET.with(|s| s.borrow().iter().find(|x| x.0 == name).map(|x| x.1)) {
        return set;
    }
    std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or)
}

fn history(seed: u64, tell: bool, less: &Less) -> Vec<u64> {
    STOOD.with(|s| s.borrow_mut().clear());
    let d = tempfile::TempDir::new().unwrap();
    let place = DirStore::create_local(&d.path().join("box")).unwrap();
    let second = (env("BETWEEN_BOXES", 1 + seed % 2) == 2).then(|| DirStore::create_local(&d.path().join("second")).unwrap());
    let mut rng = Rng(seed);
    let n = 3 + rng.below(2);
    let guest = (env("BETWEEN_GUEST", u64::from(seed % 4 == 1)) == 1).then_some(11 + (seed % 3) as u8);
    let left = Left::default();
    let changes = env("BETWEEN_KEYS", u64::from(seed % 5 == 0)) == 1;
    let devices = (0..n)
        .map(|i| {
            let (home, who) = (d.path().join(i.to_string()), 11 + i as u8);
            RefCell::new(Device { db: Some(open(&home, who, 0, &left)), home, who, gone: false, guest: guest == Some(who), keys: 0, shows: BTreeSet::new(), wrote: BTreeSet::new(), sent: BTreeSet::new(), counted: 0, page: 0, later: false, apart: BTreeSet::new(), pages: BTreeSet::new(), deleted: BTreeSet::new(), ever: BTreeSet::new(), ids: BTreeMap::new(), line: 0, known: BTreeSet::new(), kinds: Kinds::default(), kinds_sent: BTreeSet::new(), copied: [None, None] })
        })
        .collect();
    let two = env("BETWEEN_COPIES", 1 + u64::from(seed % 3 == 0)) == 2;
    let copies = rng.below(3) == 0 || two;
    let leaves = env("BETWEEN_LEAVE", u64::from(rng.below(3) == 0)) == 1;
    let world = World { place: &place, second: second.as_ref(), devices, less, steps: RefCell::default(), did: RefCell::default(), two, step: Cell::new(0), wrong: RefCell::default(), copies, leaves, left, guest, kinds: env("BETWEEN_KINDS", 0) == 1, unsure: RefCell::default(), put_back: RefCell::default(), last: RefCell::default(), old: RefCell::default(), back: Cell::new(false), reads: Cell::new(false), now: Cell::new(NOW), days: env("BETWEEN_DAYS", 0) == 1, away: second.is_some() && env("BETWEEN_AWAY", u64::from(seed % 4 == 3)) == 1, changes, keys: Cell::new(0) };
    let run = std::panic::AssertUnwindSafe(|| {
        for _ in 0..env("BETWEEN_STEPS", 25) {
            world.act(0, rng.below(u64::MAX));
        }
        let mut said = Vec::new();
        // in the end all know that the guest may write
        if let Some(guest) = guest {
            world.left.lock().unwrap().clear();
            let d = &world.devices[usize::from(guest - 11)];
            let mut d = d.borrow_mut();
            (d.shows, d.deleted, d.line) = Default::default();
            world.unsure.borrow_mut().extend(std::mem::take(&mut d.kinds).out);
        }
        let gone = world.devices.iter().map(|d| (d.borrow().who, d.borrow().gone)).find(|d| d.1).map(|d| d.0);
        if let Some(gone) = gone {
            world.left.lock().unwrap().extend((11..15).filter(|who| *who != gone).map(|who| (who, gone)));
        }
        let stay: Vec<usize> = (0..world.devices.len()).filter(|i| !world.devices[*i].borrow().gone).collect();
        for i in &stay {
            let mut d = world.devices[*i].borrow_mut();
            if d.keys < world.keys.get() {
                d.keys = world.keys.get();
                drop(d.db.take());
                d.db = Some(open(&d.home, d.who, d.keys, &world.left));
            }
        }
        let here = || stay.iter().map(|i| (*i, &world.devices[*i]));
        for round in 0..5 {
            for (i, d) in here() {
                let mut d = d.borrow_mut();
                let line = Line { to: &place, calls: Cell::new(0), then: (0, RefCell::new(None)), cut: u64::MAX };
                let boxes: Vec<&dyn PieceStore> = [&line as &dyn PieceStore].into_iter().chain(second.iter().map(|o| o as &dyn PieceStore)).collect();
                if let Err(e) = d.db().syncer().unwrap().sync_at(&boxes, world.now.get()) {
                    said.push(format!("round {round} device {i}: {e}"));
                }
                d.db().refresh().unwrap();
                follows(d.db());
                d.look("the last syncs");
            }
        }
        // but for what one is asked about: that is not made again before it is answered
        let asked: BTreeSet<Vec<u8>> = here().flat_map(|(_, d)| d.borrow_mut().db().unsent()).filter_map(|u| u.value).collect();
        let must: BTreeSet<String> = here().flat_map(|(_, d)| { let d = d.borrow(); d.shows.iter().chain(d.sent.difference(&d.ever)).cloned().collect::<Vec<_>>() }).filter(|n| !asked.contains(n.as_bytes())).collect();
        let may: BTreeSet<String> = world.devices.iter().flat_map(|d| d.borrow().wrote.clone()).collect();
        let counted: u64 = world.devices.iter().map(|d| d.borrow().counted).sum();
        let first = texts(here().next().unwrap().1.borrow_mut().db());
        let deleted: BTreeSet<String> = here().flat_map(|(_, d)| d.borrow().deleted.clone()).collect();
        let undeleted: BTreeSet<String> = here().flat_map(|(_, d)| { let mut d = d.borrow_mut(); let asked: BTreeSet<[u8; 16]> = d.db().unsent().into_iter().filter(|u| u.field == "deleted" || u.value.is_none()).map(|u| u.record).collect(); d.ids.iter().filter(|x| asked.contains(x.1)).map(|x| x.0.clone()).collect::<Vec<_>>() }).collect();
        let whose: Vec<u8> = here().map(|(_, d)| d.borrow().who).collect();
        let pages: Vec<u64> = here().map(|(_, d)| { let mut d = d.borrow_mut(); let who = d.who; page(d.db(), who) }).collect();
        for (i, d) in here() {
            let mut d = d.borrow_mut();
            let there = texts(d.db());
            let lacks: Vec<&String> = must.difference(&there).collect();
            assert!(lacks.is_empty(), "in the end device {i} lacks {lacks:?}; {said:?}");
            assert!(there.is_subset(&may) && there == first, "in the end device {i} shows others: {said:?}");
            assert!(there.intersection(&deleted).all(|n| undeleted.contains(n)), "in the end device {i} shows what was deleted: {said:?}");
            let theirs: Vec<u64> = whose.iter().map(|who| page(d.db(), *who)).collect();
            assert!(theirs == pages, "in the end device {i} shows pages {theirs:?}, not {pages:?}; {said:?}");
            let total = d.db().total(&T, SONG, PLAYS);
            // what the person is asked about is not lost, and is not there already
            let plays = |of: &[commonty_records_store::rejoin::Unsent]| of.iter().filter(|u| u.field == "plays").map(|u| u.value.clone().and_then(|v| v.try_into().ok()).map_or(0, u64::from_le_bytes)).sum::<u64>();
            let mine = d.db().unsent();
            let needless: Vec<&_> = mine.iter().filter(|u| u.field == "text" && u.table == "notes" && u.value.as_ref().is_some_and(|v| there.iter().any(|t| t.as_bytes() == v.as_slice()))).collect();
            assert!(needless.is_empty(), "in the end device {i} is asked about what it shows: {needless:?}; {said:?}");
            let least: u64 = here().map(|(at, o)| if at == i { d.line } else { o.borrow().line }).sum();
            let asked: u64 = plays(&mine) + here().filter(|(at, _)| *at != i).map(|(_, o)| plays(&o.borrow_mut().db().unsent())).sum::<u64>();
            assert!(total <= counted || env("BETWEEN_KNOWN", 0) == 1, "in the end device {i} counts {total} of {counted}; {said:?}");
            assert!(total + asked >= least, "in the end device {i} counts {total}, asked {asked}, of {least}; {said:?}");
        }
        world.check_shared(&stay, &said);
    });
    if let Err(e) = std::panic::catch_unwind(run) {
        STEPS.with(|s| *s.borrow_mut() = world.steps.take());
        if tell {
            println!("seed {seed}:\n  {}", world.did.borrow().join("\n  "));
        }
        std::panic::resume_unwind(e);
    }
    world.steps.take()
}

/// Whether each batch of its own it holds has stood on a box
fn stood(db: &Db) -> bool {
    let store = db.store().unwrap();
    let log = store.replica.log;
    let all = STOOD.with(|s| store.replica.batches().filter(|x| x.0 == log).all(|x| s.borrow().contains(x.2)));
    all
}

thread_local! {
    /// syncs, those the first box broke off, those others acted in, those the
    /// second box broke off, folders put back, reopenings, days gone by
    static DID: RefCell<[u64; 7]> = const { RefCell::new([0; 7]) };
    /// every object put on a box in this history
    static STOOD: RefCell<BTreeSet<Vec<u8>>> = const { RefCell::new(BTreeSet::new()) };
    /// the steps of the last history that went wrong
    static STEPS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// What went wrong, without its numbers
fn goes_wrong(seed: u64, less: &Less) -> Option<(String, String)> {
    let e = std::panic::catch_unwind(|| history(seed, false, less)).err()?;
    let said = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
    Some((said.chars().filter(|c| !c.is_ascii_digit()).take(30).collect(), said))
}

/// The smallest history that still goes wrong the same way
fn smallest(seed: u64) -> Less {
    // names of logs are drawn anew each time, so some go wrong only now and then
    let same = |less: &Less, kind: &str| (0..env("BETWEEN_TRIES", 12)).any(|_| goes_wrong(seed, less).is_some_and(|w| w.0 == kind));
    let mut less = Less::default();
    let kind = (0..50).find_map(|_| goes_wrong(seed, &less)).expect("it does not go wrong").0;
    loop {
        let steps: Vec<u64> = STEPS.with(|s| s.borrow().clone()).into_iter().filter(|s| !less.out.contains(s)).collect();
        let before = (less.out.len(), less.holds.len());
        let mut size = steps.len().div_ceil(2);
        while size > 0 {
            for some in steps.chunks(size) {
                let mut fewer = less.clone();
                fewer.out.extend(some);
                if fewer.out.len() > less.out.len() && same(&fewer, &kind) {
                    less = fewer;
                }
            }
            size /= 2;
        }
        for step in steps.iter().filter(|s| !less.out.contains(s)).copied().collect::<Vec<_>>() {
            let mut fewer = less.clone();
            if fewer.holds.insert(step) && same(&fewer, &kind) {
                less = fewer;
            }
        }
        if before == (less.out.len(), less.holds.len()) {
            return less;
        }
    }
}

#[test]
fn others_act_in_the_middle_of_a_sync() {
    if let Ok(one) = std::env::var("BETWEEN_ONLY") {
        history(one.parse().unwrap(), true, &Less::default());
        return;
    }
    if let Ok(one) = std::env::var("BETWEEN_SMALLEST") {
        let seed = one.parse().unwrap();
        let less = smallest(seed);
        println!("SMALLEST");
        (0..50).for_each(|_| drop(history(seed, true, &less)));
        return;
    }
    let (from, n) = (env("BETWEEN_FROM", 0), env("BETWEEN_SEEDS", 60));
    let next = AtomicU64::new(from);
    // and one that once counted a play twice: a later self of the folder had sent
    // it, and only a batch past a gap still told so
    // and one taken off the list, whose folder was put back, that was asked about a
    // note of its own that counts
    let known = [4014670, 12005221];
    let all = Mutex::new([0u64; 8]);
    let wrong: Mutex<BTreeMap<String, (u64, u64, String)>> = Mutex::default();
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let seed = match at.checked_sub(from + n) {
                    None => at,
                    Some(i) if i < known.len() as u64 => known[i as usize],
                    Some(_) => break,
                };
                if let Some((kind, said)) = goes_wrong(seed, &Less::default()) {
                    wrong.lock().unwrap().entry(kind).or_insert((0, seed, said)).0 += 1;
                }
                let mut all = all.lock().unwrap();
                let one = DID.take();
                (0..one.len()).for_each(|i| all[i] += one[i]);
                all[7] += 1;
            });
        }
    });
    let t = all.into_inner().unwrap();
    println!("histories {} syncs {} broken off {} others acted in {} second box broken off {} folders put back {} reopened {} days {}", t[7], t[0], t[1], t[2], t[3], t[4], t[5], t[6]);
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "(times, seed, what): {wrong:#?}");
}

/// A device whose log was closed may write again, and is opened anew: the app's
/// copy, kept while it might not, shows what it wrote past that end too
#[test]
fn the_apps_copy_shows_its_own_once_it_may_write_again() {
    found(81500426, &[("BETWEEN_KINDS", 0), ("BETWEEN_COPIES", 0), ("BETWEEN_GUEST", 1), ("BETWEEN_BOXES", 2)]);
}

/// All but one settle a checkpoint, not yet able to read that a log was closed
/// lower. The one that closed it goes on from theirs, or shows less for good
#[test]
fn who_closed_a_log_goes_on_from_the_checkpoint_all_others_have() {
    found(81300446, &[("BETWEEN_KINDS", 1), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 1), ("BETWEEN_BOXES", 2)]);
}

/// Only the second box answered as a tag was sent, its log was closed unheard, and
/// its folder was put back from before the tag. What that box had is made again
/// though the log was gone over before the device had read it there
#[test]
fn what_only_the_second_box_had_is_made_again_once_it_is_read() {
    found(82300839, &[("BETWEEN_KINDS", 1), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 1), ("BETWEEN_BOXES", 2)]);
}

/// A few long histories, over weeks and with new keys
const WEEKS: [(&str, u64); 6] = [("BETWEEN_STEPS", 80), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_KEYS", 1), ("BETWEEN_DAYS", 1), ("BETWEEN_KINDS", 0)];

/// A device's own note stays, or the person is asked
#[test]
fn an_own_note_outlasts_a_long_history_over_weeks() {
    found(19100147, &WEEKS);
    found(21100117, &WEEKS);
}

/// What the others show reaches a device that was put back
#[test]
fn notes_of_others_reach_all_after_a_long_history_over_weeks() {
    found(19600352, &WEEKS);
}

/// Plays count once over weeks, with one box and two, and with new keys
#[test]
fn plays_count_once_after_long_histories_of_every_kind() {
    found(19600387, &WEEKS);
    found(22600142, &WEEKS);
    found(21300681, &[("BETWEEN_STEPS", 60), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_KEYS", 0), ("BETWEEN_KINDS", 1)]);
    found(19500168, &[("BETWEEN_STEPS", 80), ("BETWEEN_COPIES", 2), ("BETWEEN_GUEST", 0), ("BETWEEN_KEYS", 1), ("BETWEEN_KINDS", 1)]);
}

/// A device's own note stays with one box too. Goes wrong in about half of the
/// runs, by the ids drawn
#[test]
fn an_own_note_outlasts_long_histories_with_one_box() {
    let one_box: Vec<(&str, u64)> = WEEKS.iter().copied().filter(|x| x.0 != "BETWEEN_KINDS").chain([("BETWEEN_KINDS", 1), ("BETWEEN_BOXES", 1)]).collect();
    for _ in 0..12 {
        found(22700976, &one_box);
    }
}

/// What the others show reaches every device, whatever ids are drawn
#[test]
fn notes_reach_a_device_that_was_long_away_whatever_ids_are_drawn() {
    for _ in 0..12 {
        found(22100113, &WEEKS);
    }
}

/// What a device wrote last on a page it shares stays, or the person is asked
#[test]
fn an_own_page_outlasts_a_long_history_over_weeks() {
    for _ in 0..12 {
        found(20600284, &WEEKS);
    }
}

/// The same with one box, whatever ids are drawn
#[test]
fn plays_count_once_over_long_histories_with_one_box() {
    for _ in 0..12 {
        found(19200499, &ONE_BOX);
    }
    found(29200593, &ONE_BOX);
}

/// What a device wrote last on a page it shares stays with one box too
#[test]
fn an_own_page_outlasts_a_long_history_with_one_box() {
    found(28201136, &ONE_BOX);
}

/// A value kept beside others reaches every device
#[test]
fn a_kept_value_reaches_all_over_a_long_history_with_one_box() {
    found(28201007, &ONE_BOX);
    for _ in 0..3 {
        found(29200959, &ONE_BOX);
    }
}

/// What was deleted stays so
#[test]
fn a_deletion_outlasts_a_long_history_with_one_box() {
    found(28200289, &ONE_BOX);
}
