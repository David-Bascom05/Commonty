//! Uploads beside reads and saves (the app's uploader, upload.rs), in a
//! test binary of its own: its timings are not shared with other tests
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use std::sync::Arc;
use tempfile::TempDir;

// deterministic bytes that do not compress or repeat
fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

// a box that takes pieces only when the test lets it: an upload under way
// for as long as the test needs one
#[derive(Default)]
struct Gate {
    open: std::sync::Mutex<bool>,
    turned: std::sync::Condvar,
    waiting: std::sync::atomic::AtomicUsize,
}
struct Held(Arc<MemStore>, Arc<Gate>);
impl PieceStore for Held {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        if bytes.len() > 1 << 20 {
            let g = &self.1;
            g.waiting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut open = g.open.lock().unwrap();
            while !*open {
                open = g.turned.wait(open).unwrap();
            }
            drop(open);
            g.waiting.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
        self.0.put(name, bytes)
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.0.get(name) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(name, offset, len) }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.0.exists(name) }
    fn delete(&self, name: &str) -> std::io::Result<()> { self.0.delete(name) }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.0.list(prefix) }
    fn free(&self) -> std::io::Result<u64> { self.0.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
}

// Uploads have nothing to do with reading or saving (the app's uploader):
// while a bundle's pieces are on their way to the boxes, the client is free,
// reads answer at once and saves are taken; then everything is on the
// boxes, readable from them alone
#[test]
fn reads_and_saves_never_wait_on_an_upload() {
    let dir = TempDir::new().unwrap();
    let (mut c, recovery) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    let root = Keys::from_recovery(&recovery).unwrap();
    c.clock = Some(1_000_000);
    let gate = Arc::new(Gate::default());
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in boxes.iter().enumerate() {
        let held: Arc<dyn PieceStore> = Arc::new(Held(b.clone(), gate.clone()));
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), held);
    }
    c.upload_elsewhere = true;
    let big = data(17_000_000, 7);
    c.put("photos/o/big", &big).unwrap();
    c.put("notes.txt", b"kept").unwrap();
    // a sync with an uploader running uploads nothing itself
    c.sync().unwrap();
    assert!(c.take_upload().is_some(), "the sync left the sealed bundle to the uploader");
    let c = Arc::new(std::sync::Mutex::new(c));
    let up = {
        let c = c.clone();
        std::thread::spawn(move || {
            let mut sent = 0;
            loop {
                let Some(job) = c.lock().unwrap().take_upload() else { return sent };
                let p = job.prepare().unwrap();
                assert!(c.lock().unwrap().start_upload(&p).unwrap());
                p.send().unwrap();
                c.lock().unwrap().finish_upload(p).unwrap();
                sent += 1;
            }
        })
    };
    // pieces on their way, held there
    let t0 = std::time::Instant::now();
    while gate.waiting.load(std::sync::atomic::Ordering::SeqCst) == 0 {
        assert!(t0.elapsed() < std::time::Duration::from_secs(60), "the upload never reached the boxes");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let mut slowest = std::time::Duration::ZERO;
    for n in 0..50 {
        let t = std::time::Instant::now();
        let mut g = c.try_lock().expect("the client is free while pieces go up");
        assert_eq!(g.get("notes.txt").unwrap(), b"kept");
        slowest = slowest.max(t.elapsed());
        g.put(&format!("new/{n}"), b"saved meanwhile").unwrap();
    }
    assert!(slowest < std::time::Duration::from_millis(100), "a read took {slowest:?} during the upload");
    assert!(gate.waiting.load(std::sync::atomic::Ordering::SeqCst) > 0, "the upload was under way throughout");
    *gate.open.lock().unwrap() = true;
    gate.turned.notify_all();
    assert!(up.join().unwrap() >= 1);
    let mut c = Arc::try_unwrap(c).ok().unwrap().into_inner().unwrap();
    c.upload_elsewhere = false;
    c.sync().unwrap();
    let rdir = TempDir::new().unwrap();
    let mut r = Client::create(&rdir.path().join("dev"), "reader", Keys::from_master(*root.master())).unwrap();
    r.clock = Some(1_000_000);
    for (i, b) in boxes.iter().enumerate() {
        r.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
    r.sync().unwrap();
    assert_eq!(r.get("photos/o/big").unwrap(), big);
    assert_eq!(r.get("new/49").unwrap(), b"saved meanwhile");
}

// One bundle that cannot go up never holds the others back: the uploader
// asks for the one after it, round to the first again; and what waits is
// counted
#[test]
fn a_failing_bundle_is_passed_over() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    for (i, b) in (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).enumerate() {
        let b: Arc<dyn PieceStore> = b;
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b);
    }
    c.upload_elsewhere = true;
    c.put("a", &data(17_000_000, 1)).unwrap();
    c.put("b", &data(17_000_000, 2)).unwrap();
    c.sync().unwrap();
    let first = c.take_upload().unwrap().bundle();
    let mut seen = vec![first];
    loop {
        let next = c.take_upload_after(seen.last()).unwrap().bundle();
        if next == first {
            break;
        }
        assert!(!seen.contains(&next), "each one once before the first again");
        seen.push(next);
    }
    assert!(seen.len() >= 2, "every waiting bundle offered in turn, round to the first again");
    assert_eq!(c.waiting_uploads(), seen.len());
    let second = seen[1];
    let p = c.take_upload().unwrap().prepare().unwrap();
    assert!(c.start_upload(&p).unwrap());
    p.send().unwrap();
    c.finish_upload(p).unwrap();
    assert_eq!(c.take_upload().unwrap().bundle(), second, "the one sent is not offered again");
}
