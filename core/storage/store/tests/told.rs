//! A restart does not send the boxes a catalog they already have: what each
//! box was told, and when, is kept with the folder, so a client opened again
//! does what one that never closed would do.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use tempfile::TempDir;

struct Box3(Arc<MemStore>, Arc<AtomicUsize>);

impl PieceStore for Box3 {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        // a device's catalog, not the mark beside it
        if n.starts_with("index/") && !n.contains('.') {
            self.1.fetch_add(1, SeqCst);
        }
        self.0.put(n, b)
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.0.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.0.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.0.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.0.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { self.0.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.0.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

const THEN: u64 = 1_000_000;

struct World {
    dir: TempDir,
    boxes: Vec<Arc<MemStore>>,
    sent: Arc<AtomicUsize>,
}

impl World {
    // three boxes, one file, all sent and told at THEN
    fn new() -> World {
        let w = World {
            dir: TempDir::new().unwrap(),
            boxes: (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect(),
            sent: Arc::default(),
        };
        let (mut c, _) = Client::init(&w.dir.path().join("laptop"), "laptop").unwrap();
        w.attach(&mut c, THEN);
        c.put("a", b"a file").unwrap();
        c.sync().unwrap();
        c.sync().unwrap();
        w
    }
    fn attach(&self, c: &mut Client, now: u64) {
        c.clock = Some(now);
        for (i, b) in self.boxes.iter().enumerate() {
            c.attach(i as u64 + 1, "r", &format!("h{i}"), &format!("b{i}"), Arc::new(Box3(b.clone(), self.sent.clone())));
        }
    }
    fn open(&self, now: u64) -> Client {
        let mut c = Client::open(&self.dir.path().join("laptop")).unwrap();
        self.attach(&mut c, now);
        c
    }
    // how often a catalog goes to a box in one sync
    fn sends(&self, c: &mut Client) -> usize {
        self.sent.store(0, SeqCst);
        c.sync().unwrap();
        self.sent.load(SeqCst)
    }
}

#[test]
fn a_restart_sends_no_box_a_catalog_it_has() {
    let w = World::new();
    assert_eq!(w.sends(&mut w.open(THEN + 60)), 0);
    assert_eq!(w.sends(&mut w.open(THEN + 3599)), 0);
}

// the hourly telling is counted from the last one, restarts or not
#[test]
fn a_restart_puts_off_no_telling() {
    let w = World::new();
    assert_eq!(w.sends(&mut w.open(THEN + 1800)), 0);
    let mut c = w.open(THEN + 3600);
    assert_eq!(w.sends(&mut c), 3);
    assert_eq!(w.sends(&mut w.open(THEN + 3700)), 0);
}

#[test]
fn a_box_that_no_longer_holds_this_mark_is_told_again() {
    let w = World::new();
    let marks = w.boxes[0].list("index/").unwrap();
    let (mark, name) = (marks.iter().find(|n| n.contains('.')).unwrap(), marks.iter().find(|n| !n.contains('.')).unwrap());
    // box 1 lost the catalog, box 2 went back to an older one
    w.boxes[1].delete(name).unwrap();
    w.boxes[2].delete(mark).unwrap();
    w.boxes[2].put(&format!("{name}.000000000000000000000000"), b"1").unwrap();
    assert_eq!(w.sends(&mut w.open(THEN + 60)), 2);
}

#[test]
fn a_change_not_told_before_the_restart_is_sent() {
    let w = World::new();
    let mut c = w.open(THEN + 60);
    c.put("b", b"another").unwrap();
    drop(c);
    assert_eq!(w.sends(&mut w.open(THEN + 120)), 3);
}

#[test]
fn a_clock_gone_back_or_a_spoilt_note_sends_it_again() {
    let w = World::new();
    assert_eq!(w.sends(&mut w.open(THEN - 60)), 3);
    let w = World::new();
    std::fs::write(w.dir.path().join("laptop/told"), b"\xff nonsense").unwrap();
    assert_eq!(w.sends(&mut w.open(THEN + 60)), 3);
    // a note from under another generation of the account's keys
    let w = World::new();
    let note = w.dir.path().join("laptop/told");
    let older: String = std::fs::read_to_string(&note).unwrap().lines()
        .map(|l| { let mut f: Vec<&str> = l.split(' ').collect(); f[1] = "9"; f.join(" ") + "\n" })
        .collect();
    std::fs::write(&note, older).unwrap();
    assert_eq!(w.sends(&mut w.open(THEN + 60)), 3);
}

// a box that lists what it holds and takes no write (a disk gone read-only, its
// marker gone) has not taken this sitting's first telling: nothing may go on as
// though it had
#[test]
fn a_box_that_takes_no_write_after_a_restart_is_not_counted() {
    let w = World::new();
    w.boxes.iter().for_each(|b| b.fail_puts.store(true, SeqCst));
    let mut c = w.open(THEN + 60);
    c.take_in_first = true;
    assert_eq!(c.sync().unwrap().published, 0);
    assert!(c.take_in_first, "the sync was called done with no box taking it");
    w.boxes.iter().for_each(|b| b.fail_puts.store(false, SeqCst));
    assert_eq!(w.sends(&mut c), 0, "taken now, and no catalog sent for it");
    assert!(!c.take_in_first);
}
