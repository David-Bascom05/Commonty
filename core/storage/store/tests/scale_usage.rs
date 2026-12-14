//! Accounting over 1,000,000 entries: 500,000 retained-name directories
//! each holding a version, built into the cache with the heap's peak asserted
//! small, no kernel watch per name, the store's own write seen at once and an
//! out-of-band file picked up by the next pass, each within a time bound.
//! One test: the allocator is global.
//! Run with `cargo test --release -p commonty-storage --test scale_usage -- --ignored`.
use commonty_storage::boxes::{DirStore, PieceStore};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering as O};
use std::time::{Duration, Instant};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 { let p = unsafe { System.alloc(l) }; if !p.is_null() { let n = LIVE.fetch_add(l.size(), O::Relaxed) + l.size(); PEAK.fetch_max(n, O::Relaxed); } p }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) { unsafe { System.dealloc(p, l) }; LIVE.fetch_sub(l.size(), O::Relaxed); }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, n) };
        if !q.is_null() { if n >= l.size() { let c = LIVE.fetch_add(n - l.size(), O::Relaxed) + n - l.size(); PEAK.fetch_max(c, O::Relaxed); } else { LIVE.fetch_sub(l.size() - n, O::Relaxed); } }
        q
    }
}
#[global_allocator]
static ALLOC: Counting = Counting;

// the process's peak resident memory, which also counts SQLite's own (C) heap
fn resident_peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    status.lines().find_map(|l| l.strip_prefix("VmHWM:")).unwrap().trim().trim_end_matches("kB").trim().parse::<usize>().unwrap() * 1024
}

const NAMES: u32 = 500_000;
const MEMORY: usize = 64 << 20;

// kernel inotify watches this process holds, from /proc
fn watches() -> usize {
    std::fs::read_dir("/proc/self/fdinfo").unwrap().flatten()
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .map(|info| info.lines().filter(|l| l.starts_with("inotify wd:")).count()).sum()
}
fn total(store: &DirStore) -> Option<u64> {
    match commonty_storage::retention_rpc::usage(store) {
        Ok(rows) => Some(rows.values().map(|u| u.payload_bytes + u.metadata_bytes).sum()),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => None,
        Err(e) => panic!("{e}"),
    }
}

#[test]
#[ignore = "scale: run in release with --ignored"]
fn a_million_entries_are_accounted_in_bounded_memory_without_per_name_watches() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("box");
    let store = DirStore::create_local(&root).unwrap();
    let start = Instant::now();
    for i in 0..NAMES {
        let key = blake3::hash(format!("o/{}/pieces/{i:08x}", "ab".repeat(32)).as_bytes()).to_hex();
        let named = root.join(format!(".retained-v1/names/{key}"));
        std::fs::create_dir_all(&named).unwrap();
        std::fs::write(named.join("0".repeat(64)), b"").unwrap();
    }
    println!("fixture: {:?}", start.elapsed());

    let live = LIVE.load(O::Relaxed);
    PEAK.store(live, O::Relaxed);
    let start = Instant::now();
    let built = loop {
        if let Some(bytes) = total(&store) { break bytes; }
        assert!(start.elapsed() < Duration::from_secs(600), "the first pass did not finish");
    };
    let took = start.elapsed();
    let peak = PEAK.load(O::Relaxed).saturating_sub(live);
    println!("first pass over 1,000,000 entries: {took:?}, peak {peak} bytes, total {built}");
    assert!(peak < MEMORY, "the first pass peaked at {peak} bytes");
    assert_eq!(watches(), 0, "no kernel watch per name, or at all");

    // the store's own write is noted and counted on the next answer
    let start = Instant::now();
    store.put("o/a/pieces/fresh", &[7; 4096]).unwrap();
    let after = loop { if let Some(bytes) = total(&store) { break bytes; } };
    assert!(after >= built + 4096, "own write accounted: {built} -> {after}");
    assert!(start.elapsed() < Duration::from_secs(5), "own write took {:?}", start.elapsed());

    // a file the store did not write is found by the next walk pass
    let start = Instant::now();
    std::fs::write(root.join("out-of-band"), vec![1; 123_457]).unwrap();
    loop {
        if total(&store).is_some_and(|bytes| bytes >= after + 123_457) { break; }
        assert!(start.elapsed() < Duration::from_secs(1200), "the next pass did not find the out-of-band file");
    }
    println!("out-of-band file found after {:?}", start.elapsed());
    let peak = PEAK.load(O::Relaxed).saturating_sub(live);
    assert!(peak < MEMORY, "steady state peaked at {peak} bytes");
    let resident = resident_peak();
    println!("resident peak {resident} bytes");
    assert!(resident < MEMORY, "the process peaked at {resident} bytes resident");
}
