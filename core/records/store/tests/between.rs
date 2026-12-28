//! Devices that act in the middle of each other's syncs: at any call to the
//! box, others join, write, count, offer checkpoints and sync; the connection
//! goes at any call; apps are closed, and folders put back from a copy. A
//! device always shows its own and takes what is written, and in the end all
//! show the same. `BETWEEN_FROM` and `BETWEEN_SEEDS` choose the histories.
use commonty_records_store::app::{Counter, Db, Indexes, Table, Text};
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

const T: Table = Table::new("notes", 1);
const TEXT: Text = Text::new("text");
const PLAYS: Counter = Counter::new("plays");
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
            Err(_) => self.to.put(name, bytes),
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

fn open(dir: &Path, who: u8) -> Db {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    let db = Db::open(dir, keys, Box::new(|_| Standing::Now), Indexes::default()).unwrap_or_else(|e| panic!("device {who} does not open: {e}"));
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
    db: Option<Db>,
    /// what it must show, and all it ever wrote
    shows: BTreeSet<String>,
    wrote: BTreeSet<String>,
    counted: u64,
    /// written since its folder was copied, and what the copy had
    copied: Option<BTreeSet<String>>,
}

impl Device {
    fn db(&mut self) -> &mut Db {
        self.db.as_mut().unwrap()
    }
    fn look(&mut self, did: &str) {
        let shows = self.shows.clone();
        let db = self.db();
        let there = texts(db);
        let lacks: Vec<&String> = shows.difference(&there).collect();
        assert!(lacks.is_empty(), "own gone after {did}: {lacks:?}");
    }
}

fn texts(db: &Db) -> BTreeSet<String> {
    db.list(&T, usize::MAX).into_iter().filter_map(|id| db.text(&T, id, TEXT)).collect()
}

struct World<'a> {
    place: &'a DirStore,
    devices: Vec<RefCell<Device>>,
    rng: RefCell<Rng>,
    did: RefCell<Vec<String>>,
    put_back: Cell<bool>,
    step: Cell<u64>,
    /// folders are put back in this one
    copies: bool,
}

impl World<'_> {
    fn below(&self, n: u64) -> u64 {
        self.rng.borrow_mut().below(n)
    }
    fn tell(&self, deep: usize, what: String) {
        self.did.borrow_mut().push(format!("{}{what}", "    ".repeat(deep)));
    }
    /// One thing done by a device that is not in the middle of something
    fn act(&self, deep: usize) {
        let free: Vec<usize> = (0..self.devices.len()).filter(|i| self.devices[*i].try_borrow_mut().is_ok()).collect();
        if free.is_empty() {
            return;
        }
        let i = free[self.below(free.len() as u64) as usize];
        let mut d = self.devices[i].borrow_mut();
        let step = self.step.replace(self.step.get() + 1);
        match self.below(100) {
            0..=29 => {
                let text = format!("{i}:{step}");
                self.tell(deep, format!("{i} writes {step}"));
                let done = d.db().edit(&T, |e| {
                    let id = e.new_record();
                    e.put(id, TEXT, &text);
                });
                assert!(done.is_ok(), "device {i} may not write: {done:?}");
                d.shows.insert(text.clone());
                d.wrote.insert(text);
                d.look("writing");
            }
            30..=37 => {
                self.tell(deep, format!("{i} counts"));
                let done = d.db().edit(&T, |e| e.count(SONG, PLAYS, 1));
                assert!(done.is_ok(), "device {i} may not count: {done:?}");
                d.counted += 1;
            }
            38..=43 => {
                self.tell(deep, format!("{i} opens again"));
                drop(d.db.take());
                d.db = Some(open(&d.home, d.who));
                d.look("opening again");
            }
            44..=47 if self.copies => {
                self.tell(deep, format!("{i} is copied"));
                drop(d.db.take());
                copy_dir(&d.home, &d.home.with_extension("copy"));
                d.copied = Some(d.shows.clone());
                d.db = Some(open(&d.home, d.who));
            }
            48..=50 if d.copied.is_some() => {
                self.tell(deep, format!("{i} is put back from the copy"));
                drop(d.db.take());
                copy_dir(&d.home.with_extension("copy"), &d.home);
                d.shows = d.copied.clone().unwrap();
                d.db = Some(open(&d.home, d.who));
                d.look("being put back");
                self.put_back.set(true);
            }
            what => {
                let (then, cut) = (self.below(40), if self.below(3) == 0 { self.below(50) } else { u64::MAX });
                let others = if deep < 2 && self.below(2) == 0 { 1 + self.below(6) } else { 0 };
                let offers = what >= 90;
                let line = Line {
                    to: self.place,
                    calls: Cell::new(0),
                    then: (then, RefCell::new((others > 0).then(|| -> Act { Box::new(move || (0..others).for_each(|_| self.act(deep + 1))) }))),
                    cut,
                };
                self.tell(deep, format!("{i} {} (others at {then}: {others}, cut at {cut})", if offers { "offers" } else { "syncs" }));
                let said = match offers {
                    true => d.db().checkpoint(&[&line]),
                    false => d.db().syncer().and_then(|s| s.sync_at(&[&line], NOW)),
                };
                self.tell(deep, format!("{i} done after {} calls: {:?}", line.calls.get(), said.err().map(|e| e.to_string())));
                d.db().refresh().unwrap();
                d.look("a sync");
            }
        }
    }
}

fn env(name: &str, or: u64) -> u64 {
    std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or)
}

fn history(seed: u64, tell: bool) {
    let d = tempfile::TempDir::new().unwrap();
    let place = DirStore::create_local(&d.path().join("box")).unwrap();
    let mut rng = Rng(seed);
    let n = 3 + rng.below(2);
    let devices = (0..n)
        .map(|i| {
            let (home, who) = (d.path().join(i.to_string()), 11 + i as u8);
            RefCell::new(Device { db: Some(open(&home, who)), home, who, shows: BTreeSet::new(), wrote: BTreeSet::new(), counted: 0, copied: None })
        })
        .collect();
    let copies = rng.below(3) == 0;
    let world = World { place: &place, devices, rng: RefCell::new(rng), did: RefCell::default(), put_back: Cell::new(false), step: Cell::new(0), copies };
    let run = std::panic::AssertUnwindSafe(|| {
        while world.step.get() < env("BETWEEN_STEPS", 50) {
            world.act(0);
        }
        let mut said = Vec::new();
        for round in 0..5 {
            for (i, d) in world.devices.iter().enumerate() {
                let mut d = d.borrow_mut();
                let line = Line { to: &place, calls: Cell::new(0), then: (0, RefCell::new(None)), cut: u64::MAX };
                if let Err(e) = d.db().syncer().unwrap().sync_at(&[&line], NOW) {
                    said.push(format!("round {round} device {i}: {e}"));
                }
                d.db().refresh().unwrap();
                d.look("the last syncs");
            }
        }
        let must: BTreeSet<String> = world.devices.iter().flat_map(|d| d.borrow().shows.clone()).collect();
        let may: BTreeSet<String> = world.devices.iter().flat_map(|d| d.borrow().wrote.clone()).collect();
        let counted: u64 = world.devices.iter().map(|d| d.borrow().counted).sum();
        let first = texts(world.devices[0].borrow_mut().db());
        for (i, d) in world.devices.iter().enumerate() {
            let mut d = d.borrow_mut();
            let there = texts(d.db());
            let lacks: Vec<&String> = must.difference(&there).collect();
            assert!(lacks.is_empty(), "in the end device {i} lacks {lacks:?}; {said:?}");
            assert!(there.is_subset(&may) && there == first, "in the end device {i} shows others: {said:?}");
            let total = d.db().total(&T, SONG, PLAYS);
            let asked = d.db().unsent();
            if world.put_back.get() {
                assert!(total <= counted, "in the end device {i} counts {total} of {counted}; {said:?}");
            } else {
                assert!(total == counted, "in the end device {i} counts {total} of {counted}; {said:?}");
                assert!(asked.is_empty(), "in the end device {i} is asked {asked:?}; {said:?}");
            }
        }
    });
    if let Err(e) = std::panic::catch_unwind(run) {
        if tell {
            println!("seed {seed}:\n  {}", world.did.borrow().join("\n  "));
        }
        std::panic::resume_unwind(e);
    }
}

#[test]
fn others_act_in_the_middle_of_a_sync() {
    if let Ok(one) = std::env::var("BETWEEN_ONLY") {
        return history(one.parse().unwrap(), true);
    }
    let (from, n) = (env("BETWEEN_FROM", 0), env("BETWEEN_SEEDS", 60));
    let next = AtomicU64::new(from);
    let wrong: Mutex<BTreeMap<String, (u64, u64, String)>> = Mutex::default();
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= from + n {
                    break;
                }
                if let Err(e) = std::panic::catch_unwind(|| history(seed, false)) {
                    let said = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                    let kind: String = said.chars().filter(|c| !c.is_ascii_digit()).take(40).collect();
                    wrong.lock().unwrap().entry(kind).or_insert((0, seed, said)).0 += 1;
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "(times, seed, what): {wrong:#?}");
}
