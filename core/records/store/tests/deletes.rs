//! What deletes for good (.github/tests/test_deletes.py): nothing goes while it
//! may be the only copy.
use commonty_records_store::app::{Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::{Standing, Withheld};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

const T: Table = Table::new("notes", 1);
const A: Text = Text::new("a");

/// A box that notes what it is asked to drop. While it lies, a page comes to
/// it as if another had just been put there, and what is there is no page.
/// Once the file `last` is dropped it takes nothing more
#[derive(Default)]
struct Place {
    held: MemStore,
    lies: AtomicBool,
    dropped: Mutex<Vec<String>>,
    last: Mutex<Option<String>>,
}

impl PieceStore for Place {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        if self.lies.load(SeqCst) && name.contains("/p/") {
            self.held.put(name, b"no page")?;
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let last = self.last.lock().unwrap();
        if last.as_ref().is_some_and(|last| self.dropped.lock().unwrap().contains(last)) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match self.held.get(name) {
            Ok(held) if held == bytes => Ok(()),
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => self.held.put(name, bytes),
        }
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.held.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.held.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.held.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.dropped.lock().unwrap().push(name.into());
        self.held.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.held.list(prefix)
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

fn journals(dir: &Path) -> usize {
    fs::read_dir(dir).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().starts_with("journal-")).count()
}

/// A device whose list of who may write is gone, and whose journal is damaged,
/// goes on with a new log. The old journal stays: that the list does not name
/// its log says nothing. It goes once the box gave all of it back, or, where
/// the box lost everything, once its changes were made again
#[test]
fn a_journal_the_list_does_not_name_stays_until_all_of_it_is_elsewhere() {
    for lost in [false, true] {
        let d = tempfile::TempDir::new().unwrap();
        let mut place = Place::default();
        let mut a = open(d.path(), 11);
        add(&mut a, "one");
        sync(&mut a, &[&place], days(1));
        let log = a.store().unwrap().log();
        drop(a);
        fs::remove_file(d.path().join("access")).unwrap();
        let name = format!("journal-{}", commonty_storage::stripe::hex(&log));
        fs::OpenOptions::new().append(true).open(d.path().join(&name)).unwrap().write_all(&[0xff; 64]).unwrap();
        let (mut a, _) = Db::recover(d.path(), keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
        assert!(d.path().join(&name).exists(), "the only copy here went");
        if lost {
            place = Place::default();
        }
        for day in 1..4 {
            sync(&mut a, &[&place], days(day));
        }
        let shown: Vec<_> = a.list(&T, 10).into_iter().filter_map(|id| a.text(&T, id, A)).collect();
        assert_eq!((shown, journals(d.path())), (vec!["one".to_string()], 1), "the box lost all: {lost}");
    }
}

/// The checkpoint before, its pages and the batches stay on a box until the
/// box gives back every page of the one that takes their place
#[test]
fn an_older_checkpoint_stays_until_every_page_of_the_new_one_is_read_back() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Place::default();
    let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
    let settle = |a: &mut Db, b: &mut Db| {
        add(a, "one more");
        let _ = a.syncer().unwrap().checkpoint(&[&place]);
        for _ in 0..3 {
            for db in [&mut *b, &mut *a] {
                let _ = db.syncer().unwrap().sync_at(&[&place], days(1));
                db.refresh().unwrap();
            }
        }
    };
    // enough for pages of their own
    a.edit(&T, |e| (0..300).for_each(|i| {
        let id = e.new_record();
        e.put(id, A, format!("{i} {}", "x".repeat(200)));
    }))
    .unwrap();
    sync(&mut a, &[&place], days(1));
    sync(&mut b, &[&place], days(1));
    settle(&mut a, &mut b);
    let count = |what: &str| place.dropped.lock().unwrap().iter().filter(|n| n.contains(what)).count();
    assert!(count("/l/") > 0, "nothing settled");
    let before = (count("/l/"), count("/settled/"));
    place.lies.store(true, SeqCst);
    settle(&mut a, &mut b);
    assert_eq!((count("/l/"), count("/settled/")), before);
    place.lies.store(false, SeqCst);
    settle(&mut a, &mut b);
    assert!(count("/l/") > before.0 && count("/settled/") > before.1, "it goes once the pages are there");
    let mut c = open(&d.path().join("c"), 13);
    sync(&mut c, &[&place], days(1));
    assert_eq!(c.list(&T, 1000).len(), 303);
}

/// The first box is a new one, and a device joins on it while the second, which
/// holds all, is away. Nobody else is left to say who had joined: the second
/// box's list is not written over before that is on the first
#[test]
fn another_boxes_list_is_not_written_over_while_it_says_more() {
    let d = tempfile::TempDir::new().unwrap();
    let (first, second) = (Place::default(), Place::default());
    let boxes: [&dyn PieceStore; 2] = [&first, &second];
    for (who, text) in [(11, "a"), (12, "b")] {
        let mut db = open(&d.path().join(text), who);
        add(&mut db, text);
        sync(&mut db, &boxes, days(1));
    }
    let first = Place::default();
    let boxes: [&dyn PieceStore; 2] = [&first, &second];
    let mut c = open(&d.path().join("c"), 13);
    add(&mut c, "c");
    sync(&mut c, &boxes[..1], days(1));
    for _ in 0..3 {
        sync(&mut c, &boxes, days(1));
    }
    let shown = |db: &Db| {
        let mut all: Vec<_> = db.list(&T, 10).into_iter().filter_map(|id| db.text(&T, id, A)).collect();
        all.sort();
        all.join(" ")
    };
    assert_eq!(shown(&c), "a b c");
    // both boxes tell one list by now
    let mut e = open(&d.path().join("e"), 14);
    sync(&mut e, &boxes, days(1));
    assert_eq!(shown(&e), "a b c");
}

/// The box is put back from a copy made before a checkpoint settled and the
/// batches under it went, and a device joins before the others come by: the
/// checkpoint names a list the box no longer has, and is taken on the word of
/// those who come back
#[test]
fn a_checkpoint_settled_after_the_boxes_copy_is_read_by_who_joins_first() {
    for vouched_by in [0, 1] {
        let d = tempfile::TempDir::new().unwrap();
        let place = Place::default();
        let boxes: [&dyn PieceStore; 1] = [&place];
        let mut old = [open(&d.path().join("a"), 11), open(&d.path().join("b"), 12)];
        sync(&mut old[0], &boxes, days(1));
        let older: Vec<(String, Vec<u8>)> = place.list("").unwrap().into_iter().map(|name| (name.clone(), place.get(&name).unwrap())).collect();
        for i in 0..20 {
            add(&mut old[i % 2], &format!("{i:02}"));
        }
        for i in 0..4 {
            sync(&mut old[i % 2], &boxes, days(1));
        }
        old[0].checkpoint(&boxes).unwrap();
        for i in 0..6 {
            sync(&mut old[i % 2], &boxes, days(1));
        }
        for db in &old {
            let store = db.store().unwrap();
            assert!(store.replica.settled().is_some() && store.replica.batches().count() < 5);
        }
        for name in place.list("").unwrap() {
            place.delete(&name).unwrap();
        }
        for (name, bytes) in older {
            place.put(&name, &bytes).unwrap();
        }
        let mut c = open(&d.path().join("c"), 13);
        add(&mut c, "of c");
        sync(&mut c, &boxes, days(1));
        // one of them comes back alone at first
        sync(&mut old[vouched_by], &boxes, days(1));
        sync(&mut c, &boxes, days(1));
        sync(&mut c, &boxes, days(1));
        assert_eq!(c.list(&T, 50).len(), 21, "on the word of {vouched_by}");
        for _ in 0..3 {
            for db in &mut old {
                sync(db, &boxes, days(1));
            }
            sync(&mut c, &boxes, days(1));
        }
        let [a, b] = &old;
        assert_eq!([a, b, &c].map(|db| db.list(&T, 50).len()), [21; 3]);
        // and clean-up goes on with all three
        let mut all = old.into_iter().chain([c]).collect::<Vec<_>>();
        for i in 0..9 {
            add(&mut all[i % 3], &format!("later {i}"));
            sync(&mut all[i % 3], &boxes, days(1));
        }
        all[2].checkpoint(&boxes).unwrap();
        for i in 0..12 {
            sync(&mut all[i % 3], &boxes, days(1));
        }
        for db in &all {
            assert_eq!(db.list(&T, 50).len(), 30);
            assert!(db.store().unwrap().replica.batches().count() < 9);
        }
    }
}

/// A link of a kind this version does not know, which says that it may be
/// passed over: nothing stops, and the list is numbered alike by all
#[test]
fn a_link_that_may_be_passed_over_stops_nobody() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Place::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut a = open(&d.path().join("a"), 11);
    sync(&mut a, &boxes, days(1));
    let (number, head) = {
        let store = a.store().unwrap();
        (store.chain().length, store.chain().head)
    };
    let mut w = commonty_records::codec::Writer::default();
    w.raw(b"CRA2");
    w.varint(number);
    w.raw(&head);
    w.u8(0);
    w.varint(99);
    w.bytes(b"of a later version");
    let k = keys(11);
    let name = k.link_name(number);
    place.put(&name, &k.seal_as(&name, &w.0).unwrap()).unwrap();
    let mut b = open(&d.path().join("b"), 12);
    for i in 0..3 {
        add(&mut a, &format!("a{i}"));
        add(&mut b, &format!("b{i}"));
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
    }
    sync(&mut a, &boxes, days(1));
    assert_eq!([&a, &b].map(|db| (db.list(&T, 50).len(), db.store().unwrap().chain().length)), [(6, number + 2); 2]);
}

/// The read copy cannot be written, for a moment, when the store is opened:
/// the one from before is not added to as if it were this one
#[cfg(unix)]
#[test]
fn a_read_copy_that_could_not_be_replaced_is_not_gone_on_with() {
    let d = tempfile::TempDir::new().unwrap();
    let at = d.path().join("a");
    let mut a = open(&at, 11);
    add(&mut a, "one");
    drop(a);
    drop(open(&at, 11));
    let older = fs::read(at.join("view")).unwrap();
    let mut a = open(&at, 11);
    add(&mut a, "two");
    drop(a);
    // as a stop before it was noted leaves it
    fs::write(at.join("view"), older).unwrap();
    // no file can be begun where whole ones are
    fs::remove_dir_all(at.join("tmp")).unwrap();
    fs::write(at.join("tmp"), b"").unwrap();
    let mut a = open(&at, 11);
    add(&mut a, "three");
    drop(a);
    fs::remove_file(at.join("tmp")).unwrap();
    assert_eq!(open(&at, 11).list(&T, 10).len(), 3);
}

/// A box holds back what others built on: said after a day, not at once, for
/// the other device may be sending it; and no longer once that device put it
/// there again
#[test]
fn the_person_is_told_when_a_box_holds_changes_back() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Place::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, mut b) = (open(&d.path().join("a"), 11), open(&d.path().join("b"), 12));
    add(&mut a, "first");
    sync(&mut a, &boxes, days(1));
    sync(&mut b, &boxes, days(1));
    add(&mut b, "after it");
    sync(&mut b, &boxes, days(1));
    let first = place.list(&keys(11).log_dir(&a.store().unwrap().log())).unwrap();
    assert!(!first.is_empty());
    first.iter().for_each(|name| place.delete(name).unwrap());
    let at = d.path().join("c");
    let mut c = open(&at, 13);
    sync(&mut c, &boxes, days(1));
    assert_eq!((c.list(&T, 10).len(), c.withheld()), (0, None));
    // counted from the first time, over a new start
    drop(c);
    let mut c = open(&at, 13);
    sync(&mut c, &boxes, days(2));
    assert_eq!(c.withheld(), Some(Withheld::Changes));
    assert!(c.withheld().unwrap().to_string().contains("have not arrived"));
    sync(&mut a, &boxes, days(2));
    sync(&mut c, &boxes, days(2));
    assert_eq!((c.list(&T, 10).len(), c.withheld(), a.withheld()), (2, None, None));
}

/// The box lacks a page of the settled checkpoint: a new device says so at
/// once, and nothing once another put it there again
#[test]
fn the_person_is_told_when_a_box_holds_a_page_back() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Place::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut a = open(&d.path().join("a"), 11);
    for i in 0..1500 {
        add(&mut a, &format!("note number {i} with a longer name"));
    }
    sync(&mut a, &boxes, days(1));
    a.checkpoint(&boxes).unwrap();
    for _ in 0..3 {
        sync(&mut a, &boxes, days(1));
    }
    let pages = place.list(&keys(11).page_dir()).unwrap();
    place.delete(&pages[0]).unwrap();
    let mut c = open(&d.path().join("c"), 13);
    sync(&mut c, &boxes, days(1));
    assert_eq!((c.list(&T, 5000).len(), c.withheld()), (0, Some(Withheld::Pages)));
    sync(&mut a, &boxes, days(1));
    sync(&mut c, &boxes, days(1));
    assert_eq!((c.list(&T, 5000).len(), c.withheld()), (1500, None));
}

/// A device long silent is closed by one that is then removed itself. The
/// first reads that only in the middle of its next sync: what the sync says is
/// done is read by the others, whatever becomes of this device's folder then
#[test]
fn a_sync_that_finds_its_own_log_closed_does_not_end_there() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Place::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let gone = Arc::new(AtomicBool::new(false));
    let open = |name: &str, who: u8| {
        let (gone, left) = (gone.clone(), keys(13).device.public());
        let accepts = move |s: &[u8; 32]| if *s == left && gone.load(SeqCst) { Standing::Before } else { Standing::Now };
        Db::open(&d.path().join(name), keys(who), Box::new(accepts), Indexes::default()).unwrap()
    };
    let (mut a, mut b, mut c) = (open("a", 11), open("b", 12), open("c", 13));
    add(&mut a, "first");
    for _ in 0..2 {
        for db in [&mut a, &mut b, &mut c] {
            sync(db, &boxes, days(1));
        }
    }
    add(&mut b, "b is not silent");
    sync(&mut b, &boxes, days(1));
    sync(&mut c, &boxes, days(200));
    gone.store(true, SeqCst);
    add(&mut a, "late");
    sync(&mut a, &boxes, days(1));
    assert_eq!(a.not_on_boxes(), 0);
    drop(a);
    sync(&mut b, &boxes, days(1));
    assert_eq!(b.list(&T, 10).len(), 3);
}

/// A folder comes back as it was before its first sync, after the others
/// closed its log: what is written then is not taken for what they counted
#[test]
fn written_on_a_folder_put_back_after_its_log_was_closed() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Place::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let home = d.path().join("a");
    drop(open(&home, 11));
    let before: Vec<_> = fs::read_dir(&home).unwrap().map(|f| f.unwrap().path()).filter(|p| p.is_file()).map(|p| (p.clone(), fs::read(p).unwrap())).collect();
    let (mut a, mut b) = (open(&home, 11), open(&d.path().join("b"), 12));
    add(&mut a, "first");
    for _ in 0..2 {
        sync(&mut a, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
    }
    drop(a);
    sync(&mut b, &boxes, days(200));
    // what a clean-up drops once all have agreed
    for name in place.list("").unwrap().into_iter().filter(|n| n.contains("/l/")) {
        place.held.delete(&name).unwrap();
    }
    fs::remove_dir_all(&home).unwrap();
    fs::create_dir_all(&home).unwrap();
    for (path, bytes) in before {
        fs::write(path, bytes).unwrap();
    }
    let mut a = open(&home, 11);
    add(&mut a, "second");
    sync(&mut a, &boxes, days(200));
    sync(&mut b, &boxes, days(200));
    let all: Vec<_> = b.list(&T, 10).into_iter().filter_map(|id| b.text(&T, id, A)).collect();
    assert!(all.contains(&"second".to_string()), "{all:?}");
}

/// A folder comes back older and damaged: what its device then writes does not
/// disappear under what it had written before, which it reads only later
#[test]
fn written_after_an_older_folder_was_recovered_is_not_passed_over() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Place::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let home = d.path().join("a");
    let (mut a, mut b) = (open(&home, 11), open(&d.path().join("b"), 12));
    let id = add(&mut a, "first");
    sync(&mut a, &boxes, days(1));
    drop(a);
    let before: Vec<_> = fs::read_dir(&home).unwrap().map(|f| f.unwrap().path()).filter(|p| p.is_file()).map(|p| (p.clone(), fs::read(p).unwrap())).collect();
    let mut a = open(&home, 11);
    for n in 0..5 {
        a.edit(&T, |e| e.put(id, A, format!("before {n}").as_str())).unwrap();
        sync(&mut a, &boxes, days(1));
    }
    drop(a);
    fs::remove_dir_all(&home).unwrap();
    fs::create_dir_all(&home).unwrap();
    for (path, mut bytes) in before {
        if path.file_name().unwrap().to_string_lossy().starts_with("journal-") {
            let last = bytes.len() - 1;
            bytes[last] ^= 1;
        }
        fs::write(path, bytes).unwrap();
    }
    let (mut a, _) = Db::recover(&home, keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
    let new = add(&mut a, "after");
    a.edit(&T, |e| e.put(id, A, "after")).unwrap();
    sync(&mut a, &boxes, days(1));
    for _ in 0..2 {
        sync(&mut b, &boxes, days(1));
        sync(&mut a, &boxes, days(1));
    }
    assert_eq!(b.text(&T, new, A).as_deref(), Some("after"));
    let shown = b.text(&T, id, A);
    assert!(shown.as_deref() == Some("after") || !a.unsent().is_empty(), "{shown:?}");
}

/// Everything was deleted and forgotten: the checkpoint that says so is one, or
/// a device that has not read it would begin a history of its own
#[test]
fn the_checkpoint_of_an_emptied_store_is_one() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Place::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let mut a = open(&d.path().join("a"), 11);
    let id = add(&mut a, "gone");
    sync(&mut a, &boxes, days(1));
    a.edit(&T, |e| e.delete(id)).unwrap();
    for _ in 0..4 {
        a.checkpoint(&boxes).unwrap();
        sync(&mut a, &boxes, days(1));
    }
    let settled: Vec<_> = place.list("").unwrap().into_iter().filter(|n| n.contains("/settled/")).collect();
    assert!(!settled.is_empty());
    for name in settled {
        let (plain, _) = keys(11).open_as(&name, &place.get(&name).unwrap()).unwrap();
        assert!(a.store().unwrap().replica.is_checkpoint(&plain));
    }
}

/// Before its first sync a store takes one large change, then its journal goes
/// bad twice: each recovery brings the change over, whole
#[test]
fn a_large_change_is_brought_over_by_a_store_on_no_list() {
    let d = tempfile::TempDir::new().unwrap();
    let home = d.path().join("a");
    let mut a = open(&home, 11);
    a.edit(&T, |e| {
        for n in 0..40 {
            let id = e.new_record();
            e.put(id, A, format!("song {n}").as_str());
        }
    })
    .unwrap();
    for turn in 0..2 {
        // what goes bad is a later one
        add(&mut a, "later");
        drop(a);
        let journal = fs::read_dir(&home).unwrap().map(|f| f.unwrap().path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with("journal-")).unwrap();
        let mut bytes = fs::read(&journal).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        fs::write(&journal, bytes).unwrap();
        a = Db::recover(&home, keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap().0;
        let songs = a.list(&T, 100).into_iter().filter_map(|id| a.text(&T, id, A)).filter(|t| t.starts_with("song")).count();
        assert_eq!(songs, 40, "after recovery {turn}");
    }
}

/// A device is closed as silent by one it has not heard of, which is removed
/// then. What its next sync says is done stays, though its folder is lost whole
/// right after and nothing of it is there to make it again
#[test]
fn what_a_sync_calls_done_outlives_the_folder() {
    let d = tempfile::TempDir::new().unwrap();
    let place = Place::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let gone = Arc::new(AtomicBool::new(false));
    let open = |name: &str, who: u8| {
        let (gone, left) = (gone.clone(), keys(13).device.public());
        let accepts = move |s: &[u8; 32]| if *s == left && gone.load(SeqCst) { Standing::Before } else { Standing::Now };
        Db::open(&d.path().join(name), keys(who), Box::new(accepts), Indexes::default()).unwrap()
    };
    let mut a = open("a", 11);
    add(&mut a, "first");
    sync(&mut a, &boxes, days(1));
    let mut c = open("c", 13);
    sync(&mut c, &boxes, days(1));
    sync(&mut c, &boxes, days(200));
    gone.store(true, SeqCst);
    add(&mut a, "late");
    sync(&mut a, &boxes, days(1));
    drop(a);
    let mut again = open("a again", 11);
    let mut b = open("b", 12);
    for _ in 0..2 {
        sync(&mut again, &boxes, days(1));
        sync(&mut b, &boxes, days(1));
    }
    let all: Vec<_> = b.list(&T, 10).into_iter().filter_map(|id| b.text(&T, id, A)).collect();
    assert!(all.contains(&"late".to_string()), "{all:?}");
}

/// A device removes a lost phone while a batch of the phone's is gone from the
/// box. It waits for that one, and by itself removes the phone with all it had
/// sent once another device has put it back; after half a year, without it
#[test]
fn a_removal_waits_for_what_cannot_be_read_yet() {
    for comes_back in [true, false] {
        let d = tempfile::TempDir::new().unwrap();
        let place = Place::default();
        let boxes: [&dyn PieceStore; 1] = [&place];
        let open = |name: &str, who: u8| Db::open(&d.path().join(name), keys(who), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
        let (mut a, mut phone) = (open("a", 11), open("phone", 12));
        for text in ["one", "two", "three"] {
            add(&mut phone, text);
            sync(&mut phone, &boxes, days(1));
            sync(&mut a, &boxes, days(1));
        }
        assert_eq!(a.list(&T, 10).len(), 3);
        let log = phone.store().unwrap().log();
        let mut sent = place.list(&keys(11).log_dir(&log)).unwrap();
        sent.sort();
        assert_eq!(sent.len(), 3);
        place.delete(&sent[0]).unwrap();
        let mut b = open("b", 13);
        sync(&mut b, &boxes, days(1));
        let said = b.store().unwrap().remove(&boxes, log);
        assert!(matches!(said, Err(commonty_records_store::store::Error::Unread)), "{said:?}");
        let cut = |db: &Db| db.store().unwrap().chain().access.cut(&log).map(|c| c.0);
        sync(&mut b, &boxes, days(2));
        assert_eq!(cut(&b), None, "closed before all was read");
        if comes_back {
            sync(&mut a, &boxes, days(3));
            sync(&mut b, &boxes, days(3));
            assert_eq!((cut(&b), b.list(&T, 10).len()), (Some(3), 3));
            sync(&mut a, &boxes, days(4));
            assert_eq!(a.list(&T, 10).len(), 3);
        } else {
            sync(&mut b, &boxes, days(400_000));
            assert_eq!(cut(&b), Some(0), "waited for without end");
        }
    }
}

/// The box lost links, a new device put its own there, and one after them no
/// device here has read: the writer it let in stays one, though the device that
/// takes it off the box stops before it has said it again. `holds`: whether one
/// that held a lost link is still here
#[test]
fn a_link_nobody_here_had_read_is_said_again() {
    for (holds, stops) in [(true, false), (true, true), (false, false), (false, true)] {
        let d = tempfile::TempDir::new().unwrap();
        let place = Place::default();
        let boxes: [&dyn PieceStore; 1] = [&place];
        let open = |name: &str, who: u8| Db::open(&d.path().join(name), keys(who), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
        let joins = |name: &str, who: u8| {
            let mut db = open(name, who);
            add(&mut db, name);
            sync(&mut db, &boxes, days(1));
            db
        };
        let mut a = joins("a", 11);
        if holds {
            drop(a);
            a = joins("b", 12);
        }
        let known = u64::from(holds) + 1;
        // these two are not here any more
        drop(joins("e", 14));
        drop(joins("f", 15));
        for lost in 1..=known {
            place.delete(&keys(11).link_name(lost)).unwrap();
        }
        let left = keys(11).link_name(known + 1);
        assert!(place.exists(&left).unwrap());
        let mut c = joins("c", 13);
        // a's next change of who may write meets what is left over
        let next = if holds { "b" } else { "a" };
        let gone = c.store().unwrap().log();
        let mut change = |db: &Db| if holds { db.syncer().unwrap().sync_at(&boxes, days(1)) } else { db.store().unwrap().remove(&boxes, gone) };
        if stops {
            *place.last.lock().unwrap() = Some(left.clone());
            assert!(change(&a).is_err());
            assert!(!place.exists(&left).unwrap(), "the link was not taken off");
            *place.last.lock().unwrap() = None;
            drop(a);
            a = open(next, if holds { 12 } else { 11 });
        }
        change(&a).unwrap();
        for _ in 0..3 {
            sync(&mut a, &boxes, days(1));
            sync(&mut c, &boxes, days(1));
        }
        for db in [&a, &c] {
            let mut shown: Vec<_> = db.list(&T, 10).into_iter().filter_map(|id| db.text(&T, id, A)).collect();
            shown.sort();
            let want: &[&str] = if holds { &["a", "b", "c", "f"] } else { &["a", "c", "f"] };
            assert_eq!(shown, want, "holds {holds}, stops {stops}");
        }
    }
}
