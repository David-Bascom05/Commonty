//! The app interface between two devices: each kind of field merges as its
//! type says, a newer app takes a table over, and what was found stays found.
mod once;

use commonty_records_store::app::{position, Bytes, Counter, Db, Indexes, Kept, Set, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::{Error, Standing};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use once::Once;

const SONGS: Table = Table::new("songs", 1);
const TITLE: Text = Text::new("title");
const ARTIST: Text = Text::new("artist");
const SECRET: Kept = Kept::new("password");
const TAGS: Set = Set::new("tags");
const PLAYS: Counter = Counter::new("plays");
const ORDER: Bytes = Bytes::new("order");

fn db(dir: &Path, n: u8) -> Db {
    let keys = keys(n, 1);
    let indexes = Indexes::default().by_value(&SONGS, ARTIST).words(&SONGS, TITLE);
    Db::open(dir, keys, Box::new(|_| Standing::Now), indexes).unwrap()
}

#[test]
fn each_field_merges_as_its_type_says() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut a = db(&dir.path().join("a"), 11);
    let mut b = db(&dir.path().join("b"), 12);
    a.sync(&boxes).unwrap();
    let song = a
        .edit(&SONGS, |e| {
            let song = e.new_record();
            e.put(song, TITLE, "Blue in Green");
            e.put(song, ARTIST, "Davis");
            e.put(song, SECRET, "one");
            e.add(song, TAGS, "jazz");
            e.add(song, TAGS, "old");
            e.count(song, PLAYS, 1);
            e.count(song, PLAYS, 1);
            song
        })
        .unwrap();
    assert_eq!((a.total(&SONGS, song, PLAYS), a.find(&SONGS, ARTIST, "Davis")), (2, vec![song]));
    a.sync(&boxes).unwrap();
    b.sync(&boxes).unwrap();
    assert_eq!(b.search(&SONGS, "green blue"), vec![song]);

    // both change apart
    a.edit(&SONGS, |e| {
        e.put(song, SECRET, "from a");
        e.remove(song, TAGS, "old");
        e.count(song, PLAYS, 3);
    })
    .unwrap();
    b.edit(&SONGS, |e| {
        e.put(song, SECRET, "from b");
        e.add(song, TAGS, "trumpet");
        e.count(song, PLAYS, 5);
    })
    .unwrap();
    a.sync(&boxes).unwrap();
    b.sync(&boxes).unwrap();
    a.sync(&boxes).unwrap();
    for d in [&a, &b] {
        assert_eq!(d.total(&SONGS, song, PLAYS), 10);
        assert_eq!(d.members(&SONGS, song, TAGS), ["jazz", "trumpet"]);
        let mut kept = d.kept(&SONGS, song, SECRET);
        kept.sort();
        assert_eq!(kept, ["from a", "from b"]);
    }
    a.edit(&SONGS, |e| e.put(song, SECRET, "chosen")).unwrap();
    assert_eq!(a.kept(&SONGS, song, SECRET), ["chosen"]);
    a.edit(&SONGS, |e| e.delete(song)).unwrap();
    assert!(a.list(&SONGS, 10).is_empty() && a.find(&SONGS, ARTIST, "Davis").is_empty());
    a.edit(&SONGS, |e| e.restore(song)).unwrap();
    assert_eq!(a.list(&SONGS, 10), vec![song]);
}

#[test]
fn a_newer_app_takes_a_table_over() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut old = db(&dir.path().join("old"), 11);
    let mut new = db(&dir.path().join("new"), 12);
    old.sync(&boxes).unwrap();
    let song = old.edit(&SONGS, |e| { let s = e.new_record(); e.put(s, TITLE, "a"); s }).unwrap();
    old.sync(&boxes).unwrap();
    new.sync(&boxes).unwrap();
    let newer = Table::new("songs", 2);
    new.edit(&newer, |e| e.put(song, TITLE, "b")).unwrap();
    new.sync(&boxes).unwrap();
    old.sync(&boxes).unwrap();
    assert!(!old.writable(&SONGS));
    assert!(matches!(old.edit(&SONGS, |e| e.put(song, TITLE, "c")), Err(Error::NewerApp)));
    assert_eq!(old.text(&SONGS, song, TITLE).as_deref(), Some("b"));
}

/// The copy kept on the device is what is read at open; it follows every change
/// and is passed over when it does not match the journal
#[test]
fn the_read_copy_is_kept_and_never_stale() {
    let dir = tempfile::TempDir::new().unwrap();
    let at = dir.path().join("a");
    let mut a = db(&at, 11);
    let song = a.edit(&SONGS, |e| { let s = e.new_record(); e.put(s, TITLE, "first"); e.put(s, ARTIST, "x"); s }).unwrap();
    drop(a);
    a = db(&at, 11);
    assert_eq!(a.text(&SONGS, song, TITLE).as_deref(), Some("first"));
    a.edit(&SONGS, |e| e.put(song, TITLE, "second")).unwrap();
    let kept = std::fs::read(at.join("view")).unwrap();
    drop(a);
    a = db(&at, 11);
    assert_eq!((a.text(&SONGS, song, TITLE).as_deref(), a.search(&SONGS, "second")), (Some("second"), vec![song]));
    a.edit(&SONGS, |e| e.put(song, TITLE, "third")).unwrap();
    drop(a);
    // an old copy, and a torn one: the journal wins
    for copy in [kept.clone(), kept[..kept.len() - 3].to_vec(), Vec::new()] {
        std::fs::write(at.join("view"), copy).unwrap();
        let a = db(&at, 11);
        assert_eq!(a.text(&SONGS, song, TITLE).as_deref(), Some("third"));
    }
    for name in ["second", "third", "first"] {
        let kept = std::fs::read(at.join("view")).unwrap();
        assert!(!kept.windows(name.len()).any(|w| w == name.as_bytes()), "{name} in the clear");
    }
}

/// A device writes before it has reached any box, and what it wrote counts,
/// also when the store it then joins has cleaned up since
#[test]
fn a_device_writes_before_it_has_met_a_box() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut new = db(&dir.path().join("new"), 12);
    let early = new.edit(&SONGS, |e| { let s = e.new_record(); e.put(s, TITLE, "early"); e.count(s, PLAYS, 2); s }).unwrap();
    new.edit(&SONGS, |e| e.count(early, PLAYS, 1)).unwrap();
    assert_eq!((new.text(&SONGS, early, TITLE).as_deref(), new.total(&SONGS, early, PLAYS)), (Some("early"), 3));

    // another device's store, with a deletion already forgotten
    let mut old = db(&dir.path().join("old"), 11);
    old.sync(&boxes).unwrap();
    let gone = old.edit(&SONGS, |e| { let s = e.new_record(); e.put(s, TITLE, "gone"); s }).unwrap();
    old.edit(&SONGS, |e| e.delete(gone)).unwrap();
    for _ in 0..3 {
        old.checkpoint(&boxes).unwrap();
        old.sync(&boxes).unwrap();
    }
    new.sync(&boxes).unwrap();
    old.sync(&boxes).unwrap();
    for d in [&old, &new] {
        assert_eq!((d.text(&SONGS, early, TITLE).as_deref(), d.total(&SONGS, early, PLAYS)), (Some("early"), 3));
        assert_eq!(d.list(&SONGS, 10), vec![early]);
    }
}

#[test]
fn a_position_always_fits_between_two() {
    let mut list = vec![position(b"", b"")];
    let mut seed = 7u64;
    for _ in 0..3000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        // often at one end or the other, where keys grow
        let at = match seed >> 60 {
            0..=5 => 0,
            6..=11 => list.len(),
            _ => (seed >> 8) as usize % (list.len() + 1),
        };
        let after = at.checked_sub(1).map_or(&b""[..], |i| list[i].as_slice());
        let before = list.get(at).map_or(&b""[..], Vec::as_slice);
        let p = position(after, before);
        assert!(p.as_slice() > after && (before.is_empty() || p.as_slice() < before), "{after:?} {p:?} {before:?}");
        list.insert(at, p);
    }
    let _ = ORDER;
}

/// A box that counts the bytes of checkpoints read from it
struct Counted(Once, AtomicUsize);

impl PieceStore for Counted {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.0.put(name, bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        let got = self.0.get(name)?;
        if name.contains("/cp/") || name.contains("/settled/") {
            self.1.fetch_add(got.len(), Ordering::Relaxed);
        }
        Ok(got)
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

#[test]
fn a_checkpoint_being_agreed_is_read_once() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Counted(Once(DirStore::create_local(&dir.path().join("box")).unwrap()), AtomicUsize::new(0));
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut a = db(&dir.path().join("a"), 11);
    let mut b = db(&dir.path().join("b"), 12);
    a.sync(&boxes).unwrap();
    b.sync(&boxes).unwrap();
    for i in 0..50 {
        a.edit(&SONGS, |e| {
            let song = e.new_record();
            e.put(song, TITLE, format!("song {i}"));
        })
        .unwrap();
    }
    a.sync(&boxes).unwrap();
    // offered by a; b has not looked yet, so it stays unsettled
    a.checkpoint(&boxes).unwrap();
    let read = || place.1.load(Ordering::Relaxed);
    let before = read();
    for _ in 0..5 {
        a.sync(&boxes).unwrap();
    }
    assert_eq!(read(), before, "read again with nothing changed");
    b.sync(&boxes).unwrap();
    let once = read();
    for _ in 0..5 {
        b.sync(&boxes).unwrap();
    }
    assert_eq!(read(), once, "read again after agreeing");
}

/// Settles everything `a` holds with `b`, and gives the pages on the box
fn settle(a: &mut Db, b: &mut Db, boxes: &[&dyn PieceStore]) -> std::collections::BTreeSet<String> {
    a.checkpoint(boxes).unwrap();
    b.sync(boxes).unwrap();
    a.sync(boxes).unwrap();
    b.sync(boxes).unwrap();
    boxes[0].list("records/").unwrap().into_iter().filter(|n| n.contains("/p/")).collect()
}

#[test]
fn a_new_checkpoint_sends_only_the_pages_that_changed() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut a = db(&dir.path().join("a"), 11);
    let mut b = db(&dir.path().join("b"), 12);
    a.sync(&boxes).unwrap();
    b.sync(&boxes).unwrap();
    let mut songs = Vec::new();
    for _ in 0..30 {
        a.edit(&SONGS, |e| {
            for _ in 0..1000 {
                let song = e.new_record();
                e.put(song, TITLE, "x");
                songs.push(song);
            }
        })
        .unwrap();
    }
    a.sync(&boxes).unwrap();
    let first = settle(&mut a, &mut b, &boxes);
    assert!(first.len() >= 100, "{} pages", first.len());

    a.edit(&SONGS, |e| e.put(songs[7], TITLE, "changed")).unwrap();
    a.sync(&boxes).unwrap();
    let second = settle(&mut a, &mut b, &boxes);
    // a page a level of the tree, now and then one more where a cut moved
    let changed = second.difference(&first).count();
    assert!((1..=8).contains(&changed), "{changed} of {} pages changed", second.len());
    // the pages they replaced are not kept
    assert!(second.len() <= first.len() + 2, "{} pages, {} before", second.len(), first.len());

    // a box that lost a page gets it back from a device that has it
    let lost = second.iter().next().unwrap().clone();
    place.delete(&lost).unwrap();
    a.sync(&boxes).unwrap();
    assert!(place.exists(&lost).unwrap());

    // a new device reads all of it from the pages
    let mut c = db(&dir.path().join("c"), 13);
    c.sync(&boxes).unwrap();
    assert_eq!(c.list(&SONGS, usize::MAX).len(), 30_000);
    assert_eq!(c.text(&SONGS, songs[7], TITLE).as_deref(), Some("changed"));
}

/// An older copy of the folder counts on: nothing either copy added is lost,
/// and nothing is counted twice
#[test]
fn a_restored_folder_keeps_what_both_copies_counted() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (at, old) = (dir.path().join("a"), dir.path().join("old"));
    let count = |db: &mut Db, song, n| db.edit(&SONGS, |e| e.count(song, PLAYS, n)).unwrap();
    let mut a = db(&at, 11);
    a.sync(&boxes).unwrap();
    let song = a.edit(&SONGS, |e| e.new_record()).unwrap();
    count(&mut a, song, 5);
    a.sync(&boxes).unwrap();
    drop(a);
    std::fs::create_dir_all(&old).unwrap();
    for f in std::fs::read_dir(&at).unwrap().map(Result::unwrap).filter(|f| f.path().is_file()) {
        std::fs::copy(f.path(), old.join(f.file_name())).unwrap();
    }
    let mut a = db(&at, 11);
    count(&mut a, song, 10);
    a.sync(&boxes).unwrap();
    drop(a);
    let mut restored = db(&old, 11);
    count(&mut restored, song, 100);
    restored.sync(&boxes).unwrap();
    restored.sync(&boxes).unwrap();
    let mut b = db(&dir.path().join("b"), 12);
    b.sync(&boxes).unwrap();
    assert_eq!((restored.total(&SONGS, song, PLAYS), b.total(&SONGS, song, PLAYS)), (115, 115));
}

fn journal(dir: &Path) -> std::path::PathBuf {
    std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with("journal-")).unwrap()
}

fn keys(n: u8, generations: u64) -> Keys {
    let mut ring = Ring::default();
    for g in 0..generations {
        // a key change keeps the naming key
        ring.gens.insert(g, GenKeys::from_secret([5; 32], &[6 + g as u8; 32]));
    }
    Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[n; 32])), "personal")
}

fn titles(db: &Db) -> Vec<String> {
    let mut out: Vec<String> = db.list(&SONGS, usize::MAX).into_iter().filter_map(|i| db.text(&SONGS, i, TITLE)).collect();
    out.sort();
    out
}

fn song(db: &mut Db, title: &str) {
    db.edit(&SONGS, |e| {
        let id = e.new_record();
        e.put(id, TITLE, title);
    })
    .unwrap();
}

/// A journal that will not open has a way back in: the file is set aside as it
/// was, everything else in it is kept, and writing goes on
#[test]
fn a_damaged_journal_is_recovered_from() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    // synced, then more that no box has
    for synced in [0, 5] {
        let at = dir.path().join(format!("a{synced}"));
        let mut a = db(&at, 11);
        a.sync(&boxes).unwrap();
        for i in 0..10 {
            song(&mut a, &format!("{synced}-{i}"));
            if i + 1 == synced {
                a.sync(&boxes).unwrap();
            }
        }
        drop(a);
        let _ = std::fs::remove_file(at.join("view"));
        let path = journal(&at);
        let mut bytes = std::fs::read(&path).unwrap();
        let middle = bytes.len() * 3 / 4;
        bytes[middle] ^= 1;
        std::fs::write(&path, &bytes).unwrap();
        let open = || Db::open(&at, keys(11, 1), Box::new(|_| Standing::Now), Indexes::default());
        assert!(open().is_err());

        let (mut a, found) = Db::recover(&at, keys(11, 1), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
        assert_eq!(std::fs::read(found.aside.unwrap()).unwrap(), bytes, "the journal as it was");
        assert_eq!(found.unreadable.len(), 1);
        let kept: Vec<String> = titles(&a).into_iter().filter(|t| t.starts_with(&format!("{synced}-"))).collect();
        assert_eq!(kept.len(), 9, "only the damaged entry is missing: {kept:?}");
        song(&mut a, &format!("{synced}-after"));
        a.sync(&boxes).unwrap();
        a.sync(&boxes).unwrap();
        drop(a);
        let a = open().unwrap();
        let mut b = db(&dir.path().join(format!("b{synced}")), 12);
        b.sync(&boxes).unwrap();
        for t in kept.iter().chain([&format!("{synced}-after")]) {
            assert!(titles(&b).contains(t) && titles(&a).contains(t), "{t}");
        }
    }
}

/// The checkpoint's pages are a file of their own. Lost or damaged, the store
/// says so rather than open with less, and takes them from the box again
#[test]
fn a_lost_or_damaged_page_file_is_recovered_from() {
    let dir = tempfile::TempDir::new().unwrap();
    for how in ["lost", "a bad byte", "cut short"] {
        let place = Once(DirStore::create_local(&dir.path().join(format!("box {how}"))).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let at = dir.path().join(format!("a {how}"));
        let mut a = db(&at, 11);
        let mut b = db(&dir.path().join(format!("b {how}")), 12);
        a.sync(&boxes).unwrap();
        b.sync(&boxes).unwrap();
        for i in 0..2000 {
            song(&mut a, &format!("{i}"));
        }
        a.sync(&boxes).unwrap();
        settle(&mut a, &mut b, &boxes);
        song(&mut a, "after");
        drop(a);
        let _ = std::fs::remove_file(at.join("view"));
        let pages = at.join("pages");
        let mut bytes = std::fs::read(&pages).unwrap();
        assert!(bytes.len() > 100_000, "{} bytes of pages", bytes.len());
        match how {
            "lost" => std::fs::remove_file(&pages).unwrap(),
            "a bad byte" => {
                // in every page: whichever are in use, one of them is hit
                for at in (200..bytes.len()).step_by(4000) {
                    bytes[at] ^= 1;
                }
                std::fs::write(&pages, &bytes).unwrap()
            }
            _ => std::fs::write(&pages, &bytes[..bytes.len() / 2]).unwrap(),
        }
        let open = Db::open(&at, keys(11, 1), Box::new(|_| Standing::Now), Indexes::default());
        assert!(open.is_err(), "{how}: opened without its pages");
        let (mut a, found) = Db::recover(&at, keys(11, 1), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
        assert!(found.settled_lost, "{how}");
        a.sync(&boxes).unwrap();
        a.sync(&boxes).unwrap();
        let held = titles(&a);
        assert_eq!(held.len(), 2001, "{how}");
        assert!(held.contains(&"after".to_string()), "{how}: the change no box had");
    }
}

/// A missing key is not damage: nothing is set aside for want of one
#[test]
fn a_missing_key_is_never_recovered_from() {
    let dir = tempfile::TempDir::new().unwrap();
    let at = dir.path().join("a");
    let open = |generations| Db::open(&at, keys(11, generations), Box::new(|_| Standing::Now), Indexes::default());
    let mut a = open(2).unwrap();
    song(&mut a, "one");
    drop(a);
    let before = std::fs::read(journal(&at)).unwrap();
    let got = Db::recover(&at, keys(11, 1), Box::new(|_| Standing::Now), Indexes::default());
    assert!(matches!(got, Err(Error::Keys)), "{:?}", got.map(|g| g.1));
    assert_eq!(std::fs::read(journal(&at)).unwrap(), before);
    assert_eq!(titles(&open(2).unwrap()), ["one"]);
}

#[test]
fn a_new_records_id_sorts_after_the_older_ones() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut ids = Vec::new();
    let mut db = db(dir.path(), 1);
    for _ in 0..3 {
        db.edit(&SONGS, |e| {
            let id = e.new_record();
            e.put(id, TITLE, "x");
            ids.push(id);
        })
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(db.list(&SONGS, 10), ids);
}
