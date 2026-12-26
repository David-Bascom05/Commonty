//! What was confirmed is still there after a bad byte on the disk, an older
//! copy of the device's folder, two programs on one device, an older key ring
//! and a torn entry. Each either keeps every confirmed write or says it cannot.
use commonty_records_store::app::{Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const T: Table = Table::new("notes", 1);
const A: Text = Text::new("a");

struct Once(DirStore);
impl PieceStore for Once {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        match self.0.get(n) {
            Ok(h) if h == b => Ok(()),
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => self.0.put(n, b),
        }
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.0.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.0.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.0.list(p) }
    fn free(&self) -> io::Result<u64> { self.0.free() }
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

fn try_open(dir: &Path, who: u8, gens: u64) -> Result<Db, String> {
    let mut ring = Ring::default();
    for g in 0..gens { ring.gens.insert(g, GenKeys::from_secret([5 + g as u8; 32], &[6; 32])); }
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    Db::open(dir, keys, Box::new(|_| Standing::Now), Indexes::default()).map_err(|e| e.to_string())
}
fn all(db: &Db) -> Vec<String> {
    let mut v: Vec<String> = db.list(&T, 1000).into_iter().filter_map(|i| db.text(&T, i, A)).collect();
    v.sort();
    v
}
fn add(db: &mut Db, s: &str) -> Result<(), String> {
    db.edit(&T, |e| { let id = e.new_record(); e.put(id, A, s) }).map_err(|e| e.to_string())
}
fn journal(dir: &Path) -> PathBuf {
    fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with("journal-")).unwrap()
}
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for f in fs::read_dir(from).unwrap() { let f = f.unwrap(); if f.path().is_dir() { continue; } fs::copy(f.path(), to.join(f.file_name())).unwrap(); }
}
fn setup() -> (tempfile::TempDir, Once) {
    let d = tempfile::TempDir::new().unwrap();
    let b = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    (d, b)
}

/// one byte of the disk goes bad in an old entry: what came after it was
/// confirmed, and no box has it
#[test]
fn a_bad_byte_in_the_journal() {
    let (d, _b) = setup();
    let at = d.path().join("a");
    let mut db = try_open(&at, 11, 1).unwrap();
    for i in 0..20 { add(&mut db, &format!("n{i:02}")).unwrap(); }
    drop(db);
    let _ = fs::remove_file(at.join("view"));
    let j = journal(&at);
    let mut bytes = fs::read(&j).unwrap();
    let len = bytes.len();
    bytes[100] ^= 1;
    fs::write(&j, bytes).unwrap();
    let got = try_open(&at, 11, 1).map(|db| { db.store().map(|_| ()).unwrap(); all(&db).len() });
    println!("bad byte: opened {got:?} of 20; journal {len} -> {}", fs::metadata(&j).unwrap().len());
    assert!(got.is_err() || got == Ok(20), "confirmed writes gone without a word: {got:?}");
}

/// the app's folder comes back older (a phone's backup, a restored disk),
/// writes on, and syncs
#[test]
fn an_older_copy_of_the_device_writes_on() {
    let (d, b) = setup();
    let boxes: [&dyn PieceStore; 1] = [&b];
    let (at, old) = (d.path().join("a"), d.path().join("old"));
    let mut db = try_open(&at, 11, 1).unwrap();
    add(&mut db, "one").unwrap();
    db.sync(&boxes).unwrap();
    drop(db);
    copy(&at, &old);
    let mut db = try_open(&at, 11, 1).unwrap();
    add(&mut db, "two").unwrap();
    db.sync(&boxes).unwrap();
    drop(db);
    let mut db = try_open(&old, 11, 1).unwrap();
    add(&mut db, "three").unwrap();
    println!("older copy: first sync {:?}", db.sync(&boxes).map_err(|e| e.to_string()));
    println!("older copy: next write {:?}", add(&mut db, "four"));
    println!("older copy: next sync {:?}", db.sync(&boxes).map_err(|e| e.to_string()));
    println!("older copy sees {:?}", all(&db));
    let mut other = try_open(&d.path().join("b"), 12, 1).unwrap();
    other.sync(&boxes).unwrap();
    println!("another device sees {:?}, unsent {}", all(&other), db.unsent().len());
    assert_eq!(all(&other), ["four", "one", "three", "two"]);
}

/// two windows or programs of one device open the store
#[test]
fn two_programs_on_one_device() {
    let (d, b) = setup();
    let boxes: [&dyn PieceStore; 1] = [&b];
    let at = d.path().join("a");
    let mut one = try_open(&at, 11, 1).unwrap();
    one.sync(&boxes).unwrap();
    let two = try_open(&at, 11, 1);
    let Ok(mut two) = two else { return };
    let r = (add(&mut one, "one"), add(&mut two, "two"));
    println!("two programs both wrote: {r:?}");
    println!("{:?} {:?}", one.sync(&boxes).map_err(|e| e.to_string()), two.sync(&boxes).map_err(|e| e.to_string()));
    println!("later writes: {:?} {:?}", add(&mut one, "one more"), add(&mut two, "two more"));
    println!("{:?} {:?}", one.sync(&boxes).map_err(|e| e.to_string()), two.sync(&boxes).map_err(|e| e.to_string()));
    let mut other = try_open(&d.path().join("b"), 12, 1).unwrap();
    other.sync(&boxes).unwrap();
    println!("another device sees {:?}", all(&other));
    drop((one, two));
    println!("opened again sees {:?}", all(&try_open(&at, 11, 1).unwrap()));
    assert_eq!(all(&other), ["one", "one more", "two", "two more"]);
}

/// opened with keys from before a rotation
#[test]
fn opened_with_an_older_key_ring() {
    let (d, b) = setup();
    let boxes: [&dyn PieceStore; 1] = [&b];
    let at = d.path().join("a");
    let mut db = try_open(&at, 11, 2).unwrap();
    add(&mut db, "one").unwrap();
    add(&mut db, "two").unwrap();
    drop(db);
    let got = try_open(&at, 11, 1);
    let Ok(mut db) = got else { println!("older ring: refused"); return };
    println!("older ring sees {:?}, writes {:?}", all(&db), add(&mut db, "three"));
    drop(db);
    let mut db = try_open(&at, 11, 2).unwrap();
    println!("whole ring again sees {:?}, writes {:?}", all(&db), add(&mut db, "four"));
    println!("syncs {:?}", db.sync(&boxes).map_err(|e| e.to_string()));
    let mut other = try_open(&d.path().join("b"), 12, 2).unwrap();
    other.sync(&boxes).unwrap();
    println!("another device sees {:?}", all(&other));
    assert_eq!(all(&other), ["four", "one", "three", "two"]);
}

/// the disk fills in the middle of an entry, and has room again: the next
/// write follows half an entry
#[test]
#[cfg(target_os = "linux")]
fn half_an_entry_then_more() {
    let (d, _b) = setup();
    let at = d.path().join("a");
    let mut db = try_open(&at, 11, 1).unwrap();
    add(&mut db, "one").unwrap();
    let len = fs::metadata(journal(&at)).unwrap().len();
    // RLIMIT-free stand-in: tear by hand what a full disk leaves
    drop(db);
    let j = journal(&at);
    let mut bytes = fs::read(&j).unwrap();
    bytes.extend_from_slice(&bytes.clone()[..(len / 2) as usize]);
    fs::write(&j, bytes).unwrap();
    let mut db = try_open(&at, 11, 1).unwrap();
    add(&mut db, "two").unwrap();
    drop(db);
    let db = try_open(&at, 11, 1).unwrap();
    db.store().map(|_| ()).unwrap();
    assert_eq!(all(&db), ["one", "two"]);
}
