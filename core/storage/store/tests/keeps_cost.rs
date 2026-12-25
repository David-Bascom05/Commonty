//! A sync asks the boxes about its keep records only for what changed, however
//! long the boxes take to answer: over the relay a look at each box is more
//! than a second, and a device there has a few hundred frames a day.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use std::collections::BTreeSet;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

#[derive(Default)]
struct Net {
    slow: AtomicBool,
    asked: AtomicUsize,
}

struct Far(Arc<MemStore>, Arc<Net>);

impl Far {
    fn asked(&self) -> &MemStore {
        self.1.asked.fetch_add(1, SeqCst);
        &self.0
    }
}

impl PieceStore for Far {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.asked().put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.asked().get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.asked().get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.asked().exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.asked().delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.asked().list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.asked().list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> {
        // past a second, so the clock has moved by the time all have answered
        if self.1.slow.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(1100));
        }
        self.asked().free()
    }
    fn space(&self) -> io::Result<(u64, u64)> { self.asked().space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.asked().disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

#[test]
fn a_far_boxs_slow_answer_does_not_sign_every_keep_record_again() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    let net = Arc::new(Net::default());
    for i in 0..3u64 {
        c.attach(i + 1, "r", &format!("h{i}"), &format!("b{i}"), Arc::new(Far(Arc::new(MemStore::new(1 << 40)), net.clone())));
    }
    for i in 0..20 {
        c.put(&format!("f{i}"), format!("file {i}").as_bytes()).unwrap();
    }
    c.sync().unwrap();
    c.sync().unwrap();
    let sync = |c: &mut Client| {
        net.asked.store(0, SeqCst);
        c.sync().unwrap();
        net.asked.load(SeqCst)
    };
    let near = sync(&mut c);
    net.slow.store(true, SeqCst);
    let (first, second) = (sync(&mut c), sync(&mut c));
    assert!(first <= near && second <= near, "near boxes: {near} requests a sync; far ones: {first}, then {second}");
}

type Asked = Arc<Mutex<BTreeSet<String>>>;

// A box that can be taken away, noting which keep records it is asked about
struct Near {
    store: MemStore,
    gone: AtomicBool,
    asked: Asked,
}

impl Near {
    fn up(&self) -> io::Result<&MemStore> {
        if self.gone.load(SeqCst) {
            return Err(io::ErrorKind::ConnectionRefused.into());
        }
        Ok(&self.store)
    }
    fn named(&self, n: &str) -> io::Result<&MemStore> {
        if let Some((_, stripe)) = n.split_once("keep/") {
            self.asked.lock().unwrap().insert(stripe.to_string());
        }
        self.up()
    }
}

impl PieceStore for Near {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.named(n)?.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.named(n)?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.named(n)?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.named(n)?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.named(n)?.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.up()?.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.up()?.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { self.up()?.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.up()?.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.up()?.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

struct Three {
    _dir: TempDir,
    c: Client,
    boxes: Vec<Arc<Near>>,
    asked: Asked,
}

impl Three {
    // three boxes, eight stripes, and nothing left to sign
    fn new() -> Three {
        let dir = TempDir::new().unwrap();
        let (c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
        let mut t = Three { _dir: dir, c, boxes: Vec::new(), asked: Arc::default() };
        for _ in 0..3 {
            t.add();
        }
        // a sync after each, so each is a bundle and a stripe of its own
        for i in 0..8 {
            t.c.put(&format!("f{i}"), format!("file {i}").as_bytes()).unwrap();
            t.c.sync().unwrap();
        }
        t.c.sync().unwrap();
        assert_eq!(t.sync(), 0, "nothing changed, nothing asked");
        assert_eq!(t.c.waiting_uploads(), 0, "nothing still waits to go up");
        assert!(t.stripes() >= 8, "{} stripes", t.stripes());
        t.names(&[1, 2, 3]);
        t
    }

    fn add(&mut self) {
        let near = Arc::new(Near { store: MemStore::new(1 << 40), gone: AtomicBool::new(false), asked: self.asked.clone() });
        let i = self.boxes.len() as u64;
        self.c.attach(i + 1, "r", &format!("h{i}"), &format!("b{i}"), near.clone());
        self.boxes.push(near);
    }

    // how many stripes' keep records one sync asks about
    fn sync(&mut self) -> usize {
        self.asked.lock().unwrap().clear();
        self.c.sync().unwrap();
        self.asked.lock().unwrap().len()
    }

    // one pass over what is due: how many were, and how many got a new record
    fn pass(&self) -> (usize, usize) {
        let k = self.c.keeps_due();
        while k.step() {}
        k.save();
        assert_eq!(k.done(), k.due(), "one was left");
        (k.due(), k.signed())
    }

    fn stripes(&self) -> usize {
        self.c.cat.bundles.values().filter(|b| b.stripe.is_some()).count()
    }

    // the places every stripe's last signing had an answer from
    #[track_caller]
    fn names(&self, places: &[u64]) {
        let text = std::fs::read_to_string(self.c.dir().join("keeps-signed")).unwrap();
        assert_eq!(text.lines().count(), self.stripes(), "a mark a stripe: {text}");
        for line in text.lines() {
            let mark: Vec<&str> = line.split(' ').collect();
            let [_name, _record, _at, _places, answered, _refused, _head] = mark[..] else { panic!("{line}") };
            let answered: Vec<u64> = answered.split(',').map(|p| p.parse().unwrap()).collect();
            assert_eq!(answered, places, "{line}");
        }
    }
}

#[test]
fn a_box_gone_and_back_signs_every_keep_record_once_each_time() {
    let mut t = Three::new();
    t.boxes[2].gone.store(true, SeqCst);
    assert_eq!(t.sync(), t.stripes(), "gone: every record again");
    t.names(&[1, 2]);
    assert_eq!(t.sync(), 0, "and only once");
    t.boxes[2].gone.store(false, SeqCst);
    assert_eq!(t.sync(), t.stripes(), "back: every record again");
    t.names(&[1, 2, 3]);
    assert_eq!(t.sync(), 0);
}

// A record is about the boxes with a piece of the stripe: a new box has none
#[test]
fn a_box_added_signs_only_what_goes_to_it() {
    let mut t = Three::new();
    t.add();
    assert_eq!(t.sync(), 0, "no piece is there yet");
    t.names(&[1, 2, 3]);
    // signed beside the client, as the app does: a recovery commit reads the
    // records too, and is not counted here
    t.c.keeps_elsewhere = true;
    t.c.put("f8", b"file 8").unwrap();
    t.c.sync().unwrap();
    assert_eq!(t.pass(), (1, 0), "the new stripe alone, its record written by the upload");
    assert_eq!(t.pass(), (0, 0), "and only once");
}

// What such a box holds that no stripe's record names is found within the hour
#[test]
fn an_hour_on_every_keep_record_is_looked_at_and_none_signed_anew() {
    let mut t = Three::new();
    t.add();
    assert_eq!(t.sync(), 0);
    t.c.clock = Some(t.c.now() + 3600);
    assert_eq!(t.pass(), (t.stripes(), 0));
    assert_eq!(t.pass(), (0, 0), "and only once");
}

// A repair signs on what it found itself, so the next sync has nothing to redo
#[test]
fn a_repair_that_finds_a_box_gone_signs_on_what_it_found() {
    let mut t = Three::new();
    t.boxes[2].gone.store(true, SeqCst);
    t.c.repair(false).unwrap();
    t.names(&[1, 2]);
    assert_eq!(t.sync(), 0, "signed by the repair already");
}
