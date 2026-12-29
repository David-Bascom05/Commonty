//! A box that answers anything: says it kept what it dropped, hands out an
//! older copy, another file's bytes, some of them or none, hides names and
//! makes others up. It has no keys. Whatever it says, a device opens, takes
//! every change and shows its own; and once it lies no more and an honest box
//! is there too, all devices show every confirmed change.
//! `LIAR_SEEDS` and `LIAR_FROM` choose more.
mod once;

use commonty_records_store::app::{Counter, Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use once::Once;

const T: Table = Table::new("notes", 1);
const TEXT: Text = Text::new("text");
const PLAYS: Counter = Counter::new("plays");
const SONG: [u8; 16] = [7; 16];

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

struct Lying {
    rng: Mutex<Rng>,
    /// everything ever given to it, by name
    had: Mutex<BTreeMap<String, Vec<Vec<u8>>>>,
    /// of a hundred answers, so many are lies
    often: AtomicU64,
    /// the kinds it tells, `LIES`
    kinds: Vec<&'static str>,
    told: Mutex<Vec<String>>,
}

const LIES: [&str; 17] = [
    "put: kept, and is not", "put: not kept, and is", "put: another is there",
    "get: none", "get: away", "get: the first copy", "get: another's bytes", "get: cut short", "get: more", "get: a bit wrong",
    "exists: the contrary", "delete: not done",
    "list: away", "list: none", "list: some", "list: made up", "list: out of order",
];

impl Lying {
    /// The lie it tells to a question, if any, and a number to tell it by
    fn lies(&self, to: &str, name: &str) -> Option<(&'static str, u64)> {
        let mut r = self.rng.lock().unwrap();
        let (lie, x) = (r.below(100) < self.often.load(Ordering::Relaxed), r.below(1 << 32));
        let of_it: Vec<&'static str> = LIES.into_iter().filter(|l| l.starts_with(to)).collect();
        let what = of_it[r.below(of_it.len() as u64) as usize];
        // about who may write: found already (hunt.rs, a_box_put_back_from_an_older_copy
        // and two_calls_are_lost_while_a_device_joins), as made up names were
        // (a_stray_file_on_the_box_counts_nothing_twice); `LIAR_KNOWN=1` tells them
        let known = (name.contains("/access/") || what == "list: made up") && env("LIAR_KNOWN", 0) == 0;
        (lie && !known && self.kinds.contains(&what)).then(|| {
            self.told.lock().unwrap().push(format!("{what} {}", name.chars().rev().take(48).collect::<Vec<_>>().into_iter().rev().collect::<String>()));
            (what, x)
        })
    }
}

impl PieceStore for Lying {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        match self.lies("put", name) {
            Some(("put: kept, and is not", _)) => return Ok(()),
            Some(("put: not kept, and is", _)) => {
                // but not over another: a name is written once
                let mut had = self.had.lock().unwrap();
                let held = had.entry(name.into()).or_default();
                if held.is_empty() {
                    held.push(bytes.to_vec());
                }
                return Err(io::ErrorKind::TimedOut.into());
            }
            Some(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            None => {}
        }
        // each name once, as a box does
        if self.had.lock().unwrap().get(name).and_then(|v| v.last()).is_some_and(|held| held != bytes) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.had.lock().unwrap().entry(name.into()).or_default().push(bytes.to_vec());
        Ok(())
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        let had = self.had.lock().unwrap();
        let held = had.get(name).and_then(|v| v.last()).cloned();
        let Some((lie, x)) = self.lies("get", name) else { return held.ok_or(io::ErrorKind::NotFound.into()) };
        let any = |x: u64| had.values().nth(x as usize % had.len().max(1)).and_then(|v| v.first()).cloned().unwrap_or_default();
        let mut bytes = held.unwrap_or_default();
        match lie {
            "get: none" => return Err(io::ErrorKind::NotFound.into()),
            "get: away" => return Err(io::ErrorKind::TimedOut.into()),
            "get: the first copy" => return Ok(had.get(name).and_then(|v| v.first()).cloned().unwrap_or_default()),
            "get: another's bytes" => return Ok(any(x)),
            "get: cut short" => bytes.truncate(x as usize % (bytes.len() + 1)),
            "get: more" => bytes.extend_from_slice(&any(x)),
            _ => {
                let at = (x / 8) as usize % bytes.len().max(1);
                bytes.iter_mut().skip(at).take(1).for_each(|b| *b ^= 1 << (x % 8));
            }
        }
        Ok(bytes)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let all = self.get(name)?;
        let from = all.len().min(offset as usize);
        Ok(all[from..all.len().min(from + len as usize)].to_vec())
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        let there = self.had.lock().unwrap().contains_key(name);
        Ok(there != self.lies("exists", name).is_some())
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        if self.lies("delete", name).is_none() {
            self.had.lock().unwrap().remove(name);
        }
        Ok(())
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        let mut names: Vec<String> = self.had.lock().unwrap().keys().filter(|n| n.starts_with(prefix)).cloned().collect();
        let Some((lie, x)) = self.lies("list", prefix) else { return Ok(names) };
        match lie {
            "list: away" => return Err(io::ErrorKind::TimedOut.into()),
            "list: none" => names.clear(),
            "list: some" => names.truncate(x as usize % (names.len() + 1)),
            "list: made up" => {
                // numbers no one wrote, near and far
                let made: Vec<String> = names.iter().filter_map(|n| n.rsplit_once('/')).flat_map(|(dir, n)| [format!("{dir}/{}", "f".repeat(n.len())), format!("{dir}/{n}0"), format!("{dir}/")]).collect();
                names.extend(made);
            }
            _ => names.reverse(),
        }
        Ok(names)
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn free(&self) -> io::Result<u64> {
        Ok(1 << 40)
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

/// `LIAR_KINDS="put: kept;list: some"` for those alone
fn kinds() -> Vec<&'static str> {
    let only = std::env::var("LIAR_KINDS").unwrap_or_default();
    LIES.into_iter().filter(|l| only.is_empty() || only.split(';').any(|o| l.starts_with(o))).collect()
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

fn texts(db: &Db) -> BTreeSet<String> {
    db.list(&T, usize::MAX).into_iter().filter_map(|id| db.text(&T, id, TEXT)).collect()
}

const QUIET: u64 = 1 << 32;

fn env(name: &str, or: u64) -> u64 {
    std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or)
}

/// What a history did, printed where it fails
struct Did(u64, Vec<String>);

impl Drop for Did {
    fn drop(&mut self) {
        if std::thread::panicking() {
            println!("seed {}:\n  {}", self.0, self.1.join("\n  "));
        }
    }
}

/// `left_out`: the steps not done, and those (from `QUIET` on) in which it
/// tells no lie
fn history(seed: u64, left_out: &BTreeSet<u64>) {
    let d = tempfile::TempDir::new().unwrap();
    let mut rng = Rng(seed);
    let often = [5, 20, 50][rng.below(3) as usize];
    let liar = Lying { rng: Mutex::new(Rng(seed ^ 0x11a5)), had: Mutex::default(), often: AtomicU64::new(often), kinds: kinds(), told: Mutex::default() };
    let good = Once(DirStore::create_local(&d.path().join("good")).unwrap());
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
    let mut devices: Vec<Db> = (0..3).map(|i| open(&d.path().join(i.to_string()), 11 + i as u8)).collect();
    // half of them have an honest box from the start
    let both = rng.below(2) == 0;
    let boxes: Vec<&dyn PieceStore> = if both { vec![&liar, &good] } else { vec![&liar] };
    let mut wrote = vec![BTreeSet::new(); 3];
    let mut counted = [0; 3];
    let mut did = Did(seed, Vec::new());
    for step in 0..env("LIAR_STEPS", 40) {
        if left_out.contains(&step) {
            continue;
        }
        // each step's own, so that the others stay as they are without it
        let mut rng = Rng(seed << 16 ^ step);
        *liar.rng.lock().unwrap() = Rng(seed << 16 ^ step ^ 0x11a5 << 40);
        liar.often.store(if left_out.contains(&(QUIET + step)) { 0 } else { often }, Ordering::Relaxed);
        let i = rng.below(3) as usize;
        match rng.below(100) {
            0..=29 => {
                let text = format!("{i}:{step}");
                did.1.push(format!("{i} writes {step}"));
                let done = devices[i].edit(&T, |e| {
                    let id = e.new_record();
                    e.put(id, TEXT, &text);
                });
                assert!(done.is_ok(), "seed {seed} step {step}: device {i} may not write: {done:?}");
                wrote[i].insert(text);
            }
            30..=39 => {
                did.1.push(format!("{i} counts"));
                devices[i].edit(&T, |e| e.count(SONG, PLAYS, 1)).unwrap_or_else(|e| panic!("seed {seed} step {step}: device {i} may not count: {e}"));
                counted[i] += 1;
            }
            40..=79 => {
                let log = devices[i].store().unwrap().log()[0];
                let said = devices[i].syncer().unwrap().sync_at(&boxes, now).err().map(|e| e.to_string());
                did.1.push(format!("{i} syncs {said:?} log {log} then {} told {:?}", devices[i].store().unwrap().log()[0], liar.told.lock().unwrap().drain(..).collect::<Vec<_>>()));
                devices[i].refresh().unwrap();
            }
            80..=89 => {
                let said = devices[i].checkpoint(&boxes).err().map(|e| e.to_string());
                did.1.push(format!("{i} offers a checkpoint {said:?} told {:?}", liar.told.lock().unwrap().drain(..).collect::<Vec<_>>()));
            }
            _ => {
                did.1.push(format!("{i} opens again"));
                let at = d.path().join(i.to_string());
                let other = open(&d.path().join("other"), 99);
                drop(std::mem::replace(&mut devices[i], other));
                devices[i] = open(&at, 11 + i as u8);
            }
        }
        let there = texts(&devices[i]);
        assert!(wrote[i].is_subset(&there), "seed {seed} step {step}: device {i} lost its own {:?}", wrote[i].difference(&there));
        assert!(devices[i].total(&T, SONG, PLAYS) >= counted[i], "seed {seed} step {step}: device {i} lost counts");
        let all: BTreeSet<String> = wrote.concat_all();
        assert!(there.is_subset(&all), "seed {seed} step {step}: device {i} shows what no one wrote");
    }
    // it lies no more, with what it has lost lost, and an honest box is there.
    // It stays the first: who may write is changed there alone
    liar.often.store(0, Ordering::Relaxed);
    let honest: [&dyn PieceStore; 2] = [&liar, &good];
    did.1.push("no more lies".into());
    let mut said = Vec::new();
    for round in 0..4 {
        for (i, db) in devices.iter_mut().enumerate() {
            if let Err(e) = db.syncer().unwrap().sync_at(&honest, now) {
                said.push(format!("round {round} device {i}: {e}"));
            }
            db.refresh().unwrap();
        }
    }
    let all: BTreeSet<String> = wrote.concat_all();
    for (i, db) in devices.iter().enumerate() {
        let there = texts(db);
        assert!(there == all, "seed {seed}, {often} of 100, both {both}: device {i} lacks {:?}; {said:?}", all.difference(&there).collect::<Vec<_>>());
        assert_eq!(db.total(&T, SONG, PLAYS), counted.iter().sum::<u64>(), "seed {seed}, {often} of 100, both {both}: device {i}; {said:?}");
    }
}

trait All {
    fn concat_all(&self) -> BTreeSet<String>;
}

impl All for Vec<BTreeSet<String>> {
    fn concat_all(&self) -> BTreeSet<String> {
        self.iter().flatten().cloned().collect()
    }
}

fn fails(seed: u64, left_out: &BTreeSet<u64>) -> Option<String> {
    let e = std::panic::catch_unwind(|| history(seed, left_out)).err()?;
    Some(e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())
}

/// What went wrong, without its numbers
fn kind(said: &str) -> String {
    ["may not write", "may not count", "lost its own", "lost counts", "what no one wrote", "does not open", "lacks", "left == right"].iter().find(|k| said.contains(**k)).map_or(said.into(), |k| k.to_string())
}

/// The steps that may be left out of it, and the lies
fn shortest(seed: u64, what: &str) -> BTreeSet<u64> {
    let mut left_out = BTreeSet::new();
    for _ in 0..3 {
        for step in (0..env("LIAR_STEPS", 40)).flat_map(|s| [s, QUIET + s]) {
            if left_out.insert(step) && !fails(seed, &left_out).is_some_and(|f| kind(&f) == what) {
                left_out.remove(&step);
            }
        }
    }
    left_out
}

#[test]
fn a_box_that_answers_anything() {
    let (from, n) = (env("LIAR_FROM", 0), env("LIAR_SEEDS", 40));
    let next = AtomicU64::new(from);
    let wrong = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= from + n {
                    break;
                }
                if let Some(said) = fails(seed, &BTreeSet::new()) {
                    wrong.lock().unwrap().push((seed, said));
                }
            });
        }
    });
    let mut wrong = wrong.into_inner().unwrap();
    wrong.sort();
    // one of each kind, cut down
    let mut known = BTreeSet::new();
    for (seed, said) in &wrong {
        if known.insert(kind(said)) {
            println!("SHORTEST");
            let left_out = shortest(*seed, &kind(said));
            println!("{:?}\nEND", fails(*seed, &left_out));
        }
    }
    assert!(wrong.is_empty(), "{} of {n}:\n{}", wrong.len(), wrong.iter().map(|w| w.1.as_str()).collect::<Vec<_>>().join("\n"));
}
