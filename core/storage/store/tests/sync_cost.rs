//! What one sync sends, fetches, asks and holds in memory as a library grows.
//! Not a check:
//! FILES=1000 cargo test --release --test sync_cost -- --ignored --nocapture
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::client::Client;
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

struct Counted;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        PEAK.fetch_max(LIVE.fetch_add(l.size(), SeqCst) + l.size(), SeqCst);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), SeqCst);
        System.dealloc(p, l)
    }
}
#[global_allocator]
static HEAP: Counted = Counted;

#[derive(Default)]
struct Seen {
    // by operation and the name's first part: requests, bytes up, bytes down
    by: Mutex<BTreeMap<String, (usize, usize, usize)>>,
}

impl Seen {
    fn note(&self, op: &str, name: &str, up: usize, down: usize) {
        let kind = name.split('/').next().unwrap_or("");
        let mut by = self.by.lock().unwrap();
        let e = by.entry(format!("{op} {kind}")).or_default();
        *e = (e.0 + 1, e.1 + up, e.2 + down);
    }
}

// the boxes keep what they are given on disk, so the heap is the client's
struct Box3(Arc<DirStore>, Arc<Seen>);

impl PieceStore for Box3 {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.1.note("put", n, b.len(), 0); self.0.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { let r = self.0.get(n); self.1.note("get", n, 0, r.as_ref().map_or(0, Vec::len)); r }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { let r = self.0.get_range(n, o, l); self.1.note("range", n, 0, r.as_ref().map_or(0, Vec::len)); r }
    fn exists(&self, n: &str) -> io::Result<bool> { self.1.note("exists", n, 0, 0); self.0.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.1.note("delete", n, 0, 0); self.0.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { let r = self.0.list(p); self.1.note("list", p, 0, r.as_ref().map_or(0, |v| v.iter().map(|x| x.len() + 1).sum())); r }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { let r = self.0.list_page(p, a, l); self.1.note("list", p, 0, r.as_ref().map_or(0, |v| v.iter().map(|x| x.len() + 1).sum())); r }
    fn free(&self) -> io::Result<u64> { self.1.note("free", "", 0, 8); self.0.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.1.note("space", "", 0, 16); self.0.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.1.note("disks", "", 0, 0); self.0.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

fn attach(c: &mut Client, boxes: &[Arc<DirStore>], seen: &Arc<Seen>) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), Arc::new(Box3(b.clone(), seen.clone())));
    }
}

fn measure(what: &str, seen: &Seen, run: impl FnOnce()) {
    seen.by.lock().unwrap().clear();
    let before = LIVE.load(SeqCst);
    PEAK.store(before, SeqCst);
    let started = std::time::Instant::now();
    run();
    let took = started.elapsed();
    let by = seen.by.lock().unwrap().clone();
    let (n, up, down) = by.values().fold((0, 0, 0), |a, e| (a.0 + e.0, a.1 + e.1, a.2 + e.2));
    eprintln!("== {what}: {n} requests, {up} B up, {down} B down, {took:?}, heap +{} B peak", PEAK.load(SeqCst).saturating_sub(before));
    for (k, (n, up, down)) in by {
        eprintln!("     {k}: {n}, {up} up, {down} down");
    }
}

#[test]
#[ignore = "a measurement, prints its figures"]
fn what_a_sync_costs() {
    let files: usize = std::env::var("FILES").ok().and_then(|v| v.parse().ok()).unwrap_or(1000);
    let dir = tempfile::tempdir().unwrap();
    let boxes: Vec<_> = (0..3).map(|i| Arc::new(DirStore::create_local(&dir.path().join(format!("box{i}"))).unwrap())).collect();
    let seen = Arc::new(Seen::default());
    let home = dir.path().join("laptop");
    let (mut c, recovery) = Client::init(&home, "laptop").unwrap();
    c.clock = Some(1_000_000);
    attach(&mut c, &boxes, &seen);
    for i in 0..files {
        c.put(&format!("Photos/2026/{:02}/IMG_{i:06}.HEIC", i % 12 + 1), format!("photo {i}").as_bytes()).unwrap();
    }
    c.sync().unwrap();
    c.sync().unwrap();
    measure("nothing new", &seen, || drop(c.sync().unwrap()));
    c.clock = Some(1_003_601);
    measure("nothing new, an hour later", &seen, || drop(c.sync().unwrap()));
    measure("one new file", &seen, || {
        c.put("Photos/2026/12/IMG_new.HEIC", b"one more").unwrap();
        c.sync().unwrap();
    });
    drop(c);
    let before = LIVE.load(SeqCst);
    let mut c = Client::open(&home).unwrap();
    c.clock = Some(1_003_700);
    eprintln!("== opened: holds {} B", LIVE.load(SeqCst).saturating_sub(before));
    attach(&mut c, &boxes, &seen);
    measure("nothing new, after a restart", &seen, || drop(c.sync().unwrap()));
    eprintln!("== after that sync: holds {} B", LIVE.load(SeqCst).saturating_sub(before));
    // a second device, which has read all this once
    let keys = commonty_storage::keys::Keys::from_recovery(&recovery).unwrap();
    let before = LIVE.load(SeqCst);
    let mut phone = Client::create(&dir.path().join("phone"), "phone", keys).unwrap();
    phone.clock = Some(1_003_800);
    attach(&mut phone, &boxes, &seen);
    measure("second device, first sync", &seen, || drop(phone.sync().unwrap()));
    phone.sync().unwrap();
    eprintln!("== second device holds {} B", LIVE.load(SeqCst).saturating_sub(before));
    measure("second device, nothing new", &seen, || drop(phone.sync().unwrap()));
    c.put("Photos/2026/12/IMG_newer.HEIC", b"and another").unwrap();
    c.sync().unwrap();
    measure("second device, one new file elsewhere", &seen, || drop(phone.sync().unwrap()));
    measure("first device, after the second told", &seen, || drop(c.sync().unwrap()));
}
