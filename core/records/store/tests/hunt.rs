//! Faults found by hunting: each test is the smallest history that shows one.
use commonty_records::codec::Writer;
use commonty_records_store::app::{position, Counter, Db, Indexes, Kept, Latest, Set, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::fs;
use std::io;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const T: Table = Table::new("notes", 1);
const A: Text = Text::new("a");
const PLAYS: Counter = Counter::new("plays");
const LEFT: Latest = Latest::new("left");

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

/// So many days from now: a checkpoint reads the device's own clock
fn days(n: u64) -> u64 {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
    now + n * 24 * 3600 * 1000
}

fn keys(who: u8) -> Keys {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal")
}
fn open(dir: &Path, who: u8) -> Db {
    Db::open(dir, keys(who), Box::new(|_| Standing::Now), Indexes::default()).unwrap()
}
fn copy(from: &Path, to: &Path) {
    let _ = fs::remove_dir_all(to);
    fs::create_dir_all(to).unwrap();
    for f in fs::read_dir(from).unwrap().map(|f| f.unwrap()).filter(|f| f.path().is_file()) {
        fs::copy(f.path(), to.join(f.file_name())).unwrap();
    }
}
fn add(db: &mut Db, text: &str) -> [u8; 16] {
    db.edit(&T, |e| {
        let id = e.new_record();
        e.put(id, A, text);
        id
    })
    .unwrap()
}
fn sync(db: &mut Db, boxes: &[&dyn PieceStore], now: u64) {
    db.syncer().unwrap().sync_at(boxes, now).unwrap();
    db.refresh().unwrap();
}

/// Two devices put something at the same place in a list; then something is
/// put between the two
#[test]
fn a_place_between_two_put_there_apart() {
    let first = position(b"", b"");
    let (a, b) = (position(&first, b""), position(&first, b""));
    assert_eq!(a, b, "made apart from the same neighbours");
    let (send, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(position(&a, &b)));
    assert!(done.recv_timeout(Duration::from_millis(100)).is_ok(), "never ends, taking memory all the while");
}

/// Where a film was left, written away and made again under a new log, and an
/// earlier place from another device that had not synced: the later one shows
#[test]
fn the_time_of_a_change_made_again() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&d.path().join("c"), 13));
    let film = add(&mut a, "film");
    for _ in 0..2 {
        for db in [&mut a, &mut b, &mut c] {
            sync(db, &boxes, days(1));
        }
    }
    add(&mut b, "b is not silent");
    sync(&mut b, &boxes, days(100));
    sync(&mut c, &boxes, days(100));
    b.edit(&T, |e| e.put(film, LEFT, "early")).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    a.edit(&T, |e| e.put(film, LEFT, "late")).unwrap();
    // a alone is set aside for silence, and joins again by itself
    sync(&mut c, &boxes, days(190));
    sync(&mut a, &boxes, days(190));
    assert_eq!(a.text(&T, film, LEFT).as_deref(), Some("late"));
    sync(&mut b, &boxes, days(190));
    assert_eq!(b.text(&T, film, LEFT).as_deref(), Some("late"));
}

/// A device recovers its journal, counts on, and only then learns that its old
/// log was closed below what it had sent
#[test]
fn counts_after_a_log_closed_late() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let at = d.path().join("a");
    let (mut a, mut c) = (open(&at, 11), open(&d.path().join("c"), 13));
    let song = add(&mut a, "song");
    sync(&mut a, &boxes, days(1));
    sync(&mut c, &boxes, days(1));
    // c never reads these two before it sets the silent a aside
    a.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
    a.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
    let before = d.path().join("before");
    copy_dir(&d.path().join("box"), &before);
    sync(&mut a, &boxes, days(1));
    drop(a);
    // the box answers c with what it had before
    let older = Once(DirStore::create_local(&before).unwrap());
    sync(&mut c, &[&older], days(1));
    damage(&at);
    let (mut a, _) = Db::recover(&at, keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
    println!("recovered: {}", a.total(&T, song, PLAYS));
    a.edit(&T, |e| e.count(song, PLAYS, 10)).unwrap();
    let had = a.total(&T, song, PLAYS);
    sync(&mut c, &[&older], days(200));
    copy_dir(&before.join("records"), &d.path().join("box/records"));
    sync(&mut a, &boxes, days(200));
    println!("had {had}, now {}", a.total(&T, song, PLAYS));
    assert!(a.total(&T, song, PLAYS) >= had, "{} of {had}", a.total(&T, song, PLAYS));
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

/// A bit of the last whole entry goes bad
fn damage(at: &Path) {
    let _ = fs::remove_file(at.join("view"));
    let path = fs::read_dir(at).unwrap().map(|f| f.unwrap().path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with("journal-")).unwrap();
    let mut w = Writer::default();
    w.raw(&fs::read(&path).unwrap());
    // junk between entries: every batch stays, and the journal does not open
    w.raw(&[9; 40]);
    fs::write(&path, w.0).unwrap();
}

/// Another device's folder was copied and both copies wrote on, each to a box
/// of its own: a third that has read both goes on writing
#[test]
fn a_fork_elsewhere_stops_no_one_writing() {
    let d = tempfile::TempDir::new().unwrap();
    let (x, y) = (Once(DirStore::create_local(&d.path().join("x")).unwrap()), Once(DirStore::create_local(&d.path().join("y")).unwrap()));
    let both: [&dyn PieceStore; 2] = [&x, &y];
    let (at, other) = (d.path().join("a"), d.path().join("a2"));
    let (mut a, mut c) = (open(&at, 11), open(&d.path().join("c"), 13));
    for _ in 0..2 {
        sync(&mut a, &both, days(1));
        sync(&mut c, &both, days(1));
    }
    drop(a);
    copy(&at, &other);
    let (mut a, mut a2) = (open(&at, 11), open(&other, 11));
    add(&mut a, "one copy");
    sync(&mut a, &[&x], days(1));
    // c reads that, and writes on top of it
    sync(&mut c, &[&x], days(1));
    let mine = add(&mut c, "mine");
    sync(&mut c, &[&x], days(1));
    add(&mut a2, "the other copy");
    sync(&mut a2, &[&y], days(1));
    let _ = c.syncer().unwrap().sync_at(&both, days(1));
    c.refresh().unwrap();
    println!("c reads its own: {:?}", c.text(&T, mine, A));
    let wrote = c.edit(&T, |e| e.put(mine, A, "changed"));
    println!("c writes: {wrote:?}");
    assert!(wrote.is_ok(), "{wrote:?}");
    drop(c);
    let _ = fs::remove_file(d.path().join("c/view"));
    let c = open(&d.path().join("c"), 13);
    assert_eq!(c.text(&T, mine, A).as_deref(), Some("changed"));
}

/// Two changes to a counter on a device whose log was closed; its record was
/// taken out meanwhile. What cannot be put back is said, a count too
#[test]
fn counts_that_cannot_be_put_back_are_said() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
    let song = add(&mut a, "song");
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
    }
    a.edit(&T, |e| e.count(song, PLAYS, 5)).unwrap();
    b.edit(&T, |e| e.delete(song)).unwrap();
    sync(&mut b, &boxes, days(1));
    sync(&mut b, &boxes, days(200));
    sync(&mut a, &boxes, days(200));
    b.edit(&T, |e| e.restore(song)).unwrap();
    sync(&mut b, &boxes, days(200));
    sync(&mut a, &boxes, days(200));
    println!("total {}, waiting {:?}", a.total(&T, song, PLAYS), a.unsent());
    assert!(a.total(&T, song, PLAYS) == 5 || a.unsent().iter().any(|u| u.field == "plays"), "five plays gone without a word");
}

/// A box that is reached for so many calls, and then no more: the last call is
/// done there, and its answer lost
struct Going<'a>(&'a dyn PieceStore, std::sync::atomic::AtomicI64);

/// Below this, the calls are answered again: a single one was lost
const BACK: i64 = 1 << 40;
impl Going<'_> {
    fn call<T>(&self, call: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
        let gone = || Err(std::io::ErrorKind::NotConnected.into());
        match self.1.fetch_sub(1, std::sync::atomic::Ordering::Relaxed) {
            n if n >= BACK => if n == BACK { gone() } else { call() },
            ..=0 => gone(),
            1 => call().and_then(|_| gone()),
            _ => call(),
        }
    }
}
impl PieceStore for Going<'_> {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.call(|| self.0.put(n, b)) }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.call(|| self.0.get(n)) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.call(|| self.0.get_range(n, o, l)) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.call(|| self.0.exists(n)) }
    fn delete(&self, n: &str) -> std::io::Result<()> { self.call(|| self.0.delete(n)) }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.call(|| self.0.list(p)) }
    fn free(&self) -> std::io::Result<u64> { self.call(|| self.0.free()) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> std::io::Result<Vec<String>> { self.call(|| self.0.list_page(p, a, l)) }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.call(|| self.0.space()) }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.call(|| self.0.disks()) }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    fn takes_records(&self) -> std::io::Result<bool> { self.call(|| Ok(true)) }
    commonty_storage::no_retention!();
}

/// A device away for half a year wrote meanwhile. The network goes in the
/// middle of its first sync, at each call in turn, and the app is closed and
/// opened again: what it wrote is there, and it goes on writing
#[test]
fn the_network_goes_while_a_device_comes_back() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (at, home) = (d.path().join("a"), d.path().join("home"));
    let (mut a, mut b) = (open(&at, 11), open(&d.path().join("b"), 12));
    sync(&mut a, &boxes, days(1));
    sync(&mut b, &boxes, days(1));
    let mine = add(&mut a, "written away");
    drop(a);
    sync(&mut b, &boxes, days(200));
    let mut wrong = Vec::new();
    for calls in 0..40 {
        copy(&at, &home);
        let a = open(&home, 11);
        let going = Going(&place, std::sync::atomic::AtomicI64::new(calls));
        let one: [&dyn PieceStore; 1] = [&going];
        if a.syncer().unwrap().sync_at(&one, days(200)).is_ok() {
            break;
        }
        drop(a);
        let _ = fs::remove_file(home.join("view"));
        let mut a = open(&home, 11);
        let (reads, writes) = (a.text(&T, mine, A), a.edit(&T, |e| e.put(mine, A, "more")));
        if reads.as_deref() != Some("written away") || writes.is_err() {
            wrong.push((calls, reads, writes));
        }
    }
    assert!(wrong.is_empty(), "after so many calls, what is read and whether it writes: {wrong:#?}");
}

/// What a batch did reach the box with is not counted again, though the answer
/// was lost and the journal then went bad
#[test]
fn a_count_that_arrived_unanswered_is_counted_once() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (at, home) = (d.path().join("a"), d.path().join("home"));
    let mut a = open(&at, 11);
    let song = add(&mut a, "song");
    // a settled checkpoint, so that what was counted before can be told
    a.checkpoint(&boxes).unwrap();
    sync(&mut a, &boxes, days(1));
    a.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
    drop(a);
    let kept = d.path().join("kept");
    copy_dir(&d.path().join("box"), &kept);
    for calls in 0..40 {
        let there = d.path().join(format!("box{calls}"));
        copy_dir(&kept, &there);
        let place = Once(DirStore::create_local(&there).unwrap());
        copy(&at, &home);
        let a = open(&home, 11);
        let going = Going(&place, std::sync::atomic::AtomicI64::new(calls));
        let done = a.syncer().unwrap().sync_at(&[&going], days(1)).is_ok();
        drop(a);
        damage(&home);
        let (mut a, _) = Db::recover(&home, keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
        for _ in 0..2 {
            sync(&mut a, &[&place], days(1));
        }
        assert!(a.total(&T, song, PLAYS) == 1 || !a.unsent().is_empty(), "the network gone after {calls} calls: {} for 1", a.total(&T, song, PLAYS));
        if done {
            break;
        }
    }
}

/// A copy of the folder lacks a file: what is there is recovered, and nothing
/// that was confirmed goes without being named
#[test]
fn a_folder_that_lacks_a_file_is_recovered() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (at, home) = (d.path().join("a"), d.path().join("home"));
    let mut a = open(&at, 11);
    let one = add(&mut a, "one");
    sync(&mut a, &boxes, days(1));
    let two = add(&mut a, "two");
    drop(a);
    let mut wrong = Vec::new();
    for file in fs::read_dir(&at).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()) {
        if at.join(&file).is_dir() {
            continue;
        }
        copy(&at, &home);
        fs::remove_file(home.join(&file)).unwrap();
        let (mut a, said) = match Db::recover(&home, keys(11), Box::new(|_| Standing::Now), Indexes::default()) {
            Ok(a) => a,
            Err(e) => {
                wrong.push(format!("without {file}: {e}"));
                continue;
            }
        };
        let offline = (a.text(&T, one, A).is_some(), a.text(&T, two, A).is_some());
        let synced = (0..2).map(|_| a.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string())).collect::<Vec<_>>();
        a.refresh().unwrap();
        let after = (a.text(&T, one, A).is_some(), a.text(&T, two, A).is_some());
        let wrote = a.edit(&T, |e| e.put(one, A, "more")).is_ok();
        println!("without {file}: {said:?}\n  {offline:?} {synced:?} {after:?} writes {wrote}");
        if !wrote || !after.0 || (!after.1 && said.missing.is_empty()) || synced.iter().any(|s| s.is_err()) {
            wrong.push(format!("without {file}: {offline:?} {synced:?} {after:?} writes {wrote}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A log recovered from is closed below what it had sent, so a sync makes a
/// change again; joined with one the app made just before, it goes under a
/// number the read copy had followed already, and is never shown
#[test]
fn what_a_sync_makes_again_is_shown() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (at, home) = (d.path().join("a"), d.path().join("home"));
    let (mut a, mut c) = (open(&at, 11), open(&d.path().join("c"), 13));
    for i in 0..5 {
        add(&mut a, &format!("song {i}"));
    }
    for _ in 0..3 {
        let _ = a.checkpoint(&boxes);
        sync(&mut c, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    assert!(a.store().unwrap().replica.settled().is_some(), "nothing settled");
    let before = d.path().join("before");
    copy_dir(&d.path().join("box"), &before);
    let late = add(&mut a, "sent and not read by c");
    sync(&mut a, &boxes, days(1));
    drop(a);
    damage(&at);
    drop(Db::recover(&at, keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap());
    // the box answers c with what it had before, for half a year
    let older = Once(DirStore::create_local(&before).unwrap());
    sync(&mut c, &[&older], days(200));
    add(&mut c, "c goes on");
    for _ in 0..3 {
        c.checkpoint(&[&older]).unwrap();
    }
    copy_dir(&before.join("records"), &d.path().join("box/records"));
    let mut wrong = Vec::new();
    for calls in 1..80 {
        copy(&at, &home);
        let there = d.path().join(format!("box{calls}"));
        copy_dir(&d.path().join("box"), &there);
        let place = Once(DirStore::create_local(&there).unwrap());
        let mut a = open(&home, 11);
        a.store().unwrap().replica.spare_pages = 0;
        let going = Going(&place, std::sync::atomic::AtomicI64::new(calls));
        let done = a.syncer().unwrap().sync_at(&[&going], days(200)).is_ok();
        let _ = a.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, "meanwhile");
        });
        let after: Vec<_> = (0..3).map(|_| a.syncer().unwrap().sync_at(&[&place], days(200)).map_err(|e| e.to_string())).collect();
        a.refresh().unwrap();
        assert!(after[2].is_ok(), "{after:?}");
        let held = !a.store().unwrap().replica.cells().record("notes", &late).is_empty();
        let shown = a.text(&T, late, A);
        drop(a);
        let again = open(&home, 11).text(&T, late, A);
        if !held || shown.is_none() || again.is_none() {
            wrong.push(format!("the network gone after {calls} calls: held {held}, shown {shown:?}, shown once opened again {again:?}"));
        }
        if done {
            break;
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The app counts right after a sync on another thread moved it to a new log
#[test]
fn a_count_before_the_app_has_looked() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("c"), 13));
    let song = add(&mut a, "song");
    a.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut c, &boxes, days(1));
    }
    a.edit(&T, |e| e.count(song, PLAYS, 10)).unwrap();
    sync(&mut c, &boxes, days(200));
    a.syncer().unwrap().sync_at(&boxes, days(200)).unwrap();
    a.edit(&T, |e| e.count(song, PLAYS, 100)).unwrap();
    a.edit(&T, |e| e.count(song, PLAYS, 1000)).unwrap();
    for _ in 0..2 {
        sync(&mut a, &boxes, days(200));
        sync(&mut c, &boxes, days(200));
    }
    assert_eq!((a.total(&T, song, PLAYS), c.total(&T, song, PLAYS)), (1111, 1111));
}

/// One member of a space puts bytes that are no checkpoint where the settled
/// one goes: the others put the real one beside it before what is under it is
/// deleted, and a new device reads everything
#[test]
fn a_settled_checkpoint_that_is_none() {
    assert_eq!(read_by_a_new_device(Lie::None).as_deref(), Some("song"), "with every member honest");
    assert_eq!(read_by_a_new_device(Lie::Settled).as_deref(), Some("song"), "with one that lies");
}

/// The same with a true checkpoint whose pages are none: names are written
/// once, so the true pages must take their place first
#[test]
fn a_settled_checkpoint_whose_pages_are_none() {
    assert_eq!(read_by_a_new_device(Lie::Pages).as_deref(), Some("song"));
}

/// The same under the name the honest device's own copy goes by: it takes that
/// for its copy only once the box gives it back whole
#[test]
fn a_settled_checkpoint_that_says_nothing_under_ones_own_name() {
    assert_eq!(read_by_a_new_device(Lie::Own).as_deref(), Some("song"));
}

/// The name of a later checkpoint alone, with nothing under it, keeps no true
/// one off the box
#[test]
fn a_later_checkpoint_by_name_alone() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut bad) = (open(&d.path().join("a"), 11), open(&d.path().join("bad"), 12));
    add(&mut a, "song");
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut bad, &boxes, days(1));
    }
    // one has settled before, so that the next is offered at all
    a.checkpoint(&boxes).unwrap();
    for _ in 0..3 {
        sync(&mut bad, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    let first = a.store().unwrap().replica.settled().expect("nothing settled").id();
    let (theirs, log) = (keys(12), bad.store().unwrap().log());
    let name = theirs.settled_name(1_000_000, &log);
    place.put(&name, &theirs.seal_as(&name, b"nothing").unwrap()).unwrap();
    add(&mut a, "another");
    a.checkpoint(&boxes).unwrap();
    for _ in 0..3 {
        sync(&mut bad, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    let total: u64 = a.store().unwrap().replica.settled().expect("nothing settled").frontier.values().map(|h| h.count).sum();
    assert_ne!(a.store().unwrap().replica.settled().unwrap().id(), first);
    let mine = theirs.settled_name(total, &a.store().unwrap().log());
    assert!(place.exists(&mine).unwrap(), "the settled checkpoint is on no box");
}

#[derive(Clone, Copy, PartialEq)]
enum Lie {
    None,
    Settled,
    /// under the honest device's own name
    Own,
    Pages,
}

fn read_by_a_new_device(lie: Lie) -> Option<String> {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut bad) = (open(&d.path().join("a"), 11), open(&d.path().join("bad"), 12));
    let song = add(&mut a, "song");
    if lie == Lie::Pages {
        // enough for the list to have pages of its own
        for i in 0..1500 {
            add(&mut a, &format!("song number {i} with a longer name"));
        }
    }
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut bad, &boxes, days(1));
    }
    let _ = a.checkpoint(&boxes);
    // it knows what the settled one will count as soon as one is offered
    let total: u64 = {
        let store = a.store().unwrap();
        let (mut most, own) = (0, store.log());
        store.replica.applied().iter().for_each(|(log, h)| most += h.count - u64::from(*log == own));
        most
    };
    let (keys, log) = (keys(12), bad.store().unwrap().log());
    let name = keys.settled_name(total, &log);
    if lie == Lie::Settled {
        place.put(&name, &keys.seal_as(&name, b"nothing").unwrap()).unwrap();
    }
    if lie == Lie::Own {
        for log in [log, a.store().unwrap().log()] {
            let name = keys.settled_name(total, &log);
            place.put(&name, &keys.seal_as(&name, b"nothing").unwrap()).unwrap();
        }
    }
    if lie == Lie::Pages {
        let mut store = a.store().unwrap();
        let cp = store.replica.make_checkpoint().unwrap();
        let pages = store.replica.page_names(&cp).unwrap();
        assert!(!pages.is_empty());
        for page in pages {
            let name = keys.page_name(&page);
            assert!(!place.exists(&name).unwrap());
            place.put(&name, &keys.seal_as(&name, b"nothing").unwrap()).unwrap();
        }
    }
    for _ in 0..3 {
        sync(&mut bad, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    let settled = a.store().unwrap().replica.settled().map(|c| c.frontier.values().map(|h| h.count).sum::<u64>());
    assert_eq!(settled, Some(total), "the history does not say what it should");
    let mut new = open(&d.path().join("new"), 13);
    for _ in 0..3 {
        let _ = new.syncer().unwrap().sync_at(&boxes, days(1));
        sync(&mut a, &boxes, days(1));
        let _ = a.checkpoint(&boxes);
    }
    new.refresh().unwrap();
    new.text(&T, song, A)
}

/// A member agrees to checkpoints without having looked. An honest device
/// that read that shows what it confirmed and goes on writing
#[test]
fn a_member_who_agrees_blind_takes_no_ones_changes() {
    let well = "a: before after song; b: after before later song; Ok(()) Ok(())";
    let sorted = |s: String| s.split("; ").map(|p| { let mut w: Vec<&str> = p.split(' ').collect(); w[1..].sort_unstable(); w.join(" ") }).collect::<Vec<_>>().join("; ");
    assert_eq!(sorted(after_an_agreement(false)), sorted(well.into()), "with every member honest");
    assert_eq!(sorted(after_an_agreement(true)), sorted(well.into()), "with one that agrees blind");
}

fn after_an_agreement(blind: bool) -> String {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    // what a learns of who writes, these keys know too
    let read = keys(11);
    let mut a = Db::open(&d.path().join("a"), read.clone(), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
    let (mut b, mut h) = (open(&d.path().join("b"), 12), open(&d.path().join("h"), 13));
    add(&mut a, "song");
    let gone = add(&mut a, "gone");
    a.edit(&T, |e| e.delete(gone)).unwrap();
    for _ in 0..2 {
        for db in [&mut a, &mut b, &mut h] {
            sync(db, &boxes, days(1));
        }
    }
    let keys = keys(13);
    let (log, start, head, mut num) = {
        let store = h.store().unwrap();
        let log = store.log();
        (log, store.chain().access.start(&log).to_vec(), store.replica.applied().get(&log).copied().unwrap_or_default(), store.replica.top() + 1000)
    };
    // from here it sends its batches by hand
    let (mut n, mut last) = (head.count, head.last);
    let mut agree = |to: &mut Db| {
        let (id, seen) = {
            let store = to.store().unwrap();
            let own = store.log();
            let id = store.replica.batches().filter(|x| x.0 == own).filter_map(|(l, n, s)| commonty_records::Batch::decode(&commonty_records::Seal::open(&read, &l, n, s)?)?.ack).last();
            (id, store.replica.applied().iter().filter(|(l, _)| **l != log).map(|(l, h)| (*l, h.count)).collect::<Vec<_>>())
        };
        num += 1000;
        let plain = commonty_records::Batch { log, n, num, prev: last, seen: if blind { start.clone() } else { seen }, ack: id, ops: Vec::new() }.encode();
        let sealed = commonty_records::Seal::seal(&keys, &log, n, &plain);
        place.put(&commonty_records_store::envelope::tagged(&keys.batch_name(&log, n), &sealed), &sealed).unwrap();
        (n, last) = (n + 1, commonty_records::hash(&plain));
        id.expect("nothing to agree to");
    };
    add(&mut b, "before");
    let mut settled = None;
    for _ in 0..2 {
        a.checkpoint(&boxes).unwrap();
        agree(&mut a);
        for _ in 0..2 {
            sync(&mut b, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        settled = a.store().unwrap().replica.settled().cloned();
    }
    // who has not seen what it agrees to has not agreed: nothing is forgotten
    assert_eq!(settled.is_some_and(|c| !c.floor.is_empty()), !blind);
    let put = |db: &mut Db, text: &str| {
        db.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, text);
        })
    };
    let first = put(&mut b, "after");
    for _ in 0..3 {
        sync(&mut b, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    let then = put(&mut b, "later");
    let shows = |db: &mut Db| db.list(&T, 100).into_iter().filter_map(|id| db.text(&T, id, A)).collect::<Vec<_>>().join(" ");
    format!("a: {}; b: {}; {:?} {:?}", shows(&mut a), shows(&mut b), first.map_err(|e| e.to_string()), then.map_err(|e| e.to_string()))
}

/// A member claims more of b's changes than b has sent. The network goes while
/// b reads that, b writes on, and joins its changes at the next sync
#[test]
fn a_member_who_claims_what_was_never_sent_takes_no_ones_changes() {
    let wrong: Vec<_> = (0..40).filter_map(|calls| {
        let (honest, lied) = (after_a_claim(calls, 0), after_a_claim(calls, 2));
        assert_eq!(honest, (Some("five".into()), Ok(())), "with every member honest");
        (lied != honest).then_some((calls, lied))
    }).collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}

fn after_a_claim(calls: i64, more: u64) -> (Option<String>, Result<(), String>) {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut b, mut h) = (open(&d.path().join("b"), 12), open(&d.path().join("h"), 13));
    let song = add(&mut b, "one");
    for _ in 0..2 {
        sync(&mut b, &boxes, days(1));
        sync(&mut h, &boxes, days(1));
    }
    let (log, of_b, head, sent) = {
        let (store, of_b) = (h.store().unwrap(), b.store().unwrap().log());
        let log = store.log();
        (log, of_b, store.replica.applied().get(&log).copied().unwrap_or_default(), store.replica.applied()[&of_b].count)
    };
    b.edit(&T, |e| e.put(song, A, "two")).unwrap();
    b.edit(&T, |e| e.put(song, A, "three")).unwrap();
    let plain = commonty_records::Batch { log, n: head.count, num: 1000, prev: head.last, seen: vec![(of_b, sent + more)], ack: None, ops: Vec::new() }.encode();
    let sealed = commonty_records::Seal::seal(&keys(13), &log, head.count, &plain);
    place.put(&commonty_records_store::envelope::tagged(&keys(13).batch_name(&log, head.count), &sealed), &sealed).unwrap();
    let going = Going(&place, std::sync::atomic::AtomicI64::new(calls));
    let _ = b.syncer().unwrap().sync_at(&[&going], days(1));
    b.edit(&T, |e| e.put(song, A, "four")).unwrap();
    for _ in 0..3 {
        let _ = b.syncer().unwrap().sync_at(&boxes, days(1));
    }
    let again = b.edit(&T, |e| e.put(song, A, "five")).map_err(|e| e.to_string());
    b.refresh().unwrap();
    (b.text(&T, song, A), again)
}

/// A checkpoint made before anything is written, and a device that joins
/// later: what is written can still settle
#[test]
fn a_checkpoint_of_nothing_stops_no_later_one() {
    assert!(settles(false), "without it");
    assert!(settles(true), "after a checkpoint of nothing");
}

fn settles(of_nothing: bool) -> bool {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
    sync(&mut a, &boxes, days(1));
    sync(&mut b, &boxes, days(1));
    if of_nothing {
        a.checkpoint(&boxes).unwrap();
    }
    sync(&mut b, &boxes, days(1));
    sync(&mut a, &boxes, days(1));
    let mut c = open(&d.path().join("c"), 13);
    for round in 0..4 {
        for db in [&mut a, &mut b, &mut c] {
            add(db, &round.to_string());
            sync(db, &boxes, days(1));
        }
        a.checkpoint(&boxes).unwrap();
        for db in [&mut b, &mut c, &mut a] {
            sync(db, &boxes, days(1));
        }
    }
    [&a, &b, &c].iter().all(|db| db.store().unwrap().replica.settled().is_some_and(|c| c.frontier.values().map(|h| h.count).sum::<u64>() > 0))
}

/// The disk has no room for the journal's joined form (a small note still
/// fits), the sync goes on, and the app is opened again: every change counts,
/// once, here and on another device
#[test]
fn a_journal_that_could_not_be_joined() {
    assert_eq!(joined_with_room(true), "a: 3 plays, nothing waiting; c: 3 plays", "with room");
    assert_eq!(joined_with_room(false), "a: 3 plays, nothing waiting; c: 3 plays", "without");
}

fn joined_with_room(room: bool) -> String {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let at = d.path().join("a");
    let (mut a, mut c) = (open(&at, 11), open(&d.path().join("c"), 13));
    let song = add(&mut a, "song");
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut c, &boxes, days(1));
    }
    for _ in 0..3 {
        a.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
    }
    let log = a.store().unwrap().log();
    let next = at.join(format!("journal-{}.next", commonty_storage::stripe::hex(&log)));
    if !room {
        fs::create_dir(&next).unwrap();
    }
    let _ = a.syncer().unwrap().sync_at(&boxes, days(1));
    drop(a);
    if !room {
        fs::remove_dir(&next).unwrap();
    }
    let mut a = open(&at, 11);
    for _ in 0..3 {
        sync(&mut a, &boxes, days(1));
        sync(&mut c, &boxes, days(1));
    }
    let waiting = if a.unsent().is_empty() { "nothing waiting".to_string() } else { format!("{} waiting for the person", a.unsent().len()) };
    format!("a: {} plays, {waiting}; c: {} plays", a.total(&T, song, PLAYS), c.total(&T, song, PLAYS))
}

/// Something deleted is put back on one device while another cleans up: it is
/// back whole, on both
#[test]
fn what_is_put_back_is_whole() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
    let note = add(&mut a, "a long note");
    let all = |a: &mut Db, b: &mut Db| {
        for _ in 0..2 {
            sync(b, &boxes, days(1));
            sync(a, &boxes, days(1));
        }
    };
    all(&mut a, &mut b);
    a.edit(&T, |e| e.delete(note)).unwrap();
    a.checkpoint(&boxes).unwrap();
    all(&mut a, &mut b);
    // on b, not yet sent
    b.edit(&T, |e| e.restore(note)).unwrap();
    assert_eq!(b.text(&T, note, A).as_deref(), Some("a long note"));
    a.checkpoint(&boxes).unwrap();
    all(&mut a, &mut b);
    assert_eq!((a.text(&T, note, A).as_deref(), b.text(&T, note, A).as_deref()), (Some("a long note"), Some("a long note")));
}

/// A batch reaches one of two boxes and its answer does not come back,
/// whichever call that is. That box is away; more is counted, joined and sent
/// to the other. Nothing goes up under a number that may have been taken: one
/// log, and each play once
#[test]
fn what_may_have_been_sent_is_never_joined() {
    for calls in 0..60 {
        let d = tempfile::TempDir::new().unwrap();
        let (x, y) = (Once(DirStore::create_local(&d.path().join("x")).unwrap()), Once(DirStore::create_local(&d.path().join("y")).unwrap()));
        let boxes: [&dyn PieceStore; 2] = [&x, &y];
        let (mut a, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("c"), 13));
        let song = add(&mut a, "song");
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
            sync(&mut c, &boxes, days(1));
        }
        let log = a.store().unwrap().log();
        let going = |calls| Going(&y, std::sync::atomic::AtomicI64::new(calls));
        a.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        // the first box is away too, or it would have it by now
        let gone = Going(&x, std::sync::atomic::AtomicI64::new(0));
        let done = a.syncer().unwrap().sync_at(&[&gone, &going(calls)], days(1)).is_ok();
        // opened again: only what was noted is known
        drop(a);
        let mut a = open(&d.path().join("a"), 11);
        a.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        let _ = a.syncer().unwrap().sync_at(&[&x, &going(0)], days(1));
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
            sync(&mut c, &boxes, days(1));
        }
        assert_eq!((a.total(&T, song, PLAYS), c.total(&T, song, PLAYS)), (2, 2), "the network gone after {calls} calls");
        assert_eq!(a.store().unwrap().log(), log, "gone after {calls} calls: two batches under one number");
        if done {
            return;
        }
    }
}

/// Every file on the box whose name says it is a batch
fn batches_on(box_: &Path) -> usize {
    let mut found = 0;
    for f in fs::read_dir(box_).unwrap().map(|f| f.unwrap()) {
        found += match f.path().is_dir() {
            true => batches_on(&f.path()),
            false => usize::from(f.path().parent().and_then(|p| p.parent()).is_some_and(|p| p.ends_with("l"))),
        };
    }
    found
}

/// Batches leave the box only once another of the account's devices has agreed
/// to what is under the checkpoint
#[test]
fn batches_stay_until_another_device_has_agreed() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut a = open(&d.path().join("a"), 11);
    for i in 0..5 {
        add(&mut a, &i.to_string());
        sync(&mut a, &boxes, days(1));
    }
    let had = batches_on(&d.path().join("box"));
    assert!(had >= 5, "{had}");
    // b has joined, and has never agreed to anything
    let mut b = open(&d.path().join("b"), 12);
    sync(&mut b, &boxes, days(1));
    a.store().unwrap().replica.make_checkpoint().unwrap();
    a.store().unwrap().write(Vec::new(), 0).unwrap();
    assert!(a.store().unwrap().replica.settled().is_some(), "a, alone as far as it knows, settles");
    sync(&mut a, &boxes, days(1));
    assert!(batches_on(&d.path().join("box")) >= had, "let go of with one device holding them");
}

/// A device that cannot take the box's settled checkpoint begins no history of
/// its own beside it
#[test]
fn no_checkpoint_beside_one_that_does_not_open() {
    let d = tempfile::TempDir::new().unwrap();
    let there = d.path().join("box");
    let place = Once(DirStore::create_local(&there).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
    for i in 0..300 {
        add(&mut a, &format!("{i} {}", "x".repeat(200)));
    }
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
    }
    a.checkpoint(&boxes).unwrap();
    for _ in 0..2 {
        sync(&mut b, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    assert!(a.store().unwrap().replica.settled().is_some());
    // its pages are lost there
    let pages = there.join(keys(11).page_dir());
    let lost = fs::read_dir(&pages).map_or(0, |d| d.filter(|f| fs::remove_file(f.as_ref().unwrap().path()).is_ok()).count());
    assert!(lost > 0, "no pages in {pages:?}");
    let mut c = open(&d.path().join("c"), 13);
    let _ = c.syncer().unwrap().sync_at(&boxes, days(1));
    assert!(c.store().unwrap().replica.settled().is_none());
    add(&mut c, "new");
    c.syncer().unwrap().checkpoint(&boxes).unwrap();
    let store = c.store().unwrap();
    let own = there.join(format!("{}cp/{}-none", keys(11).dir(), store.chain().access.version));
    assert!(!own.exists(), "it offers one without what is under the other");
}

/// A device recovers and closes its old log while the box holds a batch of it
/// that does not read: what the others have of that log goes on counting
#[test]
fn an_old_log_is_not_closed_below_what_the_box_has() {
    let d = tempfile::TempDir::new().unwrap();
    let there = d.path().join("box");
    let place = Once(DirStore::create_local(&there).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let at = d.path().join("a");
    let (mut a, mut c) = (open(&at, 11), open(&d.path().join("c"), 13));
    let before = d.path().join("before");
    add(&mut a, "zero");
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut c, &boxes, days(1));
    }
    copy(&at, &before);
    for text in ["one", "two", "three"] {
        add(&mut a, text);
        sync(&mut a, &boxes, days(1));
    }
    sync(&mut c, &boxes, days(1));
    let all = |db: &Db| {
        let mut all: Vec<_> = db.list(&T, 100).into_iter().filter_map(|id| db.text(&T, id, A)).collect();
        all.sort();
        all.join(" ")
    };
    assert_eq!(all(&c), "one three two zero");
    // an old copy of a's folder, its journal damaged, and one batch bad on the box
    let log = a.store().unwrap().log();
    drop(a);
    copy(&before, &at);
    damage(&at);
    let mut names: Vec<_> = fs::read_dir(there.join(keys(11).log_dir(&log))).unwrap().map(|f| f.unwrap().path()).collect();
    names.sort();
    let bad = &names[names.len() - 2];
    let mut bytes = fs::read(bad).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    fs::write(bad, bytes).unwrap();
    let (a, _) = Db::recover(&at, keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
    for _ in 0..2 {
        let _ = a.syncer().unwrap().sync_at(&boxes, days(1));
        let _ = c.syncer().unwrap().sync_at(&boxes, days(1));
    }
    c.refresh().unwrap();
    assert_eq!(all(&c), "one three two zero");
}

/// A new device has written before it first reaches the two boxes, and the
/// network to the first is poor: one call of its first sync is not answered,
/// and one of the next. Whichever they are, what it wrote stays shown and it
/// goes on writing
#[test]
fn two_calls_are_lost_while_a_device_joins() {
    let mut wrong = Vec::new();
    for (first, second) in (0..24).flat_map(|i| (0..24).map(move |j| (i, j))) {
        let d = tempfile::TempDir::new().unwrap();
        let (x, y) = (Once(DirStore::create_local(&d.path().join("x")).unwrap()), Once(DirStore::create_local(&d.path().join("y")).unwrap()));
        let boxes: [&dyn PieceStore; 2] = [&x, &y];
        let mut a = open(&d.path().join("a"), 11);
        add(&mut a, "there before");
        sync(&mut a, &boxes, days(1));
        let mut c = open(&d.path().join("c"), 13);
        let mine = add(&mut c, "mine");
        let mut shown = Vec::new();
        for calls in [first, second] {
            let poor = Going(&x, std::sync::atomic::AtomicI64::new(calls + BACK));
            let _ = c.syncer().unwrap().sync_at(&[&poor, &y], days(1));
            c.refresh().unwrap();
            shown.push(c.text(&T, mine, A).is_some());
        }
        let wrote = c.edit(&T, |e| e.put(mine, A, "changed")).map_err(|e| e.to_string());
        for _ in 0..2 {
            sync(&mut c, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        let after = (c.text(&T, mine, A), a.text(&T, mine, A));
        let whole = Some(if wrote.is_ok() { "changed" } else { "mine" });
        if shown != [true, true] || wrote.is_err() || (after.0.as_deref(), after.1.as_deref()) != (whole, whole) {
            wrong.push(format!("calls {first} and {second}: shown after each {shown:?}, a change {wrote:?}; after two whole syncs {after:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} pairs\n{}", wrong.len(), wrong.join("\n"));
}

/// The box is put back from a copy made before the last device joined, and
/// another joins before that one comes by again: all still read each other
#[test]
fn a_box_put_back_from_an_older_copy() {
    let d = tempfile::TempDir::new().unwrap();
    let there = d.path().join("box");
    let place = Once(DirStore::create_local(&there).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&d.path().join("c"), 13));
    add(&mut a, "a");
    sync(&mut a, &boxes, days(1));
    let older = d.path().join("older");
    copy_dir(&there, &older);
    sync(&mut b, &boxes, days(1));
    add(&mut b, "b");
    sync(&mut b, &boxes, days(1));
    fs::remove_dir_all(there.join("records")).unwrap();
    copy_dir(&older.join("records"), &there.join("records"));
    add(&mut c, "c");
    sync(&mut c, &boxes, days(1));
    let mut said = Vec::new();
    for (who, db) in [("a", 0), ("b", 1), ("c", 2)].into_iter().cycle().take(12) {
        let db = [&mut a, &mut b, &mut c].into_iter().nth(db).unwrap();
        if let Err(e) = db.syncer().unwrap().sync_at(&boxes, days(1)) {
            said.push(format!("{who}: {e}"));
        }
        db.refresh().unwrap();
    }
    let shows = |db: &Db| {
        let mut all: Vec<String> = db.list(&T, 10).into_iter().filter_map(|id| db.text(&T, id, A)).collect();
        all.sort();
        all.join(" ")
    };
    assert_eq!([shows(&a), shows(&b), shows(&c)], ["a b c", "a b c", "a b c"], "errors told: {said:?}");
}

/// A stray file lies beside a batch on the box, which no device wrote: under
/// the batch's name and one character more. A play counted once stays one
#[test]
fn a_stray_file_on_the_box_counts_nothing_twice() {
    let mut said = Vec::new();
    for stray in [false, true] {
        let d = tempfile::TempDir::new().unwrap();
        let there = d.path().join("box");
        let place = Once(DirStore::create_local(&there).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (mut a, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("c"), 13));
        let song = add(&mut a, "song");
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
            sync(&mut c, &boxes, days(1));
        }
        a.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        sync(&mut a, &boxes, days(1));
        let log = a.store().unwrap().log();
        if stray {
            let mut batches: Vec<_> = fs::read_dir(there.join(keys(11).log_dir(&log))).unwrap().map(|f| f.unwrap().path()).collect();
            batches.sort();
            let last = batches.last().unwrap();
            fs::write(format!("{}0", last.display()), b"stray").unwrap();
        }
        for _ in 0..3 {
            sync(&mut a, &boxes, days(1));
            sync(&mut c, &boxes, days(1));
        }
        said.push((stray, a.total(&T, song, PLAYS), c.total(&T, song, PLAYS), a.store().unwrap().log() == log));
    }
    // whether the file is there, what each counts, whether a kept its log
    assert_eq!(said, [(false, 1, 1, true), (true, 1, 1, true)]);
}

/// Byte `at` of `file` in a folder goes bad; false past its end
fn bad_byte(dir: &Path, file: &str, at: usize) -> bool {
    let mut bytes = fs::read(dir.join(file)).unwrap();
    let there = bytes.get_mut(at).map(|b| *b ^= 1).is_some();
    fs::write(dir.join(file), bytes).unwrap();
    there
}

/// One byte of the read copy goes bad, a file that can be made again from the
/// store at any time: wherever it is, every note is still shown
#[test]
fn a_bad_byte_in_the_read_copy() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (whole, at) = (d.path().join("whole"), d.path().join("a"));
    let mut a = open(&whole, 11);
    for i in 0..60 {
        add(&mut a, &format!("{i} {}", "x".repeat(1000)));
    }
    sync(&mut a, &boxes, days(1));
    drop(a);
    drop(open(&whole, 11));
    let size = fs::metadata(whole.join("view")).unwrap().len() as usize;
    let shown = |db: &Db| db.list(&T, 1000).into_iter().filter(|id| db.text(&T, *id, A).is_some()).count();
    let places: Vec<usize> = (0..size).step_by(size / 40).collect();
    let mut said = Vec::new();
    // whether the app looks at its notes before it first refreshes, or after
    for looks_first in [true, false] {
        // after each step, at how many places of the byte a note is not shown,
        // and how many notes at the most
        let steps = ["opened", "refreshed", "refreshed again", "synced", "opened again"];
        let mut lacking = [(0, 0); 5];
        for byte in &places {
            copy(&whole, &at);
            assert!(bad_byte(&at, "view", *byte));
            let mut a = open(&at, 11);
            let mut now = |step: usize, shown: usize| lacking[step] = (lacking[step].0 + usize::from(shown < 60), lacking[step].1.max(60 - shown));
            if looks_first {
                now(0, shown(&a));
            }
            a.refresh().unwrap();
            now(1, shown(&a));
            a.refresh().unwrap();
            now(2, shown(&a));
            sync(&mut a, &boxes, days(1));
            now(3, shown(&a));
            drop(a);
            now(4, shown(&open(&at, 11)));
        }
        said.extend(steps.into_iter().zip(lacking).filter(|(_, l)| l.0 > 0).map(|(step, l)| (looks_first, step, l)));
    }
    assert!(said.is_empty(), "of {} places: whether it looks first, when, (at how many a note is not shown, how many notes at most): {said:?}", places.len());
}

/// One byte goes bad in a file that recovery does without when it is not there
/// at all: it does without a bad one too
#[test]
fn a_bad_byte_where_no_file_is_recovered_from() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (whole, at) = (d.path().join("whole"), d.path().join("a"));
    let mut a = open(&whole, 11);
    add(&mut a, "sent");
    sync(&mut a, &boxes, days(1));
    let mut b = open(&d.path().join("b"), 12);
    sync(&mut b, &boxes, days(1));
    sync(&mut a, &boxes, days(1));
    a.checkpoint(&boxes).unwrap();
    for _ in 0..2 {
        sync(&mut b, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    assert!(a.store().unwrap().replica.settled().is_some());
    add(&mut a, "not sent");
    drop(a);
    let comes_back = |at: &Path| {
        if let Ok(db) = Db::open(at, keys(11), Box::new(|_| Standing::Now), Indexes::default()) {
            // it shows its read copy before the store itself has opened
            if db.store().is_ok() {
                return Ok(db.list(&T, 10).len());
            }
        }
        Db::recover(at, keys(11), Box::new(|_| Standing::Now), Indexes::default()).map(|x| x.0.list(&T, 10).len()).map_err(|e| e.to_string())
    };
    let mut said = Vec::new();
    for file in ["state", "access"] {
        copy(&whole, &at);
        fs::remove_file(at.join(file)).unwrap();
        assert_eq!(comes_back(&at), Ok(2), "without {file}");
        let mut came = std::collections::BTreeMap::new();
        for byte in 0.. {
            copy(&whole, &at);
            if !bad_byte(&at, file, byte) {
                break;
            }
            *came.entry(comes_back(&at)).or_insert(0) += 1;
        }
        said.extend(came.into_iter().filter(|(how, _)| *how != Ok(2)).map(|(how, bytes)| (file, how, bytes)));
    }
    assert!(said.is_empty(), "file, what comes of it, at how many of its bytes: {said:#?}");
}

/// A batch of a format this version does not know, next in `db`'s own log, as
/// a newer app of the same device writes it
fn newer_batch(db: &Db, who: u8, place: &dyn PieceStore, past: u64) {
    use commonty_records::Seal;
    let store = db.store().unwrap();
    let (log, k) = (store.log(), keys(who));
    let n = store.replica.applied().get(&log).map_or(0, |h| h.count) + past;
    let mut plain = b"CRB9".to_vec();
    plain.extend([7; 60]);
    let sealed = k.seal(&log, n, &plain);
    place.put(&commonty_records_store::envelope::tagged(&k.batch_name(&log, n), &sealed), &sealed).unwrap();
}

/// One device has a newer app, whose batches the others do not read yet. It
/// writes every month: no one takes it for silent and closes its log
#[test]
fn a_newer_app_is_not_silent() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut n) = (open(&d.path().join("a"), 11), open(&d.path().join("n"), 12));
    let note = add(&mut n, "from before");
    for _ in 0..2 {
        sync(&mut n, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    let log = n.store().unwrap().log();
    for month in 0..9 {
        newer_batch(&n, 12, &place, month);
        add(&mut a, &format!("month {month}"));
        sync(&mut a, &boxes, days(30 * month + 2));
        assert_eq!(a.text(&T, note, A).as_deref(), Some("from before"));
        let cut = a.store().unwrap().chain().access.cut(&log).map(|c| c.0);
        assert_eq!(cut, None, "month {month}: closed after so many batches of its log");
    }
}

/// As `open`, by a device that holds the keys up to generation `most`
fn open_with_keys(dir: &Path, who: u8, most: u64) -> Db {
    let mut ring = Ring::default();
    for g in 0..=most {
        ring.gens.insert(g, GenKeys::from_secret([5; 32], &[6 + g as u8; 32]));
    }
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    Db::open(dir, keys, Box::new(|_| Standing::Now), Indexes::default()).unwrap()
}

/// The keys change and one device learns of it only after so many months, in
/// which the other wrote every month. All of it is shown in the end
#[test]
fn a_device_that_learns_of_new_keys_late() {
    let mut said = Vec::new();
    for months in [1, 5, 9] {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (mut a, mut n) = (open_with_keys(&d.path().join("a"), 11, 0), open_with_keys(&d.path().join("n"), 12, 0));
        for _ in 0..2 {
            sync(&mut n, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        drop(n);
        let mut n = open_with_keys(&d.path().join("n"), 12, 1);
        let log = n.store().unwrap().log();
        for month in 0..months {
            add(&mut n, &format!("n {month}"));
            let n_said = n.syncer().unwrap().sync_at(&boxes, days(30 * month + 2));
            add(&mut a, &format!("a {month}"));
            let a_said = a.syncer().unwrap().sync_at(&boxes, days(30 * month + 2));
            for (who, one) in [("n", n_said), ("a", a_said)] {
                if let Err(e) = one {
                    said.push(format!("{months} months: in month {month} {who} says {e}"));
                }
            }
        }
        drop(a);
        let mut a = open_with_keys(&d.path().join("a"), 11, 1);
        for round in 0..4 {
            for (who, db) in [("n", &mut n), ("a", &mut a)] {
                if let Err(e) = db.syncer().unwrap().sync_at(&boxes, days(30 * months + 3)) {
                    said.push(format!("{months} months: with all keys, sync {round} of {who} says {e}"));
                }
                db.refresh().unwrap();
            }
        }
        // it was never silent: what it wrote was there, signed, and only its key
        // was lacking
        assert_eq!(n.store().unwrap().log(), log, "{months} months: closed as silent");
        let shown = (a.list(&T, 1000).len() as u64, n.list(&T, 1000).len() as u64);
        if shown != (2 * months, 2 * months) {
            said.push(format!("{months} months: {} notes written, shown at last {shown:?}", 2 * months));
        }
    }
    assert!(said.is_empty(), "{said:#?}");
}

/// One batch goes bad on the only box. Its writer has it whole and syncs every
/// day: the other device gets it, and all that was written after it
#[test]
fn a_batch_that_went_bad_on_the_box() {
    let mut said = Vec::new();
    for lost in [true, false] {
        let d = tempfile::TempDir::new().unwrap();
        let at = d.path().join("box");
        let place = Once(DirStore::create_local(&at).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
        for _ in 0..2 {
            sync(&mut b, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        let dir = keys(12).log_dir(&b.store().unwrap().log());
        let before = place.list(&dir).unwrap();
        add(&mut b, "goes bad");
        sync(&mut b, &boxes, days(2));
        let name = place.list(&dir).unwrap().into_iter().find(|n| !before.contains(n)).unwrap();
        let mut bytes = place.get(&name).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        place.delete(&name).unwrap();
        if !lost {
            place.put(&name, &bytes).unwrap();
        }
        let mut shown = Vec::new();
        for day in [3, 4, 5, 30, 100, 170, 200, 201, 202, 203] {
            add(&mut b, &format!("day {day}"));
            sync(&mut b, &boxes, days(day));
            sync(&mut a, &boxes, days(day));
            shown.push((day, b.list(&T, 1000).len(), a.list(&T, 1000).len()));
        }
        if shown.iter().any(|(_, b, a)| a != b) {
            said.push(format!("{}: (day, notes on its writer, on the other) {shown:?}", if lost { "gone" } else { "bad" }));
        }
    }
    assert!(said.is_empty(), "{said:#?}");
}

/// A newer app put an entry of its own into the journal, and the older one is
/// back: it neither opens nor recovers, and all is left for the newer one
#[test]
fn a_journal_with_an_entry_of_a_newer_app() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let dir = d.path().join("a");
    let mut a = open(&dir, 11);
    add(&mut a, "sent");
    sync(&mut a, &boxes, days(1));
    add(&mut a, "not sent");
    let journal = dir.join(format!("{}.journal", commonty_storage::stripe::hex(&a.store().unwrap().log())));
    drop(a);
    let journal = if journal.exists() { journal } else { fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).find(|p| p.to_string_lossy().contains("journal")).unwrap() };
    let mut bytes = fs::read(&journal).unwrap();
    bytes.extend(commonty_records::disk::frame(9, b"of a newer app"));
    fs::write(&journal, &bytes).unwrap();
    let opened = Db::open(&dir, keys(11), Box::new(|_| Standing::Now), Indexes::default()).and_then(|db| db.store().map(drop));
    assert!(opened.is_err());
    assert_eq!(fs::read(&journal).unwrap(), bytes, "opening changed it");
    // recovering refuses too, and leaves it as it is for the newer app
    let recovered = Db::recover(&dir, keys(11), Box::new(|_| Standing::Now), Indexes::default()).map(drop);
    assert!(recovered.is_err());
    assert_eq!(fs::read(&journal).unwrap(), bytes, "recovering changed it");
}

/// Who may write changed in a way this version does not know: it goes on
/// showing and keeping what is written on it, and an older one that has
/// changes not sent when a newer app takes the table over keeps those too
#[test]
fn an_older_app_keeps_what_it_has() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut n) = (open(&d.path().join("a"), 11), open(&d.path().join("n"), 12));
    for _ in 0..2 {
        sync(&mut n, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    add(&mut a, "not sent");
    let newer = Table::new("notes", 2);
    n.edit(&newer, |e| {
        let id = e.new_record();
        e.put(id, A, "of the newer app");
    })
    .unwrap();
    for _ in 0..2 {
        sync(&mut n, &boxes, days(2));
        sync(&mut a, &boxes, days(2));
    }
    assert_eq!((a.list(&T, 10).len(), n.list(&newer, 10).len()), (2, 2));
    assert!(!a.writable(&T));
    // now the link
    let number = n.store().unwrap().chain().length;
    let head = n.store().unwrap().chain().head;
    let k = keys(12);
    let mut w = commonty_records::codec::Writer::default();
    w.raw(b"CRA2");
    w.varint(number);
    w.raw(&head);
    // must be understood, of a kind not known here
    w.u8(1);
    w.varint(9);
    w.bytes(b"");
    let name = k.link_name(number);
    place.put(&name, &k.seal_as(&name, &w.0).unwrap()).unwrap();
    let other = Table::new("others", 1);
    for day in 3..6 {
        a.edit(&other, |e| {
            let id = e.new_record();
            e.put(id, A, "x");
        })
        .unwrap();
        assert!(a.syncer().unwrap().sync_at(&boxes, days(day)).is_err());
        a.refresh().unwrap();
        drop(a);
        a = open(&d.path().join("a"), 11);
        assert_eq!((a.list(&T, 10).len(), a.list(&other, 10).len() as u64), (2, day - 2));
    }
}

/// The batches have gone, and then one file of the checkpoint that stands for
/// them goes bad on the only box: each kind in turn. The devices that hold
/// it all go on syncing for a week, and a new one reads everything
#[test]
fn a_checkpoint_that_went_bad_on_the_box() {
    let mut said = Vec::new();
    for bad in ["nothing", "a page", "the head", "a page is gone", "the head is gone"] {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
        // enough for the list to have pages of its own
        for i in 0..1500 {
            add(&mut a, &format!("note number {i} with a longer name"));
        }
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
            sync(&mut b, &boxes, days(1));
        }
        a.checkpoint(&boxes).unwrap();
        for _ in 0..3 {
            sync(&mut b, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        let (pages, heads, left) = {
            let k = keys(11);
            let log = a.store().unwrap().log();
            let heads: Vec<String> = place.list(&format!("{}settled/", k.dir())).unwrap();
            (place.list(&k.page_dir()).unwrap(), heads, place.list(&k.log_dir(&log)).unwrap().len())
        };
        assert!(!pages.is_empty() && !heads.is_empty() && left < 5, "{} pages, {} heads, {left} batches", pages.len(), heads.len());
        let hit: Vec<String> = match bad {
            "nothing" => Vec::new(),
            "a page" | "a page is gone" => pages[..1].to_vec(),
            _ => heads[..1].to_vec(),
        };
        for name in hit {
            let mut bytes = place.get(&name).unwrap();
            place.delete(&name).unwrap();
            if !bad.contains("gone") {
                *bytes.last_mut().unwrap() ^= 1;
                place.put(&name, &bytes).unwrap();
            }
        }
        for day in 3..10 {
            sync(&mut a, &boxes, days(day));
            sync(&mut b, &boxes, days(day));
        }
        let mut new = open(&d.path().join("new"), 13);
        let mut errors = Vec::new();
        for _ in 0..3 {
            errors.extend(new.syncer().unwrap().sync_at(&boxes, days(10)).err().map(|e| e.to_string()));
            sync(&mut a, &boxes, days(10));
            sync(&mut b, &boxes, days(10));
        }
        new.refresh().unwrap();
        let shown = new.list(&T, 5000).len();
        if shown != 1500 {
            said.push(format!("{bad}: a new device shows {shown} of 1500, told {errors:?}"));
        }
    }
    assert!(said.is_empty(), "{said:#?}");
}

/// Between a place and the same with zeros after it there is nothing: asking
/// ends all the same
#[test]
fn a_place_between_two_that_differ_in_zeros() {
    for (after, before) in [(&b"\x05"[..], &b"\x05\0"[..]), (b"", b"\0\0"), (b"\x05\x80", b"\x05\x80\0\0")] {
        let (send, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(position(after, before)));
        let place = done.recv_timeout(Duration::from_millis(100)).expect("never ends, taking memory all the while");
        assert!(place[..] > *after, "{place:?} between {after:?} and {before:?}");
    }
}

/// A device's folder is put back from a copy older than its first write, a
/// checkpoint having settled over that write meanwhile. What it then writes
/// before it next syncs is shown, or put to the person: never just gone
#[test]
fn written_on_a_folder_put_back_before_it_synced() {
    let mut said = Vec::new();
    for settles in [false, true] {
        for same in [false, true] {
            let d = tempfile::TempDir::new().unwrap();
            let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
            let boxes: [&dyn PieceStore; 1] = [&place];
            let (home, old) = (d.path().join("a"), d.path().join("old"));
            let mut b = open(&d.path().join("b"), 12);
            drop(open(&home, 11));
            copy(&home, &old);
            let mut a = open(&home, 11);
            add(&mut a, "first");
            for _ in 0..2 {
                sync(&mut a, &boxes, days(1));
                sync(&mut b, &boxes, days(1));
            }
            if settles {
                b.checkpoint(&boxes).unwrap();
                for _ in 0..2 {
                    sync(&mut a, &boxes, days(1));
                    sync(&mut b, &boxes, days(1));
                }
                assert!(b.store().unwrap().replica.settled().is_some());
            }
            drop(a);
            copy(&old, &home);
            let mut a = open(&home, 11);
            // one change, or as many as there were
            let own = b.store().unwrap().replica.applied().get(&a.store().unwrap().log()).map_or(0, |h| h.count);
            let wrote = if same { own } else { 1 };
            for i in 0..wrote {
                add(&mut a, &format!("second {i}"));
            }
            for _ in 0..3 {
                sync(&mut a, &boxes, days(2));
                sync(&mut b, &boxes, days(2));
            }
            let shown = |db: &Db| db.list(&T, 100).into_iter().filter(|id| db.text(&T, *id, A).is_some_and(|t| t.starts_with("second"))).count() as u64;
            let (on_a, on_b, waits) = (shown(&a), shown(&b), a.store().unwrap().unsent().iter().filter(|u| u.field == "a").count() as u64);
            if on_a != on_b || on_a + waits != wrote {
                said.push(format!("settled {settles}: {wrote} written, {on_a} shown there, {on_b} elsewhere, {waits} put to the person"));
            }
        }
    }
    assert!(said.is_empty(), "{said:#?}");
}

/// Three counts reach the box and the last answer is lost; then the middle one
/// goes bad in the journal. The last is not counted a second time under the new
/// log: whether it arrived is not known, so it is counted once or asked about
#[test]
fn a_count_after_one_gone_bad_is_not_counted_twice() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let deaf = Unanswered(Once(DirStore::create_local(&d.path().join("box")).unwrap()));
    let boxes: [&dyn PieceStore; 1] = [&place];
    let at = d.path().join("a");
    let mut a = open(&at, 11);
    let song = add(&mut a, "song");
    a.checkpoint(&boxes).unwrap();
    sync(&mut a, &boxes, days(1));
    for by in [1, 2, 4] {
        a.edit(&T, |e| e.count(song, PLAYS, by)).unwrap();
        assert!(a.syncer().unwrap().sync_at(&[&deaf], days(1)).is_err());
    }
    let (log, middle) = {
        let store = a.store().unwrap();
        let own: Vec<_> = store.replica.batches().filter(|b| b.0 == store.log()).map(|b| b.2.to_vec()).collect();
        assert!(own.len() >= 3, "the three went up as {}", own.len());
        (store.log(), own[own.len() - 2].clone())
    };
    drop(a);
    let journal = at.join(format!("journal-{}", log.iter().map(|b| format!("{b:02x}")).collect::<String>()));
    let mut bytes = fs::read(&journal).unwrap();
    let from = bytes.windows(middle.len()).position(|w| w == middle).unwrap();
    bytes[from + middle.len() / 2] ^= 1;
    fs::write(&journal, bytes).unwrap();
    let (mut a, _) = Db::recover(&at, keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
    for _ in 0..3 {
        sync(&mut a, &boxes, days(1));
    }
    let (total, asked) = (a.total(&T, song, PLAYS), a.unsent().len());
    assert!(total == 7 || total < 7 && asked > 0, "{total} for 7, {asked} put to the person");
}

/// A directory that takes all it is given, and whose answer to that is lost
struct Unanswered(Once);

impl PieceStore for Unanswered {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.0.put(name, bytes)?;
        Err(io::ErrorKind::ConnectionReset.into())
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

/// A listed member puts on the box a checkpoint of its own making, and the link
/// that vouches for it: it names that member alone, and claims a floor over the
/// others. They go on showing what they confirmed, and writing
#[test]
fn a_member_who_vouches_for_its_own_making() {
    use commonty_records::{checkpoint::Head, Batch, Checkpoint, Seal as _};
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b, mut h) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&d.path().join("h"), 13));
    let (song, other) = (add(&mut a, "song"), add(&mut b, "other"));
    add(&mut h, "of h");
    for _ in 0..2 {
        for db in [&mut a, &mut b, &mut h] {
            sync(db, &boxes, days(1));
        }
    }
    let shows = |db: &Db| [song, other].map(|id| db.text(&T, id, A));
    let well = [Some("song".to_string()), Some("other".to_string())];
    assert_eq!((shows(&a), shows(&b)), (well.clone(), well.clone()));
    {
        let store = h.store().unwrap();
        let (log, keys) = (store.log(), keys(13));
        let head = store.replica.applied()[&log];
        let floor = store.replica.applied().keys().filter(|l| **l != log).map(|l| (*l, 1_000_000)).collect();
        let cp = Checkpoint { access: 0, after: None, frontier: [(log, Head { ..head })].into(), floor, root: Vec::new() };
        let plain = Batch { log, n: head.count, num: store.replica.top() + 1, prev: head.last, seen: Vec::new(), ack: Some(cp.id()), ops: Vec::new() }.encode();
        let mut w = Writer::default();
        w.varint(1);
        w.raw(&log);
        w.varint(head.count);
        w.bytes(&keys.seal(&log, head.count, &plain));
        w.raw(&cp.manifest());
        let name = keys.settled_name(head.count, &log);
        place.put(&name, &keys.seal_as(&name, &w.0).unwrap()).unwrap();
        let link = store.chain().next(commonty_records_store::chain::Change::Vouch { id: cp.id(), writers: vec![log] });
        let name = keys.link_name(link.number);
        place.put(&name, &keys.seal_as(&name, &link.encode()).unwrap()).unwrap();
    }
    let mut said = Vec::new();
    for _ in 0..3 {
        for db in [&mut a, &mut b] {
            said.push(db.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string()));
            let _ = db.refresh();
        }
    }
    let writes = [&mut a, &mut b].map(|db| db.edit(&T, |e| e.put(song, A, "song")).map_err(|e| e.to_string()));
    let mut new = open(&d.path().join("new"), 14);
    let _ = new.syncer().unwrap().sync_at(&boxes, days(1));
    let _ = new.refresh();
    assert_eq!((shows(&a), shows(&b), &writes), (well.clone(), well, &[Ok(()), Ok(())]), "a new device: {:?}; the syncs: {said:?}", shows(&new));
}

/// One file that is no checkpoint, in the folder for them, before the first has
/// settled: one is offered all the same, or nothing is ever cleaned up
#[test]
fn a_stray_name_before_the_first_checkpoint() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
    add(&mut a, "song");
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
    }
    let name = keys(12).settled_name(1, &[9; 16]);
    place.put(&name, b"nothing").unwrap();
    for _ in 0..4 {
        for db in [&mut a, &mut b] {
            db.checkpoint(&boxes).unwrap();
            sync(db, &boxes, days(1));
        }
    }
    assert!(a.store().unwrap().replica.settled().is_some(), "nothing settled");
}

/// The box loses one link of the list of who may write, and a device that is
/// new joins before one that knows the list syncs again: all come together
#[test]
fn a_new_device_joins_where_one_link_is_lost() {
    let mut wrong = Vec::new();
    for lost in 0..3 {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let mut devices: Vec<Db> = (0..3).map(|i| open(&d.path().join(i.to_string()), 11 + i)).collect();
        for _ in 0..2 {
            for db in &mut devices {
                sync(db, &boxes, days(1));
            }
        }
        for (i, db) in devices.iter_mut().enumerate() {
            add(db, &format!("of {i}"));
            sync(db, &boxes, days(1));
        }
        place.delete(&keys(11).link_name(lost)).unwrap();
        devices.push(open(&d.path().join("new"), 20));
        let new = devices.last_mut().unwrap();
        add(new, "of the new one");
        let _ = new.syncer().unwrap().sync_at(&boxes, days(1));
        let mut said = Vec::new();
        for _ in 0..4 {
            said = devices.iter_mut().map(|db| db.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string())).collect();
            devices.iter_mut().for_each(|db| db.refresh().unwrap());
        }
        let shown: Vec<usize> = devices.iter().map(|db| db.list(&T, 100).len()).collect();
        if shown != [4; 4] || said.iter().any(|s| s.is_err()) {
            wrong.push(format!("link {lost} lost: of 4 notes each shows {shown:?}; the last syncs {said:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Something on the box went bad, so a new device has not read all. It takes a
/// lost phone out of the store, pressed, by itself once the phone is off the
/// account, or because it was silent for long: what that phone wrote, and another device shows, stays. `late` are
/// written after the checkpoint
fn removed_unread(bad: &str, how: &str) -> Result<(), String> {
    let by_itself = how == "off the account";
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut phone) = (open(&d.path().join("a"), 11), open(&d.path().join("phone"), 12));
    for i in 0..1500 {
        add(&mut phone, &format!("note number {i} with a longer name"));
    }
    for _ in 0..2 {
        sync(&mut phone, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    a.checkpoint(&boxes).unwrap();
    for _ in 0..3 {
        sync(&mut phone, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    assert!(a.store().unwrap().replica.settled().is_some(), "nothing settled");
    let lost = phone.store().unwrap().log();
    let dir = keys(11).log_dir(&lost);
    let before = place.list(&dir).unwrap();
    for i in 0..3 {
        add(&mut phone, &format!("written since {i}"));
        sync(&mut phone, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    assert_eq!(a.list(&T, 5000).len(), 1503);
    let name = match bad {
        "nothing" => None,
        "a page" => {
            let store = a.store().unwrap();
            let cp = store.replica.settled().unwrap().clone();
            let page = store.replica.page_names(&cp).unwrap().into_iter().next().unwrap();
            Some(keys(11).page_name(&page))
        }
        // the first of those written since
        _ => {
            let mut since: Vec<String> = place.list(&dir).unwrap().into_iter().filter(|n| !before.contains(n)).collect();
            since.sort();
            Some(if bad == "the last batch" { since.swap_remove(2) } else { since.swap_remove(0) })
        }
    };
    if bad.contains("stray") {
        let like = place.list(&dir).unwrap().pop().unwrap();
        let rest = like[dir.len()..].split_once('-').unwrap().1;
        place.put(&format!("{dir}{}-{rest}", "9".repeat(18)), b"no batch at all").unwrap();
    }
    if let Some(name) = name {
        let mut bytes = place.get(&name).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        place.delete(&name).unwrap();
        if !bad.ends_with("gone") {
            place.put(&name, &bytes).unwrap();
        }
    }
    let off = SigningKey::from_bytes(&[12; 32]).verifying_key().to_bytes();
    let accepts = move |s: &[u8; 32]| if by_itself && *s == off { Standing::Before } else { Standing::Now };
    let new = Db::open(&d.path().join("new"), keys(13), Box::new(accepts), Indexes::default()).unwrap();
    let mut said = Vec::new();
    for _ in 0..2 {
        said.push(new.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string()));
    }
    if how == "silent" {
        for day in [90, 170, 190] {
            // on the last day the new device is the first to come by
            add(&mut a, "a is not silent");
            sync(&mut a, &boxes, days(day.min(170)));
            said.push(new.syncer().unwrap().sync_at(&boxes, days(day)).map_err(|e| e.to_string()));
        }
    }
    if bad.contains("stray") {
        // a puts the bad batch right, and is away then; the new one waits
        for day in [2, 3, 100, 190] {
            sync(&mut a, &boxes, days(day.min(3)));
            said.push(new.syncer().unwrap().sync_at(&boxes, days(day)).map_err(|e| e.to_string()));
        }
    }
    if how == "pressed" {
        said.push(new.store().unwrap().remove(&boxes, lost).map_err(|e| e.to_string()));
    }
    let after = if how == "silent" { 190 } else { 9 };
    for _ in 0..3 {
        sync(&mut a, &boxes, days(after));
        let _ = new.syncer().unwrap().sync_at(&boxes, days(after));
    }
    let count = |db: &Db| db.list(&T, 5000).into_iter().filter_map(|id| db.text(&T, id, A)).filter(|t| t != "a is not silent").count();
    let (shown, cut) = (count(&a), a.store().unwrap().chain().access.cut(&lost).map(|c| c.0));
    assert!(cut.is_some(), "{how}: the phone's log is still open");
    match shown {
        1503 => Ok(()),
        _ => Err(format!("{bad}, {how}: {shown} of 1503 left on the other device, the phone's log ends at {cut:?}, the new device was told {said:?}")),
    }
}

#[test]
fn a_writer_removed_by_a_device_that_has_not_read_all() {
    let bad: Vec<String> = ["nothing", "a page", "a batch", "a batch gone", "the last batch"].iter().filter_map(|bad| removed_unread(bad, "pressed").err()).collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_writer_off_the_account_cut_by_a_device_that_has_not_read_all() {
    let bad: Vec<String> = ["nothing", "a page", "a batch", "a batch gone", "the last batch"].iter().filter_map(|bad| removed_unread(bad, "off the account").err()).collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_silent_writer_cut_by_a_device_that_has_not_read_all() {
    let bad: Vec<String> = ["nothing", "a page", "a batch", "a batch gone", "the last batch"].iter().filter_map(|bad| removed_unread(bad, "silent").err()).collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A device is taken off the list by hand while its account still takes part.
/// What it had written and not sent goes from its own screen too: that is put
/// to the person, as it is where the account itself was taken off
#[test]
fn a_device_taken_off_the_list_is_told_what_no_longer_counts() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
    add(&mut a, "from a");
    add(&mut b, "from b");
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
    }
    let log = b.store().unwrap().log();
    // one that b wrote before it could know
    add(&mut b, "not sent yet");
    a.store().unwrap().remove(&boxes, log).unwrap();
    for day in 2..5 {
        sync(&mut b, &boxes, days(day));
        sync(&mut a, &boxes, days(day));
    }
    let texts = |db: &Db| {
        let mut t: Vec<_> = db.list(&T, 50).into_iter().filter_map(|id| db.text(&T, id, A)).collect();
        t.sort();
        t
    };
    assert!(!b.unsent().is_empty() || texts(&b).contains(&"not sent yet".to_string()), "it shows {:?}, and nothing is put to the person", texts(&b));
}

/// A member who has left holds back one of its batches and puts the next on the
/// box, and sends each such one only with the next two. Nothing it writes
/// after the others heard that it left counts for them
#[test]
fn one_who_left_and_keeps_a_hole_open_writes_no_more() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let left = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let of_c = SigningKey::from_bytes(&[13; 32]).verifying_key().to_bytes();
    let member = |name: &str, who: u8| {
        let left = left.clone();
        let accepts = move |s: &[u8; 32]| if *s == of_c && left.load(std::sync::atomic::Ordering::SeqCst) { Standing::Before } else { Standing::Now };
        Db::open(&d.path().join(name), keys(who), Box::new(accepts), Indexes::default()).unwrap()
    };
    let (mut a, mut b) = (member("a", 11), member("b", 12));
    // its own program goes on as if nothing were
    let mut c = open(&d.path().join("c"), 13);
    add(&mut c, "as a member");
    for _ in 0..2 {
        sync(&mut c, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
    }
    let dir = keys(13).log_dir(&c.store().unwrap().log());
    // two more batches of c, the first held back: its next sync sends that
    let two = |c: &mut Db, text: &str| {
        let before = place.list(&dir).unwrap();
        // its log is at an end: well done
        if c.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, text);
        }).is_err() {
            return;
        }
        sync(c, &boxes, days(1));
        let first: Vec<String> = place.list(&dir).unwrap().into_iter().filter(|n| !before.contains(n)).collect();
        let more = c.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, text);
        });
        if first.is_empty() || more.is_err() {
            return;
        }
        sync(c, &boxes, days(1));
        // the older of the new ones: any but its own come from before
        place.delete(&first[first.len() - 1]).unwrap();
    };
    two(&mut c, "on the day it left");
    left.store(true, std::sync::atomic::Ordering::SeqCst);
    sync(&mut a, &boxes, days(2));
    sync(&mut b, &boxes, days(2));
    for day in 3..8 {
        two(&mut c, &format!("day {day}, after it left"));
        sync(&mut a, &boxes, days(day));
        sync(&mut b, &boxes, days(day));
    }
    let shown: Vec<String> = a.list(&T, 50).into_iter().filter_map(|id| a.text(&T, id, A)).filter(|t| t.contains("after it left")).collect();
    assert!(shown.is_empty(), "written by one who left, and shown to the others: {shown:?}; its log ends at {:?}", a.store().unwrap().chain().access.cut(&c.store().unwrap().log()).map(|x| x.0));
    assert!(a.store().unwrap().chain().access.cut(&c.store().unwrap().log()).is_some(), "its removal still waits");
}

/// The box loses links of the list, and a device writes, whose sync the network
/// breaks off after so many calls, and writes on. The next syncs go well: all
/// anybody wrote is shown to all, the writer included
#[test]
fn written_after_a_sync_broken_off_over_a_lost_link() {
    let mut wrong = Vec::new();
    for lost in [&[0][..], &[1], &[0, 1, 2]] {
        for calls in (0..30).step_by(2) {
            for joins in [false, true] {
                let d = tempfile::TempDir::new().unwrap();
                let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
                let boxes: [&dyn PieceStore; 1] = [&place];
                let mut devices: Vec<Db> = (0..3).map(|i| open(&d.path().join(i.to_string()), 11 + i)).collect();
                for _ in 0..2 {
                    for (i, db) in devices.iter_mut().enumerate() {
                        add(db, &format!("of {i}"));
                        sync(db, &boxes, days(1));
                    }
                }
                for link in lost {
                    place.delete(&keys(11).link_name(*link)).unwrap();
                }
                let mut all = 6;
                if joins {
                    devices.push(open(&d.path().join("new"), 20));
                    let new = devices.last_mut().unwrap();
                    add(new, "of the new one");
                    let _ = new.syncer().unwrap().sync_at(&boxes, days(1));
                    all += 1;
                }
                for writer in devices.iter_mut().take(3) {
                    let poor = Going(&place, std::sync::atomic::AtomicI64::new(calls));
                    add(writer, "before");
                    let _ = writer.syncer().unwrap().sync_at(&[&poor], days(1));
                    writer.refresh().unwrap();
                    all += 1;
                    all += 1;
                    let wrote = writer.edit(&T, |e| {
                        let id = e.new_record();
                        e.put(id, A, "after");
                    });
                    if let Err(e) = wrote {
                        wrong.push(format!("links {lost:?} lost, broken off after {calls} calls, joins {joins}: may not write: {e}"));
                    }
                }
                let mut said = Vec::new();
                for _ in 0..4 {
                    said = devices.iter_mut().filter_map(|db| db.syncer().unwrap().sync_at(&boxes, days(1)).err().map(|e| e.to_string())).collect();
                    devices.iter_mut().for_each(|db| db.refresh().unwrap());
                }
                let shown: Vec<usize> = devices.iter().map(|db| db.list(&T, 100).len()).collect();
                let asked: usize = devices.iter().map(|db| db.unsent().len()).sum();
                if shown.iter().any(|n| *n != all) {
                    wrong.push(format!("links {lost:?} lost, one joins {joins}, broken off after {calls} calls: of {all} each shows {shown:?}, {asked} put to the person, told {said:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} histories\n{}", wrong.len(), wrong.join("\n"));
}

/// A box whose disk is failing: of the calls made to it, one read comes back
/// with a wrong bit, and one write is said to be kept and is not
struct Failing<'a>(&'a dyn PieceStore, std::sync::atomic::AtomicI64, [i64; 2]);

impl PieceStore for Failing<'_> {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        match self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == self.2[1] {
            true => Ok(()),
            false => self.0.put(n, b),
        }
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> {
        let wrong = self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == self.2[0];
        let mut bytes = self.0.get(n)?;
        if let Some(b) = bytes.last_mut().filter(|_| wrong) {
            *b ^= 1;
        }
        Ok(bytes)
    }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.0.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.0.list(p) }
    fn free(&self) -> io::Result<u64> { self.0.free() }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.0.list_page(p, a, l) }
    fn space(&self) -> io::Result<(u64, u64)> { self.0.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    fn takes_records(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

/// A disk of the box fails for two calls, in syncs of one device, which writes
/// on after each. All it wrote is shown to all once the box is well, the writer
/// included, and nothing it writes later is lost either
#[test]
fn written_on_while_the_boxes_disk_fails() {
    let mut wrong = Vec::new();
    for (read, write) in (0..12).flat_map(|i| (0..16).map(move |j| (i, j))) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
        add(&mut b, "of b");
        sync(&mut b, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
        add(&mut a, "having seen b");
        let poor = Failing(&place, std::sync::atomic::AtomicI64::new(0), [read, write]);
        for _ in 0..2 {
            let _ = a.syncer().unwrap().sync_at(&[&poor], days(1));
            a.refresh().unwrap();
            add(&mut a, "since");
        }
        let mut said = Vec::new();
        for _ in 0..4 {
            said = [&a, &b].iter().filter_map(|db| db.syncer().unwrap().sync_at(&boxes, days(1)).err().map(|e| e.to_string())).collect();
            a.refresh().unwrap();
            b.refresh().unwrap();
        }
        add(&mut a, "later, on a box that is well");
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
        let shown = [a.list(&T, 100).len(), b.list(&T, 100).len()];
        if shown != [5, 5] {
            wrong.push(format!("read {read} wrong, write {write} lost: of 5 a shows {}, b {}, {} put to the person, told {said:?}", shown[0], shown[1], a.unsent().len()));
        }
    }
    assert!(wrong.is_empty(), "{} histories\n{}", wrong.len(), wrong.join("\n"));
}

/// One who left says of a phone that is gone for good that nothing of it
/// counts, in a link that follows the list as it is, or that stands there as if
/// left over from a list the box lost. What is wrong with what is shown then
fn said_by_one_who_left(change: impl Fn([u8; 16]) -> commonty_records_store::chain::Change, left_over: bool) -> Option<String> {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let left = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let of_c = SigningKey::from_bytes(&[13; 32]).verifying_key().to_bytes();
    let member = |name: &str, who: u8| {
        let left = left.clone();
        let accepts = move |s: &[u8; 32]| if *s == of_c && left.load(std::sync::atomic::Ordering::SeqCst) { Standing::Before } else { Standing::Now };
        Db::open(&d.path().join(name), keys(who), Box::new(accepts), Indexes::default()).unwrap()
    };
    let (mut a, mut phone, mut c) = (member("a", 11), member("phone", 12), member("c", 13));
    add(&mut phone, "written on the phone");
    for _ in 0..2 {
        for db in [&mut a, &mut phone, &mut c] {
            sync(db, &boxes, days(1));
        }
    }
    let log = phone.store().unwrap().log();
    drop(phone);
    left.store(true, std::sync::atomic::Ordering::SeqCst);
    let (number, head) = {
        let store = a.store().unwrap();
        (store.chain().length, store.chain().head)
    };
    // it follows the list as it is, or stands there as if left over
    let prev = if left_over { [9; 32] } else { head };
    let name = keys(13).link_name(number);
    let plain = commonty_records_store::chain::Link { number, prev, change: change(log) }.encode();
    place.put(&name, &keys(13).seal_as(&name, &plain).unwrap()).unwrap();
    for day in 2..5 {
        sync(&mut a, &boxes, days(day));
    }
    // the list goes on: a new device joins
    let mut new = member("new", 14);
    for day in 5..8 {
        sync(&mut new, &boxes, days(day));
        sync(&mut a, &boxes, days(day));
    }
    let shown = [&a, &new].map(|db| db.list(&T, 10).len());
    let cut = a.store().unwrap().chain().access.cut(&log).map(|x| x.0);
    (shown != [1, 1]).then(|| format!("left over {left_over}: of 1 note a shows {}, a new device {}; the phone's log ends at {cut:?}", shown[0], shown[1]))
}

#[test]
fn one_who_left_sets_nobodys_log_aside() {
    use commonty_records_store::chain::Change;
    let wrong: Vec<String> = [false, true].into_iter().filter_map(|over| said_by_one_who_left(|log| Change::SetAside { log, count: 0, last: [0; 32] }, over)).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same with a removal, which is not said again for one who left
#[test]
fn a_removal_left_over_from_one_who_left_is_not_said_again() {
    use commonty_records_store::chain::Change;
    assert_eq!(said_by_one_who_left(|log| Change::Remove { log, count: 0, last: [0; 32] }, true), None);
}

/// Of a phone off the account, a batch is lost for good, or a stray file lies
/// where its batches are: how far its log counts on the other device, by day
fn waited_for(stray: bool) -> (Vec<(u64, Option<u64>)>, usize) {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let left = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let off = SigningKey::from_bytes(&[12; 32]).verifying_key().to_bytes();
    let gone = left.clone();
    let accepts = move |s: &[u8; 32]| if *s == off && gone.load(std::sync::atomic::Ordering::SeqCst) { Standing::Before } else { Standing::Now };
    let mut a = Db::open(&d.path().join("a"), keys(11), Box::new(accepts), Indexes::default()).unwrap();
    let mut phone = open(&d.path().join("phone"), 12);
    add(&mut a, "of a");
    add(&mut phone, "first");
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut phone, &boxes, days(1));
    }
    sync(&mut a, &boxes, days(1));
    let log = phone.store().unwrap().log();
    let dir = keys(12).log_dir(&log);
    let before = place.list(&dir).unwrap();
    if stray {
        let like = before.iter().max().unwrap();
        let (at, rest) = like[dir.len()..].split_once('-').unwrap();
        place.put(&format!("{dir}{}-{rest}", "9".repeat(at.len().min(18))), b"no batch at all").unwrap();
    } else {
        add(&mut phone, "lost for good");
        sync(&mut phone, &boxes, days(1));
        let hole: Vec<String> = place.list(&dir).unwrap().into_iter().filter(|n| !before.contains(n)).collect();
        add(&mut phone, "after it");
        sync(&mut phone, &boxes, days(1));
        hole.iter().for_each(|n| place.delete(n).unwrap());
    }
    drop(phone);
    left.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut cuts = Vec::new();
    for day in [2, 3, 100, 170, 190, 191] {
        sync(&mut a, &boxes, days(day));
        cuts.push((day, a.store().unwrap().chain().access.cut(&log).map(|c| c.0)));
    }
    let shown = a.list(&T, 10).len();
    (cuts, shown)
}

/// What nobody has any more is waited for half a year, and not for ever
#[test]
fn a_batch_lost_for_good_holds_a_removal_up_for_half_a_year() {
    let (cuts, shown) = waited_for(false);
    assert!(cuts[3].1.is_none() && cuts[5].1.is_some() && shown == 2, "by day {cuts:?}, {shown} shown");
}

/// A stray file is no batch, and is waited for by nobody
#[test]
fn a_stray_file_holds_no_removal_up() {
    let (cuts, shown) = waited_for(true);
    assert!(cuts[1].1.is_some() && shown == 2, "by day {cuts:?}, {shown} shown");
}

/// A stray file lies where the phone's batches are, and one of these went bad.
/// Another device puts that right: what the phone wrote stays
#[test]
fn a_stray_file_beside_a_batch_put_right_loses_nothing() {
    assert_eq!(removed_unread("a batch, and a stray file", "off the account"), Ok(()));
}

/// Nor does a removal by one who left, which follows the list and nobody had
/// read, stand in the way of the next change: a new device joins
#[test]
fn a_removal_by_one_who_left_blocks_nobody() {
    use commonty_records_store::chain::Change;
    assert_eq!(said_by_one_who_left(|log| Change::Remove { log, count: 0, last: [0; 32] }, false), None);
}

/// One who left holds a batch back until it has, and then puts another in its
/// place, or another there and at the next, written from a copy of its folder:
/// neither counts. The batch held back does, for the one after it names it
#[test]
fn one_who_left_puts_no_other_batch_where_one_is_waited_for() {
    let mut wrong = Vec::new();
    for others in 0..3 {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let aside = Once(DirStore::create_local(&d.path().join("aside")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let left = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let of_c = SigningKey::from_bytes(&[13; 32]).verifying_key().to_bytes();
        let gone = left.clone();
        let accepts = move |s: &[u8; 32]| if *s == of_c && gone.load(std::sync::atomic::Ordering::SeqCst) { Standing::Before } else { Standing::Now };
        let mut a = Db::open(&d.path().join("a"), keys(11), Box::new(accepts), Indexes::default()).unwrap();
        let (home, twin) = (d.path().join("c"), d.path().join("twin"));
        let mut c = open(&home, 13);
        add(&mut c, "as a member");
        for _ in 0..2 {
            sync(&mut c, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        let log = c.store().unwrap().log();
        let dir = keys(13).log_dir(&log);
        let new = |on: &Once, before: &[String]| -> Vec<String> {
            let mut names: Vec<String> = on.list(&dir).unwrap().into_iter().filter(|n| !before.contains(n)).collect();
            names.sort();
            names
        };
        let before = place.list(&dir).unwrap();
        for n in place.list("").unwrap() {
            aside.put(&n, &place.get(&n).unwrap()).unwrap();
        }
        drop(c);
        copy(&home, &twin);
        let mut c = open(&home, 13);
        for text in ["held back", "waited for"] {
            add(&mut c, text);
            sync(&mut c, &boxes, days(1));
        }
        let hole = new(&place, &before).remove(0);
        let held_back = place.get(&hole).unwrap();
        place.delete(&hole).unwrap();
        left.store(true, std::sync::atomic::Ordering::SeqCst);
        sync(&mut a, &boxes, days(2));
        let mut c = open(&twin, 13);
        for _ in 0..others {
            add(&mut c, "after it left");
            sync(&mut c, &[&aside], days(2));
        }
        for name in new(&aside, &before) {
            place.put(&name, &aside.get(&name).unwrap()).unwrap();
        }
        sync(&mut a, &boxes, days(3));
        sync(&mut a, &boxes, days(4));
        place.put(&hole, &held_back).unwrap();
        sync(&mut a, &boxes, days(5));
        sync(&mut a, &boxes, days(6));
        let mut shown: Vec<String> = a.list(&T, 10).into_iter().filter_map(|id| a.text(&T, id, A)).collect();
        shown.sort();
        let cut = a.store().unwrap().chain().access.cut(&log).map(|x| x.0);
        if shown != ["as a member", "held back", "waited for"] || cut.is_none() {
            wrong.push(format!("{others} other batches: shown {shown:?}, its log ends at {cut:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A log is set aside below what had settled of it, and its device is still in
/// use: it comes by again. All it had written, counted and taken away stands as
/// before, what it wrote since too, for nobody changed those cells; and the
/// person is asked nothing about what stands
#[test]
fn a_log_set_aside_below_what_had_settled_is_made_again() {
    use commonty_records_store::chain::{Change, Link};
    let mut wrong = Vec::new();
    for (since, others) in [(false, false), (true, false), (false, true), (true, true)] {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
        let ids: Vec<[u8; 16]> = (0..20).map(|i| add(&mut b, &format!("note {i}"))).collect();
        let by_a = add(&mut a, "written by a");
        for _ in 0..2 {
            sync(&mut b, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        b.edit(&T, |e| {
            e.count(ids[0], PLAYS, 5);
            e.count(by_a, PLAYS, 2);
            e.put(by_a, A, "changed by b");
            e.delete(ids[1]);
        })
        .unwrap();
        a.edit(&T, |e| e.count(ids[0], PLAYS, 3)).unwrap();
        for _ in 0..2 {
            sync(&mut b, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        a.checkpoint(&boxes).unwrap();
        for _ in 0..3 {
            sync(&mut b, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        if since {
            b.edit(&T, |e| {
                e.count(ids[0], PLAYS, 4);
                e.put(ids[2], A, "changed since");
            })
            .unwrap();
            sync(&mut b, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        let shows = |db: &Db| (db.list(&T, 50).len(), db.total(&T, ids[0], PLAYS), db.total(&T, by_a, PLAYS), db.text(&T, by_a, A), db.text(&T, ids[1], A), db.text(&T, ids[2], A));
        let mut well = shows(&a);
        assert_eq!(shows(&b), well);
        let log = b.store().unwrap().log();
        let (name, plain) = {
            let store = a.store().unwrap();
            assert!(store.replica.settled().is_some_and(|c| c.frontier.get(&log).is_some_and(|h| h.count > 0)), "nothing settled");
            let (number, prev) = (store.chain().length, store.chain().head);
            (keys(11).link_name(number), Link { number, prev, change: Change::SetAside { log, count: 0, last: [0; 32] } }.encode())
        };
        place.put(&name, &keys(11).seal_as(&name, &plain).unwrap()).unwrap();
        sync(&mut a, &boxes, days(2));
        if others {
            a.edit(&T, |e| e.put(ids[3], A, "a's own word")).unwrap();
            a.edit(&T, |e| e.count(ids[0], PLAYS, 1)).unwrap();
            well.1 += 1;
        }
        for _ in 0..4 {
            sync(&mut a, &boxes, days(3));
            sync(&mut b, &boxes, days(3));
        }
        let mut new = open(&d.path().join("new"), 14);
        sync(&mut new, &boxes, days(3));
        sync(&mut a, &boxes, days(3));
        let asked: Vec<Option<u8>> = b.unsent().iter().filter(|u| u.field == "plays").map(|u| u.value.as_ref().map(|v| v[0])).collect();
        if !b.unsent().is_empty() {
            wrong.push(format!("since {since}, others {others}: b's person is asked about {} changes, counts of {asked:?} among them", b.unsent().len()));
        }
        if others && a.text(&T, ids[3], A).as_deref() != Some("a's own word") {
            wrong.push(format!("since {since}: a's own word gone: {:?}", a.text(&T, ids[3], A)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A new device first reached only the second box, and its first sync with the
/// first one breaks off, after any number of calls. Or its link was lost and
/// another joined in its place; and then the box says too that it kept one more
/// thing, and lost it, as after a power cut. At every moment the device shows
/// what it wrote and takes more, as no sync may keep anybody from writing; in
/// the end all is there for all, counted once, and nothing is asked
#[test]
fn a_device_that_joins_late_shows_its_own_wherever_the_sync_breaks_off() {
    let mut wrong = Vec::new();
    let ways = [("the first box away", -1), ("its link lost", -1)].into_iter().chain((4..7).map(|call| ("its link lost", call)));
    for (way, lost) in ways {
        for calls in 0..40 {
            let d = tempfile::TempDir::new().unwrap();
            let first = Once(DirStore::create_local(&d.path().join("first")).unwrap());
            let second = Once(DirStore::create_local(&d.path().join("second")).unwrap());
            let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
            let mut others = None;
            add(&mut a, "of a");
            for _ in 0..2 {
                sync(&mut a, &[&first, &second], days(1));
            }
            let song = add(&mut b, "of b, first");
            b.edit(&T, |e| e.count(song, PLAYS, 5)).unwrap();
            if way == "the first box away" {
                let away = Going(&first, std::sync::atomic::AtomicI64::new(0));
                let _ = b.syncer().unwrap().sync_at(&[&away, &second], days(1));
            } else {
                sync(&mut b, &[&first], days(1));
                add(&mut a, "of a, later");
                sync(&mut a, &[&first], days(1));
                sync(&mut b, &[&first], days(1));
                first.delete(&keys(11).link_name(1)).unwrap();
                let c = others.insert(open(&d.path().join("c"), 13));
                add(c, "of c");
                sync(c, &[&first], days(1));
            }
            b.refresh().unwrap();
            let failing = Failing(&first, std::sync::atomic::AtomicI64::new(0), [-1, lost]);
            let poor = Going(&failing, std::sync::atomic::AtomicI64::new(calls));
            let both: [&dyn PieceStore; 2] = [&poor, &second];
            let ended = b.syncer().unwrap().sync_at(if way == "its link lost" { &both[..1] } else { &both }, days(2)).map_err(|e| e.to_string());
            b.refresh().unwrap();
            let shown = |db: &Db| db.list(&T, 10).into_iter().filter_map(|id| db.text(&T, id, A)).collect::<Vec<_>>();
            let own = shown(&b).iter().any(|t| t == "of b, first");
            let wrote = b.edit(&T, |e| {
                let id = e.new_record();
                e.put(id, A, "of b, after");
            });
            let mut said = Vec::new();
            let well: [&dyn PieceStore; 2] = [&first, &second];
            for _ in 0..4 {
                for db in [&mut b, &mut a].into_iter().chain(others.as_mut()) {
                    said.extend(db.syncer().unwrap().sync_at(if way == "its link lost" { &well[..1] } else { &well }, days(3)).err().map(|e| e.to_string()));
                    db.refresh().unwrap();
                }
            }
            let all: BTreeSet<String> = [&b, &a].into_iter().chain(&others).flat_map(&shown).collect();
            let ends = [&b, &a].into_iter().chain(&others).map(|db| (shown(db).len(), db.total(&T, song, PLAYS), db.unsent().len())).collect::<Vec<_>>();
            if !own || wrote.is_err() || ends.iter().any(|e| *e != (all.len(), 5, 0)) || !all.contains("of b, first") {
                wrong.push(format!("{way}, call {lost} said kept and lost, broken off after {calls} calls ({ended:?}): its own shown {own}, writing {:?}, in the end {ends:?} of {all:?}, {said:?}", wrote.map(|_| ()).map_err(|e| e.to_string())));
            }
        }
    }
    assert!(wrong.is_empty(), "{} times: {wrong:#?}", wrong.len());
}

/// The box lost the link of `b`, and another joined in its place. `a` says it
/// again; the box says it kept that and lost it, as after a power cut, or a
/// byte of an answer is wrong, and `a` is closed there or once its sync is done. It opens again with all it
/// showed, the notes of `b` too
#[test]
fn a_device_opens_though_a_link_it_said_again_was_lost() {
    let mut wrong = Vec::new();
    // a write said kept and lost, or a byte read wrong
    for (read, lost) in (-1..12).flat_map(|n| [(-1, n), (n, -1)]) {
        for calls in [6, 8, 10, 12, 1000] {
            let d = tempfile::TempDir::new().unwrap();
            let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
            let boxes: [&dyn PieceStore; 1] = [&place];
            let (mut a, mut b, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&d.path().join("c"), 13));
            add(&mut a, "of a");
            add(&mut b, "of b");
            add(&mut c, "of c");
            for _ in 0..2 {
                sync(&mut a, &boxes, days(1));
                sync(&mut b, &boxes, days(1));
            }
            sync(&mut a, &boxes, days(1));
            place.delete(&keys(11).link_name(1)).unwrap();
            sync(&mut c, &boxes, days(1));
            add(&mut a, "of a, unsent");
            let failing = Failing(&place, std::sync::atomic::AtomicI64::new(0), [read, lost]);
            let poor = Going(&failing, std::sync::atomic::AtomicI64::new(calls));
            let ended = a.syncer().unwrap().sync_at(&[&poor], days(2)).map_err(|e| e.to_string());
            drop(a);
            let at = d.path().join("a");
            let again = Db::open(&at, keys(11), Box::new(|_| Standing::Now), Indexes::default());
            match again {
                Err(e) => wrong.push(format!("read {read} wrong, call {lost} lost, broken off after {calls} calls ({ended:?}): does not open: {e}")),
                Ok(mut a) => {
                    let first = a.list(&T, 10).len();
                    for _ in 0..3 {
                        for db in [&mut a, &mut b, &mut c] {
                            sync(db, &boxes, days(3));
                        }
                    }
                    let ends = [&a, &b, &c].map(|db| db.list(&T, 10).len());
                    if first < 3 || ends != [4; 3] {
                        wrong.push(format!("read {read} wrong, call {lost} lost, broken off after {calls} calls ({ended:?}): opens with {first} of 3 notes, in the end {ends:?} of 4"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} times: {wrong:#?}", wrong.len());
}

/// The same, and `b` was a phone that never comes back: the others show its
/// note still, and a new device does
#[test]
fn a_lost_phones_notes_outlive_a_link_said_again_and_lost() {
    let mut wrong = Vec::new();
    for (read, lost) in (-1..12).flat_map(|n| [(-1, n), (n, -1)]) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (mut a, mut b, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&d.path().join("c"), 13));
        add(&mut a, "of a");
        add(&mut b, "of b");
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
            sync(&mut b, &boxes, days(1));
        }
        sync(&mut a, &boxes, days(1));
        drop(b);
        place.delete(&keys(11).link_name(1)).unwrap();
        sync(&mut c, &boxes, days(1));
        let shown = a.list(&T, 10).len();
        let failing = Failing(&place, std::sync::atomic::AtomicI64::new(0), [read, lost]);
        let ended = a.syncer().unwrap().sync_at(&[&failing], days(2)).map_err(|e| e.to_string());
        a.refresh().unwrap();
        let after = a.list(&T, 10).len();
        let mut new = open(&d.path().join("new"), 14);
        for _ in 0..3 {
            for db in [&mut a, &mut c, &mut new] {
                let _ = db.syncer().unwrap().sync_at(&boxes, days(3));
                db.refresh().unwrap();
            }
        }
        let ends = [&a, &c, &new].map(|db| db.list(&T, 10).len());
        if shown != 2 || after != 2 || ends != [2; 3] {
            wrong.push(format!("read {read} wrong, call {lost} lost: that sync ended {ended:?}; of 2 notes a shows {shown} before it and {after} after; in the end {ends:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The first sync of a device breaks off, it is away for half a year, and comes back:
/// all it wrote is there, and the person is asked nothing, least of all about
/// a field that is not theirs
#[test]
fn nobody_is_asked_about_the_version_of_a_table() {
    let mut asked = Vec::new();
    for calls in 0..20 {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
        add(&mut a, "of a");
        add(&mut b, "of b");
        sync(&mut a, &boxes, days(1));
        let poor = Going(&place, std::sync::atomic::AtomicI64::new(calls));
        let _ = b.syncer().unwrap().sync_at(&[&poor], days(1));
        for day in [2, 201, 202] {
            sync(&mut a, &boxes, days(day));
        }
        for _ in 0..2 {
            sync(&mut b, &boxes, days(203));
            sync(&mut a, &boxes, days(203));
        }
        assert_eq!([&a, &b].map(|db| db.list(&T, 10).len()), [2; 2], "broken off after {calls} calls");
        if !b.unsent().is_empty() {
            asked.push(format!("broken off after {calls} calls: {:?}", b.unsent().iter().map(|u| (u.table.clone(), u.field.clone(), u.value.clone())).collect::<Vec<_>>()));
        }
    }
    assert!(asked.is_empty(), "{} times: {asked:#?}", asked.len());
}

/// A device's folder is put back from a copy made before a checkpoint, which
/// counts more of its log than the copy holds, and it goes on. What it counts
/// then counts, or the person is asked for just that, once; and about nothing
/// that stands
#[test]
fn a_folder_put_back_from_before_a_checkpoint_asks_only_for_what_is_missing() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (home, spare) = (d.path().join("b"), d.path().join("spare"));
    let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&home, 12));
    let ids: Vec<[u8; 16]> = (0..5).map(|i| add(&mut b, &format!("note {i}"))).collect();
    b.edit(&T, |e| e.count(ids[0], PLAYS, 3)).unwrap();
    for _ in 0..2 {
        sync(&mut b, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    drop(b);
    copy(&home, &spare);
    let mut b = open(&home, 12);
    b.edit(&T, |e| e.count(ids[0], PLAYS, 10)).unwrap();
    sync(&mut b, &boxes, days(1));
    sync(&mut a, &boxes, days(1));
    a.checkpoint(&boxes).unwrap();
    for _ in 0..2 {
        sync(&mut b, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    assert!(a.store().unwrap().replica.settled().is_some(), "nothing settled");
    drop(b);
    std::fs::remove_dir_all(&home).unwrap();
    copy(&spare, &home);
    let mut b = open(&home, 12);
    b.edit(&T, |e| {
        e.count(ids[0], PLAYS, 100);
        e.put(ids[1], A, "changed on the copy");
    })
    .unwrap();
    for _ in 0..3 {
        sync(&mut b, &boxes, days(2));
        sync(&mut a, &boxes, days(2));
    }
    let asked: Vec<(String, u64)> = b.unsent().iter().map(|u| (u.field.clone(), u.value.as_deref().and_then(|v| v.try_into().ok()).map_or(0, u64::from_le_bytes))).collect();
    let counts = [&a, &b].map(|db| db.total(&T, ids[0], PLAYS));
    let texts = [&a, &b].map(|db| db.text(&T, ids[1], A).unwrap());
    let right = counts == [113; 2] && asked.is_empty() || counts == [13; 2] && asked == [("plays".into(), 100)];
    assert!(right && texts == ["changed on the copy"; 2], "of 113 plays there are {counts:?}, the person is asked for {asked:?}; the note reads {texts:?}");
}

/// The disk has no room for one moment, as a device writes down who may write;
/// the app stays open, and there is room again at once. A checkpoint made
/// then holds for the others, and the next device's notes are shown
#[test]
fn who_may_write_could_not_be_written_down_once() {
    let mut wrong = Vec::new();
    for joins in ["the device itself", "another"] {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = d.path().join("a");
        let (mut a, mut b) = (open(&home, 11), open(&d.path().join("b"), 12));
        add(&mut a, "of a, first");
        add(&mut b, "of b");
        let (list, kept) = (home.join("access"), d.path().join("kept"));
        if joins == "another" {
            sync(&mut a, &boxes, days(1));
            sync(&mut b, &boxes, days(1));
        }
        // nothing can be put in its place while a folder is there
        let was = list.exists();
        if was {
            fs::rename(&list, &kept).unwrap();
        }
        fs::create_dir(&list).unwrap();
        fs::write(list.join("in the way"), b"").unwrap();
        let first = a.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string());
        fs::remove_dir_all(&list).unwrap();
        if was {
            fs::rename(&kept, &list).unwrap();
        }
        assert!(first.is_err(), "it could be written");
        let mut said = Vec::new();
        for _ in 0..2 {
            said.push(a.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string()));
        }
        a.refresh().unwrap();
        if joins == "another" && a.list(&T, 10).len() != 2 {
            wrong.push(format!("{joins}: a shows {} of 2 after {said:?}", a.list(&T, 10).len()));
        }
        a.checkpoint(&boxes).unwrap();
        for _ in 0..2 {
            said.push(a.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string()));
            if joins == "another" {
                sync(&mut b, &boxes, days(1));
            }
        }
        add(&mut a, "of a, later");
        said.push(a.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string()));
        let mut new = open(&d.path().join("new"), 14);
        said.push(new.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string()));
        new.refresh().unwrap();
        let (shown, all) = (new.list(&T, 10).len(), if joins == "another" { 3 } else { 2 });
        if shown != all {
            // the phone it was on is lost: is it on the box at all?
            wrong.push(format!("{joins}: a new device shows {shown} of {all}, the syncs said {said:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The disk filled up in the middle of an entry of the journal, and the app is
/// opened again while it is full: what was taken can be read, and with room
/// again all goes on. (Nor does a read copy that cannot be written matter)
#[test]
fn a_full_disk_leaves_what_was_taken_to_read() {
    let mut wrong = Vec::new();
    for (torn, no_copy) in [(false, false), (false, true), (true, false), (true, true)] {
        let d = tempfile::TempDir::new().unwrap();
        let home = d.path().join("a");
        let mut a = open(&home, 11);
        add(&mut a, "a note");
        let log = a.store().unwrap().log();
        drop(a);
        let journal = home.join(format!("journal-{}", commonty_storage::stripe::hex(&log)));
        let (next, view) = (journal.with_extension("next"), home.join("view"));
        if torn {
            // as a write leaves it that found no more room: a length, and less
            let mut bytes = fs::read(&journal).unwrap();
            let entry = bytes.clone();
            bytes.extend_from_slice(&entry[..entry.len() / 2]);
            fs::write(&journal, bytes).unwrap();
        }
        // nothing can be put in their place while a folder is there
        let _ = fs::remove_file(&view);
        let mut full = vec![&next];
        if no_copy {
            full.push(&view);
        }
        for at in &full {
            fs::create_dir(at).unwrap();
            fs::write(at.join("in the way"), b"").unwrap();
        }
        let shows = || Db::open(&home, keys(11), Box::new(|_| Standing::Now), Indexes::default()).map(|a| a.list(&T, 10).len()).map_err(|e| e.to_string());
        let on_full = shows();
        for at in &full {
            fs::remove_dir_all(at).unwrap();
        }
        let after = shows();
        if (&on_full, &after) != (&Ok(1), &Ok(1)) {
            wrong.push(format!("half an entry {torn}, no read copy {no_copy}: of 1 note {on_full:?} on the full disk, {after:?} with room again"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The read copy could not be added to once, as on a full disk, and could the
/// next time: what was written in between is shown when it is opened again
#[test]
fn a_note_the_read_copy_missed_is_shown() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let home = d.path().join("a");
    let mut a = open(&home, 11);
    add(&mut a, "one");
    let (view, kept) = (home.join("view"), d.path().join("kept"));
    fs::rename(&view, &kept).unwrap();
    // nothing can be added to a folder
    fs::create_dir(&view).unwrap();
    add(&mut a, "two");
    fs::remove_dir(&view).unwrap();
    fs::rename(&kept, &view).unwrap();
    add(&mut a, "three");
    assert_eq!(a.list(&T, 10).len(), 3, "before it is closed");
    drop(a);
    let mut a = open(&home, 11);
    let mut shown = vec![("opened again", a.list(&T, 10).len())];
    a.refresh().unwrap();
    shown.push(("looked again", a.list(&T, 10).len()));
    sync(&mut a, &boxes, days(1));
    shown.push(("synced", a.list(&T, 10).len()));
    add(&mut a, "four");
    drop(a);
    let mut a = open(&home, 11);
    sync(&mut a, &boxes, days(1));
    shown.push(("one more note, opened again, synced: of 4", a.list(&T, 10).len()));
    let mut b = open(&d.path().join("b"), 12);
    sync(&mut b, &boxes, days(1));
    shown.push(("another device: of 4", b.list(&T, 10).len()));
    assert_eq!(shown.iter().map(|s| s.1).collect::<Vec<_>>(), [3, 3, 3, 4, 4], "{shown:?}");
}

/// A box to which `name` comes only later
struct NotYet {
    of: Once,
    name: &'static str,
    yet: std::sync::atomic::AtomicBool,
}

impl PieceStore for NotYet {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.of.put(name, bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        if name.ends_with(self.name) && !self.yet.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.of.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.of.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.of.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.of.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.of.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        self.of.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        self.of.list_page(prefix, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.of.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.of.disks()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        Ok(true)
    }
    fn takes_records(&self) -> io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

/// While `a` syncs, just after it has read who may write, `c` joins, and `b`
/// writes having seen what `c` wrote: `a` takes that batch, and writes. The
/// next sync breaks off, wherever that is: its own notes stay on its screen
#[test]
fn own_notes_stay_though_a_sync_breaks_off_after_another_joined() {
    let mut wrong = Vec::new();
    for calls in 0..40 {
        let d = tempfile::TempDir::new().unwrap();
        let place = NotYet { of: Once(DirStore::create_local(&d.path().join("box")).unwrap()), name: "/access/00000000000000000002", yet: true.into() };
        let boxes: [&dyn PieceStore; 1] = [&place];
        let at = |who: &str| d.path().join(who);
        let (mut a, mut b, mut c) = (open(&at("a"), 11), open(&at("b"), 12), open(&at("c"), 13));
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
        add(&mut c, "of c");
        sync(&mut c, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
        add(&mut b, "of b");
        sync(&mut b, &boxes, days(1));
        place.yet.store(false, std::sync::atomic::Ordering::Relaxed);
        sync(&mut a, &boxes, days(1));
        place.yet.store(true, std::sync::atomic::Ordering::Relaxed);
        for note in ["of a, one", "of a, two"] {
            add(&mut a, note);
        }
        let own = |a: &Db| a.list(&T, 10).into_iter().filter_map(|id| a.text(&T, id, A)).filter(|t| t.starts_with("of a")).count();
        assert_eq!(own(&a), 2);
        let said = a.syncer().unwrap().sync_at(&[&Going(&place, calls.into())], days(1)).map_err(|e| e.to_string());
        a.refresh().unwrap();
        let after = own(&a);
        let more = a.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, "of a, three");
        });
        let more = more.map_err(|e| e.to_string());
        let shown = own(&a);
        drop(a);
        let mut a = open(&at("a"), 11);
        let again = own(&a);
        for _ in 0..3 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(1));
            }
        }
        let end: Vec<usize> = [&a, &b, &c].iter().map(|db| db.list(&T, 10).len()).collect();
        if (after, shown, again) != (2, 3, 3) || more.is_err() || end != [5; 3] {
            wrong.push(format!("broken off after {calls} calls, {said:?}: a shows {after} of its 2 notes; one more {more:?}: {shown} of 3; opened again {again} of 3; in the end {end:?} of 5"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A note and a play, made while no box answered, go up joined into one, and a
/// checkpoint takes them. The folder is put back from a copy made just before:
/// the play is not counted twice, nor is the person asked about it
#[test]
fn a_play_joined_and_settled_is_not_counted_again_by_a_folder_put_back() {
    let mut wrong = Vec::new();
    for (note, later) in [(false, false), (true, false), (false, true), (true, true)] {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("a"), d.path().join("kept"));
        let (mut a, mut b) = (open(&at, 11), open(&d.path().join("b"), 12));
        let song = add(&mut a, "song");
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
            sync(&mut b, &boxes, days(1));
        }
        if note {
            add(&mut a, "a note");
        }
        a.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        drop(a);
        copy_dir(&at, &kept);
        let mut a = open(&at, 11);
        if later {
            add(&mut a, "written after the copy");
        }
        sync(&mut a, &boxes, days(1));
        a.checkpoint(&boxes).unwrap();
        for _ in 0..2 {
            sync(&mut b, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        assert!(b.store().unwrap().replica.settled().is_some(), "nothing settled");
        assert_eq!(b.total(&T, song, PLAYS), 1);
        drop(a);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut a = open(&at, 11);
        for _ in 0..3 {
            sync(&mut a, &boxes, days(1));
            sync(&mut b, &boxes, days(1));
        }
        let (there, shared, asked) = (a.total(&T, song, PLAYS), b.total(&T, song, PLAYS), a.unsent().len());
        if (there, shared) != (1, 1) {
            wrong.push(format!("a note before it {note}, one after the copy {later}: {there} and {shared} plays of 1, {asked} asked"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A folder put back from before a checkpoint: a note written on it stays on
/// the screen wherever its next sync breaks off, and more can be written
#[test]
fn a_note_on_a_folder_put_back_stays_wherever_the_sync_breaks_off() {
    let mut wrong = Vec::new();
    for (offers, calls) in (0..80).flat_map(|c| [(false, c), (true, c)]) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("a"), d.path().join("kept"));
        let (mut a, mut b) = (open(&at, 11), open(&d.path().join("b"), 12));
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
            sync(&mut b, &boxes, days(1));
        }
        drop(a);
        copy_dir(&at, &kept);
        let mut a = open(&at, 11);
        add(&mut a, "one");
        sync(&mut a, &boxes, days(1));
        add(&mut b, "of b");
        for _ in 0..2 {
            b.checkpoint(&boxes).unwrap();
            sync(&mut a, &boxes, days(1));
        }
        drop(a);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut a = open(&at, 11);
        add(&mut a, "of a, two");
        let own = |a: &Db| a.list(&T, 10).into_iter().filter_map(|id| a.text(&T, id, A)).filter(|t| t.starts_with("of a")).count();
        let going = Going(&place, calls.into());
        let said = match offers {
            true => a.checkpoint(&[&going]),
            false => a.syncer().unwrap().sync_at(&[&going], days(1)),
        };
        let said = said.map_err(|e| e.to_string());
        a.refresh().unwrap();
        let after = own(&a);
        let more = a.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, "of a, three");
        });
        let shown = own(&a);
        for _ in 0..3 {
            sync(&mut a, &boxes, days(1));
            sync(&mut b, &boxes, days(1));
        }
        let end = [a.list(&T, 10).len(), b.list(&T, 10).len()];
        if (after, shown) != (1, 2) || more.is_err() || end != [4; 2] {
            wrong.push(format!("offers {offers}, broken off after {calls}, {said:?}: {after} of 1; one more {:?}: {shown} of 2; in the end {end:?} of 4", more.map_err(|e| e.to_string())));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A box where another acts just before one call
struct Between<'a> {
    of: &'a dyn PieceStore,
    left: std::sync::atomic::AtomicI64,
    act: std::sync::Mutex<Option<Box<dyn FnOnce() + Send + 'a>>>,
}

impl Between<'_> {
    fn call(&self) -> &dyn PieceStore {
        if self.left.fetch_sub(1, std::sync::atomic::Ordering::Relaxed) == 0 {
            if let Some(act) = self.act.lock().unwrap().take() {
                act();
            }
        }
        self.of
    }
}

impl PieceStore for Between<'_> {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.call().put(name, bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.call().get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.call().get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.call().exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.call().delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.call().list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        self.of.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.of.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.of.disks()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        Ok(true)
    }
    fn takes_records(&self) -> io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

/// A folder is put back from an early copy. In the middle of its first sync,
/// before any call, another device agrees to a checkpoint as the last one, and
/// what had settled before goes off the box. What the person writes after that
/// sync is not lost
#[test]
fn a_note_after_a_checkpoint_settled_in_the_middle_of_a_sync() {
    let mut wrong = Vec::new();
    for (listed, call) in (0..40).flat_map(|c| [(false, c), (true, c)]) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("a"), d.path().join("kept"));
        let (mut a, mut b, mut c) = (open(&at, 11), open(&d.path().join("b"), 12), open(&d.path().join("c"), 13));
        if listed {
            sync(&mut a, &boxes, days(1));
        }
        drop(a);
        copy_dir(&at, &kept);
        let mut a = open(&at, 11);
        for db in [&mut a, &mut b, &mut c] {
            sync(db, &boxes, days(1));
        }
        add(&mut a, "one");
        sync(&mut a, &boxes, days(1));
        c.checkpoint(&boxes).unwrap();
        for _ in 0..2 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(1));
            }
        }
        add(&mut a, "two");
        sync(&mut a, &boxes, days(1));
        c.checkpoint(&boxes).unwrap();
        // a agrees to it, and b has not yet
        sync(&mut a, &boxes, days(1));
        drop(a);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut a = open(&at, 11);
        let last = std::sync::Mutex::new(b);
        let first = {
            let there = &boxes;
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(|| sync(&mut last.lock().unwrap(), there, days(1))))) };
            a.syncer().unwrap().sync_at(&[&between], days(1)).map_err(|e| e.to_string())
        };
        let mut b = last.into_inner().unwrap();
        a.refresh().unwrap();
        let after = a.list(&T, 10).len();
        let more = a.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, "three");
        });
        let mut said = Vec::new();
        for _ in 0..3 {
            said.push(a.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string()));
            a.refresh().unwrap();
            for db in [&mut b, &mut c] {
                sync(db, &boxes, days(1));
            }
        }
        let shown = |db: &Db| db.list(&T, 10).into_iter().filter_map(|id| db.text(&T, id, A)).collect::<Vec<_>>();
        if more.is_err() || shown(&a).len() != 3 || shown(&b).len() != 3 {
            wrong.push(format!("copied when listed {listed}, settled before call {call}, first sync {first:?}: a shows {after}, writes {:?}; then {said:?}: a shows {:?}, b {:?}, asked {}", more.map_err(|e| e.to_string()), shown(&a), shown(&b), a.unsent().len()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The box lost the last link, and another device joins in its place. The one
/// whose link it was cannot write the new list down, once: afterwards both
/// their notes are shown on every device, a new one too
#[test]
fn a_list_begun_again_could_not_be_written_down_once() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let home = d.path().join("a");
    let (mut a, mut b, mut c) = (open(&home, 11), open(&d.path().join("b"), 12), open(&d.path().join("c"), 13));
    sync(&mut b, &boxes, days(1));
    add(&mut a, "of a");
    sync(&mut a, &boxes, days(1));
    let link = place.list("records/").unwrap().into_iter().find(|n| n.ends_with("/access/00000000000000000001")).unwrap();
    place.delete(&link).unwrap();
    add(&mut c, "of c");
    sync(&mut c, &boxes, days(1));
    let (list, kept) = (home.join("access"), d.path().join("kept"));
    fs::rename(&list, &kept).unwrap();
    // nothing can be put in its place while a folder is there
    fs::create_dir(&list).unwrap();
    fs::write(list.join("in the way"), b"").unwrap();
    let first = a.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string());
    fs::remove_dir_all(&list).unwrap();
    fs::rename(&kept, &list).unwrap();
    assert!(first.is_err(), "it could be written");
    let mut said = Vec::new();
    for _ in 0..2 {
        said.push(a.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string()));
        a.refresh().unwrap();
    }
    assert_eq!(a.list(&T, 10).len(), 2, "a: {said:?}");
    a.checkpoint(&boxes).unwrap();
    for _ in 0..2 {
        for db in [&mut a, &mut b, &mut c] {
            sync(db, &boxes, days(1));
        }
    }
    let mut new = open(&d.path().join("new"), 14);
    sync(&mut new, &boxes, days(1));
    assert_eq!([&a, &b, &c, &new].map(|db| db.list(&T, 10).len()), [2; 4]);
}

/// A new device joins, with a note of its own, while the last agreement to a
/// checkpoint is on its way; a third reads that note and writes. The checkpoint
/// settles without the new one: what the third wrote stays shown, and it may
/// write on
#[test]
fn own_notes_stay_though_a_checkpoint_settles_without_a_newcomer() {
    let mut wrong = Vec::new();
    for (two, call) in (0..24).flat_map(|c| [(false, c), (true, c)]) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let second = Once(DirStore::create_local(&d.path().join("second")).unwrap());
        let boxes: Vec<&dyn PieceStore> = if two { vec![&place, &second] } else { vec![&place] };
        let (mut a, mut b, mut c, mut new) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&d.path().join("c"), 13), open(&d.path().join("new"), 14));
        add(&mut new, "of the new one");
        for db in [&mut a, &mut b, &mut c] {
            sync(db, &boxes, days(1));
        }
        for _ in 0..2 {
            // something is deleted, so that there is something to forget
            let id = a.edit(&T, |e| {
                let id = e.new_record();
                e.put(id, A, "to go");
                id
            });
            let id = id.unwrap();
            sync(&mut a, &boxes, days(1));
            a.edit(&T, |e| e.delete(id)).unwrap();
            sync(&mut a, &boxes, days(1));
            b.checkpoint(&boxes).unwrap();
            sync(&mut a, &boxes, days(1));
            // the second one waits for c alone
            if b.store().unwrap().replica.settled().is_none() {
                for db in [&mut c, &mut a, &mut b] {
                    sync(db, &boxes, days(1));
                }
                sync(&mut c, &boxes, days(1));
            }
        }
        let others = std::sync::Mutex::new((a, new));
        let said = {
            let there = &boxes;
            let act = || {
                let (a, new) = &mut *others.lock().unwrap();
                sync(new, there, days(1));
                sync(a, there, days(1));
                add(a, "of a");
            };
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(act))) };
            let mut through: Vec<&dyn PieceStore> = vec![&between];
            through.extend(boxes.iter().skip(1));
            c.syncer().unwrap().sync_at(&through, days(1)).map_err(|e| e.to_string())
        };
        let (mut a, mut new) = others.into_inner().unwrap();
        if a.list(&T, 10).is_empty() {
            continue; // the others did not act: the sync was over before
        }
        sync(&mut b, &boxes, days(1));
        let synced = a.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string());
        a.refresh().unwrap();
        let shown = a.list(&T, 10).into_iter().filter(|id| a.text(&T, *id, A).as_deref() == Some("of a")).count();
        let more = a.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, "more");
        });
        if shown != 1 || more.is_err() {
            // and with the new one gone for good?
            for _ in 0..3 {
                for db in [&mut a, &mut b, &mut c] {
                    let _ = db.syncer().unwrap().sync_at(&boxes, days(1));
                    db.refresh().unwrap();
                }
            }
            let later = [&a, &b, &c].map(|db| db.list(&T, 10).into_iter().filter_map(|id| db.text(&T, id, A)).collect::<Vec<_>>());
            for _ in 0..2 {
                for db in [&mut new, &mut a, &mut b, &mut c] {
                    let _ = db.syncer().unwrap().sync_at(&boxes, days(1));
                    db.refresh().unwrap();
                }
            }
            let back = [&a, &b, &c, &new].map(|db| db.list(&T, 10).into_iter().filter_map(|id| db.text(&T, id, A)).collect::<Vec<_>>());
            wrong.push(format!("two boxes {two}, before call {call}, c {said:?}, a {synced:?}: its own note is shown {shown} times, writing says {:?}; after three more rounds {later:?}, once the new one is back {back:?}, it is asked {}", more.map_err(|e| e.to_string()), new.unsent().len()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A folder is put back from a copy made between two syncs, and a page is
/// rewritten there as it was since the copy, in other words; another device
/// settles in the middle of its next sync. The new words are shown, or the
/// person is asked about them. The names of logs are drawn, and every other
/// one is before the other
#[test]
fn new_words_on_a_folder_put_back_are_shown_or_asked_about() {
    let page = [7; 16];
    let mut wrong = Vec::new();
    for call in (0..40).flat_map(|call| [call; 4]) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut a, mut b, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&at, 13));
        let say = |db: &mut Db, words: &str| db.edit(&T, |e| e.put(page, A, words)).unwrap();
        add(&mut b, "of b");
        sync(&mut b, &boxes, days(1));
        sync(&mut c, &boxes, days(1));
        a.checkpoint(&boxes).unwrap();
        sync(&mut c, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open(&at, 13);
        c.checkpoint(&boxes).unwrap();
        say(&mut c, "old words");
        sync(&mut c, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
        drop(c);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut c = open(&at, 13);
        say(&mut c, "new words");
        {
            let there = &boxes;
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(|| b.checkpoint(there).unwrap()))) };
            let _ = c.syncer().unwrap().sync_at(&[&between], days(1));
        }
        c.refresh().unwrap();
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
            sync(&mut c, &boxes, days(1));
        }
        let shows = c.text(&T, page, A);
        let asked = c.unsent().iter().any(|u| u.value.as_deref() == Some(b"new words"));
        if shows.as_deref() != Some("new words") && !asked {
            wrong.push(format!("before call {call}: {shows:?}, and {:?} on a, asked {:?}", a.text(&T, page, A), c.unsent()));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A new device with a note of its own joins in the middle of the sync in which
/// a checkpoint settles, and its next sync breaks off anywhere. Its note stays
/// shown, and it may write on
#[test]
fn a_newcomers_notes_stay_wherever_its_next_sync_breaks_off() {
    let mut wrong = Vec::new();
    for (call, cut) in [8, 14, 20].into_iter().flat_map(|c| (4..34).map(move |cut| (c, cut))) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (mut a, mut c, mut new) = (open(&d.path().join("a"), 11), open(&d.path().join("c"), 13), open(&d.path().join("new"), 14));
        let id = c.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, "to go");
            id
        });
        let id = id.unwrap();
        c.edit(&T, |e| e.delete(id)).unwrap();
        sync(&mut c, &boxes, days(1));
        add(&mut new, "of the new one");
        a.checkpoint(&boxes).unwrap();
        c.checkpoint(&boxes).unwrap();
        {
            let there = &boxes;
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(|| sync(&mut new, there, days(1))))) };
            let _ = a.syncer().unwrap().sync_at(&[&between], days(1));
        }
        let said = new.syncer().unwrap().sync_at(&[&Going(&place, cut.into())], days(1)).map_err(|e| e.to_string());
        new.refresh().unwrap();
        let more = new.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, "more");
        });
        let shown = new.list(&T, 10).into_iter().filter_map(|id| new.text(&T, id, A)).collect::<Vec<_>>();
        let asked = new.unsent().iter().any(|u| u.value.as_deref() == Some(b"of the new one"));
        if more.is_err() || !asked && !shown.iter().any(|t| t == "of the new one") {
            for _ in 0..2 {
                sync(&mut new, &boxes, days(1));
                sync(&mut a, &boxes, days(1));
            }
            let later = new.list(&T, 10).into_iter().filter_map(|id| new.text(&T, id, A)).collect::<Vec<_>>();
            let later = (later, new.unsent().iter().filter_map(|u| u.value.clone()).map(|v| String::from_utf8_lossy(&v).into_owned()).collect::<Vec<_>>());
            wrong.push(format!("joined before call {call}, broken off after {cut}, {said:?}: shows {shown:?}, asked {asked}, after whole syncs shows and asks {later:?}, writes {:?}", more.map_err(|e| e.to_string())));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder is copied with a note in it. That goes up in a second try, the
/// first broken off, joined with what was written since on others' notes; then
/// the copy is put back, and the next sync breaks off anywhere. Gives where the
/// note was not shown or nothing more could be written, and where the play in
/// the copy was not counted once and nobody asked
fn a_copy_that_went_up_joined_is_put_back() -> [Vec<String>; 2] {
    let (mut wrong, mut twice) = (Vec::new(), Vec::new());
    for (two, tries, calls) in (0..36).chain([1000]).flat_map(|c| [(false, false, c), (false, true, c), (true, false, c), (true, true, c)]) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let second = Once(DirStore::create_local(&d.path().join("second")).unwrap());
        let boxes: Vec<&dyn PieceStore> = if two { vec![&place, &second] } else { vec![&place] };
        let through = |c: &mut Db, calls: i64| {
            let first = Going(&place, calls.into());
            let mut boxes: Vec<&dyn PieceStore> = vec![&first];
            if two {
                boxes.push(&second);
            }
            c.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string())
        };
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut b, mut c) = (open(&d.path().join("b"), 12), open(&at, 13));
        add(&mut c, "in the copy");
        c.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open(&at, 13);
        add(&mut b, "of b");
        sync(&mut b, &boxes, days(1));
        if tries {
            let _ = through(&mut c, 3);
            c.refresh().unwrap();
        }
        add(&mut b, "of b, more");
        sync(&mut b, &boxes, days(1));
        sync(&mut c, &boxes, days(1));
        add(&mut c, "since");
        sync(&mut c, &boxes, days(1));
        drop(c);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut c = open(&at, 13);
        let said = through(&mut c, calls);
        c.refresh().unwrap();
        let shows = |c: &Db| c.list(&T, 10).into_iter().filter_map(|id| c.text(&T, id, A)).collect::<Vec<_>>();
        let shown = shows(&c);
        let more = c.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, "more");
        });
        sync(&mut c, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
        let plays = [&b, &c].map(|db| db.total(&T, [7; 16], PLAYS));
        let when = format!("two boxes {two}, a try before {tries}, broken off after {calls}, {said:?}");
        if more.is_err() || !shown.iter().any(|t| t == "in the copy") {
            wrong.push(format!("{when}: shows {shown:?}, writes {:?}; after a whole sync {:?}", more.map_err(|e| e.to_string()), shows(&c)));
        }
        if plays != [1; 2] && c.unsent().is_empty() {
            twice.push(format!("{when}: after a whole sync {plays:?} plays of 1, nobody asked"));
        }
    }
    [wrong, twice]
}

#[test]
fn a_note_in_a_copy_stays_wherever_the_sync_of_the_folder_put_back_breaks_off() {
    let [wrong, _] = a_copy_that_went_up_joined_is_put_back();
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

#[test]
fn a_play_in_a_copy_is_counted_once_as_the_folder_is_put_back() {
    let [_, twice] = a_copy_that_went_up_joined_is_put_back();
    assert!(twice.is_empty(), "{} {twice:#?}", twice.len());
}

/// A folder is put back from an early copy, something is played there, and the
/// folder is copied once more before it syncs. Then it syncs, and the second
/// copy is put back too: the play is counted once, or the person is asked
#[test]
fn a_play_on_a_folder_put_back_twice_is_counted_once() {
    let song = [7; 16];
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, first, second) = (d.path().join("c"), d.path().join("first"), d.path().join("second"));
        let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
        let put_back = |from: &Path| {
            fs::remove_dir_all(&at).unwrap();
            copy_dir(from, &at);
            open(&at, 13)
        };
        let go = |offers: bool| match offers {
            true => open(&at, 13).checkpoint(&boxes).unwrap(),
            false => sync(&mut open(&at, 13), &boxes, days(1)),
        };
        drop(open(&at, 13));
        copy_dir(&at, &first);
        if on(0) {
            add(&mut a, "of a");
        }
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
        go(on(1));
        put_back(&first).edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        if on(2) {
            sync(&mut b, &boxes, days(1));
        }
        copy_dir(&at, &second);
        go(on(3));
        if on(4) {
            sync(&mut a, &boxes, days(1));
        }
        let mut c = put_back(&second);
        for _ in 0..3 {
            for db in [&mut c, &mut a, &mut b] {
                sync(db, &boxes, days(1));
            }
        }
        let total = [&a, &b, &c].map(|db| db.total(&T, song, PLAYS));
        if total != [1; 3] && c.unsent().is_empty() {
            wrong.push(format!("way {way:05b}: {total:?} of 1, nobody asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// Something is played, the folder is copied, and it is played again; both go up
/// joined into one, and a checkpoint settles over them. The folder is put back
/// from the copy, and there it is played a third time: three plays, on every
/// device
#[test]
fn plays_before_and_after_a_copy_put_back_are_counted_once() {
    let song = [7; 16];
    let mut wrong = Vec::new();
    for way in 0..16 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("a"), d.path().join("kept"));
        let play = |a: &mut Db| a.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        let (mut a, mut b, mut c) = (open(&at, 11), open(&d.path().join("b"), 12), open(&d.path().join("c"), 13));
        add(&mut c, "of c");
        sync(&mut c, &boxes, days(1));
        if on(0) {
            sync(&mut a, &boxes, days(1));
        }
        play(&mut a);
        drop(a);
        copy_dir(&at, &kept);
        let mut a = open(&at, 11);
        play(&mut a);
        sync(&mut a, &boxes, days(1));
        if on(1) {
            sync(&mut b, &boxes, days(1));
        }
        if on(2) {
            c.checkpoint(&boxes).unwrap();
            sync(&mut b, &boxes, days(1));
            a.checkpoint(&boxes).unwrap();
        }
        if on(3) {
            sync(&mut c, &boxes, days(1));
        }
        drop(a);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut a = open(&at, 11);
        // nobody puts a folder back and plays within the millisecond
        std::thread::sleep(Duration::from_millis(2));
        play(&mut a);
        for _ in 0..3 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(1));
            }
        }
        let asked: u64 = a.unsent().iter().filter(|u| u.field == "plays").map(|u| u64::from_le_bytes(u.value.clone().unwrap().try_into().unwrap())).sum();
        let total = [&a, &b, &c].map(|db| db.total(&T, song, PLAYS));
        // once a checkpoint settled over them the box looks the same as where a
        // second copy played (`a_play_only_a_second_copy_knows_...`): it may ask
        let may_ask = u64::from(on(2));
        if total.iter().any(|t| *t > 3 || t + asked < 3 || t + asked > 3 + may_ask) {
            wrong.push(format!("way {way:04b}: {total:?} of 3, asked about {asked}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

fn open_with(dir: &Path, who: u8, most: u64) -> Db {
    let mut ring = Ring::default();
    for g in 0..=most {
        // a change of keys keeps the naming key
        ring.gens.insert(g, GenKeys::from_secret([5; 32], &[6 + g as u8; 32]));
    }
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    Db::open(dir, keys, Box::new(|_| Standing::Now), Indexes::default()).unwrap()
}

/// The keys changed, and one device has the new ones already. A folder that has
/// not is put back from a copy, and its sync runs through: it may write on
#[test]
fn a_folder_put_back_before_it_has_the_new_keys_writes_on() {
    let mut wrong = Vec::new();
    for (one, two, early, writes) in [1, 4, 7].into_iter().flat_map(|x| [0, 8, 14, 20].map(|y| (x, y))).flat_map(|(x, y)| [(x, y, false, false), (x, y, false, true), (x, y, true, true)]) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        if early {
            drop(open(&at, 13));
            copy_dir(&at, &kept);
        }
        // it stays open from one sync to the next
        let c = std::sync::Mutex::new(Some(open(&at, 13)));
        let c_syncs = || sync(c.lock().unwrap().as_mut().unwrap(), &boxes, days(1));
        // another acts before that call of the sync
        let during = |db: &mut Db, offers: bool, call: i64, act: &(dyn Fn() + Sync)| {
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(act))) };
            match offers {
                true => db.checkpoint(&[&between]).unwrap(),
                false => sync(db, &[&between], days(1)),
            }
        };
        sync(&mut open(&d.path().join("a"), 11), &boxes, days(1));
        let mut a = open_with(&d.path().join("a"), 11, 1);
        let mut b = open(&d.path().join("b"), 12);
        add(&mut open(&d.path().join("e"), 14), "of e");
        during(&mut a, false, one, &|| {
            during(&mut open(&d.path().join("e"), 14), true, 7, &c_syncs);
            drop(c.lock().unwrap().take());
            if !early {
                copy_dir(&at, &kept);
            }
            *c.lock().unwrap() = Some(open(&at, 13));
        });
        during(&mut a, false, 0, &c_syncs);
        during(&mut b, true, two, &|| {
            drop(c.lock().unwrap().take());
            fs::remove_dir_all(&at).unwrap();
            copy_dir(&kept, &at);
            let mut back = open(&at, 13);
            if writes {
                add(&mut back, "before the sync");
            }
            *c.lock().unwrap() = Some(back);
            c_syncs();
        });
        let mut c = c.into_inner().unwrap().unwrap();
        let more = c.edit(&T, |e| e.put([9; 16], A, "of c")).map_err(|e| e.to_string());
        if more.is_err() {
            let mut later = Vec::new();
            for _ in 0..3 {
                later.push(c.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string()));
                sync(&mut a, &boxes, days(1));
            }
            let again = c.edit(&T, |e| e.put([9; 16], A, "again")).map_err(|e| e.to_string());
            wrong.push(format!("the others acted before calls {one} and {two}, copied before all {early}, wrote before the sync {writes}: {more:?}; then syncs say {later:?}, and writing {again:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// The keys change while devices write and settle, and a folder is put back
/// from a copy and opened again. What it shows is what it holds: the same as
/// once its read copy is gone, and as on the others
#[test]
fn the_read_copy_of_a_folder_put_back_lacks_no_note() {
    let mut wrong = Vec::new();
    for nested in 0..32 {
        let on = |bit: u32| nested >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("b"), d.path().join("kept"));
        let (mut a, mut b, mut c, mut e) = (open(&d.path().join("a"), 11), open(&at, 12), open(&d.path().join("c"), 13), open(&d.path().join("e"), 14));
        // another acts before that call of the sync, or before all of it
        let during = |db: &mut Db, offers: bool, call: i64, inside: bool, act: &mut (dyn FnMut() + Send)| {
            if !inside {
                act();
            }
            let act: Option<Box<dyn FnOnce() + Send>> = if inside { Some(Box::new(act)) } else { None };
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(act) };
            match offers {
                true => db.checkpoint(&[&between]).unwrap(),
                false => sync(db, &[&between], days(1)),
            }
        };
        add(&mut b, "of b");
        add(&mut a, "of a");
        b.checkpoint(&boxes).unwrap();
        during(&mut c, false, 13, on(0), &mut || sync(&mut e, &boxes, days(1)));
        sync(&mut a, &boxes, days(1));
        drop(b);
        copy_dir(&at, &kept);
        let mut b = open(&at, 12);
        drop(e);
        let mut e = open_with(&d.path().join("e"), 14, 1);
        during(&mut a, true, 15, on(1), &mut || sync(&mut c, &boxes, days(1)));
        add(&mut e, "of e");
        add(&mut c, "of c");
        during(&mut e, true, 28, on(2), &mut || c.checkpoint(&boxes).unwrap());
        during(&mut e, false, 4, on(3), &mut || sync(&mut b, &boxes, days(1)));
        drop(b);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut b = open(&at, 12);
        during(&mut b, false, 24, on(4), &mut || {
            add(&mut a, "of a, again");
        });
        let shows = |db: &Db| db.list(&T, 10).into_iter().filter_map(|id| db.text(&T, id, A)).collect::<BTreeSet<_>>();
        let shown = shows(&b);
        drop(b);
        let again = shows(&open(&at, 12));
        let to = d.path().join("without");
        copy_dir(&at, &to);
        fs::remove_file(to.join("view")).unwrap();
        let holds = shows(&open(&to, 12));
        if shown != holds || again != holds {
            // and once it has the keys too
            let mut b = open_with(&at, 12, 1);
            for _ in 0..3 {
                for db in [&mut b, &mut a, &mut c, &mut e] {
                    let _ = db.syncer().unwrap().sync_at(&boxes, days(1));
                    db.refresh().unwrap();
                }
            }
            wrong.push(format!("way {nested:05b}: shows {shown:?}, opened again {again:?}, and holds {holds:?}; later {:?} where e shows {:?}", shows(&b), shows(&e)));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// One device has the new keys and the others have not yet: they settle without
/// what it wrote. Its folder was put back from a copy meanwhile. In the end,
/// with the keys on all, what it wrote before the copy is there, or it is asked
#[test]
fn a_page_in_a_copy_is_not_lost_to_those_without_the_new_keys() {
    let page = [7; 16];
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut a, mut e) = (open(&d.path().join("a"), 11), open(&d.path().join("e"), 14));
        // another acts before that call of the sync, or before all of it
        let during = |db: &mut Db, offers: bool, call: i64, inside: bool, act: &mut (dyn FnMut() + Send)| {
            if !inside {
                act();
            }
            let act: Option<Box<dyn FnOnce() + Send>> = if inside { Some(Box::new(act)) } else { None };
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(act) };
            let _ = if offers { db.checkpoint(&[&between]) } else { db.syncer().unwrap().sync_at(&[&between], days(1)) };
            db.refresh().unwrap();
        };
        open(&at, 13).edit(&T, |e| e.put(page, A, "in the copy")).unwrap();
        let id = add(&mut a, "to go");
        a.edit(&T, |e| e.delete(id)).unwrap();
        sync(&mut a, &boxes, days(1));
        copy_dir(&at, &kept);
        during(&mut e, true, 10, on(0), &mut || during(&mut a, false, 1, on(1), &mut || {
            open_with(&at, 13, 1).checkpoint(&boxes).unwrap();
            fs::remove_dir_all(&at).unwrap();
            copy_dir(&kept, &at);
            if on(2) {
                add(&mut open_with(&at, 13, 1), "since");
            }
        }));
        during(&mut a, false, 8, on(3), &mut || sync(&mut open_with(&at, 13, 1), &boxes, days(1)));
        a.checkpoint(&boxes).unwrap();
        if on(4) {
            let _ = open(&d.path().join("b"), 12).syncer().unwrap().sync_at(&boxes, days(1));
        }
        for db in [&mut e, &mut a] {
            let _ = db.syncer().unwrap().sync_at(&boxes, days(1));
        }
        drop((a, e));
        let mut all = [("c", 13), ("a", 11), ("e", 14)].map(|(name, who)| open_with(&d.path().join(name), who, 1));
        for _ in 0..3 {
            for db in &mut all {
                sync(db, &boxes, days(1));
            }
        }
        let shows = all.each_ref().map(|db| db.text(&T, page, A));
        let asked = all[0].unsent().iter().any(|u| u.value.as_deref() == Some(b"in the copy"));
        if !asked && shows.iter().any(|s| s.as_deref() != Some("in the copy")) {
            wrong.push(format!("way {way:05b}: c, a and e show {shows:?}, asked {:?}", all[0].unsent().len()));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder is put back from a copy, and others settled a checkpoint since. The
/// first of two boxes goes in the middle of its first sync: it may write on all the
/// same
#[test]
fn a_folder_put_back_writes_on_wherever_its_first_sync_breaks_off() {
    let mut wrong = Vec::new();
    for way in 0..8 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let second = Once(DirStore::create_local(&d.path().join("second")).unwrap());
        let boxes: [&dyn PieceStore; 2] = [&place, &second];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut a, mut b, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&at, 13));
        add(&mut c, "of c");
        if on(0) {
            sync(&mut c, &boxes, days(1));
        }
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open(&at, 13);
        add(&mut a, "of a");
        if on(1) {
            sync(&mut b, &boxes, days(1));
        }
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
            sync(&mut c, &boxes, days(1));
            add(&mut c, "of c, more");
        }
        a.checkpoint(&boxes).unwrap();
        for _ in 0..3 {
            for db in [&mut c, &mut b, &mut a] {
                sync(db, &boxes, days(1));
            }
            if on(2) {
                add(&mut c, "of c, again");
            }
        }
        drop(c);
        for calls in 1..60 {
            let [there, beside] = ["box", "second"].map(|name| {
                let went = d.path().join(format!("{name}{calls}"));
                copy_dir(&d.path().join(name), &went);
                Once(DirStore::create_local(&went).unwrap())
            });
            fs::remove_dir_all(&at).unwrap();
            copy_dir(&kept, &at);
            let mut c = open(&at, 13);
            let broken = Going(&there, calls.into());
            if c.syncer().unwrap().sync_at(&[&broken, &beside], days(1)).is_ok() {
                break;
            }
            c.refresh().unwrap();
            if let Err(e) = c.edit(&T, |e| e.put([9; 16], A, "later")) {
                let later = c.syncer().unwrap().sync_at(&[&there, &beside], days(1)).map_err(|e| e.to_string());
                let again = c.edit(&T, |e| e.put([9; 16], A, "again")).map_err(|e| e.to_string());
                wrong.push(format!("way {way:03b}, after {calls} calls: {e}; the next whole sync says {later:?}, and writing {again:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// Notes are written one after the other, the folder is copied, and they go up
/// joined into one. Another has the new keys already and settles over them. The
/// folder is put back from the copy, without the new keys: its own notes stay on
/// its own screen, or the person is asked
#[test]
fn own_notes_in_a_copy_stay_though_a_checkpoint_has_the_new_keys() {
    let mut wrong = Vec::new();
    for (inner, outer) in (0..30).step_by(3).flat_map(|x| [8, 16, 24, 32].map(|y| (x, y))) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut a, mut b, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&at, 13));
        // another acts before that call of the sync
        let during = |db: &mut Db, call: i64, act: &mut (dyn FnMut() + Send)| {
            let acted = std::sync::atomic::AtomicBool::new(false);
            let mut once = || {
                if !acted.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    act();
                }
            };
            let done = {
                let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(&mut once))) };
                db.syncer().unwrap().sync_at(&[&between], days(1)).map_err(|e| e.to_string())
            };
            db.refresh().unwrap();
            // where the sync was done before that call: after it
            once();
            done
        };
        let lacks = |db: &Db| {
            let there: BTreeSet<String> = db.list(&T, 20).into_iter().filter_map(|id| db.text(&T, id, A)).collect();
            let asked: BTreeSet<Vec<u8>> = db.unsent().into_iter().filter_map(|u| u.value).collect();
            ["of c", "one", "two", "three"].into_iter().filter(|t| !there.contains(*t) && !asked.contains(t.as_bytes())).collect::<Vec<_>>()
        };
        sync(&mut c, &boxes, days(1));
        add(&mut b, "of b");
        b.checkpoint(&boxes).unwrap();
        sync(&mut a, &boxes, days(1));
        sync(&mut c, &boxes, days(1));
        add(&mut c, "of c");
        add(&mut a, "of a");
        sync(&mut c, &boxes, days(1));
        during(&mut b, 28, &mut || {
            a.checkpoint(&boxes).unwrap();
            during(&mut a, 2, &mut || {
                sync(&mut c, &boxes, days(1));
                add(&mut c, "one");
                add(&mut c, "two");
            }).unwrap();
        }).unwrap();
        during(&mut b, 39, &mut || { add(&mut c, "three"); }).unwrap();
        drop(c);
        copy_dir(&at, &kept);
        sync(&mut b, &boxes, days(1));
        let mut c = open(&at, 13);
        sync(&mut c, &boxes, days(1));
        c.edit(&T, |e| e.put([13; 16], A, "page")).unwrap();
        sync(&mut a, &boxes, days(1));
        sync(&mut c, &boxes, days(1));
        b.checkpoint(&boxes).unwrap();
        c.checkpoint(&boxes).unwrap();
        for db in [&a, &b, &c] {
            assert!(lacks(db).is_empty(), "not there before: {:?}", lacks(db));
        }
        drop((a, c));
        let mut a = open_with(&d.path().join("a"), 11, 1);
        sync(&mut a, &boxes, days(1));
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut c = open(&at, 13);
        let mut first = Ok(());
        {
            let mut act = || first = during(&mut c, inner, &mut || drop(b.checkpoint(&boxes)));
            let between = Between { of: &place, left: outer.into(), act: std::sync::Mutex::new(Some(Box::new(&mut act))) };
            a.checkpoint(&[&between]).unwrap();
        }
        let gone = lacks(&c);
        let writes = c.edit(&T, |e| e.put([9; 16], A, "later")).map_err(|e| e.to_string());
        drop((b, c));
        let (mut b, mut c) = (open_with(&d.path().join("b"), 12, 1), open_with(&at, 13, 1));
        for _ in 0..3 {
            for db in [&mut c, &mut a, &mut b] {
                sync(db, &boxes, days(1));
            }
        }
        let end = [&a, &b, &c].map(lacks);
        if !gone.is_empty() || writes.is_err() || end.iter().any(|l| !l.is_empty()) {
            wrong.push(format!("others before calls {inner} and {outer}: sync {first:?}; its own screen lacks {gone:?}, writing {writes:?}; with the keys on all, a, b and c lack {end:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A play, a copy, another play: both go up joined into one as another device
/// reads, which settles over them. The folder is put back from the copy and
/// something else is written there: two plays, on every device
#[test]
fn plays_joined_and_settled_are_counted_once_as_the_folder_is_put_back() {
    let song = [7; 16];
    let mut wrong = Vec::new();
    for (call, writes, pause) in (0..24).flat_map(|c| [(c, false, false), (c, false, true), (c, true, false), (c, true, true)]) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut a, mut b, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&at, 13));
        let wait = || std::thread::sleep(std::time::Duration::from_millis(if pause { 5 } else { 0 }));
        sync(&mut b, &boxes, days(1));
        add(&mut c, "of c");
        wait();
        c.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        wait();
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open(&at, 13);
        c.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        wait();
        {
            let act = || c.checkpoint(&boxes).unwrap();
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(act))) };
            sync(&mut b, &[&between], days(1));
            if between.act.lock().unwrap().is_some() {
                break; // that sync makes fewer calls
            }
        }
        drop(c);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut c = open(&at, 13);
        if writes {
            c.edit(&T, |e| e.put([13; 16], A, "page")).unwrap();
        }
        for _ in 0..3 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(1));
            }
        }
        let asked: u64 = c.unsent().iter().filter(|u| u.field == "plays").map(|u| u64::from_le_bytes(u.value.clone().unwrap().try_into().unwrap())).sum();
        let total = [&a, &b, &c].map(|db| db.total(&T, song, PLAYS));
        // where it cannot tell it may ask
        if total.iter().any(|t| *t > 2 || t + asked < 2) {
            wrong.push(format!("before call {call}, writes {writes}, pauses {pause}: {total:?} of 2, asked about {asked}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A play, a copy, and the first sync of all, which one of two boxes breaks off.
/// The folder is put back from the copy, and its next sync reaches only the
/// second box: the play is counted once
#[test]
fn a_play_is_counted_once_where_the_first_box_is_away_as_the_folder_is_put_back() {
    let song = [7; 16];
    let mut wrong = Vec::new();
    for (most, cut, first, writes) in (0..2).flat_map(|k| (0..30).flat_map(move |c| [(k, c, 0, true), (k, c, 0, false), (k, c, 1, true)])) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let second = Once(DirStore::create_local(&d.path().join("second")).unwrap());
        let boxes: [&dyn PieceStore; 2] = [&place, &second];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let mut b = open(&d.path().join("b"), 12);
        add(&mut b, "of b");
        sync(&mut b, &boxes, days(1));
        let mut c = open_with(&at, 13, most);
        c.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        drop(c);
        copy_dir(&at, &kept);
        let c = open_with(&at, 13, most);
        let _ = c.syncer().unwrap().sync_at(&[&place, &Going(&second, cut.into())], days(1));
        drop(c);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut c = open_with(&at, 13, most);
        if writes {
            c.edit(&T, |e| e.put([13; 16], A, "page")).unwrap();
        }
        let _ = c.syncer().unwrap().sync_at(&[&Going(&place, first.into()), &second], days(1));
        drop(b);
        let mut b = open_with(&d.path().join("b"), 12, most);
        for _ in 0..3 {
            for db in [&mut b, &mut c] {
                sync(db, &boxes, days(1));
            }
        }
        let asked: u64 = c.unsent().iter().filter(|u| u.field == "plays").map(|u| u64::from_le_bytes(u.value.clone().unwrap().try_into().unwrap())).sum();
        let total = [&b, &c].map(|db| db.total(&T, song, PLAYS));
        if total.iter().any(|t| *t > 1 || t + asked < 1) {
            wrong.push(format!("keys {most}, second box gone after {cut} calls, then the first after {first}, writes {writes}: {total:?} of 1, asked about {asked}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// An early copy of a folder is put back, and something is written there before
/// it syncs. Another device, which has the new keys already, settled over what
/// the folder's later self had sent. The folder may write on after its sync
#[test]
fn a_folder_written_on_before_its_sync_writes_on_after_it() {
    let mut wrong = Vec::new();
    for way in 0..16 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        drop(open(&at, 13));
        copy_dir(&at, &kept);
        let (mut b, mut c) = (open(&d.path().join("b"), 12), open(&at, 13));
        sync(&mut b, &boxes, days(1));
        sync(&mut open(&d.path().join("a"), 11), &boxes, days(1));
        let mut a = open_with(&d.path().join("a"), 11, u64::from(on(0)));
        {
            let act = || {
                c.edit(&T, |e| e.put([13; 16], A, "page")).unwrap();
                sync(&mut c, &boxes, days(1));
            };
            let call = [4, 1, 7, 10][way >> 1 & 3];
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(act))) };
            b.checkpoint(&[&between]).unwrap();
            assert!(between.act.lock().unwrap().is_none());
        }
        c.checkpoint(&boxes).unwrap();
        if on(3) {
            sync(&mut b, &boxes, days(1));
        }
        drop(c);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut c = open(&at, 13);
        c.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
        a.checkpoint(&boxes).unwrap();
        let first = c.syncer().unwrap().sync_at(&boxes, days(1)).map_err(|e| e.to_string());
        c.refresh().unwrap();
        if let Err(e) = c.edit(&T, |e| e.put([9; 16], A, "of c")) {
            let mut later = Vec::new();
            for _ in 0..3 {
                sync(&mut a, &boxes, days(1));
                let _ = c.syncer().unwrap().sync_at(&boxes, days(1));
                later.push(c.edit(&T, |e| e.put([9; 16], A, "again")).map_err(|e| e.to_string()));
            }
            wrong.push(format!("way {way:04b}: the sync says {first:?}, writing {e}, and after each later sync {later:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// Two copies of a folder. On the first something is played and it is copied
/// again before it syncs. The first copy is put back, something else is played
/// there, that goes up and a checkpoint settles over it. Then the second copy is
/// put back: its play is in nothing that went up. It is counted, or asked about
#[test]
fn a_play_only_a_second_copy_knows_is_counted_or_asked_about() {
    let song = [7; 16];
    let mut wrong = Vec::new();
    for way in 0..64 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, first, second) = (d.path().join("c"), d.path().join("first"), d.path().join("second"));
        let wait = || std::thread::sleep(std::time::Duration::from_millis(3));
        let put_back = |from: &Path| {
            fs::remove_dir_all(&at).unwrap();
            copy_dir(from, &at);
            open(&at, 13)
        };
        let play = |c: &mut Db| {
            c.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
            wait();
        };
        let (mut b, mut c) = (open(&d.path().join("b"), 12), open(&at, 13));
        add(&mut b, "of b");
        sync(&mut b, &boxes, days(1));
        let mut plays = 2;
        if on(0) {
            play(&mut c);
            plays += 1;
        }
        if on(1) {
            sync(&mut c, &boxes, days(1));
        }
        drop(c);
        copy_dir(&at, &first);
        let mut c = open(&at, 13);
        play(&mut c);
        if on(2) {
            add(&mut c, "beside it");
        }
        drop(c);
        copy_dir(&at, &second);
        let mut c = put_back(&first);
        play(&mut c);
        if on(3) {
            play(&mut c);
            plays += 1;
        }
        sync(&mut c, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
        if on(4) {
            c.checkpoint(&boxes).unwrap();
            for _ in 0..2 {
                sync(&mut b, &boxes, days(1));
                sync(&mut c, &boxes, days(1));
            }
        }
        drop(c);
        let mut c = put_back(&second);
        if on(5) {
            c.edit(&T, |e| e.put([13; 16], A, "page")).unwrap();
        }
        for _ in 0..3 {
            for db in [&mut c, &mut b] {
                sync(db, &boxes, days(1));
            }
        }
        let asked: u64 = c.unsent().iter().filter(|u| u.field == "plays").map(|u| u64::from_le_bytes(u.value.clone().unwrap().try_into().unwrap())).sum();
        let total = [&b, &c].map(|db| db.total(&T, song, PLAYS));
        if total.iter().any(|t| *t > plays || t + asked < plays) {
            wrong.push(format!("way {way:06b}: {total:?} of {plays}, asked about {asked}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// What a closed log of a device's own wrote is made again, as a checkpoint
/// settled without it. That sync breaks off at each call in turn, and the person
/// then changes the page and plays again: the page says the new words, both
/// plays count once, and nothing is gone
#[test]
fn what_is_made_again_of_a_closed_log_is_so_once_wherever_it_breaks_off() {
    let (page, song) = ([7; 16], [8; 16]);
    let mut wrong = Vec::new();
    for (way, cut) in (0..8).flat_map(|w| (w % 5..64).step_by(9).map(move |c| (w, c))) {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut a, mut e) = (open(&d.path().join("a"), 11), open(&d.path().join("e"), 14));
        // another acts before that call of the sync
        let during = |db: &mut Db, offers: bool, call: i64, act: &mut (dyn FnMut() + Send)| {
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(act))) };
            let _ = if offers { db.checkpoint(&[&between]) } else { db.syncer().unwrap().sync_at(&[&between], days(1)) };
            db.refresh().unwrap();
            assert!(between.act.lock().unwrap().is_none());
        };
        let mut c = open(&at, 13);
        c.edit(&T, |e| e.put(page, A, "in the copy")).unwrap();
        c.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        drop(c);
        let id = add(&mut a, "to go");
        a.edit(&T, |e| e.delete(id)).unwrap();
        sync(&mut a, &boxes, days(1));
        copy_dir(&at, &kept);
        during(&mut e, true, 10, &mut || {
            open_with(&at, 13, 1).checkpoint(&boxes).unwrap();
            fs::remove_dir_all(&at).unwrap();
            copy_dir(&kept, &at);
            add(&mut open_with(&at, 13, 1), "since");
            sync(&mut a, &boxes, days(1));
        });
        during(&mut a, false, 8, &mut || sync(&mut open_with(&at, 13, 1), &boxes, days(1)));
        a.checkpoint(&boxes).unwrap();
        for db in [&mut e, &mut a] {
            let _ = db.syncer().unwrap().sync_at(&boxes, days(1));
        }
        drop((a, e));
        let mut c = open_with(&at, 13, 1);
        let whole = c.syncer().unwrap().sync_at(&[&Going(&place, cut.into())], days(1)).is_ok();
        c.refresh().unwrap();
        if on(0) {
            drop(c);
            c = open_with(&at, 13, 1);
        }
        let mut said = "in the copy";
        if on(1) && !c.unsent().iter().any(|u| u.value.as_deref() == Some(said.as_bytes())) {
            c.edit(&T, |e| e.put(page, A, "new words")).unwrap();
            said = "new words";
        }
        let plays = if on(2) { 2 } else { 1 };
        if on(2) {
            c.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        }
        let [mut a, mut e] = [("a", 11), ("e", 14)].map(|(name, who)| open_with(&d.path().join(name), who, 1));
        for _ in 0..3 {
            for db in [&mut c, &mut a, &mut e] {
                sync(db, &boxes, days(1));
            }
        }
        let words = [&c, &a, &e].map(|db| db.text(&T, page, A));
        let total = [&c, &a, &e].map(|db| db.total(&T, song, PLAYS));
        let asked: u64 = c.unsent().iter().filter(|u| u.field == "plays").map(|u| u64::from_le_bytes(u.value.clone().unwrap().try_into().unwrap())).sum();
        let ask = c.unsent().iter().any(|u| u.value.as_deref() == Some(said.as_bytes()));
        if !ask && words.iter().any(|w| w.as_deref() != Some(said)) || total.iter().any(|t| *t > plays || t + asked < plays) {
            wrong.push(format!("way {way:03b}, after {cut} calls: {words:?}, not {said:?}; plays {total:?} of {plays}, asked about {asked}"));
        }
        if whole {
            continue;
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// An early copy of a folder is put back, and a note is written and something
/// played there. Another device, which has the new keys already, settled over
/// what the folder's later self had sent. The folder syncs once without the new
/// keys and then gets them: the note and the play are there, or are asked about
#[test]
fn what_is_written_on_a_folder_put_back_outlasts_the_new_keys() {
    let song = [7; 16];
    let mut wrong = Vec::new();
    for way in 0..64 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let mut c = open(&at, 13);
        if on(0) {
            c.edit(&T, |e| e.put([13; 16], A, "early")).unwrap();
        }
        drop(c);
        copy_dir(&at, &kept);
        let (mut b, mut c) = (open(&d.path().join("b"), 12), open(&at, 13));
        sync(&mut b, &boxes, days(1));
        sync(&mut open(&d.path().join("a"), 11), &boxes, days(1));
        let mut a = open_with(&d.path().join("a"), 11, u64::from(on(1)));
        c.edit(&T, |e| e.put([13; 16], A, "page")).unwrap();
        c.checkpoint(&boxes).unwrap();
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
        drop(c);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut c = open(&at, 13);
        if on(2) {
            a.checkpoint(&boxes).unwrap();
        }
        add(&mut c, "a note");
        c.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        sync(&mut a, &boxes, days(1));
        if on(3) {
            let _ = c.syncer().unwrap().sync_at(&boxes, days(1));
        }
        if on(4) {
            let _ = c.checkpoint(&boxes);
        }
        if on(5) {
            let _ = b.syncer().unwrap().sync_at(&boxes, days(1));
        }
        c.refresh().unwrap();
        drop((a, b, c));
        let (mut a, mut b, mut c) = (open_with(&d.path().join("a"), 11, 1), open_with(&d.path().join("b"), 12, 1), open_with(&at, 13, 1));
        for _ in 0..3 {
            for db in [&mut c, &mut b, &mut a] {
                sync(db, &boxes, days(1));
            }
        }
        let note = [&a, &b, &c].map(|db| db.list(&T, 20).into_iter().any(|id| db.text(&T, id, A).as_deref() == Some("a note")));
        let ask = c.unsent().iter().any(|u| u.value.as_deref() == Some(b"a note"));
        let asked: u64 = c.unsent().iter().filter(|u| u.field == "plays").map(|u| u64::from_le_bytes(u.value.clone().unwrap().try_into().unwrap())).sum();
        let total = [&a, &b, &c].map(|db| db.total(&T, song, PLAYS));
        if !ask && note.contains(&false) || total.iter().any(|t| *t > 1 || t + asked < 1) {
            wrong.push(format!("way {way:06b}: the note is there {note:?}, asked about {ask}; plays {total:?} of 1, asked about {asked}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A guest is made a writer. Its folder was put back from a copy, so its sync
/// closes its old log. At each call of that sync in turn another device syncs
/// that still takes it for a guest, or for one who left, and may take what it
/// said of the list off the box. In the end all know better: every note is there
#[test]
fn one_taken_for_a_guest_while_it_closes_its_log_loses_no_note() {
    let of_c = SigningKey::from_bytes(&[13; 32]).verifying_key().to_bytes();
    let mut wrong = Vec::new();
    for (way, call) in (0..32).flat_map(|w| (w % 11..60).step_by(11).map(move |c| (w, c))) {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let second = Once(DirStore::create_local(&d.path().join("second")).unwrap());
        let boxes: Vec<&dyn PieceStore> = if on(0) { vec![&place, &second] } else { vec![&place] };
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let known = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut other = {
            let known = known.clone();
            let was = if on(1) { Standing::Before } else { Standing::Reads };
            let accepts = move |s: &[u8; 32]| if *s == of_c && !known.load(std::sync::atomic::Ordering::SeqCst) { was } else { Standing::Now };
            Db::open(&d.path().join("e"), keys(14), Box::new(accepts), Indexes::default()).unwrap()
        };
        let (mut a, mut c) = (open(&d.path().join("a"), 11), open(&at, 13));
        add(&mut a, "of a");
        sync(&mut a, &boxes, days(1));
        add(&mut c, "one");
        if on(2) {
            sync(&mut other, &boxes, days(1)); // it has joined already
        }
        sync(&mut c, &boxes, days(1));
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open(&at, 13);
        for text in ["two", "three"] {
            add(&mut c, text);
            sync(&mut c, &boxes, days(1));
        }
        if on(3) {
            sync(&mut a, &boxes, days(1));
        }
        drop(c);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut c = open(&at, 13);
        add(&mut c, "four");
        if on(4) {
            add(&mut c, "five");
        }
        add(&mut other, "of e");
        let acted = {
            let act = || {
                let _ = other.syncer().unwrap().sync_at(&boxes, days(1));
                other.refresh().unwrap();
                add(&mut other, "of e, again");
                let _ = other.syncer().unwrap().sync_at(&boxes, days(1));
            };
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(act))) };
            let all: Vec<&dyn PieceStore> = if on(0) { vec![&between, &second] } else { vec![&between] };
            let _ = c.syncer().unwrap().sync_at(&all, days(1));
            c.refresh().unwrap();
            let acted = between.act.lock().unwrap().is_none();
            acted
        };
        if !acted {
            continue; // that sync makes fewer calls
        }
        known.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut said = Vec::new();
        for round in 0..4 {
            for (name, db) in [("c", &mut c), ("a", &mut a), ("e", &mut other)] {
                if let Err(e) = db.syncer().unwrap().sync_at(&boxes, days(1)) {
                    said.push(format!("round {round} {name}: {e}"));
                }
                db.refresh().unwrap();
            }
        }
        let asked: BTreeSet<Vec<u8>> = c.unsent().into_iter().filter_map(|u| u.value).collect();
        let mut must = vec!["of a", "one", "two", "three", "four", "of e", "of e, again"];
        if on(4) {
            must.push("five");
        }
        for (name, db) in [("c", &c), ("a", &a), ("e", &other)] {
            let there: BTreeSet<String> = db.list(&T, 30).into_iter().filter_map(|id| db.text(&T, id, A)).collect();
            let lacks: Vec<&&str> = must.iter().filter(|m| !there.contains(**m) && !asked.contains(m.as_bytes())).collect();
            if !lacks.is_empty() {
                wrong.push(format!("way {way:05b}, before call {call}: {name} lacks {lacks:?}; {said:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// Two boxes. A folder is copied, writes on and reaches the first box alone. The
/// copy is put back, writes on, and reaches the second box alone. Then both are
/// reached: what each self had sent is there on every device, or asked about
#[test]
fn what_two_selves_of_a_folder_sent_to_a_box_each_is_all_there() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let second = Once(DirStore::create_local(&d.path().join("second")).unwrap());
        let boxes: [&dyn PieceStore; 2] = [&place, &second];
        let one: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut a, mut c) = (open(&d.path().join("a"), 11), open(&at, 13));
        add(&mut a, "of a");
        sync(&mut a, &boxes, days(1));
        add(&mut c, "one");
        if on(0) {
            sync(&mut c, &boxes, days(1));
        }
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open(&at, 13);
        add(&mut c, "two");
        if on(1) {
            sync(&mut c, &one, days(1));
        }
        add(&mut c, "three");
        sync(&mut c, &one, days(1));
        if on(2) {
            sync(&mut a, &boxes, days(1));
        }
        drop(c);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut c = open(&at, 13);
        add(&mut c, "four");
        if on(3) {
            add(&mut c, "five");
        }
        let _ = c.syncer().unwrap().sync_at(&[&Going(&place, 0.into()), &second], days(1));
        if on(4) {
            sync(&mut a, &boxes, days(1));
        }
        let mut said = Vec::new();
        for _ in 0..4 {
            for db in [&mut c, &mut a] {
                said.extend(db.syncer().unwrap().sync_at(&boxes, days(1)).err().map(|e| e.to_string()));
                db.refresh().unwrap();
            }
        }
        let asked: BTreeSet<Vec<u8>> = c.unsent().into_iter().filter_map(|u| u.value).collect();
        let must = ["of a", "one", "two", "three", "four", "five"];
        for (name, db) in [("c", &c), ("a", &a)] {
            let there: BTreeSet<String> = db.list(&T, 30).into_iter().filter_map(|id| db.text(&T, id, A)).collect();
            let lacks: Vec<&&str> = must.iter().filter(|m| (on(3) || **m != "five") && !there.contains(**m) && !asked.contains(m.as_bytes())).collect();
            if !lacks.is_empty() {
                wrong.push(format!("way {way:05b}: {name} lacks {lacks:?}; {said:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// Two boxes. A folder put back from a copy counts a play, is copied again, and
/// syncs while the first box is away, then with both. That second copy is put
/// back. The play was sent and is counted: it counts once
#[test]
fn a_play_sent_to_the_second_box_is_counted_once_as_the_folder_is_put_back_again() {
    let song = [77; 16];
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let second = Once(DirStore::create_local(&d.path().join("second")).unwrap());
        let boxes: [&dyn PieceStore; 2] = [&place, &second];
        let (at, kept, again) = (d.path().join("c"), d.path().join("kept"), d.path().join("again"));
        let (mut a, mut c) = (open(&d.path().join("a"), 11), open(&at, 13));
        add(&mut a, "of a");
        sync(&mut a, &boxes, days(1));
        if on(0) {
            sync(&mut c, &boxes, days(1));
        }
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open(&at, 13);
        add(&mut c, "one");
        sync(&mut c, &boxes, days(1));
        if on(1) {
            let _ = a.checkpoint(&boxes);
        }
        drop(c);
        let back = |from: &std::path::Path| {
            fs::remove_dir_all(&at).unwrap();
            copy_dir(from, &at);
            open(&at, 13)
        };
        let mut c = back(&kept);
        c.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        drop(c);
        copy_dir(&at, &again);
        let mut c = open(&at, 13);
        let _ = c.syncer().unwrap().sync_at(&[&Going(&place, 0.into()), &second], days(1));
        if on(2) {
            sync(&mut a, &boxes, days(1));
        }
        sync(&mut c, &boxes, days(1));
        if on(3) {
            sync(&mut a, &boxes, days(1));
        }
        c.refresh().unwrap();
        if c.total(&T, song, PLAYS) != 1 {
            wrong.push(format!("way {way:05b}: {} before it is put back", c.total(&T, song, PLAYS)));
        }
        drop(c);
        let mut c = back(&again);
        if on(4) {
            add(&mut c, "two");
        }
        let mut said = Vec::new();
        for _ in 0..4 {
            for db in [&mut c, &mut a] {
                said.extend(db.syncer().unwrap().sync_at(&boxes, days(1)).err().map(|e| e.to_string()));
                db.refresh().unwrap();
            }
        }
        let counts = [&c, &a].map(|db| db.total(&T, song, PLAYS));
        if counts.iter().any(|n| *n > 1) || counts[0] != counts[1] || counts[0] == 0 && c.unsent().is_empty() {
            wrong.push(format!("way {way:05b}: counts {counts:?}, asks about {}; {said:?}", c.unsent().len()));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// One box. A folder is copied, syncs, is put back from the copy, writes a note
/// that a whole sync sends and every device shows, and is put back from the same
/// copy again. The note is there still
#[test]
fn what_is_sent_between_two_returns_of_one_copy_is_all_there() {
    let mut wrong = Vec::new();
    for way in 0..128 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut a, mut c) = (open(&d.path().join("a"), 11), open(&at, 13));
        add(&mut a, "of a");
        sync(&mut a, &boxes, days(1));
        if on(0) {
            add(&mut c, "one"); // in the copy, not yet sent
        }
        if on(1) {
            sync(&mut c, &boxes, days(1)); // it has joined before the copy
        }
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open(&at, 13);
        if on(2) {
            add(&mut c, "two");
        }
        sync(&mut c, &boxes, days(1));
        let settle = |a: &mut Db, c: &mut Db| {
            for _ in 0..2 {
                let _ = a.checkpoint(&boxes);
                let _ = c.syncer().unwrap().sync_at(&boxes, days(1));
                c.refresh().unwrap();
                a.refresh().unwrap();
            }
            sync(a, &boxes, days(1));
        };
        if on(3) {
            settle(&mut a, &mut c);
        }
        let back = |c: Db| {
            drop(c);
            fs::remove_dir_all(&at).unwrap();
            copy_dir(&kept, &at);
            open(&at, 13)
        };
        let mut c = back(c);
        add(&mut c, "three");
        sync(&mut c, &boxes, days(1));
        if on(4) {
            settle(&mut a, &mut c);
        }
        sync(&mut a, &boxes, days(1));
        let shown = |db: &Db| db.list(&T, 30).into_iter().filter_map(|id| db.text(&T, id, A)).collect::<BTreeSet<String>>();
        let before = shown(&a).contains("three");
        let mut c = back(c);
        if on(5) {
            add(&mut c, "four");
        }
        if on(6) {
            let _ = a.checkpoint(&boxes);
        }
        let mut said = Vec::new();
        for _ in 0..4 {
            for db in [&mut c, &mut a] {
                said.extend(db.syncer().unwrap().sync_at(&boxes, days(1)).err().map(|e| e.to_string()));
                db.refresh().unwrap();
            }
        }
        let asked: BTreeSet<Vec<u8>> = c.unsent().into_iter().filter_map(|u| u.value).collect();
        let must = [(true, "of a"), (on(0), "one"), (on(2), "two"), (true, "three"), (on(5), "four")];
        for (name, db) in [("c", &c), ("a", &a)] {
            let there = shown(db);
            let lacks: Vec<&str> = must.iter().filter(|m| m.0 && !there.contains(m.1) && !asked.contains(m.1.as_bytes())).map(|m| m.1).collect();
            if !lacks.is_empty() {
                wrong.push(format!("way {way:07b}: {name} lacks {lacks:?}, a had shown \"three\": {before}; {said:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// One device has the new keys already and has joined with them; the others do
/// not, cannot read that, and settle a checkpoint that forgets a deleted note.
/// The one with the keys had sent notes meanwhile, and its folder is put back
/// from a copy made before the first of them went up. Once all have the keys,
/// every device shows them, or the person is asked
#[test]
fn what_was_sent_under_new_keys_shows_everywhere_though_the_folder_was_put_back() {
    let mut wrong = Vec::new();
    for way in 0..64 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (home, at, kept) = (d.path().join("a"), d.path().join("c"), d.path().join("kept"));
        let mut a = open_with(&home, 11, 0);
        if on(0) {
            add(&mut a, "of a");
        }
        sync(&mut a, &boxes, days(1));
        let mut c = open_with(&at, 13, 1);
        sync(&mut c, &boxes, days(1));
        if on(1) {
            add(&mut c, "one"); // in the copy, on no box yet
        }
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open_with(&at, 13, 1);
        if on(2) {
            sync(&mut c, &boxes, days(1));
        }
        add(&mut c, "two");
        sync(&mut c, &boxes, days(1));
        let id = add(&mut a, "forgotten");
        let _ = a.syncer().unwrap().sync_at(&boxes, days(1));
        a.edit(&T, |e| e.delete(id)).unwrap();
        for _ in 0..3 {
            let _ = a.checkpoint(&boxes);
            a.refresh().unwrap();
        }
        if on(3) {
            let _ = c.syncer().unwrap().sync_at(&boxes, days(1));
        }
        if !on(4) {
            drop(c);
            fs::remove_dir_all(&at).unwrap();
            copy_dir(&kept, &at);
            c = open_with(&at, 13, 1);
        }
        if on(5) {
            add(&mut c, "three");
        }
        drop(a);
        let mut a = open_with(&home, 11, 1);
        let mut said = Vec::new();
        for _ in 0..5 {
            for db in [&mut c, &mut a] {
                said.extend(db.syncer().unwrap().sync_at(&boxes, days(1)).err().map(|e| e.to_string()));
                db.refresh().unwrap();
            }
        }
        let asked: BTreeSet<Vec<u8>> = c.unsent().into_iter().filter_map(|u| u.value).collect();
        let must = [(on(0), "of a"), (on(1), "one"), (true, "two"), (on(5), "three")];
        for (name, db) in [("c", &c), ("a", &a)] {
            let there: BTreeSet<String> = db.list(&T, 30).into_iter().filter_map(|id| db.text(&T, id, A)).collect();
            let lacks: Vec<&str> = must.iter().filter(|m| m.0 && !there.contains(m.1) && !asked.contains(m.1.as_bytes())).map(|m| m.1).collect();
            if !lacks.is_empty() {
                wrong.push(format!("way {way:06b}: {name} lacks {lacks:?}; {said:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder was put back from a copy, so two batches stand on the box under one
/// number. Another device's sync breaks off at each call in turn, and may have
/// read but one of them. In the end it shows what the others do
#[test]
fn a_sync_that_read_one_of_two_batches_shows_the_same_in_the_end() {
    let mut wrong = Vec::new();
    for (way, cut) in (0..16).flat_map(|w| (4..40).map(move |c| (w, c))) {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut a, mut b, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&at, 13));
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
        let one = add(&mut c, "one");
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open(&at, 13);
        let two = add(&mut c, "two");
        c.edit(&T, |e| e.delete(one)).unwrap();
        sync(&mut c, &boxes, days(1));
        if on(0) {
            c.edit(&T, |e| e.delete(two)).unwrap();
            sync(&mut c, &boxes, days(1));
        }
        if on(1) {
            sync(&mut a, &boxes, days(1));
        }
        drop(c);
        fs::remove_dir_all(&at).unwrap();
        copy_dir(&kept, &at);
        let mut c = open(&at, 13);
        if on(2) {
            add(&mut c, "three");
        }
        let _ = c.syncer().unwrap().sync_at(&boxes, days(1));
        let _ = b.syncer().unwrap().sync_at(&[&Going(&place, cut.into())], days(1));
        if on(3) {
            b.refresh().unwrap();
        }
        for _ in 0..4 {
            for db in [&mut b, &mut c, &mut a] {
                let _ = db.syncer().unwrap().sync_at(&boxes, days(1));
                db.refresh().unwrap();
            }
        }
        let shown = [&a, &b, &c].map(|db| db.list(&T, 30).into_iter().filter_map(|id| db.text(&T, id, A)).collect::<BTreeSet<String>>());
        if shown[0] != shown[1] || shown[0] != shown[2] {
            wrong.push(format!("way {way:04b}, broken off at {cut}: a, b and c show {shown:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A device silent for long is set aside, and goes on in a new log. Silent there
/// too, it writes a note and sends it in the middle of the very sync by which
/// another sets that log aside. Then its folder is put back from a copy made
/// before it had that log. The note is there still
#[test]
fn what_a_new_log_sent_outlasts_its_folder_put_back() {
    let mut wrong = Vec::new();
    for (way, call) in (0..32).flat_map(|w| (0..60).map(move |k| (w, k))) {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (at, kept) = (d.path().join("c"), d.path().join("kept"));
        let (mut a, mut b, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12), open(&at, 13));
        add(&mut c, "one");
        for db in [&mut c, &mut a, &mut b] {
            sync(db, &boxes, days(1));
        }
        if on(0) {
            add(&mut c, "unsent");
        }
        drop(c);
        copy_dir(&at, &kept);
        let mut c = open(&at, 13);
        if on(1) {
            sync(&mut b, &boxes, days(60)); // not silent as c is
        }
        sync(&mut a, &boxes, days(200)); // hears nothing of c
        if on(2) {
            let _ = a.checkpoint(&boxes);
        }
        let _ = c.syncer().unwrap().sync_at(&boxes, days(200));
        c.refresh().unwrap();
        sync(&mut b, &boxes, days(200)); // hears of the new log
        if on(3) {
            sync(&mut a, &boxes, days(390));
        }
        add(&mut c, "two");
        let mut c = Some(c);
        let mut sent = false;
        let acted = {
            let act = || {
                let was = c.take().unwrap();
                sent = was.syncer().unwrap().sync_at(&boxes, days(400)).is_ok();
                drop(was);
                fs::remove_dir_all(&at).unwrap();
                copy_dir(&kept, &at);
                c = Some(open(&at, 13));
            };
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(act))) };
            let _ = b.syncer().unwrap().sync_at(&[&between], days(400));
            let acted = between.act.lock().unwrap().is_none();
            acted
        };
        if !acted || !sent {
            continue;
        }
        let mut c = c.unwrap();
        if on(4) {
            let _ = b.checkpoint(&boxes);
        }
        let mut said = Vec::new();
        for _ in 0..5 {
            for db in [&mut a, &mut b, &mut c] {
                said.extend(db.syncer().unwrap().sync_at(&boxes, days(400)).err().map(|e| e.to_string()));
                db.refresh().unwrap();
            }
        }
        let asked: BTreeSet<Vec<u8>> = c.unsent().into_iter().filter_map(|u| u.value).collect();
        for (name, db) in [("a", &a), ("b", &b), ("c", &c)] {
            let there: BTreeSet<String> = db.list(&T, 30).into_iter().filter_map(|id| db.text(&T, id, A)).collect();
            let lacks: Vec<&str> = ["one", "two"].into_iter().filter(|m| !there.contains(*m) && !asked.contains(m.as_bytes())).collect();
            if !lacks.is_empty() {
                wrong.push(format!("way {way:05b}, before call {call}: {name} lacks {lacks:?}; {said:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// What two devices write apart in one record, one of them before it moves to a
/// new log: a password set on both is there twice for the person to choose from
/// ([`Kept`]), and a tag taken out by one that did not know the other had put it back
/// is there ([`Set`]), and
/// what was said last stands ([`Latest`])
#[test]
fn what_is_made_again_in_a_new_log_takes_nothing_it_had_not_seen() {
    const CODE: Kept = Kept::new("code");
    const TAGS: Set = Set::new("tags");
    let mut wrong = Vec::new();
    // the second device goes on in the log it had; finds the first box away as
    // it joins; is away for so long that it was set aside; its folder is put
    // back from a copy; it finds the second box away as it joins;
    // it joins where the others have cleaned up a deleted note
    for way in ["none", "first box away", "away for long", "put back", "second box away", "joins late"] {
        let d = tempfile::TempDir::new().unwrap();
        let (one, two) = (Once(DirStore::create_local(&d.path().join("one")).unwrap()), Once(DirStore::create_local(&d.path().join("two")).unwrap()));
        let both: [&dyn PieceStore; 2] = [&one, &two];
        let (home, kept) = (d.path().join("b"), d.path().join("copy"));
        let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&home, 12));
        let id = [1; 16];
        let mut now = days(1);
        let joins = way.ends_with("box away") || way == "joins late";
        if !joins {
            a.edit(&T, |e| e.add(id, TAGS, "tag")).unwrap();
            for _ in 0..2 {
                sync(&mut a, &both, now);
                sync(&mut b, &both, now);
            }
        }
        if way == "put back" {
            drop(b);
            copy_dir(&home, &kept);
            b = open(&home, 12);
            add(&mut b, "a note");
            sync(&mut b, &both, now);
            drop(b);
            fs::remove_dir_all(&home).unwrap();
            copy_dir(&kept, &home);
            b = open(&home, 12);
        }
        let mut c = open(&d.path().join("c"), 13);
        if way == "joins late" {
            let note = add(&mut a, "a note");
            for n in 0..8 {
                if n == 2 {
                    a.edit(&T, |e| e.delete(note)).unwrap();
                }
                for db in [&mut a, &mut c] {
                    sync(db, &both, now);
                    let _ = db.checkpoint(&both);
                }
            }
            assert!(!a.store().unwrap().replica.settled().unwrap().floor.is_empty(), "nothing was cleaned up");
        }
        // neither has seen what the other writes here
        b.edit(&T, |e| {
            e.put(id, CODE, "of b");
            e.put(id, LEFT, "earlier");
            e.remove(id, TAGS, "tag");
        }).unwrap();
        std::thread::sleep(Duration::from_millis(2));
        a.edit(&T, |e| {
            e.put(id, CODE, "of a");
            e.put(id, LEFT, "later");
            e.add(id, TAGS, "tag");
        }).unwrap();
        if way == "away for long" {
            for n in [100, 200, 300, 400] {
                now = days(n);
                sync(&mut a, &both, now);
            }
        }
        sync(&mut a, &both, now);
        let away = Going(&one, 0.into());
        match way {
            "first box away" => drop(b.syncer().unwrap().sync_at(&[&away, &two], now)),
            "second box away" => drop(b.syncer().unwrap().sync_at(&[&one], now)),
            _ => {}
        }
        b.refresh().unwrap();
        for _ in 0..4 {
            sync(&mut b, &both, now);
            sync(&mut a, &both, now);
        }
        let asked: Vec<String> = b.unsent().into_iter().map(|u| format!("{} {:?} {:?}", u.field, String::from_utf8_lossy(&u.member), u.value.map(|v| String::from_utf8_lossy(&v).into_owned()))).collect();
        for (name, db) in [("a", &a), ("b", &b)] {
            let (codes, tags) = (db.kept(&T, id, CODE), db.members(&T, id, TAGS));
            if codes.len() != 2 && !asked.iter().any(|a| a.starts_with("code")) || tags.is_empty() {
                wrong.push(format!("{way}: {name} shows the codes {codes:?} and the tags {tags:?}; asked {asked:?}"));
            }
            if db.text(&T, id, LEFT).as_deref() != Some("later") {
                wrong.push(format!("{way}: {name} is where it was left {:?}", db.text(&T, id, LEFT)));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A folder is put back from a copy, and its next sync breaks off at each call
/// in turn. A password written then is there at once ([`Kept`]), though another
/// device replaced the one this device had written under the same number
#[test]
fn a_password_written_after_a_folder_is_put_back_shows_at_once() {
    const CODE: Kept = Kept::new("code");
    let id = [1; 16];
    let mut wrong = Vec::new();
    for (offers, call) in [false, true].into_iter().flat_map(|o| (0..30).map(move |c| (o, c))) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let (home, kept) = (d.path().join("b"), d.path().join("copy"));
        let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&home, 12));
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
            sync(&mut b, &boxes, days(1));
        }
        drop(b);
        copy_dir(&home, &kept);
        let mut b = open(&home, 12);
        let put = |db: &mut Db, code: &str| db.edit(&T, |e| e.put(id, CODE, code)).unwrap();
        put(&mut b, "first");
        sync(&mut b, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
        put(&mut a, "second");
        sync(&mut a, &boxes, days(1));
        drop(b);
        fs::remove_dir_all(&home).unwrap();
        copy_dir(&kept, &home);
        let mut b = open(&home, 12);
        let going = Going(&place, call.into());
        let _ = match offers {
            true => b.checkpoint(&[&going]),
            false => b.syncer().unwrap().sync_at(&[&going], days(1)),
        };
        b.refresh().unwrap();
        put(&mut b, "third");
        let there = b.kept(&T, id, CODE);
        if !there.contains(&"third".to_string()) {
            wrong.push(format!("offers {offers}, cut at {call}: shows {there:?}"));
        }
        for _ in 0..3 {
            sync(&mut b, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        for (name, db) in [("a", &a), ("b", &b)] {
            let there = db.kept(&T, id, CODE);
            let asked = b.unsent().iter().any(|u| u.value.as_deref() == Some(b"third"));
            if !there.contains(&"third".to_string()) && !asked {
                wrong.push(format!("offers {offers}, cut at {call}: in the end {name} shows {there:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A record is deleted and one device has cleaned it up already. It is written
/// there again, as from a window still open: after some syncs every device
/// shows the same
#[test]
fn what_is_written_where_a_record_was_cleaned_up_shows_the_same_everywhere() {
    let mut wrong = Vec::new();
    for (way, writer) in (0..4).flat_map(|w| (0..3).map(move |d| (w, d))) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let mut all: Vec<Db> = (0..3).map(|i| open(&d.path().join(i.to_string()), 11 + i)).collect();
        let round = |all: &mut Vec<Db>| all.iter_mut().for_each(|db| sync(db, &boxes, days(1)));
        let id = add(&mut all[0], "one");
        round(&mut all);
        round(&mut all);
        all[0].edit(&T, |e| e.delete(id)).unwrap();
        round(&mut all);
        round(&mut all);
        // the clean-up is offered, and one or all go on
        for i in 0..=way {
            all[i % 3].checkpoint(&boxes).unwrap();
            all[i % 3].refresh().unwrap();
        }
        all[writer].edit(&T, |e| e.put(id, A, "written on")).unwrap();
        for _ in 0..6 {
            round(&mut all);
        }
        let shows: Vec<Option<String>> = all.iter().map(|db| db.text(&T, id, A).filter(|_| db.list(&T, 9).contains(&id))).collect();
        let settled: Vec<bool> = all.iter().map(|db| db.store().unwrap().replica.settled().is_some_and(|c| !c.floor.is_empty())).collect();
        if shows.iter().any(|s| *s != shows[0]) {
            wrong.push(format!("way {way}, writer {writer}: {shows:?}, cleaned up {settled:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A record is deleted and one device has cleaned it up already. It is written
/// there again, as from a window still open. Each app is closed as a sync ends,
/// before it has read what that brought: opened again, all show the same
#[test]
fn what_is_written_where_a_record_was_cleaned_up_shows_everywhere_though_the_app_closes() {
    let mut wrong = Vec::new();
    for (way, writer) in (0..4).flat_map(|w| (0..3).map(move |d| (w, d))) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let mut all: Vec<Db> = (0..3).map(|i| open(&d.path().join(i.to_string()), 11 + i)).collect();
        let round = |all: &mut Vec<Db>| all.iter_mut().for_each(|db| sync(db, &boxes, days(1)));
        let id = add(&mut all[0], "one");
        round(&mut all);
        round(&mut all);
        all[0].edit(&T, |e| e.delete(id)).unwrap();
        round(&mut all);
        round(&mut all);
        // the clean-up is offered, and one or all go on
        for i in 0..=way {
            all[i % 3].checkpoint(&boxes).unwrap();
            all[i % 3].refresh().unwrap();
        }
        all[writer].edit(&T, |e| e.put(id, A, "written on")).unwrap();
        for _ in 0..6 {
            for i in 0..3 {
                all[i].syncer().unwrap().sync_at(&boxes, days(1)).unwrap();
                drop(all.remove(i));
                all.insert(i, open(&d.path().join(i.to_string()), 11 + i as u8));
            }
        }
        all.iter_mut().for_each(|db| db.refresh().unwrap());
        let shows: Vec<Option<String>> = all.iter().map(|db| db.text(&T, id, A).filter(|_| db.list(&T, 9).contains(&id))).collect();
        let settled: Vec<bool> = all.iter().map(|db| db.store().unwrap().replica.settled().is_some_and(|c| !c.floor.is_empty())).collect();
        if shows.iter().any(|s| *s != shows[0]) {
            wrong.push(format!("way {way}, writer {writer}: {shows:?}, cleaned up {settled:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A record without a text is deleted and cleaned up while another device names
/// it, and a third brings it back: all show the same name in the end
#[test]
fn a_record_named_and_brought_back_shows_the_same_everywhere() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let id = [9; 16];
        let mut all: Vec<Db> = (0..3).map(|i| open(&d.path().join(i.to_string()), 11 + i)).collect();
        let offer = |db: &mut Db| {
            db.checkpoint(&boxes).unwrap();
            db.refresh().unwrap();
        };
        if on(0) {
            all.iter_mut().for_each(|db| sync(db, &boxes, days(1)));
        }
        all[2].edit(&T, |e| e.restore(id)).unwrap();
        all[2].edit(&T, |e| e.delete(id)).unwrap();
        sync(&mut all[2], &boxes, days(1));
        sync(&mut all[1], &boxes, days(1));
        offer(&mut all[0]);
        all[1].edit(&T, |e| e.put(id, A, "named")).unwrap();
        if on(1) {
            sync(&mut all[1], &boxes, days(1));
        }
        if on(2) {
            offer(&mut all[2]);
        }
        if on(3) {
            offer(&mut all[1]);
        }
        if on(4) {
            sync(&mut all[0], &boxes, days(1));
        }
        all[0].edit(&T, |e| e.restore(id)).unwrap();
        for _ in 0..5 {
            all.iter_mut().for_each(|db| sync(db, &boxes, days(1)));
        }
        let shows: Vec<(bool, Option<String>)> = all.iter().map(|db| (db.list(&T, 9).contains(&id), db.text(&T, id, A))).collect();
        let held: Vec<Vec<String>> = all.iter().map(|db| db.store().unwrap().replica.cells().record("notes", &id).iter().map(|(k, _)| k.field.to_string()).collect()).collect();
        if shows.iter().any(|s| *s != shows[0]) {
            wrong.push(format!("way {way:05b}: {shows:?}; fields in the database {held:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A guest who wrote a note, was away for long and is a writer again is not
/// asked about the note where it shows already, nor about a play that counts:
/// added on the person's word, it would count twice
#[test]
fn a_writer_again_is_not_asked_about_what_it_shows() {
    let of_b = SigningKey::from_bytes(&[12; 32]).verifying_key().to_bytes();
    let mut wrong = Vec::new();
    for way in 0..64 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let reads = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut b = {
            let reads = reads.clone();
            let accepts = move |s: &[u8; 32]| if *s == of_b && reads.load(std::sync::atomic::Ordering::SeqCst) { Standing::Reads } else { Standing::Now };
            Db::open(&d.path().join("b"), keys(12), Box::new(accepts), Indexes::default()).unwrap()
        };
        let (mut a, mut c) = (open(&d.path().join("a"), 11), open(&d.path().join("c"), 13));
        add(&mut a, "of a");
        for db in [&mut a, &mut b, &mut c] {
            sync(db, &boxes, days(1));
        }
        add(&mut b, "of b");
        b.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
        if on(0) {
            sync(&mut b, &boxes, days(1));
        }
        reads.store(true, std::sync::atomic::Ordering::SeqCst);
        if on(1) {
            sync(&mut a, &boxes, days(48));
        }
        if on(2) {
            let _ = b.checkpoint(&boxes);
            b.refresh().unwrap();
        }
        if on(3) {
            sync(&mut b, &boxes, days(97));
        }
        if on(4) {
            sync(&mut a, &boxes, days(97));
        }
        for now in [150, 200] {
            sync(&mut a, &boxes, days(now));
            sync(&mut c, &boxes, days(now));
        }
        if on(5) {
            sync(&mut b, &boxes, days(200));
        }
        reads.store(false, std::sync::atomic::Ordering::SeqCst);
        for _ in 0..4 {
            for db in [&mut b, &mut a, &mut c] {
                let _ = db.syncer().unwrap().sync_at(&boxes, days(200));
                db.refresh().unwrap();
            }
        }
        let shows = |db: &Db| db.list(&T, 30).into_iter().any(|id| db.text(&T, id, A).as_deref() == Some("of b"));
        let asked = b.unsent().iter().any(|u| u.value.as_deref() == Some(b"of b"));
        let there = [shows(&a), shows(&b), shows(&c)];
        if asked && there.contains(&true) || !asked && there != [true; 3] {
            wrong.push(format!("way {way:06b}: shown {there:?}, asked {asked}"));
        }
        let more = b.unsent().iter().filter(|u| u.field == "plays").count() as u64;
        let total = [&a, &b, &c].map(|db| db.total(&T, [7; 16], PLAYS));
        if total.iter().any(|t| t + more != 1) {
            wrong.push(format!("way {way:06b}: {total:?} of 1 play, asked about {more} more"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A deleted note is brought back while another renames it, not having heard of
/// either. The new name stands everywhere, and beats the old whoever wrote more
#[test]
fn a_note_brought_back_keeps_the_name_another_gave_it_meanwhile() {
    let mut wrong = Vec::new();
    for way in 0..8 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let mut all: Vec<Db> = (0..3).map(|i| open(&d.path().join(i.to_string()), 11 + i)).collect();
        let round = |all: &mut [Db]| all.iter_mut().for_each(|db| sync(db, &boxes, days(1)));
        let id = add(&mut all[0], "old");
        all[0].edit(&T, |e| e.put(id, LEFT, "old")).unwrap();
        round(&mut all);
        round(&mut all);
        all[0].edit(&T, |e| e.delete(id)).unwrap();
        round(&mut all[..2]);
        round(&mut all[..2]);
        // a clean-up is offered over the deletion, which the third may have heard of
        all[0].checkpoint(&boxes).unwrap();
        round(&mut all[..2]);
        if on(0) {
            round(&mut all);
            round(&mut all);
        }
        for _ in 0..if on(1) { 5 } else { 0 } {
            add(&mut all[1], "more");
        }
        std::thread::sleep(Duration::from_millis(2));
        let rename = |db: &mut Db| db.edit(&T, |e| {
            if on(0) {
                e.restore(id);
            }
            e.put(id, A, "new");
            e.put(id, LEFT, "new");
        }).unwrap();
        let back = |db: &mut Db| db.edit(&T, |e| e.restore(id)).unwrap();
        rename(&mut all[2]);
        std::thread::sleep(Duration::from_millis(2));
        back(&mut all[1]);
        // and the next clean-up may come before or after they meet
        if on(2) {
            let _ = all[0].checkpoint(&boxes);
        }
        for _ in 0..4 {
            round(&mut all);
            let _ = all[0].checkpoint(&boxes);
        }
        for (i, db) in all.iter().enumerate() {
            let shows = (db.list(&T, 30).contains(&id), db.text(&T, id, A), db.text(&T, id, LEFT));
            if shows != (true, Some("new".into()), Some("new".into())) {
                wrong.push(format!("way {way:03b}: {i} shows {shows:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// Changes sent without an error under the old keys, after one with the new ones
/// closed their writer's log unheard: the folder put back from before them, they
/// are there again or are asked about
#[test]
fn what_was_sent_to_a_log_closed_unheard_outlasts_a_folder_put_back() {
    let mut wrong = Vec::new();
    for way in 0..16 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let mut b = open_with_keys(&home("b"), 12, 0);
        if on(0) {
            add(&mut b, "early");
        }
        sync(&mut b, &boxes, days(0));
        // the other has the new keys, and closes the log of one long silent
        let mut c = open_with_keys(&home("c"), 13, 1);
        sync(&mut c, &boxes, days(1));
        sync(&mut c, &boxes, days(190));
        sync(&mut c, &boxes, days(191));
        if on(1) {
            sync(&mut b, &boxes, days(191));
        }
        drop(b);
        copy_dir(&home("b"), &home("copy"));
        let mut b = open_with_keys(&home("b"), 12, 0);
        add(&mut b, "one");
        add(&mut b, "two");
        sync(&mut b, &boxes, days(191));
        drop(b);
        std::fs::remove_dir_all(home("b")).unwrap();
        copy_dir(&home("copy"), &home("b"));
        let mut b = open_with_keys(&home("b"), 12, 0);
        if on(2) {
            add(&mut b, "three");
        }
        if on(3) {
            sync(&mut c, &boxes, days(192));
        }
        drop(b);
        let mut b = open_with_keys(&home("b"), 12, 1);
        for _ in 0..5 {
            sync(&mut b, &boxes, days(192));
            sync(&mut c, &boxes, days(192));
        }
        for text in ["one", "two"] {
            let there = [&b, &c].map(|db| db.list(&T, 30).into_iter().any(|id| db.text(&T, id, A).as_deref() == Some(text)));
            let asked = b.unsent().iter().any(|u| u.value.as_deref() == Some(text.as_bytes()));
            if there != [true; 2] && !asked {
                wrong.push(format!("way {way:04b}: {text} shown {there:?}, not asked"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// One with the new keys closed another's log, unheard for want of them. Both
/// settle a checkpoint, each by its own list: what was written shows to both
#[test]
fn what_is_written_while_two_checkpoints_settle_shows_to_both() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let mut c = open_with_keys(&home("c"), 13, 0);
        add(&mut c, "first");
        sync(&mut c, &boxes, days(0));
        let mut b = open_with_keys(&home("b"), 12, 1);
        if on(0) {
            let _ = b.checkpoint(&boxes);
        }
        sync(&mut b, &boxes, days(1));
        if on(0) {
            let _ = b.checkpoint(&boxes);
        }
        sync(&mut b, &boxes, days(190));
        for _ in 0..if on(1) { 2 } else { 1 } {
            sync(&mut c, &boxes, days(191));
            let _ = c.checkpoint(&boxes);
        }
        add(&mut c, "later");
        if on(2) {
            sync(&mut c, &boxes, days(191));
        }
        for _ in 0..if on(3) { 2 } else { 1 } {
            let _ = b.checkpoint(&boxes);
            sync(&mut b, &boxes, days(191));
        }
        for _ in 0..if on(4) { 2 } else { 1 } {
            let _ = c.checkpoint(&boxes);
            sync(&mut c, &boxes, days(191));
        }
        drop(c);
        let mut c = open_with_keys(&home("c"), 13, 1);
        for _ in 0..5 {
            sync(&mut b, &boxes, days(192));
            sync(&mut c, &boxes, days(192));
        }
        let there = [&b, &c].map(|db| db.list(&T, 30).into_iter().filter_map(|id| db.text(&T, id, A)).collect::<Vec<_>>().len());
        if there != [2, 2] && c.unsent().is_empty() {
            wrong.push(format!("way {way:05b}: b and c show {there:?} notes of 2, same checkpoint {}", b.store().unwrap().replica.settled().map(|x| x.id()) == c.store().unwrap().replica.settled().map(|x| x.id())));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A play is under a checkpoint sealed with the new keys, and off the box. The
/// folder put back from before it was sent synced without those keys and could
/// not tell. Once it has them it sees that the play counts: no question stays
#[test]
fn a_play_under_a_checkpoint_not_yet_readable_is_not_asked_about_for_good() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0));
        let mut c = open_with_keys(&home("c"), 13, 0);
        c.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
        drop(c);
        copy_dir(&home("c"), &home("copy"));
        let mut c = open_with_keys(&home("c"), 13, 0);
        for db in [&mut a, &mut b, &mut c] {
            sync(db, &boxes, days(0));
        }
        if on(0) {
            add(&mut b, "of b");
        }
        b.checkpoint(&boxes).unwrap();
        for db in [&mut c, &mut a, &mut b] {
            sync(db, &boxes, days(1));
        }
        if on(1) {
            sync(&mut c, &boxes, days(1));
        }
        // the others agree to a second one, and the last to do so has new keys
        b.checkpoint(&boxes).unwrap();
        c.checkpoint(&boxes).unwrap();
        if on(2) {
            sync(&mut b, &boxes, days(1));
        }
        drop(a);
        let mut a = open_with_keys(&home("a"), 11, 1);
        for _ in 0..if on(3) { 2 } else { 1 } {
            sync(&mut a, &boxes, days(1));
            let _ = a.checkpoint(&boxes);
        }
        drop(c);
        std::fs::remove_dir_all(home("c")).unwrap();
        copy_dir(&home("copy"), &home("c"));
        if !on(4) {
            let c = open_with_keys(&home("c"), 13, 0);
            let _ = c.syncer().unwrap().sync_at(&boxes, days(2));
        }
        drop(b);
        let (mut b, mut c) = (open_with_keys(&home("b"), 12, 1), open_with_keys(&home("c"), 13, 1));
        for _ in 0..5 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(2));
            }
        }
        let total = [&a, &b, &c].map(|db| db.total(&T, [7; 16], PLAYS));
        let asked = c.unsent().iter().filter(|u| u.field == "plays").count() as u64;
        if total.iter().any(|t| t + asked != 1) {
            wrong.push(format!("way {way:05b}: {total:?} of 1 play, asked about {asked}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A log is closed in the very sync in the middle of which its writer, long
/// silent, sends its notes, and that sync ends without an error. All have the
/// same keys. The folder put back from between the notes, the later one is there
/// again or is asked about
#[test]
fn what_was_sent_as_its_log_was_closed_outlasts_a_folder_put_back() {
    let mut wrong = Vec::new();
    for call in 0..60i64 {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let there: &[&dyn PieceStore] = &[&place];
        let home = |n: &str| d.path().join(n);
        let (mut b, mut c) = (open(&home("b"), 12), open(&home("c"), 13));
        sync(&mut c, there, days(0));
        sync(&mut b, there, days(0));
        add(&mut c, "early");
        drop(c);
        copy_dir(&home("c"), &home("copy"));
        let mut c = open(&home("c"), 13);
        add(&mut c, "late");
        // a checkpoint has waited for it for long
        add(&mut b, "of b");
        b.checkpoint(there).unwrap();
        sync(&mut b, there, days(50));
        let sent = {
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(|| sync(&mut c, there, days(191))))) };
            sync(&mut b, &[&between], days(191));
            between.act.into_inner().unwrap().is_none()
        };
        drop(c);
        std::fs::remove_dir_all(home("c")).unwrap();
        copy_dir(&home("copy"), &home("c"));
        let mut c = open(&home("c"), 13);
        for _ in 0..4 {
            sync(&mut c, there, days(192));
            sync(&mut b, there, days(192));
        }
        for text in ["early", "late"] {
            let shown = [&b, &c].map(|db| db.list(&T, 30).into_iter().any(|id| db.text(&T, id, A).as_deref() == Some(text)));
            let asked = c.unsent().iter().any(|u| u.value.as_deref() == Some(text.as_bytes()));
            if sent && shown != [true; 2] && !asked {
                wrong.push(format!("call {call}: {text} shown {shown:?}, not asked"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// One who has the new keys first is put back from a copy, plays once and syncs:
/// the play is made again in a new log. Those without the keys then settle a
/// checkpoint that knows of neither log. The play is counted once
#[test]
fn a_play_made_again_is_not_made_again_for_a_checkpoint_of_others() {
    let mut wrong = Vec::new();
    for way in 0..64 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut c) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("c"), 13, 0));
        let mut b = open_with_keys(&home("b"), 12, 1);
        let old = add(&mut a, "of a");
        if on(0) {
            add(&mut b, "of b");
        }
        sync(&mut a, &boxes, days(0));
        sync(&mut c, &boxes, days(0));
        drop(b);
        copy_dir(&home("b"), &home("copy"));
        let mut b = open_with_keys(&home("b"), 12, 1);
        a.edit(&T, |e| e.delete(old)).unwrap();
        a.checkpoint(&boxes).unwrap();
        if on(1) {
            sync(&mut b, &boxes, days(0));
        }
        sync(&mut c, &boxes, days(0));
        if on(2) {
            let _ = b.checkpoint(&boxes);
        }
        add(&mut c, "of c");
        sync(&mut c, &boxes, days(0));
        drop(b);
        std::fs::remove_dir_all(home("b")).unwrap();
        copy_dir(&home("copy"), &home("b"));
        let mut b = open_with_keys(&home("b"), 12, 1);
        b.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
        if on(3) {
            sync(&mut a, &boxes, days(0));
        }
        sync(&mut b, &boxes, days(0));
        // a second checkpoint, of the two without the keys
        for _ in 0..if on(4) { 2 } else { 1 } {
            let _ = a.checkpoint(&boxes);
            sync(&mut c, &boxes, days(0));
        }
        if on(5) {
            sync(&mut b, &boxes, days(0));
        }
        drop((a, c));
        let (mut a, mut c) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("c"), 13, 1));
        for _ in 0..5 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(0));
            }
        }
        let total = [&a, &b, &c].map(|db| db.total(&T, [7; 16], PLAYS));
        let asked = b.unsent().iter().filter(|u| u.field == "plays").count() as u64;
        if total.iter().any(|t| t + asked != 1) {
            wrong.push(format!("way {way:06b}: {total:?} of 1 play, asked about {asked}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A page and then a note went up joined into one, in a sync that broke off once
/// a box had them. The folder is put back from between the two, and its next two
/// syncs break off, the last with the second box away. What a box has is there
/// again in the end or is asked about
#[test]
fn a_note_a_box_has_outlasts_a_folder_put_back_and_syncs_broken_off() {
    let mut wrong = Vec::new();
    for (sent, first, second) in [20i64, 999].into_iter().flat_map(|s| (12..24i64).step_by(4).flat_map(move |a| (26..50i64).step_by(2).map(move |b| (s, a, b)))) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let other = Once(DirStore::create_local(&d.path().join("second")).unwrap());
        let there: &[&dyn PieceStore] = &[&place, &other];
        let home = |n: &str| d.path().join(n);
        let (mut b, mut c) = (open(&home("b"), 12), open(&home("c"), 13));
        let mut a = open(&home("a"), 11);
        add(&mut b, "of b");
        for db in [&mut b, &mut a] {
            sync(db, there, days(0));
        }
        // a checkpoint has settled that knows nothing of the third
        b.checkpoint(there).unwrap();
        for _ in 0..2 {
            sync(&mut a, there, days(0));
            sync(&mut b, there, days(0));
        }
        add(&mut c, "page");
        drop(c);
        copy_dir(&home("c"), &home("copy"));
        let mut c = open(&home("c"), 13);
        add(&mut c, "note");
        let done = c.syncer().unwrap().sync_at(&[&Going(&place, sent.into()), &other], days(0)).is_ok();
        // whether a box has it: one who reads both sees it
        copy_dir(&d.path().join("box"), &home("box2"));
        copy_dir(&d.path().join("second"), &home("second2"));
        copy_dir(&home("b"), &home("w"));
        let (x, y) = (Once(DirStore::create_local(&home("box2")).unwrap()), Once(DirStore::create_local(&home("second2")).unwrap()));
        let mut w = open(&home("w"), 12);
        let _ = w.syncer().unwrap().sync_at(&[&x, &y], days(0));
        w.refresh().unwrap();
        let reached = w.list(&T, 30).into_iter().any(|id| w.text(&T, id, A).as_deref() == Some("note"));
        drop(c);
        std::fs::remove_dir_all(home("c")).unwrap();
        copy_dir(&home("copy"), &home("c"));
        let mut c = open(&home("c"), 13);
        for calls in [first, second] {
            let _ = c.syncer().unwrap().sync_at(&[&Going(&place, calls.into()), &Going(&other, if calls == first { 999 } else { 0 }.into())], days(0));
            c.refresh().unwrap();
        }
        for _ in 0..4 {
            sync(&mut c, there, days(0));
            sync(&mut b, there, days(0));
        }
        for text in ["page", "note"] {
            let shown = [&b, &c].map(|db| db.list(&T, 30).into_iter().any(|id| db.text(&T, id, A).as_deref() == Some(text)));
            if (done || reached) && shown != [true; 2] && !c.unsent().iter().any(|u| u.value.as_deref() == Some(text.as_bytes())) {
                wrong.push(format!("sent {sent} ok {done} reached {reached}, broken off at {first} and {second}: {text} shown {shown:?}, not asked"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {:#?}", wrong.len(), wrong);
}

/// A folder put back from before it joined, and without the new keys, writes a
/// note and syncs without an error: it and another show the note. A clean-up it
/// could not read, under the new keys, keeps the note's log from counting once
/// all read that. Put back once more, the note is made again or asked about
#[test]
fn a_note_that_missed_a_clean_up_outlasts_a_second_putting_back() {
    let mut wrong = Vec::new();
    for way in 0..64 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        drop(open_with_keys(&home("a"), 11, 0));
        copy_dir(&home("a"), &home("copy"));
        let (mut a, mut b, mut c) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0), open_with_keys(&home("c"), 13, 0));
        for db in [&mut a, &mut b, &mut c] {
            sync(db, &boxes, days(0));
        }
        let old = add(&mut a, "old");
        a.edit(&T, |e| e.delete(old)).unwrap();
        a.checkpoint(&boxes).unwrap();
        if on(5) {
            b.checkpoint(&boxes).unwrap();
        } else {
            sync(&mut b, &boxes, days(0));
        }
        for _ in 0..if on(0) { 2 } else { 1 } {
            c.checkpoint(&boxes).unwrap();
        }
        drop(b);
        let mut b = open_with_keys(&home("b"), 12, 1);
        sync(&mut a, &boxes, days(1));
        for _ in 0..if on(1) { 2 } else { 1 } {
            sync(&mut b, &boxes, days(if on(2) { 1 } else { 56 }));
        }
        let has = |db: &Db| db.list(&T, 30).into_iter().any(|id| db.text(&T, id, A).as_deref() == Some("new"));
        let mut shown = false;
        for time in 0..2 {
            drop(a);
            std::fs::remove_dir_all(home("a")).unwrap();
            copy_dir(&home("copy"), &home("a"));
            a = open_with_keys(&home("a"), 11, 0);
            if time == 0 {
                add(&mut a, "new");
                let now = days(56);
                match on(3) {
                    true => sync(&mut a, &boxes, now),
                    false => a.checkpoint(&boxes).unwrap(),
                }
                sync(&mut c, &boxes, now);
                shown = has(&a) && has(&c);
                if on(4) {
                    let _ = c.checkpoint(&boxes);
                    c.refresh().unwrap();
                    sync(&mut b, &boxes, now);
                }
            }
        }
        drop((a, c));
        let (mut a, mut c) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("c"), 13, 1));
        for _ in 0..5 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(60));
            }
        }
        let there = [&a, &b, &c].map(has);
        if shown && there != [true; 3] && !a.unsent().iter().any(|u| u.value.as_deref() == Some(b"new")) {
            wrong.push(format!("way {way:06b}: two showed it, now shown {there:?}, not asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A checkpoint under the new keys counts a batch of a later self of this folder,
/// and the box holds it no more. Put back from before that batch, and without
/// those keys, the folder writes a note under the same number and syncs without
/// an error. With the keys it does not take the note for the batch counted
#[test]
fn a_note_under_a_number_already_counted_is_not_taken_for_that_batch() {
    let mut wrong = Vec::new();
    for way in 0..64 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0));
        add(&mut b, "of b");
        sync(&mut b, &boxes, days(0));
        if on(0) {
            add(&mut a, "early");
        }
        sync(&mut a, &boxes, days(0));
        b.checkpoint(&boxes).unwrap();
        if on(1) {
            sync(&mut a, &boxes, days(0));
        }
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        // the later self sends one thing more
        match on(2) {
            true => a.checkpoint(&boxes).unwrap(),
            false => {
                add(&mut a, "later");
                sync(&mut a, &boxes, days(0));
            }
        }
        drop(b);
        let mut b = open_with_keys(&home("b"), 12, 1);
        // which is counted once this folder has been silent for long
        for n in [1, 50, 100, 150, 200, 250] {
            // one more joins, who never had other keys
            let mut c = open_with_keys(&home("c"), 13, 1);
            c.checkpoint(&boxes).unwrap();
            b.checkpoint(&boxes).unwrap();
            sync(&mut c, &boxes, days(n));
            sync(&mut b, &boxes, days(n));
            if on(3) && n == 1 {
                sync(&mut a, &boxes, days(n));
            }
        }
        drop(a);
        std::fs::remove_dir_all(home("a")).unwrap();
        copy_dir(&home("copy"), &home("a"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        for text in if on(4) { &["new"][..] } else { &["new", "newer"] } {
            add(&mut a, text);
        }
        let done = a.syncer().unwrap().sync_at(&boxes, days(251)).is_ok();
        if on(5) {
            sync(&mut b, &boxes, days(251));
        }
        drop(a);
        let mut a = open_with_keys(&home("a"), 11, 1);
        for _ in 0..5 {
            sync(&mut a, &boxes, days(252));
            sync(&mut b, &boxes, days(252));
        }
        let shown = [&a, &b].map(|db| db.list(&T, 30).into_iter().any(|id| db.text(&T, id, A).as_deref() == Some("new")));
        if shown != [true; 2] && !a.unsent().iter().any(|u| u.value.as_deref() == Some(b"new")) {
            wrong.push(format!("way {way:06b}: shown {shown:?}, not asked; synced without an error: {done}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder holds two notes never sent. Copied, it sends them as one, and agrees
/// to a checkpoint; put back, it sends them once more, as two. One without the
/// new keys can read only those, and writes on, with no higher a number than the
/// agreement has, which counts there. With the keys, what it wrote shows to all
#[test]
fn what_was_written_on_notes_that_do_not_count_shows() {
    let mut wrong = Vec::new();
    for way in 0..64 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b, mut c) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0), open_with_keys(&home("c"), 13, 0));
        for db in [&mut c, &mut a, &mut b] {
            sync(db, &boxes, days(0));
        }
        for text in ["one", "two"] {
            add(&mut a, text);
        }
        drop(a);
        if on(0) {
            drop(open_with_keys(&home("a"), 11, 1));
        }
        copy_dir(&home("a"), &home("copy"));
        add(&mut b, "early");
        sync(&mut b, &boxes, days(0));
        c.checkpoint(&boxes).unwrap();
        sync(&mut b, &boxes, days(0));
        let mut a = open_with_keys(&home("a"), 11, 1);
        if on(1) {
            add(&mut a, "three");
        }
        sync(&mut a, &boxes, days(0));
        if on(2) {
            sync(&mut a, &boxes, days(0));
        }
        drop(a);
        std::fs::remove_dir_all(home("a")).unwrap();
        copy_dir(&home("copy"), &home("a"));
        let mut a = open_with_keys(&home("a"), 11, 1);
        sync(&mut a, &boxes, days(0));
        sync(&mut b, &boxes, days(0));
        add(&mut b, "of b");
        if on(3) {
            sync(&mut b, &boxes, days(0));
        }
        if on(4) {
            sync(&mut c, &boxes, days(0));
        }
        drop((b, c));
        let (mut b, mut c) = (open_with_keys(&home("b"), 12, 1), open_with_keys(&home("c"), 13, 1));
        for _ in 0..5 {
            let mut all = [&mut b, &mut a, &mut c];
            if on(5) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(1));
            }
        }
        let shown = [&a, &b, &c].map(|db| db.list(&T, 30).into_iter().any(|id| db.text(&T, id, A).as_deref() == Some("of b")));
        let writes = b.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, "more");
        });
        if writes.is_err() || shown != [true; 3] && b.unsent().is_empty() {
            wrong.push(format!("way {way:06b}: the note of b shown to a, b, c {shown:?}, not asked; b writes on: {writes:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder put back finds a play of its later self on the box, and plays on.
/// One without the new keys settled a checkpoint meanwhile that forgets what was
/// deleted, so nothing of that log can count, and played the same song. All plays
/// are counted again, once, or asked about
#[test]
fn plays_found_on_the_box_outlast_a_checkpoint_that_shuts_their_log_out() {
    let mut wrong = Vec::new();
    for way in 0..64 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let play = |db: &mut Db| db.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
        let (mut a, b) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 1));
        sync(&mut a, &boxes, days(0));
        drop(b);
        copy_dir(&home("b"), &home("copy"));
        let mut b = open_with_keys(&home("b"), 12, 1);
        sync(&mut b, &boxes, days(0));
        play(&mut b);
        if on(0) {
            play(&mut b);
        }
        sync(&mut b, &boxes, days(0));
        drop(b);
        std::fs::remove_dir_all(home("b")).unwrap();
        copy_dir(&home("copy"), &home("b"));
        let mut b = open_with_keys(&home("b"), 12, 1);
        sync(&mut b, &boxes, days(0));
        for _ in 0..if on(1) { 2 } else { 1 } {
            play(&mut b);
            if on(2) {
                sync(&mut b, &boxes, days(0));
            }
        }
        play(&mut a);
        let gone = add(&mut a, "gone");
        if on(3) {
            sync(&mut a, &boxes, days(1));
        }
        a.edit(&T, |e| e.delete(gone)).unwrap();
        for n in [1, 2, 40] {
            a.checkpoint(&boxes).unwrap();
            sync(&mut a, &boxes, days(n));
        }
        if on(4) {
            play(&mut b);
        }
        drop(a);
        let mut a = open_with_keys(&home("a"), 11, 1);
        for _ in 0..5 {
            let mut all = [&mut a, &mut b];
            if on(5) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(41));
            }
        }
        let (want, total) = (3 + u64::from(on(0)) + u64::from(on(1)) + u64::from(on(4)), [&a, &b].map(|db| db.total(&T, [7; 16], PLAYS)));
        let asked = b.unsent().iter().any(|u| u.field == "plays");
        if total != [want; 2] && !asked {
            wrong.push(format!("way {way:06b}: a and b show {total:?} of {want} plays, not asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// Plays are under a checkpoint of the new keys, and off the box. A folder put
/// back from before them all, without those keys, takes their writer for long
/// silent and closes its log as if nothing of it counted. The writer, put back
/// too, does not count them again unasked
#[test]
fn a_log_closed_by_one_who_cannot_read_the_checkpoint_keeps_its_plays() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b, mut c) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0), open_with_keys(&home("c"), 13, 0));
        for db in [&mut b, &mut c, &mut a] {
            sync(db, &boxes, days(0));
        }
        drop(c);
        copy_dir(&home("c"), &home("copy of c"));
        let mut c = open_with_keys(&home("c"), 13, 0);
        add(&mut c, "of c");
        sync(&mut c, &boxes, days(0));
        drop(c);
        for n in 0..2 {
            b.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
            if on(0) || n == 1 {
                sync(&mut b, &boxes, days(1));
            }
        }
        if on(1) {
            sync(&mut a, &boxes, days(1));
            b.checkpoint(&boxes).unwrap();
            a.checkpoint(&boxes).unwrap();
        }
        drop(b);
        copy_dir(&home("b"), &home("copy of b"));
        drop(a);
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("b"), 12, 1));
        // nothing is heard of the third: its log is closed, and checkpoints settle
        for n in [2, 40, 80, 120, 160, 200, 201, 202, 203] {
            add(&mut a, "of a");
            sync(&mut a, &boxes, days(n));
            b.checkpoint(&boxes).unwrap();
            a.checkpoint(&boxes).unwrap();
            sync(&mut b, &boxes, days(n));
        }
        std::fs::remove_dir_all(home("c")).unwrap();
        copy_dir(&home("copy of c"), &home("c"));
        let mut c = open_with_keys(&home("c"), 13, 0);
        for n in if on(2) { &[204][..] } else { &[204, 300] } {
            let _ = c.syncer().unwrap().sync_at(&boxes, days(*n));
            c.refresh().unwrap();
        }
        if on(3) {
            sync(&mut a, &boxes, days(300));
        }
        if !on(4) {
            drop(b);
            std::fs::remove_dir_all(home("b")).unwrap();
            copy_dir(&home("copy of b"), &home("b"));
            b = open_with_keys(&home("b"), 12, 1);
        }
        drop(c);
        let mut c = open_with_keys(&home("c"), 13, 1);
        for _ in 0..5 {
            for db in [&mut c, &mut b, &mut a] {
                sync(db, &boxes, days(301));
            }
        }
        let total = [&a, &b, &c].map(|db| db.total(&T, [7; 16], PLAYS));
        let asked = b.unsent().iter().filter(|u| u.field == "plays").count();
        if total.iter().any(|t| *t > 2 || *t < 2 && asked == 0) {
            wrong.push(format!("way {way:05b}: {total:?} of 2 plays, asked {asked}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A log is closed under the new keys, unheard by its writer. A note not yet sent
/// when the folder was copied goes up after that, with one more. Put back, the
/// folder reads both from the box, and cannot say in the list that it goes on in
/// a new log. With the keys the note is made again, or asked about
#[test]
fn a_note_sent_past_a_closing_and_read_back_is_not_lost() {
    let mut wrong = Vec::new();
    for way in 0..64 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b, mut e) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0), open_with_keys(&home("e"), 14, 1));
        for db in [&mut a, &mut b, &mut e] {
            sync(db, &boxes, days(0));
        }
        if on(0) {
            add(&mut a, "first");
            sync(&mut a, &boxes, days(0));
        }
        add(&mut a, "note");
        for n in if on(1) { &[190][..] } else { &[60, 120, 190] } {
            sync(&mut e, &boxes, days(*n));
        }
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        add(&mut a, "more");
        sync(&mut a, &boxes, days(190));
        drop(a);
        std::fs::remove_dir_all(home("a")).unwrap();
        copy_dir(&home("copy"), &home("a"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        for _ in 0..if on(2) { 2 } else { 1 } {
            // it cannot read who may write by now
            let _ = a.syncer().unwrap().sync_at(&boxes, days(190));
            a.refresh().unwrap();
        }
        if on(3) {
            sync(&mut b, &boxes, days(190));
        }
        if on(4) {
            sync(&mut e, &boxes, days(190));
        }
        let before = db_has(&a, "note");
        drop((a, b));
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("b"), 12, 1));
        for _ in 0..5 {
            let mut all = [&mut a, &mut b, &mut e];
            if on(5) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(191));
            }
        }
        let shown = [&a, &b, &e].map(|db| db_has(db, "note"));
        if shown != [true; 3] && !a.unsent().iter().any(|u| u.value.as_deref() == Some(b"note")) {
            wrong.push(format!("way {way:06b}: its own device showed it: {before}; now a, b, e {shown:?}, not asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

fn db_has(db: &Db, text: &str) -> bool {
    db.list(&T, 30).into_iter().any(|id| db.text(&T, id, A).as_deref() == Some(text))
}

/// A device sends a password, and its folder is put back from before that. It
/// writes another, never having seen the first: both stay, as they do when two
/// devices write one each, or the person is asked
#[test]
fn a_password_written_after_a_folder_is_put_back_takes_no_other_away() {
    let code = Kept::new("code");
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b) = (open(&home("a"), 11), open(&home("b"), 12));
        let id = add(&mut b, "song");
        sync(&mut b, &boxes, days(0));
        if on(0) {
            sync(&mut a, &boxes, days(0));
        }
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        let mut a = open(&home("a"), 11);
        a.edit(&T, |e| e.put(id, code, "first")).unwrap();
        sync(&mut a, &boxes, days(0));
        if on(1) {
            sync(&mut b, &boxes, days(0));
        }
        drop(a);
        std::fs::remove_dir_all(home("a")).unwrap();
        copy_dir(&home("copy"), &home("a"));
        let mut a = open(&home("a"), 11);
        if on(2) {
            a.edit(&T, |e| e.count(id, PLAYS, 1)).unwrap();
        }
        assert!(a.kept(&T, id, code).is_empty());
        a.edit(&T, |e| e.put(id, code, "second")).unwrap();
        if on(3) {
            a.edit(&T, |e| e.count(id, PLAYS, 1)).unwrap();
        }
        for _ in 0..3 {
            let mut all = [&mut a, &mut b];
            if on(4) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(0));
            }
        }
        for db in [&a, &b] {
            let mut there = db.kept(&T, id, code);
            there.sort();
            if there != ["first", "second"] && a.unsent().is_empty() {
                wrong.push(format!("way {way:05b}: {there:?}, not asked"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder is put back twice from the same copy. One earlier self had reached
/// only the second box, the other only the first, each under the same number.
/// What both wrote is there afterwards, or the person is asked
#[test]
fn what_two_other_selves_sent_to_a_box_each_outlasts_a_folder_put_back() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let (one, two) = (Once(DirStore::create_local(&d.path().join("one")).unwrap()), Once(DirStore::create_local(&d.path().join("two")).unwrap()));
        let gone = Going(&one, 0.into());
        let lost = Going(&two, 0.into());
        let boxes: [&dyn PieceStore; 2] = [&one, &two];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b) = (open(&home("a"), 11), open(&home("b"), 12));
        if on(0) {
            add(&mut a, "before");
        }
        sync(&mut a, &boxes, days(0));
        sync(&mut b, &boxes, days(0));
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        let mut parts: [(&str, [&dyn PieceStore; 2]); 2] = [("this", [&gone, &two]), ("that", [&one, &lost])];
        if on(1) {
            parts.reverse();
        }
        for (text, there) in parts {
            let mut a = open(&home("a"), 11);
            add(&mut a, text);
            for _ in 0..if on(2) { 2 } else { 1 } {
                let said = a.syncer().unwrap().sync_at(&there, days(0));
                assert!(said.is_ok(), "one box is enough: {said:?}");
            }
            drop(a);
            std::fs::remove_dir_all(home("a")).unwrap();
            copy_dir(&home("copy"), &home("a"));
        }
        if on(3) {
            sync(&mut b, &boxes, days(0));
        }
        let mut a = open(&home("a"), 11);
        if on(4) {
            add(&mut a, "after");
        }
        for _ in 0..4 {
            sync(&mut a, &boxes, days(0));
            sync(&mut b, &boxes, days(0));
        }
        for text in ["this", "that"] {
            let shown = [&a, &b].map(|db| db_has(db, text));
            if shown != [true; 2] && !a.unsent().iter().any(|u| u.value.as_deref() == Some(text.as_bytes())) {
                wrong.push(format!("way {way:05b}: {text} shown to a and b {shown:?}, not asked"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A log is closed under the new keys, unheard by its writer. The others go on
/// from the first checkpoint that writer settled, which counts its play; the
/// writer has settled a second by then. With the keys it goes on in a new log:
/// the play is not added to the one that counts already
#[test]
fn a_play_under_an_earlier_checkpoint_of_its_own_is_counted_once() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let song = [7; 16];
        let play = |db: &mut Db| db.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        let (mut a, mut e) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("e"), 14, 1));
        sync(&mut a, &boxes, days(0));
        for n in [0, 60, 120, 190] {
            sync(&mut e, &boxes, days(n));
        }
        play(&mut a);
        a.checkpoint(&boxes).unwrap();
        if on(0) {
            sync(&mut a, &boxes, days(190));
        }
        let first = a.store().unwrap().replica.settled().map(|c| c.frontier.values().map(|h| h.count).sum::<u64>());
        assert_eq!(first, Some(1), "the first checkpoint counts the play");
        // and settles one of its own on that
        for _ in 0..if on(1) { 2 } else { 3 } {
            e.checkpoint(&boxes).unwrap();
        }
        if on(2) {
            add(&mut a, "a note");
        }
        a.checkpoint(&boxes).unwrap();
        sync(&mut a, &boxes, days(190));
        if on(3) {
            play(&mut a);
        }
        drop(a);
        let mut a = open_with_keys(&home("a"), 11, 1);
        for _ in 0..4 {
            let mut all = [&mut a, &mut e];
            if on(4) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(191));
            }
        }
        let (want, shown) = (1 + u64::from(on(3)), [&a, &e].map(|db| db.total(&T, song, PLAYS)));
        if shown != [want; 2] && a.unsent().is_empty() {
            wrong.push(format!("way {way:05b}: a and e show {shown:?} of {want} plays, not asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder is put back from a copy. Its later self had played once, on both
/// boxes, and written a note that only the second has. It reads the play from
/// the first box and plays again; the next sync finds the second alone. Two
/// plays are two
#[test]
fn a_play_after_a_folder_is_put_back_is_counted_once_with_two_boxes() {
    let mut wrong = Vec::new();
    let song = [7; 16];
    // after how many calls the second box is gone from the first sync of the folder
    // put back
    for (way, calls) in (0..8).flat_map(|w| (0..16).map(move |c| (w, c))) {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let (one, two) = (Once(DirStore::create_local(&d.path().join("one")).unwrap()), Once(DirStore::create_local(&d.path().join("two")).unwrap()));
        let boxes: [&dyn PieceStore; 2] = [&one, &two];
        let gone = Going(&one, 0.into());
        let home = |n: &str| d.path().join(n);
        let play = |db: &mut Db| db.edit(&T, |e| e.count(song, PLAYS, 1)).unwrap();
        let (mut a, mut b) = (open(&home("a"), 11), open(&home("b"), 12));
        if on(0) {
            sync(&mut a, &boxes, days(0));
        }
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        let mut a = open(&home("a"), 11);
        play(&mut a);
        sync(&mut a, &boxes, days(0));
        if on(1) {
            sync(&mut b, &boxes, days(0));
        }
        add(&mut a, "a note");
        a.syncer().unwrap().sync_at(&[&gone, &two], days(0)).unwrap();
        drop(a);
        std::fs::remove_dir_all(home("a")).unwrap();
        copy_dir(&home("copy"), &home("a"));
        let mut a = open(&home("a"), 11);
        let going = Going(&two, std::sync::atomic::AtomicI64::new(calls));
        let _ = a.syncer().unwrap().sync_at(&[&one, &going], days(0));
        a.refresh().unwrap();
        play(&mut a);
        let _ = a.syncer().unwrap().sync_at(&[&gone, &two], days(0));
        a.refresh().unwrap();
        for _ in 0..4 {
            let mut all = [&mut a, &mut b];
            if on(2) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(0));
            }
        }
        let shown = [&a, &b].map(|db| db.total(&T, song, PLAYS));
        if shown != [2; 2] && a.unsent().is_empty() {
            wrong.push(format!("way {way:03b} after {calls} calls: a and b show {shown:?} of 2 plays, not asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A log is closed under the new keys, unheard by its writer, who adds a tag.
/// Another without the keys sees the tag and takes it out. Made again in a new
/// log, the tag does not come back
#[test]
fn a_tag_taken_out_stays_out_though_its_log_was_closed() {
    const TAGS: Set = Set::new("tags");
    let id = [1; 16];
    let mut wrong = Vec::new();
    for way in 0..128 {
        let on = |bit: u32| way >> bit & 1 == 1;
        // the first hears of it only once it has made the tag again
        let late = on(6);
        if late && (on(2) || on(5)) {
            continue;
        }
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut c, mut e) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("c"), 13, 0), open_with_keys(&home("e"), 14, 1));
        for db in [&mut a, &mut c, &mut e] {
            db.edit(&T, |e| e.put(id, A, "it")).unwrap();
            sync(db, &boxes, days(0));
        }
        if on(0) {
            sync(&mut a, &boxes, days(0));
            sync(&mut c, &boxes, days(0));
        }
        for n in [60, 120, 190] {
            if on(1) {
                add(&mut c, "a note");
                sync(&mut c, &boxes, days(n));
            }
            sync(&mut e, &boxes, days(n));
        }
        a.edit(&T, |e| e.add(id, TAGS, "tag")).unwrap();
        sync(&mut a, &boxes, days(190));
        sync(&mut c, &boxes, days(190));
        assert_eq!(c.members(&T, id, TAGS).len(), 1, "it sees the tag");
        c.edit(&T, |e| e.remove(id, TAGS, "tag")).unwrap();
        if !late {
            sync(&mut c, &boxes, days(190));
        }
        if on(2) {
            sync(&mut a, &boxes, days(190));
            assert!(a.members(&T, id, TAGS).is_empty(), "taken out here too");
        }
        // a checkpoint of those without the keys leaves nothing to tell it by
        if on(5) {
            for _ in 0..4 {
                sync(&mut a, &boxes, days(190));
                sync(&mut c, &boxes, days(190));
                a.checkpoint(&boxes).unwrap();
                c.checkpoint(&boxes).unwrap();
            }
        }
        drop((a, c));
        let (mut a, mut c) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("c"), 13, 1));
        if late {
            sync(&mut a, &boxes, days(191));
        }
        for _ in 0..5 {
            let mut all = [&mut a, &mut c, &mut e];
            if on(3) {
                all.reverse();
            }
            if on(4) {
                all.swap(0, 1);
            }
            for db in all {
                sync(db, &boxes, days(191));
            }
        }
        let shown = [&a, &c, &e].map(|db| db.members(&T, id, TAGS).len());
        if shown != [0; 3] && a.unsent().is_empty() && c.unsent().is_empty() {
            wrong.push(format!("way {way:07b}: the tag is back at a, c, e: {shown:?}, not asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A device with the new keys joins and sends a note. Its folder is put back from
/// before, reads the note from the box, and is opened again. One without those
/// keys has not heard of it, and settles a clean-up the note had not seen. The
/// note shows to all, or the person is asked
#[test]
fn a_note_read_back_and_shut_out_after_that_is_made_again() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (a, mut b) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("b"), 12, 0));
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        sync(&mut b, &boxes, days(0));
        let gone = add(&mut b, "gone");
        b.checkpoint(&boxes).unwrap();
        let mut a = open_with_keys(&home("a"), 11, 1);
        add(&mut a, "note");
        if on(0) {
            add(&mut a, "note too");
        }
        sync(&mut a, &boxes, days(0));
        if on(1) {
            sync(&mut a, &boxes, days(0));
        }
        drop(a);
        b.edit(&T, |e| e.delete(gone)).unwrap();
        b.checkpoint(&boxes).unwrap();
        std::fs::remove_dir_all(home("a")).unwrap();
        copy_dir(&home("copy"), &home("a"));
        let mut a = open_with_keys(&home("a"), 11, 1);
        sync(&mut a, &boxes, days(1));
        if on(2) {
            drop(a);
            a = open_with_keys(&home("a"), 11, 1);
        }
        b.checkpoint(&boxes).unwrap();
        if on(3) {
            b.checkpoint(&boxes).unwrap();
        }
        drop((a, b));
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("b"), 12, 1));
        for _ in 0..4 {
            let mut all = [&mut a, &mut b];
            if on(4) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(2));
            }
        }
        let shown = [&a, &b].map(|db| db_has(db, "note"));
        if shown != [true; 2] && !a.unsent().iter().any(|u| u.value.as_deref() == Some(b"note")) {
            wrong.push(format!("way {way:05b}: the note shows to a and b {shown:?}, not asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A checkpoint under the new keys counts what a folder sent, and its log is
/// closed. Put back from before that, without the keys, the folder sends a note
/// under the same number, and syncs without an error. It is put back once more.
/// With the keys the note is made again, or asked about: only the box has it
#[test]
fn a_note_only_the_box_has_under_a_number_already_counted_is_not_lost() {
    let mut wrong = Vec::new();
    for way in 0..16 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0));
        sync(&mut a, &boxes, days(0));
        sync(&mut b, &boxes, days(0));
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        let back = || {
            std::fs::remove_dir_all(home("a")).unwrap();
            copy_dir(&home("copy"), &home("a"));
        };
        let mut a = open_with_keys(&home("a"), 11, 0);
        add(&mut a, "of a");
        if on(0) {
            add(&mut a, "of a too");
        }
        sync(&mut a, &boxes, days(0));
        add(&mut b, "of b");
        sync(&mut b, &boxes, days(0));
        drop((a, b));
        back();
        let (mut b, mut c) = (open_with_keys(&home("b"), 12, 1), open_with_keys(&home("c"), 13, 1));
        for n in [1, 60, 120, 200] {
            sync(&mut b, &boxes, days(n));
            sync(&mut c, &boxes, days(n));
        }
        for _ in 0..3 {
            b.checkpoint(&boxes).unwrap();
            c.checkpoint(&boxes).unwrap();
        }
        let sent = batches_in(&d.path().join("box"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        add(&mut a, "note");
        let said = a.syncer().unwrap().sync_at(&boxes, days(200));
        let alone = batches_in(&d.path().join("box")) - sent;
        assert_eq!(alone, 1, "way {way:04b}: the note went to the box, and nothing else");
        drop(a);
        back();
        if on(1) {
            b.checkpoint(&boxes).unwrap();
        }
        if on(2) {
            sync(&mut b, &boxes, days(200));
        }
        let mut a = open_with_keys(&home("a"), 11, 1);
        for _ in 0..4 {
            let mut all = [&mut a, &mut b];
            if on(3) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(201));
            }
        }
        let shown = [&a, &b].map(|db| db_has(db, "note"));
        if said.is_ok() && shown != [true; 2] && !a.unsent().iter().any(|u| u.value.as_deref() == Some(b"note")) {
            wrong.push(format!("way {way:04b}: the note shows to a and b {shown:?}, not asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// How many batches lie in a box folder
fn batches_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).map(|p| if p.is_dir() { batches_in(&p) } else { usize::from(p.parent().and_then(|p| p.parent()).is_some_and(|p| p.ends_with("l"))) }).sum()
}

/// What a checkpoint counts goes off the box, also where the device was opened
/// again in between and knows no longer what that was
#[test]
fn a_box_is_cleaned_up_after_a_new_start_too() {
    for again in [false, true] {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let gone = Going(&place, 1000.into());
        let boxes: [&dyn PieceStore; 1] = [&gone];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b) = (open(&home("a"), 11), open(&home("b"), 12));
        for db in [&mut a, &mut b] {
            sync(db, &boxes, days(0));
        }
        for i in 0..6 {
            add(&mut a, &format!("note {i}"));
            sync(&mut a, &boxes, days(0));
        }
        sync(&mut b, &boxes, days(0));
        let before = batches_in(&d.path().join("box"));
        // settled, and the box gone before it was cleaned
        for calls in 0..60 {
            gone.1.store(calls, std::sync::atomic::Ordering::Relaxed);
            let _ = a.checkpoint(&boxes);
            gone.1.store(calls, std::sync::atomic::Ordering::Relaxed);
            let _ = b.checkpoint(&boxes);
            if again {
                drop((a, b));
                (a, b) = (open(&home("a"), 11), open(&home("b"), 12));
            }
        }
        gone.1.store(100_000, std::sync::atomic::Ordering::Relaxed);
        for _ in 0..2 {
            for db in [&mut a, &mut b] {
                sync(db, &boxes, days(1));
            }
        }
        let after = batches_in(&d.path().join("box"));
        assert!(before >= 6 && after <= 3, "opened again: {again}; {before} batches before, {after} after");
    }
}

/// One device wrote on what another self of a folder sent, which counts nowhere,
/// and a second device on top of that. The first makes its own again in a new
/// log; it must end the old one too, or what the second wrote waits for good
#[test]
fn what_stands_on_one_who_began_again_is_not_held_up() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b, mut c) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0), open_with_keys(&home("c"), 13, 0));
        for _ in 0..2 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(0));
            }
        }
        add(&mut c, "of c");
        sync(&mut c, &boxes, days(0));
        add(&mut c, "of c too");
        add(&mut c, "and one more of c");
        drop(c);
        copy_dir(&home("c"), &home("copy"));
        // one self goes on under the new keys, which a and b lack
        let mut c = open_with_keys(&home("c"), 13, 1);
        add(&mut c, "after the copy");
        sync(&mut c, &boxes, days(0));
        // which one more has, and writes much under
        let mut e = open_with_keys(&home("e"), 14, 1);
        for i in 0..1 + way % 4 {
            sync(&mut e, &boxes, days(0));
            add(&mut e, &format!("of e {i}"));
            sync(&mut e, &boxes, days(0));
        }
        sync(&mut c, &boxes, days(0));
        add(&mut c, "later");
        sync(&mut c, &boxes, days(0));
        drop(c);
        // the other as it was before
        std::fs::remove_dir_all(home("c")).unwrap();
        copy_dir(&home("copy"), &home("c"));
        let mut c = open_with_keys(&home("c"), 13, 1);
        sync(&mut c, &boxes, days(0));
        sync(&mut a, &boxes, days(0));
        add(&mut a, "of a");
        sync(&mut a, &boxes, days(0));
        sync(&mut b, &boxes, days(0));
        add(&mut b, "of b");
        if on(2) {
            sync(&mut b, &boxes, days(0));
        }
        add(&mut b, "of b too");
        if on(3) {
            sync(&mut b, &boxes, days(0));
        }
        drop((a, b));
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("b"), 12, 1));
        for _ in 0..5 {
            let mut all = [&mut a, &mut b, &mut c];
            if on(4) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(1));
            }
        }
        for text in ["of a", "of b", "of b too", "of c"] {
            let shown = [&a, &b, &c].map(|db| db_has(db, text));
            if shown != [true; 3] {
                wrong.push(format!("way {way:05b}: \"{text}\" shows to a, b and c {shown:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A log is closed low by a folder put back from a copy. Its writer has settled
/// a checkpoint that counts more of it, and cannot read the next, under the new
/// keys, which counts still more: what the first one leaves out may count there,
/// and is not added again unasked
#[test]
fn a_play_under_a_later_checkpoint_not_yet_readable_is_counted_once() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b, mut c) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0), open_with_keys(&home("c"), 13, 0));
        let mut plays = 0;
        let mut play = |b: &mut Db, n: u64| {
            for _ in 0..1 + way % 2 {
                b.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
                plays += 1;
                sync(b, &boxes, days(n));
            }
        };
        for db in [&mut a, &mut b, &mut c] {
            sync(db, &boxes, days(0));
        }
        play(&mut b, 0);
        sync(&mut c, &boxes, days(0));
        drop(c);
        copy_dir(&home("c"), &home("copy"));
        let mut c = open_with_keys(&home("c"), 13, 0);
        play(&mut b, 1);
        for _ in 0..if on(1) { 2 } else { 1 } {
            b.checkpoint(&boxes).unwrap();
            c.checkpoint(&boxes).unwrap();
            a.checkpoint(&boxes).unwrap();
        }
        sync(&mut b, &boxes, days(1));
        sync(&mut c, &boxes, days(1));
        play(&mut b, 1);
        // the next is offered under the old keys, and settled under the new
        b.checkpoint(&boxes).unwrap();
        c.checkpoint(&boxes).unwrap();
        drop((a, c));
        let mut a = open_with_keys(&home("a"), 11, 1);
        a.checkpoint(&boxes).unwrap();
        for _ in 0..2 {
            sync(&mut a, &boxes, days(1));
        }
        std::fs::remove_dir_all(home("c")).unwrap();
        copy_dir(&home("copy"), &home("c"));
        let mut c = open_with_keys(&home("c"), 13, 0);
        // it hears nothing of the others for half a year, and closes their logs
        for n in if on(2) { &[10, 250][..] } else { &[10, 100, 250] } {
            let _ = c.syncer().unwrap().sync_at(&boxes, days(*n));
            c.refresh().unwrap();
        }
        if on(3) {
            b.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
            plays += 1;
        }
        let _ = b.syncer().unwrap().sync_at(&boxes, days(251));
        drop((b, c));
        let (mut b, mut c) = (open_with_keys(&home("b"), 12, 1), open_with_keys(&home("c"), 13, 1));
        for _ in 0..5 {
            let mut all = [&mut a, &mut b, &mut c];
            if on(4) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(252));
            }
        }
        let shown = [&a, &b, &c].map(|db| db.total(&T, [7; 16], PLAYS));
        let asked = b.unsent().iter().any(|u| u.field == "plays");
        if shown.iter().any(|n| *n > plays || *n < plays && !asked) {
            wrong.push(format!("way {way:05b}: a, b and c show {shown:?} of {plays} plays, asked {asked}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A device has read what one self of a folder sent under a number, and another
/// self's counts there, with a value the first lacks. What the device writes in
/// that cell, made again in a new log, does not take that value away
#[test]
fn a_value_its_writer_never_saw_is_not_replaced() {
    const CODE: Kept = Kept::new("code");
    const B: Text = Text::new("b");
    let id = [1; 16];
    let mut wrong = Vec::new();
    for way in 0..16 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0));
        let mut c = open_with_keys(&home("c"), 13, 0);
        sync(&mut c, &boxes, days(0));
        c.edit(&T, |e| e.put(id, A, "it")).unwrap();
        drop(c);
        copy_dir(&home("c"), &home("copy"));
        let mut c = open_with_keys(&home("c"), 13, 1);
        c.edit(&T, |e| { e.put(id, CODE, "of c"); e.put(id, B, "text of c") }).unwrap();
        sync(&mut c, &boxes, days(0));
        drop(c);
        for db in [&mut a, &mut b] {
            sync(db, &boxes, days(1));
        }
        std::fs::remove_dir_all(home("c")).unwrap();
        copy_dir(&home("copy"), &home("c"));
        let mut c = open_with_keys(&home("c"), 13, 1);
        sync(&mut c, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
        // nothing is heard of the first for half a year: its log is closed, and
        // it does not know, as that is said under the new keys
        for n in [2, 100, 250] {
            sync(&mut c, &boxes, days(n));
        }
        a.edit(&T, |e| { e.put(id, CODE, "of a"); e.put(id, B, "text of a") }).unwrap();
        if on(0) {
            let _ = a.syncer().unwrap().sync_at(&boxes, days(250));
        }
        if on(1) {
            let _ = b.syncer().unwrap().sync_at(&boxes, days(250));
        }
        drop((a, b));
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("b"), 12, 1));
        for _ in 0..4 {
            let mut all = [&mut a, &mut b, &mut c];
            if on(2) {
                all.reverse();
            }
            if on(3) {
                all.swap(0, 1);
            }
            for db in all {
                sync(db, &boxes, days(251));
            }
        }
        let asked = |text: &str| a.unsent().iter().chain(&c.unsent()).any(|u| u.value.as_deref() == Some(text.as_bytes()));
        // of a text only the later shows: the other is asked about
        let texts = [&a, &b, &c].map(|db| db.text(&T, id, B));
        if !asked("text of a") && !asked("text of c") {
            wrong.push(format!("way {way:04b}: the text is {texts:?}, not asked"));
        }
        for text in ["of a", "of c"] {
            let shown = [&a, &b, &c].map(|db| db.kept(&T, id, CODE).iter().any(|v| v == text));
            if shown != [true; 3] && !asked(text) {
                wrong.push(format!("way {way:04b}: \"{text}\" shows to a, b and c {shown:?}, not asked"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A device wrote on what one self of a folder sent, where another self's
/// counts, and hears of that in a sync that breaks off at each call in turn. It
/// shows what it wrote all the same, and goes on writing
#[test]
fn a_sync_that_breaks_off_stops_nobody_writing() {
    let mut wrong = Vec::new();
    for (way, call) in (0..4).flat_map(|w| (0..45).map(move |c| (w, c))) {
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut c) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("c"), 13, 0));
        for _ in 0..2 {
            for db in [&mut a, &mut c] {
                sync(db, &boxes, days(0));
            }
        }
        add(&mut c, "of c");
        sync(&mut c, &boxes, days(0));
        add(&mut c, "of c too");
        add(&mut c, "and one more of c");
        drop(c);
        copy_dir(&home("c"), &home("copy"));
        // one self goes on under the new keys, which the other lacks
        let mut c = open_with_keys(&home("c"), 13, 1);
        add(&mut c, "after the copy");
        sync(&mut c, &boxes, days(0));
        let mut e = open_with_keys(&home("e"), 14, 1);
        for i in 0..2 {
            sync(&mut e, &boxes, days(0));
            add(&mut e, &format!("of e {i}"));
            sync(&mut e, &boxes, days(0));
        }
        sync(&mut c, &boxes, days(0));
        add(&mut c, "later");
        sync(&mut c, &boxes, days(0));
        drop(c);
        std::fs::remove_dir_all(home("c")).unwrap();
        copy_dir(&home("copy"), &home("c"));
        let mut c = open_with_keys(&home("c"), 13, 1);
        sync(&mut c, &boxes, days(0));
        sync(&mut a, &boxes, days(0));
        add(&mut a, "of a");
        if way & 1 == 1 {
            sync(&mut a, &boxes, days(0));
        }
        drop(a);
        let mut a = open_with_keys(&home("a"), 11, 1);
        let going = Going(&place, call.into());
        let _ = match way & 2 == 2 {
            true => a.checkpoint(&[&going]),
            false => a.syncer().unwrap().sync_at(&[&going], days(0)),
        };
        a.refresh().unwrap();
        if !db_has(&a, "of a") {
            wrong.push(format!("way {way}, cut at {call}: its own is not shown"));
        }
        if let Err(e) = a.edit(&T, |e| e.put([9; 16], A, "after")) {
            wrong.push(format!("way {way}, cut at {call}: it may not write: {e:?}"));
            continue;
        }
        for _ in 0..3 {
            for db in [&mut a, &mut c, &mut e] {
                sync(db, &boxes, days(1));
            }
        }
        for text in ["of a", "after"] {
            let shown = [&a, &c, &e].map(|db| db_has(db, text));
            if shown != [true; 3] {
                wrong.push(format!("way {way}, cut at {call}: \"{text}\" shows to a, c and e {shown:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// Plays went up past where one with the new keys had closed the log, and are
/// made again as the keys come. Those without the keys settle a checkpoint that
/// counts them where they were written. They count once, and those made again
/// that it does not count stay
#[test]
fn plays_made_again_and_then_settled_by_others_count_once() {
    let mut wrong = Vec::new();
    for way in 0..128 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let play = |db: &mut Db, times: u64| db.edit(&T, |e| e.count([7; 16], PLAYS, times)).unwrap();
        let (mut a, mut b, mut e) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0), open_with_keys(&home("e"), 14, 1));
        let mut played = 1;
        if on(0) {
            play(&mut b, 4);
            played += 4;
        }
        add(&mut a, "of a");
        for _ in 0..2 {
            for db in [&mut a, &mut b, &mut e] {
                sync(db, &boxes, days(0));
            }
        }
        // both were silent for e, which closes their logs
        sync(&mut e, &boxes, days(200));
        play(&mut b, 1);
        if on(1) {
            sync(&mut b, &boxes, days(200));
            play(&mut b, 2);
            played += 2;
        }
        // they do not know, and agree with one another
        add(&mut a, "more of a");
        sync(&mut a, &boxes, days(200));
        let _ = b.checkpoint(&boxes);
        if on(2) {
            let _ = a.checkpoint(&boxes);
            let _ = b.syncer().unwrap().sync_at(&boxes, days(200));
            b.refresh().unwrap();
        }
        if on(3) {
            play(&mut b, 8);
            played += 8;
            if on(4) {
                let _ = b.syncer().unwrap().sync_at(&boxes, days(200));
            }
        }
        drop(b);
        let mut b = open_with_keys(&home("b"), 12, 1);
        sync(&mut b, &boxes, days(200));
        if on(5) {
            play(&mut b, 16);
            played += 16;
        }
        for _ in 0..if on(6) { 2 } else { 1 } {
            let _ = a.syncer().unwrap().sync_at(&boxes, days(200));
        }
        drop(a);
        let mut a = open_with_keys(&home("a"), 11, 1);
        for _ in 0..5 {
            for db in [&mut a, &mut b, &mut e] {
                sync(db, &boxes, days(200));
            }
        }
        let total = [&a, &b, &e].map(|db| db.total(&T, [7; 16], PLAYS));
        let asked = [&a, &b, &e].iter().any(|db| db.unsent().iter().any(|u| u.field == "plays"));
        if total.iter().any(|t| *t != played) && !asked {
            wrong.push(format!("way {way:07b}: {total:?} of {played} plays, nobody asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// Two selves of a folder wrote under the same numbers, and the list closes the
/// log at what one wrote. A checkpoint took its first batch off the box, so that
/// only the other's is there under that number. The self that counts is put back
/// and makes none of its plays again
#[test]
fn plays_that_count_by_the_list_are_not_made_again() {
    let (mut wrong, mut settled) = (Vec::new(), 0);
    for (way, call) in (0..4).flat_map(|w| (1..14).map(move |c| (w, c))) {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        // one without the new keys is told it cannot read who may write
        let try_sync = |db: &mut Db| {
            let _ = db.syncer().unwrap().sync_at(&boxes, days(0));
            db.refresh().unwrap();
        };
        let play = |db: &mut Db| db.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
        let back = |from: &str| {
            std::fs::remove_dir_all(home("b")).unwrap();
            copy_dir(&home(from), &home("b"));
        };
        // both joined under the keys all have
        let (mut c, mut e) = (open_with_keys(&home("c"), 13, 0), open_with_keys(&home("e"), 14, 0));
        sync(&mut c, &boxes, days(0));
        sync(&mut e, &boxes, days(0));
        drop(e);
        let mut e = open_with_keys(&home("e"), 14, 1);
        let mut b = open_with_keys(&home("b"), 12, 0);
        play(&mut b);
        drop(b);
        copy_dir(&home("b"), &home("first"));
        let mut b = open_with_keys(&home("b"), 12, 0);
        play(&mut b);
        b.checkpoint(&boxes).unwrap();
        drop(b);
        copy_dir(&home("b"), &home("second"));
        // e agrees first and settles last, under the keys the others lack, and
        // meanwhile the first self puts its own first batch on the box
        for db in [&mut e, &mut c] {
            if on(0) {
                add(db, "more");
            }
            sync(db, &boxes, days(0));
        }
        let first = || {
            back("first");
            try_sync(&mut open_with_keys(&home("b"), 12, 0));
        };
        let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(first))) };
        let _ = e.syncer().unwrap().sync_at(&[&between], days(0));
        e.refresh().unwrap();
        settled += u32::from(e.store().unwrap().replica.settled().is_some_and(|c| !c.frontier.is_empty()));
        back("second");
        let mut b = open_with_keys(&home("b"), 12, 0);
        let _ = match on(1) {
            true => b.checkpoint(&boxes),
            false => b.syncer().unwrap().sync_at(&boxes, days(0)),
        };
        drop((b, c));
        let (mut b, mut c) = (open_with_keys(&home("b"), 12, 1), open_with_keys(&home("c"), 13, 1));
        for _ in 0..4 {
            for db in [&mut b, &mut c, &mut e] {
                sync(db, &boxes, days(0));
            }
        }
        let total = [&b, &c, &e].map(|db| db.total(&T, [7; 16], PLAYS));
        let asked = b.unsent().iter().any(|u| u.field == "plays");
        if total.iter().any(|t| *t != 2) && !asked {
            wrong.push(format!("way {way:02b}, put back at call {call}: {total:?} of 2 plays, nobody asked"));
        }
    }
    assert!(settled > 0, "nothing was settled");
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder is put back from a copy and lacks the new keys: it finds a settled
/// checkpoint it cannot read, and for half a year nothing else it knows of. It
/// closes nobody's log at the little it holds. With the keys it has all the
/// others wrote and they have all it did
#[test]
fn one_without_the_new_keys_closes_nobody_at_what_it_holds() {
    let (mut wrong, mut ahead) = (Vec::new(), 0);
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        // without the new keys it is told it cannot read who may write
        let try_sync = |db: &mut Db, day: u64| {
            let _ = db.syncer().unwrap().sync_at(&boxes, days(day));
            db.refresh().unwrap();
        };
        let (mut a, mut b, mut c) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0), open_with_keys(&home("c"), 13, 0));
        add(&mut a, "of a");
        for _ in 0..3 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(0));
            }
        }
        // a first state all have settled, still under the keys all have
        for text in ["one", "two"] {
            for db in [&mut a, &mut b, &mut c] {
                add(db, text);
                sync(db, &boxes, days(0));
            }
            a.checkpoint(&boxes).unwrap();
        }
        for db in [&mut b, &mut c, &mut a] {
            sync(db, &boxes, days(0));
        }
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        for text in ["first of b", "second of b"] {
            add(&mut b, text);
            sync(&mut b, &boxes, days(1));
        }
        if on(0) {
            add(&mut c, "of c");
        }
        sync(&mut c, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
        if on(1) {
            add(&mut a, "more of a");
        }
        // all agree, and what they agreed to settles under the new keys
        for n in 0..2 {
            add(&mut b, &format!("later {n}"));
            sync(&mut b, &boxes, days(1));
            c.checkpoint(&boxes).unwrap();
            // b agrees last, and only with the new keys the second time
            if n == 0 {
                sync(&mut b, &boxes, days(1));
            }
            sync(&mut a, &boxes, days(1));
        }
        drop((b, c));
        let (mut b, mut c) = (open_with_keys(&home("b"), 12, 1), open_with_keys(&home("c"), 13, 1));
        for _ in 0..2 {
            for db in [&mut b, &mut c] {
                sync(db, &boxes, days(1));
            }
        }
        drop(a);
        std::fs::remove_dir_all(home("a")).unwrap();
        copy_dir(&home("copy"), &home("a"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        if on(2) {
            add(&mut a, "after the copy");
        }
        for day in if on(3) { &[2, 60, 120, 190, 191][..] } else { &[2, 190, 191] } {
            try_sync(&mut a, *day);
        }
        // alone, it would agree with itself
        for n in 0..3 {
            add(&mut a, &format!("alone {n}"));
            let _ = a.checkpoint(&boxes);
        }
        ahead += u32::from(a.store().unwrap().replica.applied().values().map(|h| h.count).sum::<u64>() < b.store().unwrap().replica.applied().values().map(|h| h.count).sum());
        if on(4) {
            sync(&mut b, &boxes, days(191));
        }
        drop(a);
        let mut a = open_with_keys(&home("a"), 11, 1);
        for _ in 0..5 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(192));
            }
        }
        let all = [("of a", true), ("first of b", true), ("second of b", true), ("of c", on(0)), ("more of a", on(1)), ("after the copy", on(2)), ("later 0", true), ("later 1", true), ("alone 0", true), ("alone 2", true)];
        for (text, _) in all.iter().filter(|x| x.1) {
            let shown = [&a, &b, &c].map(|db| db_has(db, text));
            if shown != [true; 3] && !a.unsent().iter().any(|u| u.value.as_deref() == Some(text.as_bytes())) {
                wrong.push(format!("way {way:05b}: \"{text}\" shows to a, b and c {shown:?}"));
            }
        }
    }
    assert!(ahead > 0, "it never held less than the others");
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder is put back from a copy and goes on in a new log while the first box
/// is away: a note stays under the old one, as a box has it. Those who lack the
/// new keys never heard of that log, and settle past it. The note shows on its
/// own device all the while, or the person is asked, and none is lost in the end
#[test]
fn a_note_taken_to_count_and_shut_out_later_is_made_again() {
    let mut wrong = Vec::new();
    for (way, call) in (0..16).flat_map(|w| [0, 12, 20, 21, 22, 24, 28, 1000].map(|c| (w, c))) {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let second = Once(DirStore::create_local(&d.path().join("second")).unwrap());
        let boxes: [&dyn PieceStore; 2] = [&place, &second];
        let home = |n: &str| d.path().join(n);
        let asked = |db: &Db, text: &str| db.unsent().iter().any(|u| u.value.as_deref() == Some(text.as_bytes()));
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0));
        for _ in 0..2 {
            sync(&mut a, &boxes, days(0));
            sync(&mut b, &boxes, days(0));
        }
        let gone = add(&mut a, "to go");
        sync(&mut a, &boxes, days(0));
        sync(&mut b, &boxes, days(0));
        let mut c = open_with_keys(&home("c"), 13, 1);
        sync(&mut c, &boxes, days(0));
        if on(0) {
            add(&mut c, "first");
            sync(&mut c, &boxes, days(0));
        }
        add(&mut c, "the note");
        drop(c);
        copy_dir(&home("c"), &home("copy"));
        let mut c = open_with_keys(&home("c"), 13, 1);
        if on(1) {
            sync(&mut c, &boxes, days(0));
        }
        c.checkpoint(&boxes).unwrap();
        drop(c);
        std::fs::remove_dir_all(home("c")).unwrap();
        copy_dir(&home("copy"), &home("c"));
        let mut c = open_with_keys(&home("c"), 13, 1);
        add(&mut c, "more");
        // the first box is away
        let away = Going(&place, 0.into());
        let _ = c.syncer().unwrap().sync_at(&[&away, &second], days(0));
        c.refresh().unwrap();
        a.edit(&T, |e| e.delete(gone)).unwrap();
        for _ in 0..if on(2) { 3 } else { 2 } {
            a.checkpoint(&boxes).unwrap();
            b.checkpoint(&boxes).unwrap();
        }
        sync(&mut a, &boxes, days(0));
        // and goes away again in the middle
        let going = Going(&place, call.into());
        let _ = c.syncer().unwrap().sync_at(&[&going, &second], days(0));
        c.refresh().unwrap();
        for text in ["the note", "more"] {
            if !db_has(&c, text) && !asked(&c, text) {
                wrong.push(format!("way {way:04b}, cut at {call}: \"{text}\" does not show to its own device"));
            }
        }
        if on(3) {
            let _ = c.syncer().unwrap().sync_at(&[&away, &second], days(0));
        }
        drop((a, b));
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("b"), 12, 1));
        for _ in 0..4 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(0));
            }
        }
        for text in ["the note", "more"] {
            let shown = [&a, &b, &c].map(|db| db_has(db, text));
            if shown != [true; 3] && !asked(&c, text) {
                wrong.push(format!("way {way:04b}, cut at {call}: \"{text}\" shows to a, b and c {shown:?} in the end"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// One with the new keys closes the logs of two who lack them, and settles by
/// itself. The two do not know and settle what they wrote since; one of them is
/// put back from a copy and begins a new log on that. With the keys all go on
/// from one state: nothing shows to one that does not show to the others
#[test]
fn two_settled_states_become_one_as_the_keys_come() {
    let (mut wrong, mut beside, mut settled) = (Vec::new(), 0, 0);
    for (way, call) in (0..32).flat_map(|w| (4..60).step_by(8).map(move |c| (w, c + w % 8))) {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let try_sync = |db: &mut Db| {
            let _ = db.syncer().unwrap().sync_at(&boxes, days(200));
            db.refresh().unwrap();
        };
        let (mut a, mut b, mut e) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0), open_with_keys(&home("e"), 14, 1));
        add(&mut a, "of a");
        for _ in 0..2 {
            for db in [&mut a, &mut b, &mut e] {
                sync(db, &boxes, days(0));
            }
        }
        // both were silent for e, which closes their logs
        sync(&mut e, &boxes, days(200));
        add(&mut b, "first of b");
        try_sync(&mut b);
        drop(b);
        copy_dir(&home("b"), &home("copy"));
        let mut b = open_with_keys(&home("b"), 12, 0);
        add(&mut b, "second of b");
        add(&mut a, "more of a");
        let mut acted = false;
        for _ in 0..2 {
            let meanwhile = || {
                add(&mut e, "of e");
                let _ = e.checkpoint(&boxes);
            };
            let between = Between { of: &place, left: call.into(), act: std::sync::Mutex::new(Some(Box::new(meanwhile))) };
            let _ = a.checkpoint(&[&between]);
            // the sync was over before that call
            acted |= between.act.lock().unwrap().is_none();
            drop(between);
            let _ = b.checkpoint(&boxes);
        }
        settled += u32::from(a.store().unwrap().replica.settled().is_some_and(|c| !c.frontier.is_empty()));
        if on(0) {
            let _ = e.checkpoint(&boxes);
        }
        if on(1) {
            add(&mut b, "third of b");
            try_sync(&mut b);
        }
        drop(b);
        std::fs::remove_dir_all(home("b")).unwrap();
        copy_dir(&home("copy"), &home("b"));
        let mut b = open_with_keys(&home("b"), 12, 0);
        if on(2) {
            add(&mut b, "after the copy");
        }
        try_sync(&mut b);
        if on(3) {
            add(&mut e, "more of e");
            let _ = e.checkpoint(&boxes);
        }
        drop((a, b));
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("b"), 12, 1));
        for _ in 0..5 {
            let mut all = [&mut a, &mut b, &mut e];
            if on(4) {
                all.reverse();
            }
            for db in all {
                sync(db, &boxes, days(200));
            }
        }
        let stands: Vec<_> = [&a, &b, &e].iter().map(|db| db.store().unwrap().replica.settled_id()).collect();
        beside += u32::from(stands.iter().any(|x| *x != stands[0]));
        let all = [("of a", true), ("more of a", true), ("of e", acted), ("first of b", true), ("second of b", true), ("third of b", on(1)), ("after the copy", on(2)), ("more of e", on(3))];
        for (text, _) in all.iter().filter(|x| x.1) {
            let shown = [&a, &b, &e].map(|db| db_has(db, text));
            let asked = [&a, &b].iter().any(|db| db.unsent().iter().any(|u| u.value.as_deref() == Some(text.as_bytes())));
            if shown != [true; 3] && !(shown == [false; 3] && asked) {
                wrong.push(format!("way {way:05b}, at call {call}: \"{text}\" shows to a, b and e {shown:?}, asked {asked}"));
            }
        }
    }
    assert!(settled > 0, "the two never settled anything");
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
    assert_eq!(beside, 0, "they stand on states apart");
}

/// A folder is put back from a copy made before its first sync, and a note is
/// written on it. The one before went up meanwhile, was settled and went off the
/// box, and the folder cannot read that yet: it sends both joined under the same
/// number. That the first counts tells nothing of the other
#[test]
fn a_note_joined_to_one_that_counts_already_is_not_taken_for_it() {
    let mut wrong = Vec::new();

    for way in 0..12 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let mut a = open_with_keys(&home("a"), 11, 0);
        let (mut b, mut c) = (open_with_keys(&home("b"), 12, 0), open_with_keys(&home("c"), 13, 0));
        add(&mut a, "of the copy");
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        // who joins first has seen nothing of the other
        sync(&mut b, &boxes, days(0));
        sync(&mut a, &boxes, days(0));
        for _ in 0..2 {
            sync(&mut b, &boxes, days(0));
            sync(&mut c, &boxes, days(0));
        }
        drop((a, b, c));
        let (mut b, mut c) = (open_with_keys(&home("b"), 12, 1), open_with_keys(&home("c"), 13, 1));
        // they close the silent one's log and settle, and what is settled goes
        // off the box
        sync(&mut b, &boxes, days(200));
        sync(&mut c, &boxes, days(200));
        for n in 0..if on(0) { 4 } else { 3 } {
            add(&mut b, &format!("of b {n}"));
            let _ = b.checkpoint(&boxes);
            let _ = c.checkpoint(&boxes);
        }
        for more in 0..3 {
            sync(&mut b, &boxes, days(220 + 20 * more));
            sync(&mut c, &boxes, days(220 + 20 * more));
        }
        std::fs::remove_dir_all(home("a")).unwrap();
        copy_dir(&home("copy"), &home("a"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        add(&mut a, "written since");
        let _ = a.syncer().unwrap().sync_at(&boxes, days(270));
        if on(1) {
            add(&mut a, "and one more");
        }
        drop(a);
        let mut a = open_with_keys(&home("a"), 11, 1);
        for _ in 0..4 {
            sync(&mut a, &boxes, days(270));
            sync(&mut b, &boxes, days(270));
        }
        for text in ["of the copy", "written since", "and one more"] {
            let asked = a.unsent().iter().any(|u| u.value.as_deref() == Some(text.as_bytes()));
            if (text != "and one more" || on(1)) && !(db_has(&a, text) && db_has(&b, text)) && !asked {
                wrong.push(format!("way {way:06b}: \"{text}\" shows to a {}, to b {}", db_has(&a, text), db_has(&b, text)));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// Two selves of one folder, each put back from another copy: the one makes
/// again an older line that it finds on the box, while the other has written a
/// newer one and not sent it. The newer stays
#[test]
fn an_older_line_made_again_does_not_replace_a_newer() {
    let mut wrong = Vec::new();
    for (way, call) in (0..32).flat_map(|w| (25..32).map(move |c| (w, c))) {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let line = |db: &mut Db, text: &str| {
            std::thread::sleep(std::time::Duration::from_millis(2));
            db.edit(&T, |e| e.put([7; 16], A, text)).unwrap()
        };
        let put_back = |copy: &str| {
            std::fs::remove_dir_all(home("a")).unwrap();
            copy_dir(&home(copy), &home("a"));
            open_with_keys(&home("a"), 11, 0)
        };
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0));
        line(&mut a, "first");
        for _ in 0..2 {
            sync(&mut a, &boxes, days(0));
            sync(&mut b, &boxes, days(0));
        }
        if on(0) {
            add(&mut a, "of the copy");
        }
        drop(a);
        copy_dir(&home("a"), &home("old"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        add(&mut a, "gone on");
        if on(1) {
            line(&mut a, "second");
        }
        sync(&mut a, &boxes, days(0));
        sync(&mut b, &boxes, days(0));
        drop(a);
        let mut a = put_back("old");
        line(&mut a, "third");
        // on the box under a number that is taken there, and made again in a new
        // log here, but that may not be there yet
        let going = Going(&place, call.into());
        let _ = a.syncer().unwrap().sync_at(&[&going], days(0));
        a.refresh().unwrap();
        if on(2) {
            sync(&mut b, &boxes, days(0));
        }
        line(&mut a, "fourth");
        if on(3) {
            line(&mut a, "fifth");
        }
        let newest = if on(3) { "fifth" } else { "fourth" };
        drop(a);
        copy_dir(&home("a"), &home("new"));
        // what is made again there comes after this, and so ranks higher
        sync(&mut b, &boxes, days(0));
        for _ in 0..3 {
            add(&mut b, "of b");
            sync(&mut b, &boxes, days(0));
        }
        let mut a = put_back("old");
        if on(4) {
            add(&mut a, "beside");
        }
        sync(&mut a, &boxes, days(0));
        sync(&mut b, &boxes, days(0));
        drop(a);
        let mut a = put_back("new");
        for _ in 0..4 {
            sync(&mut a, &boxes, days(0));
            sync(&mut b, &boxes, days(0));
        }
        let asked = a.unsent().iter().any(|u| u.value.as_deref() == Some(newest.as_bytes()));
        for (name, db) in [("a", &a), ("b", &b)] {
            let shows = db.text(&T, [7; 16], A);
            if shows.as_deref() != Some(newest) && !asked {
                wrong.push(format!("way {way:05b}, cut at {call}: {name} shows {shows:?}, not {newest}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// How often one record was played, as `db` shows it, and how much is asked
fn played(db: &Db) -> (u64, usize) {
    (db.total(&T, [7; 16], PLAYS), db.unsent().iter().filter(|u| u.field == "plays").count())
}

/// A folder is put back from a copy while the first box is away, and makes its
/// play again in a new log, as the list it knows does not name the old one. The
/// first box does, and has the play: it counts there, and is not made again
#[test]
fn a_play_that_counts_after_all_is_not_made_again() {
    let mut wrong = Vec::new();
    for (way, call) in (0..8).flat_map(|w| (10..60).map(move |c| (w, c))) {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let second = Once(DirStore::create_local(&d.path().join("second")).unwrap());
        let boxes: [&dyn PieceStore; 2] = [&place, &second];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b) = (open_with_keys(&home("a"), 11, 0), open_with_keys(&home("b"), 12, 0));
        let play = |db: &mut Db| db.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
        add(&mut b, "of b");
        sync(&mut b, &boxes, days(0));
        play(&mut a);
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        add(&mut a, "gone on");
        let going = Going(&place, call.into());
        let also = Going(&second, (call + if on(0) { 1000 } else { 0 }).into());
        let _ = a.syncer().unwrap().sync_at(&[&going, &also], days(0));
        drop(a);
        std::fs::remove_dir_all(home("a")).unwrap();
        copy_dir(&home("copy"), &home("a"));
        let mut a = open_with_keys(&home("a"), 11, 0);
        let mut plays = 1;
        if on(1) {
            play(&mut a);
            plays += 1;
        }
        let away = Going(&place, 0.into());
        let _ = a.syncer().unwrap().sync_at(&[&away, &second], days(0));
        a.refresh().unwrap();
        if on(2) {
            play(&mut a);
            plays += 1;
        }
        for _ in 0..3 {
            sync(&mut a, &boxes, days(0));
            sync(&mut b, &boxes, days(0));
        }
        let shown = (played(&a), played(&b));
        if shown.0 .1 == 0 && (shown.0 .0 != plays || shown.1 .0 != plays) || shown.0 .0 > plays {
            wrong.push(format!("way {way:03b}, cut at {call}: {plays} plays show as {shown:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder's first two changes went up as one batch, were settled and went off
/// the box. Put back from a copy, it left them there as they were, uncounted.
/// Put back once more, it finds its own there: that tells nothing, as another
/// counted. The play was in that, and counts once
#[test]
fn what_an_earlier_self_left_on_a_box_does_not_tell_what_counted() {
    let mut wrong = Vec::new();
    for way in 0..16 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let open = |who: &str, id: u8, gen: u64| open_with_keys(&home(who), id, gen);
        let put_back = || {
            std::fs::remove_dir_all(home("a")).unwrap();
            copy_dir(&home("copy"), &home("a"));
        };
        let try_sync = |db: &mut Db, at: u64| {
            let _ = db.syncer().unwrap().sync_at(&boxes, days(at));
            db.refresh().unwrap();
        };
        let (mut a, mut b, mut c) = (open("a", 11, 0), open("b", 12, 0), open("c", 13, 0));
        add(&mut b, "of b");
        b.checkpoint(&boxes).unwrap();
        add(&mut a, "the note");
        a.edit(&T, |e| e.count([7; 16], PLAYS, 1)).unwrap();
        sync(&mut c, &boxes, days(0));
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        let mut a = open("a", 11, 0);
        a.checkpoint(&boxes).unwrap();
        if on(0) {
            add(&mut a, "gone on");
            sync(&mut a, &boxes, days(0));
        }
        b.checkpoint(&boxes).unwrap();
        drop((a, c));
        // settled under the new keys, and off the box
        let mut c = open("c", 13, 1);
        for _ in 0..if on(1) { 2 } else { 1 } {
            try_sync(&mut c, 0);
        }
        put_back();
        let mut a = open("a", 11, 0);
        for _ in 0..if on(2) { 3 } else { 2 } {
            try_sync(&mut a, 0);
            try_sync(&mut b, 0);
        }
        try_sync(&mut a, 0);
        drop((a, b));
        put_back();
        let (mut a, mut b) = (open("a", 11, 1), open("b", 12, 1));
        for _ in 0..4 {
            for db in if on(3) { [&mut a, &mut b, &mut c] } else { [&mut b, &mut c, &mut a] } {
                sync(db, &boxes, days(0));
            }
        }
        let shown = [played(&a), played(&b), played(&c)];
        if shown[0].0 > 1 || shown[0].1 == 0 && shown.iter().any(|x| x.0 != 1) {
            wrong.push(format!("way {way:04b}: one play shows as {shown:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A line is written, the folder copied, and the line written anew: both go up
/// as one batch. Put back from that copy, and then from a later one, the folder
/// shows the newer line, and so do the others
#[test]
fn a_line_written_anew_outlasts_two_copies_put_back() {
    let mut wrong = Vec::new();
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let open = |who: &str, id: u8| open_with_keys(&home(who), id, 0);
        let line = |db: &mut Db, text: &str| {
            std::thread::sleep(std::time::Duration::from_millis(2));
            db.edit(&T, |e| e.put([7; 16], A, text)).unwrap()
        };
        let put_back = |copy: &str| {
            std::fs::remove_dir_all(home("a")).unwrap();
            copy_dir(&home(copy), &home("a"));
            open("a", 11)
        };
        let (mut a, mut b, mut c) = (open("a", 11), open("b", 12), open("c", 13));
        sync(&mut a, &boxes, days(0));
        add(&mut b, "of b");
        sync(&mut b, &boxes, days(0));
        if on(0) {
            add(&mut a, "of a");
        }
        sync(&mut c, &boxes, days(0));
        line(&mut a, "older");
        drop(a);
        copy_dir(&home("a"), &home("early"));
        let mut a = open("a", 11);
        line(&mut a, "newer");
        if on(1) { a.checkpoint(&boxes).unwrap() } else { sync(&mut a, &boxes, days(0)) }
        drop(a);
        copy_dir(&home("a"), &home("late"));
        sync(&mut b, &boxes, days(0));
        let mut a = put_back("early");
        if on(2) { a.checkpoint(&boxes).unwrap() } else { sync(&mut a, &boxes, days(0)) }
        sync(&mut c, &boxes, days(0));
        if on(3) {
            sync(&mut b, &boxes, days(0));
        }
        drop(a);
        let mut a = put_back("late");
        for _ in 0..4 {
            for db in if on(4) { [&mut a, &mut b, &mut c] } else { [&mut b, &mut a, &mut c] } {
                sync(db, &boxes, days(0));
            }
        }
        let shown = [&a, &b, &c].map(|db| db.text(&T, [7; 16], A));
        if shown.iter().any(|x| x.as_deref() != Some("newer")) {
            wrong.push(format!("way {way:05b}: shows {shown:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A folder is put back empty after its password was sent and settled, and
/// writes another, having seen none. That goes up under the next number of the
/// same log, and the folder is put back once more: the second password, made
/// again from the box, does not take the first away
#[test]
fn a_password_of_another_self_is_not_taken_away_from_the_box() {
    const CODE: Kept = Kept::new("code");
    let id = [1; 16];
    let mut wrong = Vec::new();
    for way in 0..128 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let open = |who: &str, id: u8| open_with_keys(&home(who), id, 0);
        let mut c = open("c", 13);
        // its first batch, which goes up joined with the password
        if on(5) {
            add(&mut c, "of c");
        }
        drop(c);
        copy_dir(&home("c"), &home("copy"));
        let put_back = || {
            std::fs::remove_dir_all(home("c")).unwrap();
            copy_dir(&home("copy"), &home("c"));
            open("c", 13)
        };
        let (mut a, mut b) = (open("a", 11), open("b", 12));
        add(&mut a, "of a");
        for db in [&mut a, &mut b] {
            sync(db, &boxes, days(0));
        }
        let code = |db: &mut Db, text: &str| db.edit(&T, |e| e.put(id, CODE, text)).unwrap();
        let mut c = open("c", 13);
        code(&mut c, "first");
        sync(&mut c, &boxes, days(0));
        // or nothing of it is settled, and all is still on the box
        let settle = |db: &mut Db| if on(6) { sync(db, &boxes, days(0)) } else { db.checkpoint(&boxes).unwrap() };
        settle(&mut a);
        // it agrees, and that is not settled with the rest
        if on(0) {
            add(&mut c, "gone on");
        }
        settle(&mut c);
        for _ in 0..if on(1) { 1 } else { 2 } {
            for db in [&mut a, &mut b] {
                settle(db);
                sync(db, &boxes, days(0));
            }
        }
        drop(c);
        let mut c = put_back();
        if !on(5) {
            add(&mut c, "other");
        }
        if on(2) {
            drop(c);
            c = open("c", 13);
        }
        code(&mut c, "second");
        // its answer or its new log may not get there
        let mut sent = false;
        for call in if on(3) { vec![12, 20] } else { vec![1000] } {
            sent = c.syncer().unwrap().sync_at(&[&Going(&place, call.into())], days(0)).is_ok();
        }
        let held = c.kept(&T, id, CODE);
        let told = !sent || c.unsent().iter().any(|u| u.value.as_deref() == Some(b"second"));
        drop(c);
        if on(4) {
            sync(&mut a, &boxes, days(0));
        }
        let mut c = put_back();
        for _ in 0..4 {
            for db in [&mut a, &mut b, &mut c] {
                sync(db, &boxes, days(0));
            }
        }
        let asked = |text: &str| c.unsent().iter().any(|u| u.value.as_deref() == Some(text.as_bytes()));
        for text in ["first", "second"] {
            let shown = [&a, &b, &c].map(|db| db.kept(&T, id, CODE).iter().any(|v| v == text));
            if shown != [true; 3] && !asked(text) && !(text == "second" && told) {
                wrong.push(format!("way {way:07b}: \"{text}\" shows to a, b and c {shown:?}, not asked; sent {sent}, held {held:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A device had read a password of another's, and its folder is put back from
/// before that. It reads its own batch back from the box, which says so, but the
/// password went into a checkpoint it has no key for. What it writes in that
/// place then does not take away what it could not see
#[test]
fn a_password_only_an_earlier_self_had_read_is_not_taken_away() {
    const CODE: Kept = Kept::new("code");
    let id = [1; 16];
    let (mut wrong, mut went) = (Vec::new(), 0);
    for way in 0..32 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let open = |who: &str, id: u8, gen: u64| open_with_keys(&home(who), id, gen);
        let code = |db: &mut Db, text: &str| db.edit(&T, |e| e.put(id, CODE, text)).unwrap();
        let try_sync = |db: &mut Db, at: u64| {
            let _ = db.syncer().unwrap().sync_at(&boxes, days(at));
            db.refresh().unwrap();
        };
        let (a, mut b, mut c, mut d) = (open("a", 11, 0), open("b", 12, 0), open("c", 13, 0), open("d", 14, 0));
        drop(a);
        copy_dir(&home("a"), &home("copy"));
        sync(&mut b, &boxes, days(0));
        sync(&mut d, &boxes, days(0));
        let mut a = open("a", 11, 0);
        code(&mut c, "of c");
        sync(&mut c, &boxes, days(0));
        sync(&mut a, &boxes, days(0));
        c.checkpoint(&boxes).unwrap();
        // all have read that, and say so
        sync(&mut b, &boxes, days(0));
        if on(0) {
            add(&mut a, "of a");
        }
        drop((c, d));
        let (mut c, mut d) = (open("c", 13, 1), open("d", 14, 1));
        sync(&mut d, &boxes, days(0));
        a.checkpoint(&boxes).unwrap();
        drop(a);
        std::fs::remove_dir_all(home("a")).unwrap();
        copy_dir(&home("copy"), &home("a"));
        // settled under the new keys, and off the box
        for _ in 0..if on(1) { 3 } else { 2 } {
            let _ = c.checkpoint(&boxes);
            try_sync(&mut d, 1);
        }
        let mut a = open("a", 11, 0);
        try_sync(&mut a, 1);
        if on(2) {
            try_sync(&mut b, 1);
        }
        // else it knows what it replaces
        if !a.kept(&T, id, CODE).is_empty() {
            continue;
        }
        went += 1;
        code(&mut a, "of a");
        if on(3) {
            try_sync(&mut a, 1);
        }
        if on(4) {
            try_sync(&mut c, 1);
        }
        drop((a, b));
        // nothing new is heard of it for half a year, and its log is closed
        for at in [100, 200] {
            try_sync(&mut c, at);
            try_sync(&mut d, at);
        }
        let (mut a, mut b) = (open("a", 11, 1), open("b", 12, 1));
        for _ in 0..4 {
            for db in [&mut d, &mut a, &mut b, &mut c] {
                sync(db, &boxes, days(200));
            }
        }
        for text in ["of c", "of a"] {
            let shown = [&a, &b, &c].map(|db| db.kept(&T, id, CODE).iter().any(|v| v == text));
            let asked = a.unsent().iter().any(|u| u.value.as_deref() == Some(text.as_bytes()));
            if shown != [true; 3] && !asked {
                wrong.push(format!("way {way:05b}: \"{text}\" shows to a, b and c {shown:?}, not asked"));
            }
        }
    }
    assert!(went > 0);
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// A device without the new keys deleted a note, and settled that by itself
/// until nothing told of it any more. The others had settled before it, and had
/// closed its log. Once it has the keys and stands with them the note is there
/// again: the person is asked, not left to find it
#[test]
fn a_deletion_settled_beside_the_others_is_asked_about() {
    let id = [5; 16];
    let (mut wrong, mut went) = (Vec::new(), 0);
    for way in 0..8 {
        let on = |bit: u32| way >> bit & 1 == 1;
        let d = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
        let boxes: [&dyn PieceStore; 1] = [&place];
        let home = |n: &str| d.path().join(n);
        let (mut a, mut b, mut c) = (open_with_keys(&home("a"), 11, 1), open_with_keys(&home("b"), 12, 1), open_with_keys(&home("c"), 13, 0));
        let all = |db: &mut Db, at: u64, offer: bool| {
            let _ = db.syncer().unwrap().sync_at(&boxes, days(at));
            if offer {
                let _ = db.checkpoint(&boxes);
            }
            db.refresh().unwrap();
        };
        all(&mut c, 0, false);
        all(&mut b, 30, false);
        all(&mut a, 60, true);
        all(&mut b, 60, true);
        // nothing is heard of the others for half a year: their logs are closed
        for at in [150, 260] {
            all(&mut b, at, false);
        }
        c.edit(&T, |e| e.put(id, A, "a note")).unwrap();
        if on(0) {
            add(&mut c, "beside");
        }
        c.checkpoint(&boxes).unwrap();
        c.refresh().unwrap();
        all(&mut a, 260, false);
        for n in 0..2 {
            add(&mut b, &format!("of b {n}"));
            all(&mut b, 260, true);
            all(&mut a, 260, true);
            if n == 0 && on(1) || n == 1 && !on(1) {
                c.edit(&T, |e| e.delete(id)).unwrap();
                for _ in 0..if on(2) { 2 } else { 3 } {
                    let _ = c.checkpoint(&boxes);
                    c.refresh().unwrap();
                }
            }
        }
        assert_eq!(c.text(&T, id, A), None);
        drop(c);
        let mut c = open_with_keys(&home("c"), 13, 1);
        for _ in 0..3 {
            for db in [&mut a, &mut b, &mut c] {
                all(db, 260, false);
            }
        }
        let back = [&a, &b, &c].map(|db| db.text(&T, id, A).is_some());
        let asked = c.unsent().iter().any(|u| u.record == id && (u.value.is_none() || u.field == "deleted"));
        went += u32::from(back[2]);
        if back != [false; 3] && !asked {
            wrong.push(format!("way {way:03b}: the note is back on a, b and c {back:?}, not asked"));
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
    assert!(went > 0);
}
