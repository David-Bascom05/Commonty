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
    // times any of the boxes was asked something it must answer
    asked: std::sync::atomic::AtomicUsize,
}
impl Held {
    fn asked(&self) -> &MemStore {
        self.1.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        &self.0
    }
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
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.asked().get(name) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> { self.asked().get_range(name, offset, len) }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.asked().exists(name) }
    fn delete(&self, name: &str) -> std::io::Result<()> { self.0.delete(name) }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.asked().list(prefix) }
    fn free(&self) -> std::io::Result<u64> { self.asked().free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.asked().space() }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

// The app takes an upload with the client held, which reads, saves and a lock
// wait for: a box that answers slowly or not at all must not be asked there.
// Its room is asked in `prepare`, with no client held
#[test]
fn taking_an_upload_asks_no_box() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let gate = Arc::new(Gate::default());
    *gate.open.lock().unwrap() = true;
    for i in 0..3 {
        let held: Arc<dyn PieceStore> = Arc::new(Held(Arc::new(MemStore::new(1 << 40)), gate.clone()));
        c.attach(100 + i, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), held);
    }
    c.upload_elsewhere = true;
    c.put("notes.txt", b"kept").unwrap();
    c.sync().unwrap();
    let asked = || gate.asked.load(std::sync::atomic::Ordering::SeqCst);
    let before = asked();
    let job = c.take_upload().unwrap();
    assert_eq!(asked(), before, "a box was asked while the upload was taken");
    job.prepare().unwrap();
    assert!(asked() > before, "prepare asks the boxes for their room");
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

// the bundle files in a device's cache
fn cached(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir.join("dev/cache")).map_or(0, |d| d.count())
}

// the upload steps for one bundle, as the app's uploader runs them
fn send(c: &mut Client, job: commonty_storage::client::Upload) {
    let p = job.prepare().unwrap();
    assert!(c.start_upload(&p).unwrap());
    p.send().unwrap();
    c.finish_upload(p).unwrap();
}

// A file sent straight from its source (photos.md, Import): sealed in
// memory a bundle at a time, every bundle Stored on the boxes as it fills,
// nothing in this device's cache; another device reads it from the boxes,
// and a part it shares with a file already stored is not sent again
#[test]
fn a_file_goes_straight_to_the_boxes_with_no_cached_copy() {
    let dir = TempDir::new().unwrap();
    let (mut c, recovery) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    let root = Keys::from_recovery(&recovery).unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in boxes.iter().enumerate() {
        let s: Arc<dyn PieceStore> = b.clone();
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), s);
    }
    c.upload_elsewhere = true;
    let big = data(40_000_000, 3);
    let mut d = c.direct_begin().unwrap();
    c.direct_file(&mut d, "photos/o/film", big.len() as u64).unwrap();
    let mut went = 0;
    for part in big.chunks(4 << 20) {
        if let Some(job) = c.direct_add(&mut d, part).unwrap() {
            send(&mut c, job);
            went += 1;
        }
    }
    if let Some(job) = c.direct_last(&mut d) {
        send(&mut c, job);
        went += 1;
    }
    c.direct_commit(d).unwrap();
    assert!(went >= 2, "{went} bundles");
    assert_eq!(cached(dir.path()), 0, "no copy in the cache");
    assert!(c.take_upload().is_none(), "nothing left waiting");
    assert_eq!(c.get("photos/o/film").unwrap(), big, "read back from the boxes");
    // the same bytes again: nothing new to send
    // two small files after it share one bundle
    let mut d = c.direct_begin().unwrap();
    c.direct_file(&mut d, "photos/o/again", big.len() as u64).unwrap();
    for part in big.chunks(4 << 20) {
        assert!(c.direct_add(&mut d, part).unwrap().is_none(), "every chunk was stored already");
    }
    let small: Vec<Vec<u8>> = (0..2).map(|i| data(300_000, 20 + i)).collect();
    for (i, s) in small.iter().enumerate() {
        c.direct_file(&mut d, &format!("photos/s/{i}"), s.len() as u64).unwrap();
        assert!(c.direct_add(&mut d, s).unwrap().is_none());
    }
    let job = c.direct_last(&mut d).expect("the small files' bundle");
    send(&mut c, job);
    assert_eq!(c.direct_commit(d).unwrap().len(), 3);
    assert_eq!(cached(dir.path()), 0);
    c.upload_elsewhere = false;
    c.sync().unwrap();
    let rdir = TempDir::new().unwrap();
    let mut r = Client::create(&rdir.path().join("dev"), "reader", Keys::from_master(*root.master())).unwrap();
    r.clock = Some(1_000_000);
    for (i, b) in boxes.iter().enumerate() {
        r.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
    r.sync().unwrap();
    assert_eq!(r.get("photos/o/film").unwrap(), big);
    assert_eq!(r.get("photos/o/again").unwrap(), big);
    assert_eq!(r.get("photos/s/1").unwrap(), small[1]);
}

// A direct save whose boxes have no room is given up: nothing names it,
// and its file is not there
#[test]
fn a_direct_save_the_boxes_cannot_take_leaves_nothing() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    for i in 0..3 {
        let s: Arc<dyn PieceStore> = Arc::new(MemStore::new(1 << 10));
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), s);
    }
    let big = data(20_000_000, 4);
    let mut d = c.direct_begin().unwrap();
    c.direct_file(&mut d, "photos/o/x", big.len() as u64).unwrap();
    assert!(c.direct_add(&mut d,&big).is_err(), "oversized compatibility call rejected before mutation");
    let mut at=0;
    let job=loop {
        let (used,job)=c.direct_add_part(&mut d,&big[at..]).unwrap();at+=used;
        if let Some(job)=job {break job;}
        assert!(at<big.len());
    };
    assert!(job.prepare().is_err(), "no room");
    c.direct_abort(d);
    assert!(c.get("photos/o/x").is_err());
    assert_eq!(cached(dir.path()), 0);
}

// Stored bundles leave the cache once every piece is checked on the boxes,
// and every file still reads from the boxes alone; a bundle not yet Stored
// keeps its only copy
#[test]
fn stored_bundles_leave_the_cache_and_read_from_the_boxes() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in boxes.iter().enumerate() {
        let s: Arc<dyn PieceStore> = b.clone();
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), s);
    }
    c.upload_elsewhere = true;
    let files: Vec<Vec<u8>> = (0..3).map(|i| data(17_000_000, 10 + i)).collect();
    for (i, f) in files.iter().enumerate() {
        c.put(&format!("f{i}"), f).unwrap();
    }
    // one bundle up, the rest still only here
    let job = c.take_upload().unwrap();
    send(&mut c, job);
    let before = cached(dir.path());
    assert_eq!(c.reclaim_cache(), 1);
    assert_eq!(cached(dir.path()), before - 1, "only the Stored bundle left");
    while let Some(job) = c.take_upload() {
        send(&mut c, job);
    }
    // a piece missing from its box: that bundle keeps its copy
    let held = c.cached_stored();
    let first = held.first().unwrap().bundle;
    for b in &boxes {
        for name in b.list("pieces/").unwrap_or_default() {
            if name.contains(&commonty_storage::stripe::hex(&first)) {
                b.delete(&name).unwrap();
            }
        }
    }
    let n = held.len();
    assert_eq!(c.reclaim_cache(), n - 1, "the bundle with a piece gone stays");
    assert_eq!(cached(dir.path()), 1);
    for (i, f) in files.iter().enumerate().skip(1) {
        if c.get(&format!("f{i}")).ok().as_ref() != Some(f) {
            panic!("f{i} did not read back from the boxes");
        }
    }
}

// A plan reads a file with no client held (the app's pictures while a sync
// holds the client): from this device's cache while its bundle has no other
// copy, then from the boxes once the cache let it go; it says Stored only
// once every chunk is
#[test]
fn a_plan_reads_from_the_cache_then_the_boxes_with_no_client() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in boxes.iter().enumerate() {
        let s: Arc<dyn PieceStore> = b.clone();
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), s);
    }
    c.upload_elsewhere = true;
    let pack = data(9_000_000, 41);
    c.put("photos/p/g2/202512-0", &pack).unwrap();
    let plan = c.plan("photos/p/g2/202512-0").unwrap();
    assert!(!plan.stored(), "only in this device's cache");
    assert_eq!(plan.len(), pack.len() as u64);
    let c = std::sync::Mutex::new(c);
    // the client held throughout, as a sync holds it
    let held = c.lock().unwrap();
    assert_eq!(plan.range(0, u64::MAX).unwrap(), pack);
    assert_eq!(plan.range(4_000_000, 10).unwrap(), &pack[4_000_000..4_000_010]);
    assert_eq!(plan.range(8_999_995, 100).unwrap(), &pack[8_999_995..]);
    drop(held);
    let mut c = c.into_inner().unwrap();
    c.sync().unwrap();
    while let Some(job) = c.take_upload() {
        send(&mut c, job);
    }
    let plan = c.plan("photos/p/g2/202512-0").unwrap();
    assert!(plan.stored());
    assert!(c.reclaim_cache() > 0);
    assert_eq!(cached(dir.path()), 0);
    assert_eq!(plan.range(0, u64::MAX).unwrap(), pack, "read from the boxes");
    // a tampered cache copy is refused, never shown
    c.put("photos/p/g/202512-0", b"a small pack").unwrap();
    c.sync().unwrap();
    let plan = c.plan("photos/p/g/202512-0").unwrap();
    assert_eq!(plan.range(0, u64::MAX).unwrap(), b"a small pack");
    for e in std::fs::read_dir(dir.path().join("dev/cache")).unwrap() {
        let p = e.unwrap().path();
        let mut b = std::fs::read(&p).unwrap();
        let n = b.len();
        b[n / 2] ^= 1;
        std::fs::write(&p, b).unwrap();
    }
    assert!(plan.range(0, u64::MAX).is_err());
    assert!(c.plan("nothing/here").is_err());
    let all = c.plans(&["photos/p/"]);
    assert_eq!(all.len(), 2);
    assert!(all.get("photos/p/g2/202512-0").unwrap().stored() && !all.get("photos/p/g/202512-0").unwrap().stored());
    assert_eq!(all.get("photos/p/g2/202512-0").unwrap().range(0, 16).unwrap(), &pack[..16]);
}

// A box's word that it has a piece is not enough for the cache to let its
// copy go: a piece cut short, or one whose header is not the signed one,
// keeps the bundle in the cache; the others leave
#[test]
fn the_cache_keeps_a_bundle_whose_piece_on_a_box_is_short_or_wrong() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in boxes.iter().enumerate() {
        let s: Arc<dyn PieceStore> = b.clone();
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), s);
    }
    c.upload_elsewhere = true;
    for i in 0..4 {
        c.put(&format!("f{i}"), &data(17_000_000, 60 + i)).unwrap();
    }
    while let Some(job) = c.take_upload() {
        send(&mut c, job);
    }
    let held = c.cached_stored();
    assert!(held.len() >= 3);
    let piece_of = |bundle: &[u8; 32]| {
        let h = commonty_storage::stripe::hex(bundle);
        boxes.iter().find_map(|b| b.list("pieces/").unwrap().into_iter().find(|n| n.contains(&h)).map(|n| (b.clone(), n))).unwrap()
    };
    let (b, n) = piece_of(&held[0].bundle);
    let f = b.get(&n).unwrap();
    b.put(&n, &f[..f.len() - 1]).unwrap();
    let (b, n) = piece_of(&held[1].bundle);
    let mut f = b.get(&n).unwrap();
    f[8] ^= 1;
    b.put(&n, &f).unwrap();
    let before = cached(dir.path());
    assert_eq!(c.reclaim_cache(), held.len() - 2, "a bundle left with a bad piece on a box");
    assert_eq!(cached(dir.path()), before - (held.len() - 2));
    for h in &held[..2] {
        assert!(dir.path().join("dev/cache").join(commonty_storage::stripe::hex(&h.bundle)).exists());
    }
}

// a box that takes no piece: every put of one fails
struct NoPieces(Arc<MemStore>);
impl PieceStore for NoPieces {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        if name.starts_with("pieces/") {
            return Err(std::io::Error::other("disk full"));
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
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

// A stripe is recorded only once every piece is on its box: when one box
// takes no piece the send fails, no box holds a stripe record, the bundle
// waits to go up again and keeps its cached copy
#[test]
fn no_stripe_is_recorded_before_every_piece_is_on_its_box() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in boxes.iter().enumerate() {
        let s: Arc<dyn PieceStore> = if i == 1 { Arc::new(NoPieces(b.clone())) } else { b.clone() };
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), s);
    }
    c.upload_elsewhere = true;
    c.put("f", &data(17_000_000, 70)).unwrap();
    let job = c.take_upload().unwrap();
    let bundle = job.bundle();
    let p = job.prepare().unwrap();
    assert!(c.start_upload(&p).unwrap());
    assert!(p.send().is_err(), "a send with a piece refused went through");
    drop(p);
    for b in &boxes {
        assert!(b.list("stripes/").unwrap().is_empty(), "a stripe recorded before its pieces");
    }
    assert_eq!(c.take_upload().map(|j| j.bundle()), Some(bundle), "the bundle no longer waits to go up");
    assert_eq!(c.reclaim_cache(), 0);
    assert!(dir.path().join("dev/cache").join(commonty_storage::stripe::hex(&bundle)).exists());
}

// a box that stops answering when the test says: as every box is at an
// app's start, before any is reached
struct Away(Arc<MemStore>, Arc<std::sync::atomic::AtomicBool>, std::io::ErrorKind);
impl Away {
    fn check(&self) -> std::io::Result<()> {
        if self.1.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(std::io::Error::new(self.2, "not reached"));
        }
        Ok(())
    }
}
impl PieceStore for Away {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> { self.check()?; self.0.put(name, bytes) }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.check()?; self.0.get(name) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> { self.check()?; self.0.get_range(name, offset, len) }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.check()?; self.0.exists(name) }
    fn delete(&self, name: &str) -> std::io::Result<()> { self.check()?; self.0.delete(name) }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.check()?; self.0.list(prefix) }
    fn free(&self) -> std::io::Result<u64> { self.check()?; self.0.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.check()?; self.0.space() }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

// 2026-12-20: an app's uploader at its start, no box reached yet, said "no
// room on the boxes for 3 pieces" with hundreds of GB free on each. Boxes
// that do not answer are away; only boxes that said they are full have no room
#[test]
fn boxes_not_reached_are_away_not_full() {
    let dir = TempDir::new().unwrap();
    let (mut c, _recovery) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let away = Arc::new(std::sync::atomic::AtomicBool::new(false));
    for i in 0..3u64 {
        let b: Arc<dyn PieceStore> = Arc::new(Away(Arc::new(MemStore::new(1 << 40)), away.clone(), std::io::ErrorKind::Other));
        c.attach(100 + i, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b);
    }
    c.upload_elsewhere = true;
    c.put("notes.txt", &data(300_000, 3)).unwrap();
    c.sync().unwrap();
    let job = c.take_upload().expect("a sealed bundle");
    away.store(true, std::sync::atomic::Ordering::SeqCst);
    let e = job.prepare().err().expect("nowhere to put it").to_string();
    assert!(!e.contains("no room"), "{e}");
    assert!(e.contains("none of the 3 boxes answered"), "{e}");
}

// A box that answers and refuses is not one that does not answer: a new
// member's first upload was told "none of the 1 boxes answered" until the box
// had read the account list naming their device
#[test]
fn boxes_that_refuse_are_not_said_to_be_silent() {
    let dir = TempDir::new().unwrap();
    let (mut c, _recovery) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let refuses = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let b: Arc<dyn PieceStore> = Arc::new(Away(Arc::new(MemStore::new(1 << 40)), refuses.clone(), std::io::ErrorKind::PermissionDenied));
    c.attach(100, "region", "home", "box", b);
    c.upload_elsewhere = true;
    c.put("notes.txt", &data(300_000, 3)).unwrap();
    c.sync().unwrap();
    let job = c.take_upload().expect("a sealed bundle");
    refuses.store(true, std::sync::atomic::Ordering::SeqCst);
    let e = job.prepare().err().expect("nowhere to put it").to_string();
    assert!(e.contains("the boxes refused this device (1 asked)"), "{e}");
}

type Arrived = Arc<std::sync::Mutex<Option<Box<dyn Fn() + Send + Sync>>>>;
// Three boxes that let the test do something each time a piece has arrived
struct Told(Arc<MemStore>, Arrived);
impl PieceStore for Told {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.0.put(name, bytes)?;
        if name.starts_with("pieces/") {
            // (one at a time, and never while one is at it already)
            if let Some(f) = self.1.try_lock().ok().as_deref().and_then(|f| f.as_ref()) {
                f();
            }
        }
        Ok(())
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.0.get(name) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(name, offset, len) }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.0.exists(name) }
    fn delete(&self, name: &str) -> std::io::Result<()> { self.0.delete(name) }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.0.list(prefix) }
    fn free(&self) -> std::io::Result<u64> { self.0.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

struct Fleet3 {
    dir: TempDir,
    root: Keys,
    boxes: Vec<Arc<MemStore>>,
    arrived: Arrived,
}

impl Fleet3 {
    fn new() -> (Fleet3, Client) {
        let dir = TempDir::new().unwrap();
        let (mut c, recovery) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
        let f = Fleet3 {
            dir,
            root: Keys::from_recovery(&recovery).unwrap(),
            boxes: (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect(),
            arrived: Default::default(),
        };
        f.attach(&mut c);
        // the account on the boxes, as before any upload
        c.sync().unwrap();
        (f, c)
    }

    fn attach(&self, c: &mut Client) {
        c.clock = Some(1_000_000);
        for (i, b) in self.boxes.iter().enumerate() {
            c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), Arc::new(Told(b.clone(), self.arrived.clone())));
        }
        c.upload_elsewhere = true;
    }

    fn pieces(&self) -> usize {
        self.boxes.iter().map(|b| b.list("pieces/").unwrap().len()).sum()
    }

    // what another device reads, from the boxes alone
    fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        let t = TempDir::new().unwrap();
        let mut r = Client::create(&t.path().join("dev"), "reader", Keys::from_master(*self.root.master())).unwrap();
        self.attach(&mut r);
        r.sync().unwrap();
        r.get(name).map_err(|e| e.to_string())
    }
}

// The uploader sends with the client free, and a signal or the clock syncs
// whenever it likes. A sync between `start_upload` and `finish_upload` took
// the pieces on their way for strays of a failed attempt, deleted them, and
// the bundle was recorded as stored: the save was lost, a file sent straight
// from its source for the device that sent it too (2026-12-23, #534)
#[test]
fn a_sync_at_any_point_of_an_upload_loses_nothing() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::Mutex;
    let bytes = data(300_000, 5);
    for direct in [false, true] {
        for point in ["taken", "prepared", "started", "each piece arrived", "sent", "locked and unlocked", "finished"] {
            let what = format!("direct {direct}, a sync once {point}");
            let (f, mut c) = Fleet3::new();
            let sync = |c: &mut Client| {
                c.sync().unwrap();
                c.clean_strays();
            };
            let mut save = None;
            let job = if direct {
                let mut d = c.direct_begin().unwrap();
                c.direct_file(&mut d, "film", bytes.len() as u64).unwrap();
                assert!(c.direct_add(&mut d, &bytes).unwrap().is_none());
                let job = c.direct_last(&mut d).unwrap();
                save = Some(d);
                job
            } else {
                c.put("film", &bytes).unwrap();
                c.sync().unwrap();
                c.take_upload().unwrap()
            };
            if point == "taken" { sync(&mut c) }
            let p = job.prepare().unwrap();
            if point == "prepared" { sync(&mut c) }
            assert!(c.start_upload(&p).unwrap());
            if point == "started" { sync(&mut c) }
            let c = Arc::new(Mutex::new(c));
            let synced = Arc::new(AtomicUsize::new(0));
            if point == "each piece arrived" {
                let (c, n) = (c.clone(), synced.clone());
                *f.arrived.lock().unwrap() = Some(Box::new(move || {
                    if let Ok(mut c) = c.try_lock() {
                        c.sync().unwrap();
                        c.clean_strays();
                        n.fetch_add(1, SeqCst);
                    }
                }));
            }
            p.send().unwrap();
            f.arrived.lock().unwrap().take();
            assert!(point != "each piece arrived" || synced.load(SeqCst) > 0, "{what}: no sync ran");
            let mut c = Arc::try_unwrap(c).ok().unwrap().into_inner().unwrap();
            if point == "sent" { sync(&mut c) }
            if point == "locked and unlocked" {
                drop(c);
                c = Client::open(&f.dir.path().join("dev")).unwrap();
                f.attach(&mut c);
                sync(&mut c);
            }
            assert_eq!(f.pieces(), 3, "{what}: pieces on their way were deleted");
            c.finish_upload(p).unwrap();
            if point == "finished" { sync(&mut c) }
            if let Some(d) = save {
                c.direct_commit(d).unwrap();
            }
            sync(&mut c);
            c.sync().unwrap();
            assert_eq!(c.waiting_uploads(), 0, "{what}");
            assert!(c.cat.strays.is_empty(), "{what}: notes left");
            assert_eq!(f.read("film").as_ref(), Ok(&bytes), "{what}");
        }
    }
}

// An attempt that failed half way: its pieces stay while the bundle waits to
// go up again (the next attempt writes the same names, and a box may carry
// out a deletion late), and go once it is stored elsewhere. Those of a file
// sent straight from its source, which nothing sends again, go at once
#[test]
fn a_failed_attempt_is_cleaned_up_only_once_it_cannot_hit_the_next() {
    let bytes = data(300_000, 6);
    let (f, mut c) = Fleet3::new();
    c.put("notes", &bytes).unwrap();
    c.sync().unwrap();
    let p = c.take_upload().unwrap().prepare().unwrap();
    assert!(c.start_upload(&p).unwrap());
    p.send().unwrap();
    // the app is killed here: nothing says the pieces arrived
    drop((p, c));
    let mut c = Client::open(&f.dir.path().join("dev")).unwrap();
    f.attach(&mut c);
    c.sync().unwrap();
    assert_eq!(c.clean_strays(), 0);
    assert_eq!((f.pieces(), c.cat.strays.len()), (3, 3));
    let job = c.take_upload().unwrap();
    send(&mut c, job);
    c.sync().unwrap();
    assert_eq!((f.pieces(), c.cat.strays.len()), (3, 0), "stored, and nothing left of the first attempt");
    assert_eq!(f.read("notes").as_ref(), Ok(&bytes));

    let mut d = c.direct_begin().unwrap();
    c.direct_file(&mut d, "film", 300_000).unwrap();
    assert!(c.direct_add(&mut d, &data(300_000, 8)).unwrap().is_none());
    let p = c.direct_last(&mut d).unwrap().prepare().unwrap();
    assert!(c.start_upload(&p).unwrap());
    p.send().unwrap();
    assert_eq!(f.pieces(), 6);
    drop(p);
    c.direct_abort(d);
    c.sync().unwrap();
    assert_eq!((f.pieces(), c.cat.strays.len()), (3, 0), "nothing sends them again");
}

// Should anything clean up the pieces of an upload under way all the same,
// the bundle is not recorded as stored: it goes up again
#[test]
fn an_upload_whose_pieces_were_cleaned_up_is_not_stored() {
    let bytes = data(300_000, 9);
    let (f, mut c) = Fleet3::new();
    c.put("notes", &bytes).unwrap();
    c.sync().unwrap();
    let p = c.take_upload().unwrap().prepare().unwrap();
    assert!(c.start_upload(&p).unwrap());
    p.send().unwrap();
    let x = c.cat.strays.pop().unwrap();
    let place = &f.boxes[x.place as usize - 100];
    for name in place.list("pieces/").unwrap() {
        place.delete(&name).unwrap();
    }
    assert!(c.finish_upload(p).is_err());
    assert_eq!(c.waiting_uploads(), 1, "still waiting to go up");
    let job = c.take_upload().unwrap();
    send(&mut c, job);
    c.sync().unwrap();
    assert_eq!(f.read("notes").as_ref(), Ok(&bytes));
}

// three boxes in memory, as a device has them
fn attach_all(c: &mut Client, boxes: &[Arc<MemStore>]) {
    c.clock = Some(1_000_000);
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

// A closed bundle gets another name than it was filled under, on the disk
// before anything is sent. The device stopping at any step from there to the
// first piece, and after: opened again it has every file, sends it, and
// another device reads it. Nothing is ever on a box under the name the bundle
// was filled under
#[test]
fn a_stop_while_a_bundle_gets_its_name_loses_nothing() {
    use commonty_storage::boxes::Faults;
    let mut stopped_at = 0;
    for steps in 0..500 {
        let dir = TempDir::new().unwrap();
        let dev = dir.path().join("dev");
        let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let (mut c, recovery) = Client::init(&dev, "laptop").unwrap();
        attach_all(&mut c, &boxes);
        let (one, two) = (data(300_000, 1), data(200_000, 2));
        c.put("one", &one).unwrap();
        c.put("two", &two).unwrap();
        c.save().unwrap();
        let filled: Vec<String> = c.cat.bundles.keys().map(|b| commonty_storage::stripe::hex(b)).collect();
        assert_eq!(filled.len(), 1);
        let faults = Arc::new(Faults::default());
        c.faults = Some(faults.clone());
        faults.crash_after(steps);
        let _ = c.seal_open().and_then(|()| c.flush().map(|_| ()));
        let stopped = faults.crashed();
        drop(c);

        let mut c = Client::open(&dev).unwrap();
        attach_all(&mut c, &boxes);
        for (name, bytes) in [("one", &one), ("two", &two)] {
            assert_eq!(c.get(name).unwrap(), *bytes, "stopped after {steps} steps: {name} on the device");
        }
        c.sync().unwrap();
        c.sync().unwrap();
        assert_eq!(c.waiting_uploads(), 0, "stopped after {steps} steps");
        let mut r = Client::create(&dir.path().join("reader"), "reader", Keys::from_recovery(&recovery).unwrap()).unwrap();
        attach_all(&mut r, &boxes);
        r.sync().unwrap();
        for (name, bytes) in [("one", &one), ("two", &two)] {
            assert_eq!(r.get(name).unwrap(), *bytes, "stopped after {steps} steps: {name} on another device");
        }
        for b in &boxes {
            assert!(!b.list("pieces/").unwrap().iter().any(|n| n.contains(&filled[0])), "sent under the name it was filled under");
        }
        if !stopped {
            stopped_at = steps;
            break;
        }
    }
    assert!(stopped_at > 10, "stopped at {stopped_at} steps only");
}

// a phone's folder with four closed bundles of one file each
fn four_waiting(dev: &std::path::Path) -> Client {
    let (mut c, _) = Client::init(dev, "phone").unwrap();
    for i in 0..4 {
        c.put(&format!("f{i}"), &data(200_000, i)).unwrap();
        c.seal_open().unwrap();
    }
    assert_eq!(c.waiting_uploads(), 4);
    c
}

fn reads_all(c: &Client) {
    for i in 0..4 {
        assert_eq!(c.get(&format!("f{i}")).unwrap(), data(200_000, i));
    }
}

fn in_cache(dev: &std::path::Path) -> usize {
    std::fs::read_dir(dev.join("cache")).unwrap().count()
}

// Where a second name is a copy (Android), waiting bundles get their names one
// by one: wherever the send stops there is one copy at most, and it is gone
// when the folder is opened again
#[test]
fn waiting_bundles_are_copied_one_at_a_time() {
    use commonty_storage::boxes::Faults;
    let mut most = 0;
    for steps in 0..2_000 {
        let dir = TempDir::new().unwrap();
        let dev = dir.path().join("dev");
        let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let mut c = four_waiting(&dev);
        attach_all(&mut c, &boxes);
        let faults = Arc::new(Faults::default());
        faults.no_links.store(true, std::sync::atomic::Ordering::SeqCst);
        c.faults = Some(faults.clone());
        faults.crash_after(steps);
        let _ = c.flush();
        let stopped = faults.crashed();
        drop(c);
        // each step may leave the file it was writing under tmp too
        most = most.max(in_cache(&dev));
        assert!(in_cache(&dev) <= 5, "stopped after {steps} steps: {} files", in_cache(&dev));
        let c = Client::open(&dev).unwrap();
        assert!(in_cache(&dev) <= 4, "stopped after {steps} steps: a copy is left");
        reads_all(&c);
        if !stopped {
            assert_eq!(c.waiting_uploads(), 0);
            assert_eq!(most, 5, "no copy was ever made");
            return;
        }
    }
    panic!("never sent whole");
}

// No box to send to: the waiting bundles keep their names however often the
// app starts
#[test]
fn starts_without_a_box_name_nothing() {
    let dir = TempDir::new().unwrap();
    let dev = dir.path().join("dev");
    let c = four_waiting(&dev);
    let names = |c: &Client| c.cat.bundles.keys().copied().collect::<Vec<_>>();
    let was = names(&c);
    drop(c);
    for _ in 0..2 {
        let mut c = Client::open(&dev).unwrap();
        let _ = c.flush();
        let _ = c.take_upload();
        assert_eq!(names(&c), was);
    }
}

// Neither a second name nor room for a copy: what waits is sent all the same
#[test]
fn a_full_disk_still_sends_what_waits() {
    use commonty_storage::boxes::Faults;
    for uploader in [false, true] {
        let dir = TempDir::new().unwrap();
        let dev = dir.path().join("dev");
        let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let mut c = four_waiting(&dev);
        attach_all(&mut c, &boxes);
        let faults = Arc::new(Faults::default());
        faults.no_links.store(true, std::sync::atomic::Ordering::SeqCst);
        faults.no_room.store(true, std::sync::atomic::Ordering::SeqCst);
        c.faults = Some(faults);
        if uploader {
            c.refresh_account().unwrap();
            while let Some(job) = c.take_upload() {
                let p = job.prepare().unwrap();
                assert!(c.start_upload(&p).unwrap());
                p.send().unwrap();
                c.finish_upload(p).unwrap();
            }
        } else {
            c.flush().unwrap();
        }
        assert_eq!(c.waiting_uploads(), 0, "uploader {uploader}");
        assert_eq!(in_cache(&dev), 4);
        reads_all(&c);
    }
}

// Opening clears a file no bundle names only when a bundle it knows has the
// same bytes
#[test]
fn a_file_of_no_bundle_stays_unless_it_is_a_second_copy() {
    let dir = TempDir::new().unwrap();
    let dev = dir.path().join("dev");
    let c = four_waiting(&dev);
    let held = dev.join("cache").join(commonty_storage::stripe::hex(c.cat.bundles.keys().next().unwrap()));
    drop(c);
    let named = |n: u8| dev.join("cache").join(commonty_storage::stripe::hex(&[n; 32]));
    let mut other = std::fs::read(&held).unwrap();
    std::fs::write(named(1), &other).unwrap();
    *other.last_mut().unwrap() ^= 1;
    std::fs::write(named(2), &other).unwrap();
    let c = Client::open(&dev).unwrap();
    assert!(!named(1).exists() && named(2).exists() && held.exists());
    reads_all(&c);
}

// A read copy and a read plan made before a bundle got its name, and used
// afterwards: the files are read from here, with no box
#[test]
fn a_read_begun_before_a_bundle_got_its_name_goes_on() {
    for no_links in [false, true] {
        let dir = TempDir::new().unwrap();
        let mut c = four_waiting(&dir.path().join("dev"));
        let faults = Arc::new(commonty_storage::boxes::Faults::default());
        faults.no_links.store(no_links, std::sync::atomic::Ordering::SeqCst);
        c.faults = Some(faults);
        let copy = c.read_copy();
        let plans: Vec<_> = c.list().iter().map(|l| (l.name.clone(), c.plan(&l.name).unwrap())).collect();
        let before: Vec<_> = c.cat.bundles.keys().copied().collect();
        attach_all(&mut c, &(0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect::<Vec<_>>());
        // a box refuses one under its new name: it gets another
        let p = c.take_upload().unwrap().prepare().unwrap();
        let refused = p.bundle();
        assert!(!before.contains(&refused));
        c.upload_failed(&p, &std::io::Error::other(commonty_storage::stripe::OTHER_PIECE).into()).unwrap();
        drop(p);
        assert!(!c.cat.bundles.contains_key(&refused));
        reads_all(&copy);
        c.sync().unwrap();
        assert!(before.iter().all(|b| !c.cat.bundles.contains_key(b)), "each has a new name");
        reads_all(&copy);
        for (name, plan) in plans {
            assert_eq!(plan.range(0, u64::MAX).unwrap(), c.get(&name).unwrap());
        }
    }
}

// Another device told of a file while its bundle is still being filled reads
// it once the bundle is on the boxes
#[test]
fn a_file_told_of_before_its_bundle_is_closed_is_read_afterwards() {
    let dir = TempDir::new().unwrap();
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    let (mut c, recovery) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    attach_all(&mut c, &boxes);
    c.put("first", b"first").unwrap();
    c.sync().unwrap();
    let mut r = Client::create(&dir.path().join("reader"), "reader", Keys::from_recovery(&recovery).unwrap()).unwrap();
    attach_all(&mut r, &boxes);
    r.sync().unwrap();

    let later = data(300_000, 3);
    c.put("later", &later).unwrap();
    c.save().unwrap();
    assert!(c.cat.bundles.values().any(|b| b.state == commonty_storage::catalog::BundleState::Open && b.len > 0), "the bundle is still open");
    c.send_catalog(c.writes().now().count).unwrap();
    r.sync().unwrap();
    let early = r.get("later").map(|_| ());
    assert!(matches!(early, Err(commonty_storage::Error::OnItsWay(_))), "told of it, with nothing on a box yet: {early:?}");

    c.sync().unwrap();
    r.sync().unwrap();
    assert_eq!(r.get("later").unwrap(), later);
    assert_eq!(c.get("later").unwrap(), later);
}
