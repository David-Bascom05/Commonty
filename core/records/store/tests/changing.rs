//! Whole histories in which the keys change and each device learns of it when
//! it does: it cannot read what is sealed under keys it lacks until then. In
//! the end every device shows all that was written, and counts each play once.
//! `KEY_SEEDS` and `KEY_FROM` choose more.
use commonty_records_store::app::{Counter, Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::{Error, Standing};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;

const T: Table = Table::new("notes", 1);
const TEXT: Text = Text::new("text");
const PLAYS: Counter = Counter::new("plays");
const SONG: [u8; 16] = [7; 16];
const DAY: u64 = 86_400_000;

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

fn open(dir: &Path, who: u8, most: u64) -> Db {
    let mut ring = Ring::default();
    for g in 0..=most {
        // a change of keys keeps the naming key
        ring.gens.insert(g, GenKeys::from_secret([5; 32], &[6 + g as u8; 32]));
    }
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    let db = Db::open(dir, keys, Box::new(|_| Standing::Now), Indexes::default()).unwrap();
    let mut store = db.store().unwrap();
    store.replica.flush_at = 5;
    store.replica.spare_pages = 0;
    drop(store);
    db
}

fn history(seed: u64) -> Result<(), String> {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut rng = Rng(seed);
    let (mut newest, mut now) = (0, 1_800_000_000_000);
    let mut dbs: Vec<(Option<Db>, u64)> = (0..3).map(|i| (Some(open(&d.path().join(i.to_string()), 11 + i, 0)), 0)).collect();
    let (mut wrote, mut plays) = (BTreeSet::new(), 0);
    let mut said = Vec::new();
    for step in 0..60 {
        let who = rng.below(3) as usize;
        let (db, held) = &mut dbs[who];
        let one = db.as_mut().unwrap();
        match rng.below(12) {
            0..=3 => {
                let text = format!("{who}-{step}");
                one.edit(&T, |e| {
                    let id = e.new_record();
                    e.put(id, TEXT, &text);
                })
                .map_err(|e| format!("step {step}: {who} may not write: {e}"))?;
                wrote.insert(text);
            }
            4 => {
                one.edit(&T, |e| e.count(SONG, PLAYS, 1)).map_err(|e| format!("step {step}: {who} may not count: {e}"))?;
                plays += 1;
            }
            5..=8 => {
                match one.syncer().unwrap().sync_at(&boxes, now) {
                    // who joined is sealed under keys it lacks: it reads no
                    // further until it has them
                    Err(Error::Chain) if *held < newest => {}
                    Err(e) => said.push(format!("step {step}: sync of {who}: {e}")),
                    Ok(()) => {}
                }
                one.refresh().unwrap();
            }
            9 => drop(one.checkpoint(&boxes)),
            10 => {
                newest += u64::from(newest < 4 && rng.below(3) == 0);
                *held = newest.min(*held + 1 + rng.below(3));
                drop(db.take());
                *db = Some(open(&d.path().join(who.to_string()), 11 + who as u8, *held));
            }
            _ => now += DAY,
        }
    }
    for (who, (db, _)) in dbs.iter_mut().enumerate() {
        drop(db.take());
        *db = Some(open(&d.path().join(who.to_string()), 11 + who as u8, newest));
    }
    for _ in 0..4 {
        for (who, (db, _)) in dbs.iter_mut().enumerate() {
            let db = db.as_mut().unwrap();
            db.syncer().unwrap().sync_at(&boxes, now).map_err(|e| format!("{who} with all keys: {e}"))?;
            db.refresh().unwrap();
        }
    }
    for (who, (db, _)) in dbs.iter().enumerate() {
        let db = db.as_ref().unwrap();
        let there: BTreeSet<String> = db.list(&T, 1000).into_iter().filter_map(|id| db.text(&T, id, TEXT)).collect();
        if there != wrote {
            return Err(format!("{who} lacks {:?}; {said:?}", wrote.difference(&there).collect::<Vec<_>>()));
        }
        if db.total(&T, SONG, PLAYS) != plays {
            return Err(format!("{who} counts {} of {plays}; {said:?}", db.total(&T, SONG, PLAYS)));
        }
    }
    match said.is_empty() {
        true => Ok(()),
        false => Err(format!("all is there, but {said:?}")),
    }
}

#[test]
fn keys_change_in_the_middle() {
    let env = |name: &str, or: u64| std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or);
    let (from, seeds) = (env("KEY_FROM", 0), env("KEY_SEEDS", 40));
    let mut wrong: BTreeMap<String, (u64, u64, String)> = BTreeMap::new();
    for seed in from..from + seeds {
        let said = catch_unwind(AssertUnwindSafe(|| history(seed))).unwrap_or_else(|e| Err(format!("panicked {:?}", e.downcast_ref::<String>())));
        if let Err(e) = said {
            let kind: String = e.chars().filter(|c| !c.is_ascii_digit()).take(40).collect();
            wrong.entry(kind).or_insert((0, seed, e)).0 += 1;
        }
    }
    assert!(wrong.is_empty(), "(times, seed, what): {:#?}", wrong.values());
}
