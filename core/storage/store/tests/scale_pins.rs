//! A pin ledger of 1,000,000 dependencies: written, reopened (the reference
//! index rebuilt from it), looked up and audited, with the heap's peak above
//! the starting point asserted small, and a format 1 ledger at that format's
//! read bound migrated the same way, and one name's 1,000,000 references in
//! the reference index streamed. One test: the allocator is global.
//! Run with `cargo test --release -p commonty-storage --features home-loss-protection --test scale_pins -- --ignored`.
//! The protection's own ledger: a build without the protection writes none,
//! and leaves one it finds as it is. Gated here, not by a `[[test]]` entry in
//! Cargo.toml, which every package built without the tests could not parse
#![cfg(feature = "home-loss-protection")]
use commonty_storage::boxes::DirStore;
use commonty_storage::pin_ledger::{self, Dep};
use commonty_storage::reference_index::ReferenceIndex;
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Write;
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

const PINS: u32 = 1_000_000;
const LEGACY_PINS: u32 = 300_000;
const MEMORY: usize = 64 << 20;

fn owner() -> String { "ab".repeat(32) }
fn dep(i: u32) -> Dep { Dep(format!("o/{}/pieces/{:02x}/{i:08x}", owner(), i % 256), *blake3::hash(&i.to_le_bytes()).as_bytes()) }
// every dependency of n in name order: by bucket, then number
fn ordered(n: u32) -> impl Iterator<Item = u32> { (0..256u32).flat_map(move |b| (b..n).step_by(256)) }
fn reset() -> usize { let live = LIVE.load(O::Relaxed); PEAK.store(live, O::Relaxed); live }
fn peak(base: usize) -> usize { PEAK.load(O::Relaxed).saturating_sub(base) }
fn timed<T>(what: &str, limit: Duration, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    let took = start.elapsed();
    println!("{what}: {took:?}");
    assert!(took < limit, "{what} took {took:?}, bound {limit:?}");
    out
}

#[test]
#[ignore = "scale: run in release with --ignored"]
fn a_million_pin_ledger_is_written_read_and_migrated_in_bounded_memory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("box");
    drop(DirStore::create_local(&root).unwrap());
    let name = format!("o/{}/recovery/commits/{:064x}", owner(), 1);

    let base = reset();
    timed("stage and publish 1,000,000 pins", Duration::from_secs(120), || {
        let ledger = pin_ledger::stage(&root, &name, &"cd".repeat(32), ordered(PINS).map(|i| Ok(dep(i))), None, None).unwrap();
        commonty_storage::boxes::atomic_write(&root, &pin_ledger::manifest_path(&name), &pin_ledger::encode(&ledger).unwrap(), None).unwrap();
    });
    let written = peak(base);

    // the first open in a process rebuilds the reference index from the ledger
    let base = reset();
    let store = timed("open, rebuilding the reference index", Duration::from_secs(120), || DirStore::open(&root).unwrap());
    let opened = peak(base);

    let base = reset();
    timed("1,000 lookups", Duration::from_secs(10), || {
        for i in (0..PINS).step_by((PINS / 1000) as usize) {
            let d = dep(i);
            assert_eq!(commonty_storage::retention::pins_for_name(&root, &d.0).unwrap(), vec![d.1]);
        }
        assert!(commonty_storage::retention::pins_for_name(&root, "o/absent").unwrap().is_empty());
    });
    let looked = peak(base);

    let base = reset();
    let names: std::collections::BTreeSet<String> = (0..100u32).map(|i| dep(i * 9973).0).collect();
    let evidence = timed("independent audit of 100 names", Duration::from_secs(10), || commonty_storage::retention::audit_pins(&root, &names, &mut |_| {}).unwrap());
    for i in 0..100u32 { let d = dep(i * 9973); assert!(evidence.pinned(&root, &d.0, &d.1).unwrap()); }
    let audited = peak(base);

    let base = reset();
    let stored = commonty_storage::retention::open_ledger(&root, &name).unwrap().unwrap();
    let mut count = 0u64;
    timed("stream every pin", Duration::from_secs(60), || stored.each(&mut |_| { count += 1; Ok(()) }).unwrap());
    assert_eq!(count, PINS as u64);
    let streamed = peak(base);
    drop(store);

    // format 1 at its read bound, written without holding it, migrated on open
    // written before this process first opens the disk, as an upgrade finds it
    let legacy_root = dir.path().join("legacy");
    let legacy_name = format!("o/{}/recovery/commits/{:064x}", owner(), 2);
    {
        let path = legacy_root.join(pin_ledger::manifest_path(&legacy_name));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut out = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        write!(out, "{{\"name\":{},\"digest\":\"{}\",\"dependencies\":[", serde_json::to_string(&legacy_name).unwrap(), "ef".repeat(32)).unwrap();
        for (n, i) in ordered(LEGACY_PINS).enumerate() {
            let d = dep(i);
            if n > 0 { out.write_all(b",").unwrap(); }
            out.write_all(&serde_json::to_vec(&(d.0, d.1)).unwrap()).unwrap();
        }
        out.write_all(b"]}").unwrap();
        out.flush().unwrap();
    }
    let base = reset();
    let legacy = timed("open, migrating a 300,000-pin format 1 ledger", Duration::from_secs(120), || DirStore::create_local(&legacy_root).unwrap());
    let migrated = peak(base);
    let after = commonty_storage::retention::open_ledger(&legacy_root, &legacy_name).unwrap().unwrap();
    assert_eq!(after.count(), Some(LEGACY_PINS as u64), "migrated to format 2");
    let d = dep(LEGACY_PINS - 1);
    assert_eq!(commonty_storage::retention::pins_for_name(&legacy_root, &d.0).unwrap(), vec![d.1]);
    drop(legacy);

    // one name in 1,000,000 ledgers: its references stream, never collected
    let index_path = dir.path().join("index");
    let base = reset();
    timed("index 1,000,000 ledgers naming one piece", Duration::from_secs(180), || {
        let mut index = ReferenceIndex::open(&index_path, true).unwrap();
        index.begin_rebuild().unwrap();
        for i in 0..PINS { index.replace(&format!("{i:064x}"), "o/a", &["shared".to_string(), format!("own/{i}")]).unwrap(); }
        index.finish_rebuild(&dir.path().join("nothing")).unwrap();
    });
    let indexed = peak(base);
    let base = reset();
    let index = ReferenceIndex::open(&index_path, false).unwrap();
    let mut seen = 0u64;
    let mut last = String::new();
    timed("stream 1,000,000 references to one name", Duration::from_secs(120), || index.each_reference("shared", &mut |ledger| {
        assert!(ledger > last.as_str());
        last = ledger.to_string();
        seen += 1;
        Ok(true)
    }).unwrap());
    assert_eq!(seen, PINS as u64);
    let referenced = peak(base);

    println!("peaks: write {written}, open {opened}, lookups {looked}, audit {audited}, stream {streamed}, migrate {migrated}, index {indexed}, references {referenced}");
    let resident = resident_peak();
    println!("resident peak {resident} bytes");
    assert!(resident < MEMORY, "the process peaked at {resident} bytes resident");
    for (what, bytes) in [("write", written), ("open", opened), ("lookups", looked), ("audit", audited), ("stream", streamed), ("migrate", migrated), ("index", indexed), ("references", referenced)] {
        assert!(bytes < MEMORY, "{what} peaked at {bytes} bytes");
    }
}
