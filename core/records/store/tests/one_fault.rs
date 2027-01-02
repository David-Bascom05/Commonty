//! Small histories in which one call to the box goes wrong: each call in turn,
//! in each way. Whatever it is, every device shows its own and takes more at
//! every step, opens again, and once the box is well all show all that was
//! written, counted once. `FAULT_STEP=1` tries every call, `FAULT_ONLY` one
//! history, `FAULT_KIND` one kind, `FAULT_PAIRS=n` n random pairs of faults.
use commonty_records_store::app::{Counter, Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const T: Table = Table::new("notes", 1);
const TEXT: Text = Text::new("text");
const PLAYS: Counter = Counter::new("plays");
const SONG: [u8; 16] = [7; 16];

const KINDS: [&str; 6] = ["said done and is not", "nothing there", "a bad byte", "done, its answer lost", "gone until the sync ends", "a short list"];

/// A box that writes each name once, with faults at chosen calls
struct Box_ {
    dir: DirStore,
    calls: Mutex<(u64, bool)>,
    faults: Vec<(u64, usize)>,
    what: Mutex<Vec<String>>,
}

impl Box_ {
    fn wrong(&self, call: &str, name: &str) -> Option<&'static str> {
        let mut calls = self.calls.lock().unwrap();
        calls.0 += 1;
        if calls.1 {
            return Some("away");
        }
        let kind = KINDS[self.faults.iter().find(|f| f.0 == calls.0)?.1];
        calls.1 = kind == "gone until the sync ends";
        self.what.lock().unwrap().push(format!("call {} {call} ..{}: {kind}", calls.0, &name[name.len().saturating_sub(34)..]));
        Some(kind)
    }
    fn away<T>() -> io::Result<T> {
        Err(io::ErrorKind::NotConnected.into())
    }
}

impl PieceStore for Box_ {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let put = || match self.dir.get(name) {
            Ok(held) if held == bytes => Ok(()),
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => self.dir.put(name, bytes),
        };
        match self.wrong("put", name) {
            Some("said done and is not") => Ok(()),
            Some("done, its answer lost") => put().and_then(|()| Self::away()),
            Some("away" | "gone until the sync ends") => Self::away(),
            _ => put(),
        }
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        match self.wrong("get", name) {
            Some("nothing there") => Err(io::ErrorKind::NotFound.into()),
            Some("a bad byte") => self.dir.get(name).map(|mut b| {
                let middle = b.len() / 2;
                b.iter_mut().skip(middle).take(1).for_each(|b| *b ^= 1);
                b
            }),
            Some("away" | "gone until the sync ends" | "done, its answer lost") => Self::away(),
            _ => self.dir.get(name),
        }
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let all = self.get(name)?;
        let from = all.len().min(offset as usize);
        Ok(all[from..all.len().min(from + len as usize)].to_vec())
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        match self.wrong("exists", name) {
            Some("away" | "gone until the sync ends" | "done, its answer lost") => Self::away(),
            _ => self.dir.exists(name),
        }
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        match self.wrong("delete", name) {
            Some("said done and is not") => Ok(()),
            Some("done, its answer lost") => self.dir.delete(name).and_then(|()| Self::away()),
            Some("away" | "gone until the sync ends") => Self::away(),
            _ => self.dir.delete(name),
        }
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        match self.wrong("list", prefix) {
            Some("away" | "gone until the sync ends" | "done, its answer lost") => Self::away(),
            Some("a short list") => self.dir.list(prefix).map(|mut n| {
                n.sort();
                n.truncate(n.len() / 2);
                n
            }),
            _ => self.dir.list(prefix),
        }
    }
    fn free(&self) -> io::Result<u64> {
        Ok(1 << 40)
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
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
        Ok(true)
    }
    commonty_storage::no_retention!();
}

#[derive(Clone, Copy, Debug)]
enum Step {
    /// a device writes a note and counts a play
    Write(usize),
    Sync(usize),
    /// its app is closed, and opened again
    Again(usize),
    Offer(usize),
    /// the first box loses its link of this number, or all from it on
    LoseLink(u64),
    LoseFrom(u64),
    Days(u64),
    /// it is lost for good; still on the account, or off it
    Lost(usize),
    Off(usize),
    /// one device takes the log of another off the list by hand
    Remove(usize, usize),
    /// its folder is copied, and put back later in place of what it became
    Copy(usize),
    PutBack(usize),
    /// new keys are made, which only this device has; another learns of them
    NewKeys(usize),
    Learns(usize),
}
use Step::*;

/// By name, with how many boxes there are, the last of which has the faults
fn histories() -> Vec<(&'static str, usize, Vec<Step>)> {
    let two = || vec![Write(0), Write(1), Sync(0), Sync(1), Sync(0), Sync(1)];
    let with = |more: &[Step]| two().into_iter().chain(more.iter().copied()).collect::<Vec<_>>();
    vec![
        ("joining", 1, with(&[Write(2), Sync(2), Write(0), Sync(0), Write(1), Sync(1), Sync(2)])),
        ("joining, two boxes", 2, with(&[Write(2), Sync(2), Write(0), Sync(0), Write(1), Sync(1), Sync(2)])),
        ("a link lost, another joins", 1, with(&[LoseLink(1), Write(2), Sync(2), Write(0), Sync(0), Again(0), Write(1), Sync(1), Sync(2)])),
        ("a link lost, and its phone", 1, with(&[Lost(1), LoseLink(1), Write(2), Sync(2), Write(0), Sync(0), Again(0), Sync(2)])),
        ("every link lost, two boxes", 2, with(&[LoseFrom(0), Write(2), Sync(2), Write(0), Sync(0), Again(0), Write(1), Sync(1), Sync(2)])),
        ("a checkpoint", 1, with(&[Offer(0), Sync(1), Sync(0), Write(1), Sync(1), Sync(0), Again(0), Sync(1), Write(2), Sync(2), Sync(0)])),
        ("two checkpoints", 1, with(&[Offer(0), Sync(1), Sync(0), Write(1), Sync(1), Write(0), Offer(0), Sync(1), Sync(0), Sync(1), Sync(0), Write(2), Sync(2)])),
        ("a checkpoint, two boxes", 2, with(&[Offer(0), Sync(1), Sync(0), Write(1), Sync(1), Sync(0), Again(0), Sync(1), Write(2), Sync(2), Sync(0)])),
        ("half a year away", 1, with(&[Write(1), Days(200), Write(0), Sync(0), Write(0), Sync(0), Sync(1), Again(1), Write(1), Sync(1), Sync(0)])),
        ("half a year away, a checkpoint", 1, with(&[Write(1), Days(200), Write(0), Sync(0), Offer(0), Sync(0), Sync(0), Sync(1), Again(1), Write(1), Sync(1), Sync(0)])),
        ("off the account", 1, with(&[Write(1), Sync(1), Off(1), Write(0), Sync(0), Again(0), Write(2), Sync(2), Sync(0)])),
        ("off the account, two boxes", 2, with(&[Write(1), Sync(1), Off(1), Write(0), Sync(0), Again(0), Write(2), Sync(2), Sync(0)])),
        ("removed by hand", 1, with(&[Write(1), Sync(1), Lost(1), Write(0), Remove(0, 1), Again(0), Write(2), Sync(2), Sync(0)])),
        ("removed by hand, two boxes", 2, with(&[Write(1), Sync(1), Lost(1), Write(0), Remove(0, 1), Again(0), Write(2), Sync(2), Sync(0)])),
        ("put back", 1, with(&[Copy(1), Write(1), Sync(1), Sync(0), PutBack(1), Write(1), Sync(1), Again(1), Write(1), Sync(1), Sync(0)])),
        ("put back, a checkpoint", 1, with(&[Copy(1), Write(1), Sync(1), Sync(0), Offer(0), Sync(1), Sync(0), PutBack(1), Write(1), Sync(1), Again(1), Write(1), Sync(1), Sync(0)])),
        ("put back unsent", 1, with(&[Write(1), Copy(1), Sync(1), Sync(0), PutBack(1), Write(1), Sync(1), Again(1), Sync(0)])),
        ("put back, several unsent", 1, with(&[Write(1), Write(1), Write(1), Copy(1), Sync(1), Sync(0), PutBack(1), Write(1), Sync(1), Again(1), Sync(0)])),
        ("new keys", 1, with(&[NewKeys(0), Write(0), Sync(0), Write(1), Sync(1), Again(1), Learns(1), Sync(1), Write(1), Sync(1), Sync(0)])),
        ("new keys, a checkpoint", 1, with(&[NewKeys(0), Write(0), Sync(0), Offer(0), Sync(1), Learns(1), Sync(1), Sync(0), Write(1), Sync(1), Write(2), Learns(2), Sync(2), Sync(0)])),
        ("new keys, a link lost", 1, with(&[NewKeys(0), Learns(1), LoseLink(1), Write(2), Learns(2), Sync(2), Write(0), Sync(0), Again(0), Write(1), Sync(1), Sync(2)])),
    ]
}

fn open(dir: &Path, who: usize, off: &Arc<AtomicBool>, keys: u64) -> Result<Db, String> {
    let mut ring = Ring::default();
    for g in 0..=keys {
        ring.gens.insert(g, GenKeys::from_secret([5; 32], &[6 + g as u8; 32]));
    }
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[11 + who as u8; 32])), "personal");
    let left = SigningKey::from_bytes(&[12; 32]).verifying_key().to_bytes();
    let off = off.clone();
    let accepts = move |s: &[u8; 32]| if *s == left && off.load(Ordering::SeqCst) { Standing::Before } else { Standing::Now };
    let db = Db::open(dir, keys, Box::new(accepts), Indexes::default()).map_err(|e| format!("{who} does not open: {e}"))?;
    let mut store = db.store().unwrap();
    store.replica.flush_at = 3;
    store.replica.spare_pages = 0;
    drop(store);
    Ok(db)
}

fn copy(from: &Path, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).unwrap();
    for f in std::fs::read_dir(from).unwrap() {
        let f = f.unwrap();
        match f.file_type().unwrap().is_dir() {
            true => copy(&f.path(), &to.join(f.file_name())),
            false => drop(std::fs::copy(f.path(), to.join(f.file_name())).unwrap()),
        }
    }
}

fn texts(db: &Db) -> BTreeSet<String> {
    db.list(&T, 1000).into_iter().filter_map(|id| db.text(&T, id, TEXT)).collect()
}

/// How many calls the box with the faults had, and what went wrong
fn run(steps: &[Step], boxes: usize, at: usize, faults: &[(u64, usize)]) -> (u64, Result<(), String>, Vec<String>) {
    let d = tempfile::TempDir::new().unwrap();
    let made: Vec<Box_> = (0..boxes).map(|i| Box_ { dir: DirStore::create_local(&d.path().join(format!("box{i}"))).unwrap(), calls: Mutex::default(), faults: if i == at { faults.to_vec() } else { Vec::new() }, what: Mutex::default() }).collect();
    let result = catch_unwind(AssertUnwindSafe(|| history(steps, &made, d.path()))).unwrap_or_else(|e| Err(format!("panicked: {:?}", e.downcast_ref::<String>())));
    let what = made[at].what.lock().unwrap().clone();
    let calls = made[at].calls.lock().unwrap().0;
    (calls, result, what)
}

fn history(steps: &[Step], made: &[Box_], d: &Path) -> Result<(), String> {
    let all: Vec<&dyn PieceStore> = made.iter().map(|b| b as &dyn PieceStore).collect();
    let off = Arc::new(AtomicBool::new(false));
    let at = |i: usize| d.join(i.to_string());
    let mut dbs: Vec<Option<Db>> = (0..3).map(|i| open(&at(i), i, &off, 0).map(Some)).collect::<Result<_, _>>()?;
    // its first two are there from the start; what the third writes comes later
    let (mut wrote, mut own, mut now) = (BTreeSet::new(), vec![BTreeSet::new(); 3], 1_800_000_000_000u64);
    // whether its last sync said all is on the boxes, and what may be lost with
    // a phone: what was on none of them, or no other device had read
    let (mut done, mut may_go) = ([false; 3], BTreeSet::new());
    let forgets = steps.iter().any(|s| matches!(s, LoseLink(_) | LoseFrom(_)));
    // which keys each has, what it had when its folder was copied
    let (mut has, mut copied) = ([0; 4], BTreeSet::new());
    let mut said = Vec::new();
    for (n, step) in steps.iter().enumerate() {
        let link = |n: u64| {
            let mut ring = Ring::default();
            ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
            Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[11; 32])), "personal").link_name(n)
        };
        if let Lost(i) | Off(i) | PutBack(i) = *step {
            let shown: BTreeSet<String> = dbs.iter().enumerate().filter(|(j, _)| *j != i).filter_map(|(_, db)| db.as_ref()).flat_map(texts).collect();
            let kept = done[i] && !forgets && !made.iter().any(|b| b.what.lock().unwrap().iter().any(|w| w.contains(KINDS[0])));
            may_go.extend(own[i].difference(&shown).filter(|_| !kept).cloned());
        }
        match *step {
            Write(i) => {
                let text = format!("{i}-{n}");
                let written = dbs[i].as_mut().unwrap().edit(&T, |e| {
                    let id = e.new_record();
                    e.put(id, TEXT, &text);
                    e.count(SONG, PLAYS, 1);
                });
                written.map_err(|e| format!("step {n}: {i} may not write: {e}"))?;
                done[i] = false;
                own[i].insert(text.clone());
                wrote.insert(text);
            }
            Sync(i) => {
                let db = dbs[i].as_mut().unwrap();
                let told = db.syncer().unwrap().sync_at(&all, now);
                done[i] = told.is_ok();
                if let Err(e) = told {
                    said.push(format!("step {n}, {i}: {e}"));
                }
                made.iter().for_each(|b| b.calls.lock().unwrap().1 = false);
                db.refresh().map_err(|e| format!("step {n}: {i} shows nothing: {e}"))?;
            }
            Offer(i) => {
                let db = dbs[i].as_mut().unwrap();
                let _ = db.checkpoint(&all);
                made.iter().for_each(|b| b.calls.lock().unwrap().1 = false);
                db.refresh().map_err(|e| format!("step {n}: {i} shows nothing: {e}"))?;
            }
            Again(i) => {
                drop(dbs[i].take());
                dbs[i] = Some(open(&at(i), i, &off, has[i]).map_err(|e| format!("step {n}: {e}; {said:?}"))?);
            }
            LoseLink(l) => made[0].dir.delete(&link(l)).unwrap(),
            LoseFrom(l) => (l..l + 8).for_each(|l| drop(made[0].dir.delete(&link(l)))),
            Remove(i, j) => {
                let log = SigningKey::from_bytes(&[11 + j as u8; 32]).verifying_key().to_bytes();
                let db = dbs[i].as_mut().unwrap();
                let mut store = db.store().unwrap();
                let log = store.chain().signers.iter().find(|(_, s)| **s == log).map(|(l, _)| *l);
                if let Some(Err(e)) = log.map(|log| store.remove(&all, log)) {
                    said.push(format!("step {n}, {i} removes {j}: {e}"));
                }
                drop(store);
                made.iter().for_each(|b| b.calls.lock().unwrap().1 = false);
                db.refresh().map_err(|e| format!("step {n}: {i} shows nothing: {e}"))?;
            }
            Copy(i) => {
                drop(dbs[i].take());
                copy(&at(i), &d.join("copy"));
                copied = own[i].clone();
                dbs[i] = Some(open(&at(i), i, &off, has[i]).map_err(|e| format!("step {n}: {e}; {said:?}"))?);
            }
            PutBack(i) => {
                drop(dbs[i].take());
                copy(&d.join("copy"), &at(i));
                own[i] = copied.clone();
                dbs[i] = Some(open(&at(i), i, &off, has[i]).map_err(|e| format!("step {n}: {e}; {said:?}"))?);
            }
            NewKeys(i) | Learns(i) => {
                has[i] = 1;
                drop(dbs[i].take());
                dbs[i] = Some(open(&at(i), i, &off, 1).map_err(|e| format!("step {n}: {e}; {said:?}"))?);
            }
            Days(days) => now += days * 86_400_000,
            Lost(i) => drop(dbs[i].take()),
            Off(i) => {
                drop(dbs[i].take());
                off.store(true, Ordering::SeqCst);
            }
        }
        for (i, db) in dbs.iter().enumerate() {
            let Some(db) = db else { continue };
            let there = texts(db);
            if !own[i].is_subset(&there) {
                return Err(format!("step {n}: {i} does not show its own {:?}; {said:?}", own[i].difference(&there).collect::<Vec<_>>()));
            }
        }
    }
    // the box is well from here on, and all have the keys
    for (i, db) in dbs.iter_mut().enumerate() {
        if db.take().is_some() {
            *db = Some(open(&at(i), i, &off, 1).map_err(|e| format!("after it all: {e}; {said:?}"))?);
        }
    }
    let before = said.len();
    for round in 0..4 {
        for (i, db) in dbs.iter_mut().enumerate() {
            let Some(db) = db else { continue };
            let told = db.syncer().unwrap().sync_at(&[&made[0].dir as &dyn PieceStore].into_iter().chain(made[1..].iter().map(|b| &b.dir as &dyn PieceStore)).collect::<Vec<_>>(), now);
            if let (3, Err(e)) = (round, told) {
                said.push(format!("in the end, {i}: {e}"));
            }
            db.refresh().map_err(|e| format!("in the end {i} shows nothing: {e}"))?;
        }
    }
    if said.len() > before {
        return Err(format!("the box is well, and {:?}", &said[before..]));
    }
    for (i, db) in dbs.iter_mut().enumerate() {
        if db.take().is_some() {
            *db = Some(open(&at(i), i, &off, 1).map_err(|e| format!("in the end: {e}"))?);
        }
    }
    dbs.push(Some(open(&at(3), 3, &off, 1)?));
    let new = dbs[3].as_mut().unwrap();
    let well: Vec<&dyn PieceStore> = made.iter().map(|b| &b.dir as &dyn PieceStore).collect();
    new.syncer().unwrap().sync_at(&well, now).map_err(|e| format!("a new device: {e}"))?;
    new.refresh().unwrap();
    let one = texts(dbs[3].as_ref().unwrap());
    for (i, db) in dbs.iter().enumerate() {
        let Some(db) = db else { continue };
        let there = texts(db);
        let lacks: Vec<_> = wrote.difference(&there).filter(|t| !may_go.contains(*t)).collect();
        if !lacks.is_empty() || there != one {
            return Err(format!("in the end {i} lacks {lacks:?}, a new device has {} and it {}; {said:?}", one.len(), there.len()));
        }
        // each note was written with a play
        if db.total(&T, SONG, PLAYS) != there.len() as u64 {
            return Err(format!("in the end {i} counts {} of {}; {said:?}, 1 is asked about {:?}", db.total(&T, SONG, PLAYS), there.len(), dbs[1].as_ref().map(|b| b.unsent().iter().map(|u| (u.field.clone(), u.value.clone())).collect::<Vec<_>>())));
        }
        if !db.unsent().is_empty() {
            return Err(format!("in the end {i} asks about {:?}; {said:?}", db.unsent().iter().map(|u| (&u.field, &u.value)).collect::<Vec<_>>()));
        }
    }
    Ok(())
}

#[test]
fn one_call_goes_wrong() {
    let env = |name: &str| std::env::var(name).ok();
    let step = env("FAULT_STEP").and_then(|s| s.parse().ok()).unwrap_or(if cfg!(debug_assertions) { 47 } else { 7 });
    let pairs: u64 = env("FAULT_PAIRS").and_then(|s| s.parse().ok()).unwrap_or(0);
    let (only, one) = (env("FAULT_ONLY"), env("FAULT_KIND"));
    let wrong: Mutex<BTreeMap<String, (u64, String)>> = Mutex::default();
    let mut work = Vec::new();
    let made = histories();
    for (h, (name, boxes, steps)) in made.iter().enumerate().filter(|(_, h)| only.as_ref().is_none_or(|o| o == h.0)) {
        let (calls, well, _) = run(steps, *boxes, boxes - 1, &[]);
        if let Err(e) = well {
            wrong.lock().unwrap().insert(format!("{name}, with nothing wrong"), (1, e));
            continue;
        }
        let kinds: Vec<usize> = (0..KINDS.len()).filter(|k| one.as_ref().is_none_or(|o| o == KINDS[*k])).collect();
        if pairs == 0 {
            // a different share of the calls for each kind
            work.extend(kinds.iter().flat_map(|k| (1 + *k as u64 % step..=calls + 5).step_by(step as usize).map(move |c| (h, vec![(c, *k)]))));
        }
        let mut x = 0x9e37_79b9_7f4a_7c15u64 ^ h as u64;
        let mut below = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        work.extend((0..pairs).map(|_| (h, (0..2).map(|_| (1 + below(calls + 5), kinds[below(kinds.len() as u64) as usize])).collect())));
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| {
                while let Some((h, faults)) = work.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let (name, boxes, steps) = &made[*h];
                    if let (_, Err(e), what) = run(steps, *boxes, boxes - 1, faults) {
                        let kind: String = e.chars().filter(|c| !c.is_ascii_digit()).take(34).collect();
                        wrong.lock().unwrap().entry(format!("{name}: {kind}")).or_insert((0, format!("{e} <- {what:?}"))).0 += 1;
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "of {} histories, by kind (times, one of them): {wrong:#?}", work.len());
}
