//! A device's folder with one of its files damaged, any of them in any way:
//! bits, bytes, lengths, a piece twice, cut short, empty, gone, or another
//! file's bytes. It opens and shows every confirmed change, or it says it does
//! not open; then it is recovered, or that is refused too. It never panics,
//! and with the box there, what had been sent is there again after a sync.
//! `DAMAGE_SEEDS` and `DAMAGE_FROM` choose more; `DAMAGE_FILE=pages` one file.
mod once;

use commonty_records_store::app::{Db, Indexes, Table, Text};
use commonty_records_store::chain::Link;
use commonty_records_store::seal::Keys;
use commonty_records_store::{Error, Standing};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use once::Once;

const T: Table = Table::new("notes", 1);
const TEXT: Text = Text::new("text");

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

fn env(name: &str, or: u64) -> u64 {
    std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or)
}

fn keys(who: u8) -> Keys {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal")
}

fn open(dir: &Path, who: u8) -> Result<Db, Error> {
    let db = Db::open(dir, keys(who), Box::new(|_| Standing::Now), Indexes::default())?;
    let mut store = db.store()?;
    store.replica.flush_at = 3;
    store.replica.spare_pages = 0;
    drop(store);
    Ok(db)
}

fn add(db: &mut Db, text: &str) {
    db.edit(&T, |e| {
        let id = e.new_record();
        e.put(id, TEXT, format!("{text} {}", "x".repeat(2000)));
    })
    .unwrap();
}

fn texts(db: &Db) -> BTreeSet<String> {
    db.list(&T, usize::MAX).into_iter().filter_map(|id| db.text(&T, id, TEXT)).filter_map(|t| t.split(' ').next().map(String::from)).collect()
}

fn mutate(r: &mut Rng, base: &[u8], other: &[u8]) -> Vec<u8> {
    let mut b = base.to_vec();
    match r.below(20) {
        0 => return Vec::new(),
        1 => return other.to_vec(),
        _ => {}
    }
    for _ in 0..1 + r.below(3) {
        let at = r.below(b.len() as u64 + 1) as usize;
        match r.below(7) {
            0 | 1 if at < b.len() => b[at] ^= 1 << r.below(8),
            2 => drop(b.splice(at..at, [0xff, 0xff, 0xff, 0xff, 0x0f])),
            3 => b.truncate(at),
            4 => {
                let end = (at + r.below(64) as usize).min(b.len());
                let copy = b[at..end].to_vec();
                b.splice(at..at, copy);
            }
            5 if at < b.len() => b[at] = r.below(256) as u8,
            _ => b.extend((0..r.below(32)).map(|_| r.below(256) as u8)),
        }
    }
    b
}

type Files = BTreeMap<String, Vec<u8>>;

struct There {
    files: Files,
    place: Once,
    sent: BTreeSet<String>,
    all: BTreeSet<String>,
}

/// A device with all its files in use: pages, a settled checkpoint, batches
/// past it, some of them not sent
fn there(dir: &Path) -> There {
    let place = Once(DirStore::create_local(&dir.join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b) = (open(&dir.join("a"), 11).unwrap(), open(&dir.join("b"), 12).unwrap());
    let sync = |db: &Db| db.syncer().unwrap().sync(&boxes).unwrap();
    for i in 0..12 {
        add(&mut a, &format!("a{i}"));
    }
    for db in [&a, &b, &a, &b] {
        sync(db);
    }
    a.checkpoint(&boxes).unwrap();
    for db in [&b, &a, &b, &a] {
        sync(db);
    }
    assert!(a.store().unwrap().replica.settled().is_some());
    add(&mut b, "b0");
    sync(&b);
    add(&mut a, "a12");
    sync(&a);
    a.refresh().unwrap();
    let sent = texts(&a);
    assert_eq!(sent.len(), 14);
    add(&mut a, "unsent0");
    add(&mut a, "unsent1");
    a.refresh().unwrap();
    let all = texts(&a);
    drop(a);
    let files = fs::read_dir(dir.join("a")).unwrap().map(|f| f.unwrap()).filter(|f| f.path().is_file()).map(|f| (f.file_name().into_string().unwrap(), fs::read(f.path()).unwrap())).collect();
    There { files, place, sent, all }
}

fn drop_and_open(db: Db, dir: &Path) -> Result<Db, String> {
    drop(db);
    open(dir, 11).map_err(|e| e.to_string())
}

/// What came of it, or what is wrong
fn one(there: &There, seed: u64, dir: &Path) -> Result<String, String> {
    let mut r = Rng(seed);
    let only = std::env::var("DAMAGE_FILE").unwrap_or_default();
    let names: Vec<&String> = there.files.keys().filter(|n| n.starts_with(&only)).collect();
    let name = names[r.below(names.len() as u64) as usize];
    let other = there.files.values().nth(r.below(there.files.len() as u64) as usize).unwrap();
    let gone = r.below(20) == 0;
    let bytes = mutate(&mut r, &there.files[name], other);
    let short: String = name.chars().take(7).collect();
    if !gone && bytes == there.files[name] {
        return Ok(format!("{short}: as it was"));
    }
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).unwrap();
    for (n, b) in &there.files {
        match n == name {
            true if gone => {}
            true => fs::write(dir.join(n), &bytes).unwrap(),
            false => fs::write(dir.join(n), b).unwrap(),
        }
    }
    // a journal that ends early reads as one whose last write did not end
    // (docs/design/records.md): what is past its end is not to be told
    let cut = !gone && bytes.len() < there.files[name].len();
    let what = format!("{short}{}, {} of {} bytes", if gone { " gone" } else if cut { " cut" } else { "" }, bytes.len(), there.files[name].len());
    let began = std::time::Instant::now();
    let (db, how) = match open(dir, 11) {
        Ok(mut db) => {
            // a bad read copy shows little until it was looked at and then
            // refreshed (hunt.rs, a_bad_byte_in_the_read_copy)
            let _ = texts(&db);
            db.refresh().map_err(|e| format!("opens, does not show: {e} ({what})"))?;
            let lacks: Vec<_> = there.all.difference(&texts(&db)).cloned().collect();
            if !lacks.is_empty() && !(cut && short == "journal") {
                let mut held = 0;
                db.store().unwrap().replica.cells().each(|_, _| held += 1);
                let again = drop_and_open(db, dir).map(|db| there.all.difference(&texts(&db)).count());
                return Err(format!("opens and says nothing, and lacks {} of {}; the store holds {held} cells; opened again it lacks {again:?} ({what})", lacks.len(), there.all.len()));
            }
            (db, "opens")
        }
        Err(_) => match Db::recover(dir, keys(11), Box::new(|_| Standing::Now), Indexes::default()) {
            Ok((db, _)) => (db, "recovered"),
            Err(e) => return Ok(format!("{short}: refused: {e}")),
        },
    };
    let mut db = db;
    let before = texts(&db);
    for _ in 0..2 {
        db.syncer().unwrap().sync(&[&there.place]).map_err(|e| format!("{how}, does not sync: {e} ({what})"))?;
    }
    db.refresh().map_err(|e| format!("{how}, does not show: {e} ({what})"))?;
    let after = texts(&db);
    let lacks: Vec<_> = there.sent.union(&before).filter(|t| !after.contains(*t)).cloned().collect();
    if !lacks.is_empty() {
        return Err(format!("{how}, synced, and lacks {lacks:?} ({what})"));
    }
    if db.edit(&T, |e| { let id = e.new_record(); e.put(id, TEXT, "after") }).is_err() {
        return Err(format!("{how}, synced, and takes no change ({what})"));
    }
    if began.elapsed().as_secs() > 5 {
        return Err(format!("{how} in {:?} ({what})", began.elapsed()));
    }
    Ok(format!("{short}: {how}"))
}

#[test]
fn one_file_damaged() {
    let d = tempfile::TempDir::new().unwrap();
    let there = there(d.path());
    println!("{:?}", there.files.iter().map(|(n, b)| (n, b.len())).collect::<Vec<_>>());
    let box_dir = d.path().join("box");
    let (from, n) = (env("DAMAGE_FROM", 0), env("DAMAGE_SEEDS", 400));
    let next = AtomicU64::new(from);
    let came: Mutex<BTreeMap<String, u64>> = Mutex::default();
    let wrong: Mutex<BTreeMap<String, (u64, u64)>> = Mutex::default();
    std::thread::scope(|s| {
        for w in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            let (there, next, came, wrong, home, box_dir) = (&there, &next, &came, &wrong, d.path().join(format!("w{w}")), &box_dir);
            s.spawn(move || loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= from + n {
                    break;
                }
                // a box of its own each time: a recovery writes to it
                let own = home.join("box");
                let _ = fs::remove_dir_all(&own);
                copy_dir(box_dir, &own);
                let there = There { files: there.files.clone(), place: Once(DirStore::create_local(&own).unwrap()), sent: there.sent.clone(), all: there.all.clone() };
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one(&there, seed, &home.join("a")))) {
                    Ok(Ok(how)) => *came.lock().unwrap().entry(how).or_default() += 1,
                    Ok(Err(why)) => wrong.lock().unwrap().entry(why).or_insert((seed, 0)).1 += 1,
                    Err(_) => wrong.lock().unwrap().entry("panics".into()).or_insert((seed, 0)).1 += 1,
                }
            });
        }
    });
    came.into_inner().unwrap().iter().for_each(|(how, n)| println!("{n} {how}"));
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong.iter().take(25).map(|(w, (seed, n))| format!("{n} times, seed {seed}: {w}")).collect::<Vec<_>>().join("\n"));
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for f in fs::read_dir(from).unwrap().map(|f| f.unwrap()) {
        let to = to.join(f.file_name());
        match f.path().is_dir() {
            true => copy_dir(&f.path(), &to),
            false => drop(fs::copy(f.path(), to).unwrap()),
        }
    }
}

/// Bytes into the one reader of plain bytes the core's own test does not reach
#[test]
fn hostile_links() {
    let mut r = Rng(3);
    let base = (0..200u8).collect::<Vec<_>>();
    let link = Link { number: 3, prev: [7; 32], change: commonty_records_store::chain::Change::Admit { log: [1; 16], signer: [2; 32], start: vec![([3; 16], 9), ([4; 16], 1)] } }.encode();
    assert!(Link::decode(&link).is_some());
    for _ in 0..env("DAMAGE_LINKS", 100_000) {
        let bytes = mutate(&mut r, &link, &base);
        if let Some(l) = Link::decode(&bytes) {
            assert_eq!(Link::decode(&l.encode()).map(|l| l.encode()), Some(l.encode()));
        }
    }
}
