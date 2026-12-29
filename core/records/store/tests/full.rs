//! A disk that is full, or nearly: `FULL_DIR` names a small file system of
//! its own (as root: `mount -t tmpfs -o size=3m tmpfs DIR`); without it
//! nothing is tried. What was taken is there, the store opens and shows it
//! whatever room there is, and once there is room again all goes on.
//! `FULL_FROM` and `FULL_SEEDS` choose the histories, `FULL_KNOWN=1` makes room
//! where it does not open.
//! `FULL_ONCE=1`: the disk is never filled, `FULL_DIR` may be any folder, and
//! one call may fail once, anywhere, as this makes it, for each N in turn:
//! `strace -f -e trace=write -e inject=write:error=ENOSPC:when=N PROGRAM`
//! (`FULL_STEPS` keeps the histories short)
mod once;

use commonty_records_store::app::{Counter, Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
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

fn open(dir: &Path, who: u8) -> Result<Db, String> {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    let db = Db::open(dir, keys, Box::new(|_| Standing::Now), Indexes::default()).map_err(|e| e.to_string())?;
    let mut store = db.store().unwrap();
    store.replica.flush_at = 4;
    store.replica.spare_pages = 0;
    drop(store);
    Ok(db)
}

/// Leaves about `room` bytes free
fn fill(small: &Path, room: u64) {
    let _ = std::fs::remove_file(small.join("ballast"));
    let mut f = std::fs::File::create(small.join("ballast")).unwrap();
    while f.write(&[1; 4096]).is_ok_and(|n| n > 0) {}
    let len = f.metadata().unwrap().len();
    f.set_len(len.saturating_sub(room)).unwrap();
}

/// One call may fail once
fn once() -> bool {
    std::env::var_os("FULL_ONCE").is_some()
}

/// Opened, at the second try where one call may fail
fn open_twice(dir: &Path, who: u8) -> Result<Db, String> {
    open(dir, who).or_else(|e| if once() { open(dir, who).map_err(|again| format!("{again} (after {e})")) } else { Err(e) })
}

fn history(seed: u64, small: &Path) -> Result<(), String> {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut rng = Rng(seed);
    let home = small.join("a");
    for f in std::fs::read_dir(small).unwrap() {
        let f = f.unwrap().path();
        let _ = std::fs::remove_dir_all(&f);
        let _ = std::fs::remove_file(&f);
    }
    let mut a = Some(open_twice(&home, 11)?);
    let mut b = open_twice(&d.path().join("b"), 12)?;
    let (mut wrote, mut plays, mut refused, mut now) = (BTreeSet::new(), 0, 0, 1_800_000_000_000);
    let mut did = Vec::new();
    let steps = std::env::var("FULL_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
    for step in 0..steps {
        let what = rng.below(20);
        did.push((step, what));
        match what {
            0..=6 => {
                let text = format!("a-{step}-{}", "x".repeat(rng.below(3000) as usize));
                let done = a.as_mut().unwrap().edit(&T, |e| {
                    let id = e.new_record();
                    e.put(id, TEXT, &text);
                    e.count(SONG, PLAYS, 1);
                });
                match done {
                    Ok(()) => {
                        wrote.insert(text);
                        plays += 1;
                    }
                    Err(_) => refused += 1,
                }
            }
            7 | 8 => {
                let text = format!("b-{step}-{}", "y".repeat(rng.below(3000) as usize));
                let done = b.edit(&T, |e| {
                    let id = e.new_record();
                    e.put(id, TEXT, &text);
                });
                match done {
                    Ok(()) => drop(wrote.insert(text)),
                    Err(_) if once() => refused += 1,
                    Err(e) => return Err(format!("b may not write: {e}")),
                }
            }
            9 | 10 => {
                let _ = b.syncer().unwrap().sync_at(&boxes, now);
                b.refresh().or_else(|e| if once() { Ok(()) } else { Err(e.to_string()) })?;
            }
            11..=13 => {
                let _ = a.as_ref().unwrap().syncer().unwrap().sync_at(&boxes, now);
                let _ = a.as_mut().unwrap().refresh();
            }
            14 => drop(a.as_mut().unwrap().checkpoint(&boxes)),
            15 | 16 => {
                drop(a.take());
                let mut again = open_twice(&home, 11);
                // found already (hunt.rs, a_full_disk_leaves_what_was_taken_to_read)
                if again.as_ref().is_err_and(|e| e.contains("No space left")) && std::env::var_os("FULL_KNOWN").is_some() {
                    let _ = std::fs::remove_file(small.join("ballast"));
                    again = open(&home, 11);
                }
                a = Some(again.map_err(|e| format!("step {step}: does not open: {e}; {did:?}"))?);
            }
            17 | 18 if once() => {}
            17 | 18 => fill(small, [0, 4096, 8192, 20_000, 60_000][rng.below(5) as usize]),
            _ => {
                let _ = std::fs::remove_file(small.join("ballast"));
                now += 40 * 86_400_000;
            }
        }
        let db = a.as_ref().unwrap();
        let there: BTreeSet<String> = db.list(&T, 1000).into_iter().filter_map(|id| db.text(&T, id, TEXT)).collect();
        let mine: Vec<&String> = wrote.iter().filter(|t| t.starts_with('a') && !there.contains(*t)).collect();
        if !mine.is_empty() {
            return Err(format!("step {step}: taken and not shown: {} of {}; {did:?}", mine.len(), wrote.len()));
        }
    }
    let _ = std::fs::remove_file(small.join("ballast"));
    drop(a.take());
    let mut a = open_twice(&home, 11).map_err(|e| format!("with room again: does not open: {e}; {did:?}"))?;
    if once() {
        // one that could not write once says so until it is opened again
        drop(b);
        b = open_twice(&d.path().join("b"), 12).map_err(|e| format!("with room again: b does not open: {e}; {did:?}"))?;
        // whatever still fails once, fails here
        for _ in 0..2 {
            for db in [&mut a, &mut b] {
                let _ = db.syncer().unwrap().sync_at(&boxes, now);
                let _ = db.refresh();
            }
        }
        drop(a);
        a = open_twice(&home, 11).map_err(|e| format!("in the end: does not open: {e}; {did:?}"))?;
        drop(b);
        b = open_twice(&d.path().join("b"), 12).map_err(|e| format!("in the end: b does not open: {e}; {did:?}"))?;
    }
    a.edit(&T, |e| {
        let id = e.new_record();
        e.put(id, TEXT, "a with room again");
    })
    .map_err(|e| format!("with room again: may not write: {e}; {did:?}"))?;
    wrote.insert("a with room again".into());
    for _ in 0..3 {
        for db in [&mut a, &mut b] {
            db.syncer().unwrap().sync_at(&boxes, now).or_else(|e| if once() { Ok(()) } else { Err(format!("with room again: sync: {e}; {did:?}")) })?;
            db.refresh().map_err(|e| e.to_string())?;
        }
    }
    for (who, db) in [("a", &a), ("b", &b)] {
        let there: BTreeSet<String> = db.list(&T, 1000).into_iter().filter_map(|id| db.text(&T, id, TEXT)).collect();
        // one refused may be there all the same: that it is on the disk was not known
        let more = there.difference(&wrote).count();
        if !wrote.is_subset(&there) || more > if once() { refused } else { 0 } {
            return Err(format!("in the end: {who} lacks {} and has {} more of {} ({refused} refused); {did:?}", wrote.difference(&there).count(), there.difference(&wrote).count(), wrote.len()));
        }
        if !(plays..=plays + if once() { refused as u64 } else { 0 }).contains(&db.total(&T, SONG, PLAYS)) {
            return Err(format!("in the end: {who} counts {} of {plays}; {did:?}", db.total(&T, SONG, PLAYS)));
        }
    }
    if !a.unsent().is_empty() {
        return Err(format!("in the end: a is asked about {:?}; {did:?}", a.unsent().iter().map(|u| u.field.clone()).collect::<Vec<_>>()));
    }
    Ok(())
}

#[test]
fn a_full_disk_takes_nothing_away() {
    let Some(small) = std::env::var_os("FULL_DIR") else { return };
    let env = |name: &str, or| std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or);
    let mut wrong: BTreeMap<String, (u64, u64, String)> = BTreeMap::new();
    for seed in env("FULL_FROM", 0)..env("FULL_FROM", 0) + env("FULL_SEEDS", 100) {
        let small = Path::new(&small);
        let said = std::panic::catch_unwind(|| history(seed, small)).unwrap_or_else(|e| Err(format!("panicked {:?}", e.downcast_ref::<String>())));
        if let Err(e) = said {
            let kind: String = e.chars().filter(|c| !c.is_ascii_digit()).take(44).collect();
            wrong.entry(kind).or_insert((0, seed, e)).0 += 1;
        }
    }
    assert!(wrong.is_empty(), "(times, seed, what): {wrong:#?}");
}
