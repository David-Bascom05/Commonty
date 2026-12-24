//! A sync asks the boxes about its keep records only for what changed, however
//! long the boxes take to answer: over the relay a look at each box is more
//! than a second, and a device there has a few hundred frames a day.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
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
