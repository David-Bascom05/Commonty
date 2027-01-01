//! A copy of the app's folder that lacks a file, and two copies of one folder
//! that reach different boxes. Neither may say all is well and lose a change.
use commonty_records_store::app::{Counter, Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::{Error, Standing};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const T: Table = Table::new("notes", 1);
const A: Text = Text::new("a");
const PLAYS: Counter = Counter::new("plays");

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
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for f in fs::read_dir(from).unwrap() { let f = f.unwrap(); if f.path().is_dir() { continue; } fs::copy(f.path(), to.join(f.file_name())).unwrap(); }
}
/// A box that does not answer
struct Away;
impl PieceStore for Away {
    fn put(&self, _: &str, _: &[u8]) -> io::Result<()> { Err(io::ErrorKind::NotConnected.into()) }
    fn get(&self, _: &str) -> io::Result<Vec<u8>> { Err(io::ErrorKind::NotConnected.into()) }
    fn get_range(&self, _: &str, _: u64, _: u64) -> io::Result<Vec<u8>> { Err(io::ErrorKind::NotConnected.into()) }
    fn exists(&self, _: &str) -> io::Result<bool> { Err(io::ErrorKind::NotConnected.into()) }
    fn delete(&self, _: &str) -> io::Result<()> { Err(io::ErrorKind::NotConnected.into()) }
    fn list(&self, _: &str) -> io::Result<Vec<String>> { Err(io::ErrorKind::NotConnected.into()) }
    fn free(&self) -> io::Result<u64> { Err(io::ErrorKind::NotConnected.into()) }
    fn list_page(&self, _: &str, _: &str, _: usize) -> io::Result<Vec<String>> { Err(io::ErrorKind::NotConnected.into()) }
    fn space(&self) -> io::Result<(u64, u64)> { Err(io::ErrorKind::NotConnected.into()) }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { Err(io::ErrorKind::NotConnected.into()) }
    fn takes_checkpoints(&self) -> io::Result<bool> { Err(io::ErrorKind::NotConnected.into()) }
    fn takes_records(&self) -> io::Result<bool> { Err(io::ErrorKind::NotConnected.into()) }
    commonty_storage::no_retention!();
}

fn open(dir: &Path, who: u8) -> Db {
    try_open(dir, who, 1).unwrap()
}

/// The folder as a copy made while it was being written may hold it: without
/// any one of its files
#[test]
fn a_copy_that_lacks_a_file_says_so() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let at = d.path().join("a");
    let mut a = open(&at, 11);
    add(&mut a, "one").unwrap();
    a.sync(&boxes).unwrap();
    add(&mut a, "two").unwrap();
    drop(a);
    let files: Vec<PathBuf> = fs::read_dir(&at).unwrap().map(|f| f.unwrap().path()).filter(|p| p.is_file()).collect();
    for lacking in &files {
        let name = lacking.file_name().unwrap().to_string_lossy().into_owned();
        // what is rebuilt from the rest, or holds nothing
        for view in [true, false] {
            let to = d.path().join(format!("{name}-{view}"));
            copy(&at, &to);
            fs::remove_file(to.join(&name)).unwrap();
            if !view {
                let _ = fs::remove_file(to.join("view"));
            }
            match try_open(&to, 11, 1) {
                Err(why) => assert!(!why.is_empty()),
                Ok(db) => assert_eq!(all(&db), ["one", "two"], "without {name} (view {view}) it opens with less"),
            }
        }
    }
}

/// Both copies are told all is well by their own box; a third device that
/// reaches both must come to hold what both wrote
#[test]
fn two_copies_on_two_boxes_lose_nothing() {
    let d = tempfile::TempDir::new().unwrap();
    let x = Once(DirStore::create_local(&d.path().join("x")).unwrap());
    let y = Once(DirStore::create_local(&d.path().join("y")).unwrap());
    // every device has both boxes in this order; one or the other is away
    let away = Away;
    let both = |a, b| -> [&dyn PieceStore; 2] { [a, b] };
    let (on_x, on_y, on_both) = (both(&x, &away), both(&away, &y), both(&x, &y));
    let (at_a, at_b, at_c) = (d.path().join("a"), d.path().join("b"), d.path().join("c"));
    let mut a = open(&at_a, 11);
    a.sync(&on_both).unwrap();
    let mut c = open(&at_c, 12);
    c.sync(&on_both).unwrap();
    a.sync(&on_both).unwrap();
    drop(a);
    copy(&at_a, &at_b);
    let (mut a, mut b) = (open(&at_a, 11), open(&at_b, 11));
    add(&mut a, "from a").unwrap();
    a.sync(&on_x).unwrap();
    add(&mut b, "from b").unwrap();
    b.sync(&on_y).unwrap();
    for _ in 0..4 {
        c.sync(&on_both).unwrap();
        a.sync(&on_x).unwrap();
        let waits = b.sync(&on_y);
        assert!(matches!(waits, Ok(()) | Err(Error::FirstBoxAway)), "{waits:?}");
    }
    // the copy that cannot reach the first box says so, and keeps its change
    assert!(matches!(b.sync(&on_y), Err(Error::FirstBoxAway)));
    assert_eq!(all(&b), ["from a", "from b"]);
    // one that reaches both boxes has it by now: the log both wrote ends where
    // that copy's part does
    assert_eq!(all(&c), ["from a", "from b"]);
    for _ in 0..2 {
        b.sync(&on_both).unwrap();
        c.sync(&on_both).unwrap();
        a.sync(&on_x).unwrap();
    }
    for (who, db) in [("c", &c), ("a", &a), ("b", &b)] {
        assert_eq!(all(db), ["from a", "from b"], "{who}, with {} waiting", db.unsent().len());
    }
}

/// A box that answers and then will not keep anything
struct Full(Once);
impl PieceStore for Full {
    fn put(&self, _: &str, _: &[u8]) -> io::Result<()> {
        Err(io::Error::other("no room"))
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> {
        self.0.get(n)
    }
    fn get_range(&self, n: &str, a: u64, b: u64) -> io::Result<Vec<u8>> {
        self.0.get_range(n, a, b)
    }
    fn exists(&self, n: &str) -> io::Result<bool> {
        self.0.exists(n)
    }
    fn delete(&self, n: &str) -> io::Result<()> {
        self.0.delete(n)
    }
    fn list(&self, p: &str) -> io::Result<Vec<String>> {
        self.0.list(p)
    }
    fn free(&self) -> io::Result<u64> {
        Ok(0)
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        self.0.list_page(prefix, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        Ok((0, 0))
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

#[test]
fn one_failing_box_does_not_stop_the_others_and_what_is_only_here_is_said() {
    let dir = tempfile::TempDir::new().unwrap();
    let good = Once(DirStore::create_local(&dir.path().join("good")).unwrap());
    let full = Full(Once(DirStore::create_local(&dir.path().join("full")).unwrap()));
    let away = Away;
    let (mut a, mut b) = (open(&dir.path().join("a"), 1), open(&dir.path().join("b"), 2));
    a.sync(&[&good]).unwrap();
    b.sync(&[&good]).unwrap();
    assert_eq!(a.not_on_boxes(), 0);
    add(&mut a, "one").unwrap();
    add(&mut a, "two").unwrap();
    assert_eq!(a.not_on_boxes(), 2);
    // no box takes it: still only here
    assert!(a.sync(&[&full]).is_err());
    assert_eq!(a.not_on_boxes(), 2);
    // the failing ones are said, and the good one has everything
    assert!(a.sync(&[&good, &away, &full]).is_err());
    assert_eq!(a.not_on_boxes(), 0);
    b.sync(&[&good]).unwrap();
    assert_eq!(all(&b), ["one", "two"]);
}

/// Changes made while no box answered go up joined into one. The folder as it
/// was before that is put back: they are the same changes, counted once, and
/// nobody is asked about them. Others were
/// written before them, or are after
#[test]
fn a_folder_put_back_knows_its_changes_that_went_up_joined() {
    for (later, before) in [(0, 0), (0, 2), (3, 0), (3, 2)] {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (home, kept) = (d.path().join("a"), d.path().join("kept"));
        let mut made = 0;
        let mut write = |db: &mut Db, n: u64| {
            for _ in 0..n {
                made += 1;
                db.edit(&T, |e| {
                    let id = e.new_record();
                    e.put(id, A, format!("note {made}"));
                    e.count([7; 16], PLAYS, 1);
                })
                .unwrap();
            }
        };
        let mut a = open(&home, 11);
        write(&mut a, before);
        if before > 0 {
            a.sync(&boxes).unwrap();
        }
        write(&mut a, 3);
        drop(a);
        copy(&home, &kept);
        let mut a = open(&home, 11);
        a.sync(&boxes).unwrap();
        drop(a);
        fs::remove_dir_all(&home).unwrap();
        copy(&kept, &home);
        let mut a = open(&home, 11);
        write(&mut a, later);
        let mut b = open(&d.path().join("b"), 12);
        for _ in 0..2 {
            a.sync(&boxes).unwrap();
            b.sync(&boxes).unwrap();
        }
        drop(a);
        let a = open(&home, 11);
        let every = before + 3 + later;
        for db in [&a, &b] {
            assert_eq!((all(db).len() as u64, db.total(&T, [7; 16], PLAYS)), (every, every), "{before} before, {later} later");
        }
        assert_eq!(a.unsent(), [], "{before} before, {later} later");
    }
}

/// The same, where the folder wrote more after it was copied, and that went up
/// joined with the rest; a checkpoint may have settled over it. What was sent
/// counts once, what is written on the folder put back is added, and nobody is
/// asked about a play. A note changed on both sides is shown with one of them,
/// and the other is put to the person
#[test]
fn a_folder_put_back_knows_what_went_up_joined_with_more() {
    let mut wrong = Vec::new();
    for case in 0..16 {
        let [before, settles, later, both] = [1, 2, 4, 8].map(|bit| case & bit != 0);
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (home, kept) = (d.path().join("a"), d.path().join("kept"));
        let mut b = open(&d.path().join("b"), 12);
        let write = |db: &mut Db, text: &str| {
            db.edit(&T, |e| {
                let id = e.new_record();
                e.put(id, A, text);
                e.count([7; 16], PLAYS, 1);
            })
            .unwrap();
        };
        let change = |db: &mut Db, text: &str| db.edit(&T, |e| e.put([8; 16], A, text)).unwrap();
        let mut a = open(&home, 11);
        a.edit(&T, |e| e.put([8; 16], A, "the note")).unwrap();
        for _ in 0..2 {
            a.sync(&boxes).unwrap();
            b.sync(&boxes).unwrap();
        }
        let mut every = 0;
        if before {
            write(&mut a, "before");
            a.sync(&boxes).unwrap();
            every += 1;
        }
        write(&mut a, "copied, one");
        write(&mut a, "copied, two");
        drop(a);
        copy(&home, &kept);
        let mut a = open(&home, 11);
        write(&mut a, "gone on");
        if both {
            change(&mut a, "gone on");
        }
        a.sync(&boxes).unwrap();
        every += 3;
        if settles {
            a.checkpoint(&boxes).unwrap();
            for _ in 0..2 {
                b.sync(&boxes).unwrap();
                a.sync(&boxes).unwrap();
            }
            assert!(b.store().unwrap().replica.settled().is_some());
        }
        drop(a);
        fs::remove_dir_all(&home).unwrap();
        copy(&kept, &home);
        let mut a = open(&home, 11);
        if later {
            write(&mut a, "put back");
            every += 1;
        }
        if both {
            change(&mut a, "put back");
        }
        for _ in 0..3 {
            a.sync(&boxes).unwrap();
            b.sync(&boxes).unwrap();
        }
        let shown: Vec<_> = [&a, &b].iter().map(|db| (db.list(&T, 100).len() as u64 - 2, db.total(&T, [7; 16], PLAYS))).collect();
        let asked: Vec<_> = a.unsent().iter().map(|u| (u.field.clone(), u.value.clone())).collect();
        let note = a.text(&T, [8; 16], A);
        let told = asked.iter().any(|(_, v)| v.as_deref() == Some(b"put back")) || note.as_deref() == Some("put back");
        if shown != [(every, every); 2] || asked.iter().any(|(field, _)| field == "plays") || both && !told {
            wrong.push(format!("before {before}, settles {settles}, later {later}, both {both}: {shown:?} of {every}, the note {note:?}, asked {asked:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A box that answers a call only where `at_call` says so
struct Calls<'a> {
    of: &'a dyn PieceStore,
    at_call: &'a (dyn Fn() -> bool + Sync),
}
impl Calls<'_> {
    fn to(&self) -> io::Result<&dyn PieceStore> {
        (self.at_call)().then_some(self.of).ok_or(io::ErrorKind::NotConnected.into())
    }
}
impl PieceStore for Calls<'_> {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.to()?.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.to()?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.to()?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.to()?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.to()?.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.to()?.list(p) }
    fn list_page(&self, p: &str, after: &str, limit: usize) -> io::Result<Vec<String>> { self.to()?.list_page(p, after, limit) }
    fn free(&self) -> io::Result<u64> { self.of.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.of.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.of.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    fn takes_records(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

/// A folder is put back from an early copy, and in the middle of its first sync
/// a later checkpoint settles: the box has only the end of this device's own
/// batches. Wherever the sync breaks off, it writes on, and all of it stays
#[test]
fn a_folder_put_back_writes_on_where_a_checkpoint_settles_in_its_sync() {
    let mut wrong = Vec::new();
    for (settles, cut) in [9, 10, 12].into_iter().flat_map(|s| (s..s + 24).step_by(5).chain([s + 9]).map(move |c| (s, c))) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (home, kept) = (d.path().join("a"), d.path().join("kept"));
        let write = |db: &mut Db, text: &str| {
            db.edit(&T, |e| {
                let id = e.new_record();
                e.put(id, A, text);
            })
        };
        let mut a = open(&home, 11);
        a.sync(&boxes).unwrap();
        drop(a);
        copy(&home, &kept);
        let (mut a, mut b, mut c) = (open(&home, 11), open(&d.path().join("b"), 12), open(&d.path().join("c"), 13));
        for db in [&mut a, &mut b, &mut c] {
            db.sync(&boxes).unwrap();
        }
        for text in ["one", "two"] {
            write(&mut a, text).unwrap();
            a.sync(&boxes).unwrap();
            c.checkpoint(&boxes).unwrap();
            a.sync(&boxes).unwrap();
            if text == "one" {
                b.sync(&boxes).unwrap();
                c.sync(&boxes).unwrap();
            }
        }
        drop(a);
        fs::remove_dir_all(&home).unwrap();
        copy(&kept, &home);
        let mut a = open(&home, 11);
        let (calls, last) = (std::sync::atomic::AtomicU64::new(0), std::sync::Mutex::new(b));
        let at_call = || match calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
            n if n == settles => last.lock().unwrap().sync(&boxes).is_ok(),
            n => n < cut,
        };
        let _ = a.sync(&[&Calls { of: &place, at_call: &at_call }]);
        let mut b = last.into_inner().unwrap();
        a.refresh().unwrap();
        let after: Vec<String> = (0..6).filter_map(|n| write(&mut a, &format!("after {n}")).err()).map(|e| e.to_string()).collect();
        for _ in 0..3 {
            for db in [&mut a, &mut b, &mut c] {
                db.sync(&boxes).unwrap();
            }
        }
        let shown = [&a, &b, &c].map(|db| all(db).len());
        if !after.is_empty() || shown != [8; 3] || !a.unsent().is_empty() {
            wrong.push(format!("settled at call {settles}, cut at {cut}: refused {after:?}, {shown:?} of 8, asked {:?}", a.unsent()));
        }
    }
    assert!(wrong.is_empty(), "{} {:#?}", wrong.len(), &wrong[..wrong.len().min(8)]);
}

/// A call to a box that panics ends that sync, and the app goes on
#[test]
fn a_call_that_panics_ends_only_the_sync() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let mut a = open(&d.path().join("a"), 11);
    add(&mut a, "one").unwrap();
    let of = Calls { of: &place, at_call: &|| panic!("a call that panics") };
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| a.syncer().unwrap().sync(&[&of]).is_ok()));
    assert!(ended.is_err());
    add(&mut a, "two").unwrap();
    a.sync(&[&place]).unwrap();
    assert_eq!(all(&a), ["one", "two"]);
}
