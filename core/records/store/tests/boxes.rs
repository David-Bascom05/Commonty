//! The boxes themselves go wrong while honest devices write: one is put back
//! from an older copy at any moment, calls are lost, or any one file on it goes
//! bad. In the end every device, a new one too, shows all that was written and
//! counts each play once. `BOX_SEEDS` and `BOX_FROM` choose more.
use commonty_records_store::app::{Counter, Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::{fs, io};

const T: Table = Table::new("notes", 1);
const TEXT: Text = Text::new("text");
const PLAYS: Counter = Counter::new("plays");
const SONG: [u8; 16] = [7; 16];

fn days(n: u64) -> u64 {
    1_800_000_000_000 + n * 86_400_000
}

/// A directory that writes each name once, as a box does
struct Once(DirStore);

impl PieceStore for Once {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        match self.0.get(name) {
            Ok(held) if held == bytes => Ok(()),
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => self.0.put(name, bytes),
        }
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.0.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.0.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.0.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.0.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.0.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        self.0.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        Ok((self.free()?, 0))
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

/// A box the network takes away after so many calls
struct Going<'a>(&'a Once, AtomicI64);

impl Going<'_> {
    fn there(&self) -> io::Result<()> {
        match self.1.fetch_sub(1, Ordering::Relaxed) > 0 {
            true => Ok(()),
            false => Err(io::ErrorKind::TimedOut.into()),
        }
    }
}

impl PieceStore for Going<'_> {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let last = self.1.load(Ordering::Relaxed);
        self.there()?;
        self.0.put(name, bytes)?;
        // it arrived, and the answer is lost
        if last == 1 { Err(io::ErrorKind::TimedOut.into()) } else { Ok(()) }
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.there()?;
        self.0.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.there()?;
        self.0.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.there()?;
        self.0.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.there()?;
        self.0.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.there()?;
        self.0.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        self.0.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        self.there()?;
        self.0.list_page(prefix, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.0.space()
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

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        (z ^ (z >> 31)) % n.max(1)
    }
}

fn open(dir: &Path, who: u8) -> Db {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    let db = Db::open(dir, keys, Box::new(|_| Standing::Now), Indexes::default()).unwrap();
    let mut store = db.store().unwrap();
    store.replica.flush_at = 5;
    store.replica.spare_pages = 0;
    drop(store);
    db
}

fn write(db: &mut Db, text: &str) -> Result<(), String> {
    db.edit(&T, |e| {
        let id = e.new_record();
        e.put(id, TEXT, text);
    })
    .map_err(|e| format!("may not write: {e}"))
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let to = to.join(e.file_name());
        match e.file_type().unwrap().is_dir() {
            true => copy_dir(&e.path(), &to),
            false => drop(fs::copy(e.path(), to).unwrap()),
        }
    }
}

fn all_there(dbs: &[Db], wrote: &BTreeSet<String>, plays: Option<u64>, said: &[String]) -> Result<(), String> {
    for (who, db) in dbs.iter().enumerate() {
        let there: BTreeSet<String> = db.list(&T, 5000).into_iter().filter_map(|id| db.text(&T, id, TEXT)).collect();
        if there != *wrote {
            let lacks: Vec<_> = wrote.difference(&there).collect();
            return Err(format!("lacks: {who} lacks {} of {}: {:?}; {said:?}", lacks.len(), wrote.len(), &lacks[..lacks.len().min(5)]));
        }
        if let Some(plays) = plays.filter(|p| db.total(&T, SONG, PLAYS) != *p) {
            return Err(format!("counts: {who} counts {} of {plays}; {said:?}", db.total(&T, SONG, PLAYS)));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Write(usize),
    Count(usize),
    /// the first box is gone after so many calls
    Sync(usize, i64),
    NewDevice,
    /// a copy of the first box is kept
    Copy,
    /// the so manieth of them takes the box's place
    PutBack(usize),
    /// this device hears that the first box was taken off the account: the
    /// second is its first from now on
    Hears(usize),
    /// the first box answers nobody any more
    Dies,
    /// it is not there yet: nobody has heard of it, and then each in its time
    Later,
}

/// `back`: whether the first box is put back from an older copy, and `poor`
/// whether calls are lost
fn steps(seed: u64, back: bool, poor: bool) -> (bool, Vec<Step>) {
    let mut rng = Rng(seed);
    let both = rng.below(2) == 1;
    let (mut devices, mut copies) = (2, 0);
    let mut out = Vec::new();
    for _ in 0..40 {
        let who = rng.below(devices) as usize;
        out.push(match rng.below(14) {
            0..=3 => Step::Write(who),
            4 => Step::Count(who),
            5..=10 => Step::Sync(who, if poor && rng.below(2) == 0 { rng.below(40) as i64 } else { i64::MAX }),
            11 if devices < 5 => {
                devices += 1;
                Step::NewDevice
            }
            12 if back => {
                copies += 1;
                Step::Copy
            }
            13 if copies > 0 => Step::PutBack(rng.below(copies) as usize),
            _ => continue,
        });
    }
    (both, out)
}

/// The first box is taken off the account, and may die before all have heard
fn steps_taken_off(seed: u64, poor: bool) -> Vec<Step> {
    let mut rng = Rng(seed ^ 0x7a6b);
    let (_, mut out) = steps(seed, false, poor);
    for who in 0..rng.below(5) {
        out.insert(rng.below(out.len() as u64 + 1) as usize, Step::Hears(who as usize));
    }
    if rng.below(2) == 0 {
        out.insert(rng.below(out.len() as u64 + 1) as usize, Step::Dies);
    }
    out
}

/// A new, empty box is added to the account and comes before the old one
fn steps_added(seed: u64, poor: bool) -> Vec<Step> {
    let mut rng = Rng(seed ^ 0x51c3);
    let (_, mut out) = steps(seed, false, poor);
    for who in 0..rng.below(5) {
        out.insert(rng.below(out.len() as u64 + 1) as usize, Step::Hears(who as usize));
    }
    out.insert(0, Step::Later);
    out
}

/// `both`: whether there is a second box, to which nothing happens
fn run(both: bool, steps: &[Step]) -> Result<(), String> {
    let d = tempfile::TempDir::new().unwrap();
    let places: Vec<Once> = ["x", "y"].map(|n| Once(DirStore::create_local(&d.path().join(n)).unwrap())).into();
    let mut dbs: Vec<Db> = (0..2).map(|i| open(&d.path().join(i.to_string()), 11 + i)).collect();
    let (mut wrote, mut plays, mut copies) = (BTreeSet::new(), 0, 0);
    let (mut heard, mut dead) = (BTreeSet::new(), false);
    let later = steps.iter().any(|s| matches!(s, Step::Later));
    let off = !later && steps.iter().any(|s| matches!(s, Step::Hears(_) | Step::Dies));
    let mut said = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        match *step {
            Step::Write(who) if who < dbs.len() => {
                let text = format!("{who}-{at}");
                write(&mut dbs[who], &text).map_err(|e| format!("{e}, {who} at step {at}; {said:?}"))?;
                wrote.insert(text);
            }
            Step::Count(who) if who < dbs.len() => {
                dbs[who].edit(&T, |e| e.count(SONG, PLAYS, 1)).map_err(|e| format!("may not count: {e}, {who} at step {at}; {said:?}"))?;
                plays += 1;
            }
            Step::Sync(who, calls) if who < dbs.len() => {
                let first = Going(&places[0], AtomicI64::new(if dead { 0 } else { calls }));
                let boxes: Vec<&dyn PieceStore> = match (both, heard.contains(&who) != later) {
                    (true, true) => vec![&places[1]],
                    (true, false) => vec![&first, &places[1]],
                    _ => vec![&first],
                };
                if let Err(e) = dbs[who].syncer().unwrap().sync_at(&boxes, days(1)) {
                    said.push(format!("{at}: {e}"));
                }
                dbs[who].refresh().unwrap();
            }
            Step::NewDevice => {
                let n = dbs.len();
                dbs.push(open(&d.path().join(n.to_string()), 11 + n as u8));
            }
            Step::Hears(who) => drop(heard.insert(who)),
            Step::Dies => dead = true,
            Step::Later => {}
            Step::Copy => {
                copy_dir(&d.path().join("x"), &d.path().join(format!("copy-{copies}")));
                copies += 1;
            }
            Step::PutBack(which) if which < copies => {
                fs::remove_dir_all(d.path().join("x/records")).ok();
                let from = d.path().join(format!("copy-{which}/records"));
                if from.exists() {
                    copy_dir(&from, &d.path().join("x/records"));
                }
            }
            _ => {}
        }
    }
    dbs.push(open(&d.path().join("new"), 40));
    let boxes: Vec<&dyn PieceStore> = match both {
        true if off => vec![&places[1]],
        true => vec![&places[0], &places[1]],
        false => vec![&places[0]],
    };
    for round in 0..5 {
        for (who, db) in dbs.iter_mut().enumerate() {
            if let Err(e) = db.syncer().unwrap().sync_at(&boxes, days(2)) {
                said.push(format!("last {round}, {who}: {e}"));
                if round == 4 {
                    return Err(format!("still told: {e}; {said:?}"));
                }
            }
            db.refresh().unwrap();
        }
    }
    // nor is a box said to hold back what it gave
    if let Some(who) = dbs.iter().position(|db| db.store().unwrap().replica.waits()) {
        return Err(format!("waits: {who} still waits for a batch; {said:?}"));
    }
    all_there(&dbs, &wrote, Some(plays), &said)
}

fn kind(e: &str) -> String {
    e.chars().filter(|c| !c.is_ascii_digit()).take(14).collect()
}

/// Fails with the shortest history that goes wrong the same way
fn history(seed: u64, back: bool, poor: bool) -> Result<(), String> {
    let (both, steps) = steps(seed, back, poor);
    shortest(both, steps)
}

fn shortest(both: bool, mut steps: Vec<Step>) -> Result<(), String> {
    let caught = |both, steps: &[Step]| catch_unwind(AssertUnwindSafe(|| run(both, steps))).unwrap_or_else(|e| Err(format!("panicked {:?}", e.downcast_ref::<String>())));
    let Err(mut why) = caught(both, &steps) else { return Ok(()) };
    let mut again = true;
    while std::mem::take(&mut again) {
        for i in (0..steps.len()).rev() {
            let mut fewer = steps.clone();
            fewer.remove(i);
            if let Err(e) = caught(both, &fewer) {
                if kind(&e) == kind(&why) {
                    (steps, why, again) = (fewer, e, true);
                }
            }
        }
    }
    Err(format!("{why}; second box: {both}; {steps:?}"))
}

fn search(count: u64, one: impl Fn(u64) -> Result<(), String> + Sync) {
    let env = |name: &str, or: u64| std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or);
    let (from, seeds) = (env("BOX_FROM", 0), env("BOX_SEEDS", count));
    let mut wrong: BTreeMap<String, (u64, u64, String)> = BTreeMap::new();
    for seed in from..from + seeds {
        let said = catch_unwind(AssertUnwindSafe(|| one(seed))).unwrap_or_else(|e| Err(format!("panicked {:?}", e.downcast_ref::<String>())));
        if let Err(e) = said {
            let held = wrong.entry(kind(&e)).or_insert((0, seed, e.clone()));
            held.0 += 1;
            // the shortest told
            if e.len() < held.2.len() {
                (held.1, held.2) = (seed, e);
            }
        }
    }
    assert!(wrong.is_empty(), "of {seeds} (times, seed, what): {:#?}", wrong.values());
}

#[test]
fn a_box_put_back_at_any_moment() {
    search(40, |seed| history(seed, true, false));
}

#[test]
fn calls_lost_at_any_moment() {
    search(40, |seed| history(seed, false, true));
}

/// The store's first box is taken off the account: each device hears of it in
/// its own time and then goes by the next box, others still by the first, dead
/// or not. Nothing is lost or counted twice, and a new device joins
#[test]
fn the_first_box_taken_off_the_account() {
    search(60, |seed| shortest(true, steps_taken_off(seed, seed % 2 == 1)));
}

/// A box added to the account may come first in the fixed order, with nothing
/// on it, and each device hears of it in its own time
#[test]
fn a_new_box_that_comes_first() {
    search(60, |seed| shortest(true, steps_added(seed, seed % 2 == 1)));
}

#[test]
fn a_box_put_back_and_calls_lost() {
    search(40, |seed| history(seed, true, true));
}

/// Any one file on the only box goes bad, at any moment. Two devices hold all
/// and sync every day for a week: then a new one reads everything, and what is
/// written later is still cleaned up
#[test]
fn any_file_on_the_box_goes_bad() {
    search(60, |seed| {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("x")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let mut rng = Rng(seed);
        let mut dbs: Vec<Db> = (0..2).map(|i| open(&d.path().join(i.to_string()), 11 + i)).collect();
        let mut wrote = BTreeSet::new();
        let sync = |db: &mut Db, day: u64| {
            let said = db.syncer().unwrap().sync_at(&boxes, days(day));
            db.refresh().unwrap();
            said.map_err(|e| format!("sync: {e}"))
        };
        // both have joined and hold the same
        for db in [0, 1, 0, 1] {
            sync(&mut dbs[db], 1)?;
        }
        for step in 0..rng.below(30) {
            let who = rng.below(2) as usize;
            match rng.below(5) {
                0..=1 => {
                    let text = format!("{who}-{step}");
                    write(&mut dbs[who], &text)?;
                    wrote.insert(text);
                }
                2..=3 => sync(&mut dbs[who], 1)?,
                _ => drop(dbs[who].checkpoint(&boxes)),
            }
        }
        if rng.below(2) == 0 {
            for i in 0..rng.below(300) {
                let text = format!("a longer name for number {i}");
                write(&mut dbs[0], &text)?;
                wrote.insert(text);
            }
            for db in [0, 1, 0, 1] {
                sync(&mut dbs[db], 1)?;
            }
            let _ = dbs[0].checkpoint(&boxes);
            for db in [0, 1, 0, 1] {
                sync(&mut dbs[db], 1)?;
            }
        }
        // the devices hold what is on the box, whatever goes bad there
        for db in [0, 1, 0, 1] {
            sync(&mut dbs[db], 1)?;
        }
        let names = place.list("records/").unwrap();
        let name = names[rng.below(names.len() as u64) as usize].clone();
        let kind = name.split('/').nth(2).unwrap_or("?").to_string();
        let mut bytes = place.get(&name).unwrap();
        place.delete(&name).unwrap();
        let at = rng.below(bytes.len() as u64) as usize;
        bytes[at] ^= 1;
        place.put(&name, &bytes).unwrap();
        for day in 3..10 {
            for db in &mut dbs {
                sync(db, day).map_err(|e| format!("{kind}: {e} on day {day}"))?;
            }
        }
        let mut new = open(&d.path().join("new"), 40);
        for _ in 0..3 {
            sync(&mut new, 10).map_err(|e| format!("{kind}: of a new device {e}"))?;
            for db in &mut dbs {
                sync(db, 10).map_err(|e| format!("{kind}: {e} on day 10"))?;
            }
        }
        dbs.push(new);
        all_there(&dbs, &wrote, None, &[]).map_err(|e| format!("{kind}: {e}"))?;
        let _ = dbs[0].checkpoint(&boxes);
        for _ in 0..4 {
            for db in &mut dbs {
                sync(db, 11)?;
            }
        }
        let left = dbs[0].store().unwrap().replica.batches().count();
        if left > 12 {
            return Err(format!("{kind}: no clean-up, {left} batches"));
        }
        Ok(())
    });
}

/// The first box loses all it holds, twice, beside a second one that keeps
/// everything. A device that joins takes the list from the second and puts its
/// own link on the empty first with none before it; one with another list then
/// puts back what comes before. The two parts never fit, and stay
#[test]
fn a_list_begun_twice_beside_a_second_box() {
    let d = tempfile::TempDir::new().unwrap();
    let place = |n: &str| Once(DirStore::create_local(&d.path().join(n)).unwrap());
    let (x, y) = (place("x"), place("y"));
    let boxes: [&dyn PieceStore; 2] = [&x, &y];
    let lost = || fs::remove_dir_all(d.path().join("x/records")).unwrap();
    let mut dbs: Vec<Db> = (0..3).map(|i| open(&d.path().join(i.to_string()), 11 + i)).collect();
    let mut wrote = BTreeSet::new();
    for (i, db) in dbs.iter_mut().enumerate() {
        write(db, &format!("of {i}")).unwrap();
        wrote.insert(format!("of {i}"));
    }
    dbs[1].syncer().unwrap().sync_at(&boxes, days(1)).unwrap();
    lost();
    dbs[2].syncer().unwrap().sync_at(&boxes, days(1)).unwrap();
    dbs[2].syncer().unwrap().sync_at(&boxes, days(1)).unwrap();
    lost();
    let mut said = Vec::new();
    for round in 0..6 {
        for (who, db) in dbs.iter_mut().enumerate() {
            if let Err(e) = db.syncer().unwrap().sync_at(&boxes, days(2)) {
                said.push(format!("round {round}, {who}: {e}"));
            }
            db.refresh().unwrap();
        }
    }
    let last = said.iter().filter(|s| s.starts_with("round 5")).count();
    assert_eq!((last, all_there(&dbs, &wrote, None, &[])), (0, Ok(())), "{said:#?}");
}
