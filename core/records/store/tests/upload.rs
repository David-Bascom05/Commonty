//! Changes made between two syncs go up as few batches, and never under a
//! number that may already be on a box.
mod once;

use commonty_records_store::app::{Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use once::Once;

const T: Table = Table::new("notes", 1);
const A: Text = Text::new("a");

fn open(dir: &Path, who: u8) -> Db {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    Db::open(dir, keys, Box::new(|_| Standing::Now), Indexes::default()).unwrap()
}

fn add(db: &mut Db, s: &str) {
    db.edit(&T, |e| {
        let id = e.new_record();
        e.put(id, A, s)
    })
    .unwrap();
}

fn all(db: &Db) -> BTreeSet<String> {
    db.list(&T, usize::MAX).into_iter().filter_map(|i| db.text(&T, i, A)).collect()
}

/// A box that counts what is put, and may lose its answers
struct Counting {
    inner: Once,
    puts: AtomicUsize,
    /// what is put arrives, and the answer does not
    unanswered: AtomicBool,
}

impl Counting {
    fn at(dir: &Path) -> Counting {
        Counting { inner: Once(DirStore::create_local(dir).unwrap()), puts: AtomicUsize::new(0), unanswered: AtomicBool::new(false) }
    }
    fn puts(&self) -> usize {
        self.puts.swap(0, Relaxed)
    }
}

impl PieceStore for Counting {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        self.puts.fetch_add(1, Relaxed);
        self.inner.put(n, b)?;
        match self.unanswered.load(Relaxed) && n.contains("/l/") {
            true => Err(io::Error::other("no answer")),
            false => Ok(()),
        }
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> {
        self.inner.get(n)
    }
    fn get_range(&self, n: &str, a: u64, l: u64) -> io::Result<Vec<u8>> {
        self.inner.get_range(n, a, l)
    }
    fn exists(&self, n: &str) -> io::Result<bool> {
        self.inner.exists(n)
    }
    fn delete(&self, n: &str) -> io::Result<()> {
        self.inner.delete(n)
    }
    fn list(&self, d: &str) -> io::Result<Vec<String>> {
        self.inner.list(d)
    }
    fn free(&self) -> io::Result<u64> {
        self.inner.free()
    }
    fn list_page(&self, d: &str, a: &str, l: usize) -> io::Result<Vec<String>> {
        self.inner.list_page(d, a, l)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.inner.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.inner.disks()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.inner.takes_checkpoints()
    }
    fn takes_records(&self) -> io::Result<bool> {
        self.inner.takes_records()
    }
    commonty_storage::no_retention!();
}

#[test]
fn many_changes_go_up_as_one() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Counting::at(&dir.path().join("box"));
    let (mut a, mut b) = (open(&dir.path().join("a"), 11), open(&dir.path().join("b"), 12));
    a.sync(&[&place]).unwrap();
    b.sync(&[&place]).unwrap();
    a.sync(&[&place]).unwrap();
    place.puts();
    for i in 0..300 {
        add(&mut a, &format!("n{i}"));
    }
    // edits of one field over and over, each replacing the last
    let one = a.list(&T, 1)[0];
    for i in 0..50 {
        a.edit(&T, |e| e.put(one, A, format!("again {i}"))).unwrap();
    }
    a.sync(&[&place]).unwrap();
    let puts = place.puts();
    assert!(puts <= 8, "{puts} puts for 350 changes");
    assert_eq!(a.not_on_boxes(), 0);
    b.sync(&[&place]).unwrap();
    assert_eq!(all(&b), all(&a));
    assert_eq!(b.text(&T, one, A).as_deref(), Some("again 49"));
    // and as the store reads itself again, with no checkpoint it never had
    drop(a);
    let a = open(&dir.path().join("a"), 11);
    assert_eq!(all(&a), all(&b));
    assert!(a.store().unwrap().replica.settled().is_none(), "joining made up a checkpoint");
}

/// What arrived without an answer is on the box: joining it to later changes
/// would send its number twice
#[test]
fn an_upload_without_an_answer_is_not_joined_again() {
    for second_box in [false, true] {
        let dir = tempfile::TempDir::new().unwrap();
        let place = Counting::at(&dir.path().join("box"));
        let other = Counting::at(&dir.path().join("other"));
        let boxes: Vec<&dyn PieceStore> = if second_box { vec![&place, &other] } else { vec![&place] };
        let (mut a, mut b) = (open(&dir.path().join("a"), 11), open(&dir.path().join("b"), 12));
        a.sync(&boxes).unwrap();
        b.sync(&boxes).unwrap();
        a.sync(&boxes).unwrap();
        let log = a.store().unwrap().log();
        place.unanswered.store(true, Relaxed);
        add(&mut a, "one");
        add(&mut a, "two");
        assert!(a.sync(&boxes).is_err());
        add(&mut a, "three");
        add(&mut a, "four");
        // the box it went to is away, and another has none of it
        let without: Vec<&dyn PieceStore> = if second_box { vec![&other] } else { vec![&place] };
        let _ = a.sync(&without);
        place.unanswered.store(false, Relaxed);
        add(&mut a, "five");
        a.sync(&boxes).unwrap();
        a.sync(&boxes).unwrap();
        b.sync(&boxes).unwrap();
        assert_eq!(a.store().unwrap().log(), log, "joined again with a new log");
        assert_eq!(all(&a).len(), 5);
        assert_eq!(all(&b), all(&a), "second box {second_box}");
        assert!(a.unsent().is_empty());
    }
}

/// Two copies of one folder, each with changes of its own not yet sent: none
/// is lost, and what they share is not put to the person twice
#[test]
fn two_copies_with_unsent_changes_lose_none() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Counting::at(&dir.path().join("box"));
    let (at, old) = (dir.path().join("a"), dir.path().join("old"));
    let mut a = open(&at, 11);
    a.sync(&[&place]).unwrap();
    add(&mut a, "shared one");
    add(&mut a, "shared two");
    let shared = a.list(&T, usize::MAX)[0];
    drop(a);
    std::fs::create_dir_all(&old).unwrap();
    for f in std::fs::read_dir(&at).unwrap().map(Result::unwrap).filter(|f| f.path().is_file()) {
        std::fs::copy(f.path(), old.join(f.file_name())).unwrap();
    }
    let mut a = open(&at, 11);
    a.edit(&T, |e| e.put(shared, A, "changed by the first")).unwrap();
    a.sync(&[&place]).unwrap();
    let mut restored = open(&old, 11);
    restored.edit(&T, |e| e.put(shared, A, "changed by the second")).unwrap();
    add(&mut restored, "only the second");
    for _ in 0..3 {
        restored.sync(&[&place]).unwrap();
        a.sync(&[&place]).unwrap();
    }
    let mut b = open(&dir.path().join("b"), 12);
    b.sync(&[&place]).unwrap();
    let has = all(&b);
    assert!(has.contains("only the second"), "{has:?}");
    // one of the two changes of a field stands, and the other is shown to the
    // person: neither goes silently
    let waiting: Vec<Vec<u8>> = restored.unsent().into_iter().chain(a.unsent()).filter_map(|u| u.value).collect();
    for wrote in ["changed by the first", "changed by the second"] {
        assert!(has.contains(wrote) || waiting.iter().any(|v| v == wrote.as_bytes()), "{wrote} is gone: {has:?}, {waiting:?}");
    }
}

/// A copy writes something else first: what the other copy changed under an
/// earlier number of the same log was not seen by it, and is not written over
/// without a word
#[test]
fn a_copy_has_not_seen_what_the_other_wrote_under_an_earlier_number() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Counting::at(&dir.path().join("box"));
    let (at, old) = (dir.path().join("a"), dir.path().join("old"));
    let mut a = open(&at, 11);
    a.sync(&[&place]).unwrap();
    add(&mut a, "as before");
    a.sync(&[&place]).unwrap();
    let shared = a.list(&T, 1)[0];
    drop(a);
    std::fs::create_dir_all(&old).unwrap();
    for f in std::fs::read_dir(&at).unwrap().map(Result::unwrap).filter(|f| f.path().is_file()) {
        std::fs::copy(f.path(), old.join(f.file_name())).unwrap();
    }
    let mut a = open(&at, 11);
    a.edit(&T, |e| e.put(shared, A, "changed by the first")).unwrap();
    a.sync(&[&place]).unwrap();
    let mut restored = open(&old, 11);
    add(&mut restored, "only the second");
    restored.edit(&T, |e| e.put(shared, A, "changed by the second")).unwrap();
    for _ in 0..3 {
        restored.sync(&[&place]).unwrap();
        a.sync(&[&place]).unwrap();
    }
    let mut b = open(&dir.path().join("b"), 12);
    b.sync(&[&place]).unwrap();
    let has = all(&b);
    assert!(has.contains("only the second"), "{has:?}");
    let waiting: Vec<Vec<u8>> = restored.unsent().into_iter().chain(a.unsent()).filter_map(|u| u.value).collect();
    for wrote in ["changed by the first", "changed by the second"] {
        assert!(has.contains(wrote) || waiting.iter().any(|v| v == wrote.as_bytes()), "{wrote} is gone: {has:?}, {waiting:?}");
    }
}

/// A batch of many changes is a batch like any other: a device that sends one
/// for each change and one that joins them read each other, and agree on
/// checkpoints
#[test]
fn devices_that_join_and_that_do_not_read_each_other() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Counting::at(&dir.path().join("box"));
    let (mut joins, mut single) = (open(&dir.path().join("a"), 11), open(&dir.path().join("b"), 12));
    single.store().unwrap().one_by_one = true;
    joins.sync(&[&place]).unwrap();
    single.sync(&[&place]).unwrap();
    for round in 0..4 {
        for db in [&mut joins, &mut single] {
            for i in 0..30 {
                add(db, &format!("{round}-{i}-{}", db.not_on_boxes()));
            }
            let first = db.list(&T, 1)[0];
            db.edit(&T, |e| e.put(first, A, format!("first of round {round}"))).unwrap();
            db.sync(&[&place]).unwrap();
        }
        match round % 2 {
            0 => joins.checkpoint(&[&place]).unwrap(),
            _ => single.checkpoint(&[&place]).unwrap(),
        }
        for _ in 0..3 {
            single.sync(&[&place]).unwrap();
            joins.sync(&[&place]).unwrap();
        }
        assert_eq!(all(&joins), all(&single), "round {round}");
    }
    assert!(joins.store().unwrap().replica.settled().is_some() && single.store().unwrap().replica.settled().is_some());
    assert!(joins.unsent().is_empty() && single.unsent().is_empty());
}
