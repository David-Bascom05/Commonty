//! What a library of many files takes of the device's memory, and what a small
//! save, a listing and a sync's change add to it for a moment. One test in a
//! program of its own: it counts every byte the whole program holds.
//!
//!     cargo test -p commonty-app-device --features testing --test memory -- --nocapture
#![cfg(feature = "testing")]
#![cfg(target_os = "linux")]
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};
use commonty_storage::catalog::{BundleRec, BundleState, ChunkLoc, Entry};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

struct Counted;
static HELD: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);
static TAKEN: AtomicUsize = AtomicUsize::new(0);

fn took(n: usize) {
    TAKEN.fetch_add(n, SeqCst);
    MOST.fetch_max(HELD.fetch_add(n, SeqCst) + n, SeqCst);
}

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        took(l.size());
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        HELD.fetch_sub(l.size(), SeqCst);
        System.dealloc(p, l)
    }
}

#[global_allocator]
static ALL: Counted = Counted;

#[derive(Clone, Copy, Debug)]
struct Cost {
    // held more after it
    kept: i64,
    // the most held during it, above what was held before
    peak: i64,
    // all blocks asked for
    taken: usize,
    // to the disk, by this thread
    written: u64,
    time: Duration,
}

fn written() -> u64 {
    let s = std::fs::read_to_string("/proc/thread-self/io").unwrap();
    s.lines().find_map(|l| l.strip_prefix("wchar:")).unwrap().trim().parse().unwrap()
}

fn cost<T>(f: impl FnOnce() -> T) -> Cost {
    let (held, taken) = (HELD.load(SeqCst), TAKEN.load(SeqCst));
    let before = written();
    MOST.store(held, SeqCst);
    let begun = Instant::now();
    let r = f();
    let time = begun.elapsed();
    drop(r);
    Cost { kept: HELD.load(SeqCst) as i64 - held as i64, peak: MOST.load(SeqCst) as i64 - held as i64, taken: TAKEN.load(SeqCst) - taken, written: written() - before, time }
}

const KB: i64 = 1 << 10;

// Files of one chunk each, half of them saved twice, as records only
fn library(files: u32) -> Vec<(&'static str, Cost)> {
    let dir = tempfile::tempdir().unwrap();
    let d = alone(dir.path());
    d.unlock(Some(PIN)).unwrap();
    d.with_client_mut(|c| {
        c.put("photos/o/like", b"one of them").map_err(|e| e.to_string())?;
        let like = c.heads_of("photos/o/like").pop().ok_or("not there")?;
        for i in 0..files {
            let id = *blake3::hash(&i.to_le_bytes()).as_bytes();
            let bundle = *blake3::hash(&(i / 256).to_be_bytes()).as_bytes();
            if i % 256 == 0 {
                c.cat.apply(Entry::Bundle(Box::new(BundleRec { id: bundle, len: 0, state: BundleState::Open, chunks: vec![], stripe: None, old: None, gen: 0 })));
            }
            c.cat.apply(Entry::Chunk(id, ChunkLoc { bundle, offset: (i % 256) as u64 * 1000, sealed: 1000, plain: 900, key: Some(id) }));
            c.cat.apply(Entry::Manifest(id, vec![commonty_storage::catalog::ChunkRef { id, len: 900 }]));
            let mut parent = None;
            for _ in 0..1 + i % 2 {
                let mut v = like.clone();
                (v.id, v.path, v.parent, v.content) = (c.cat.next_id(), format!("photos/p/{i:06}").into_bytes(), parent, id);
                parent = Some(v.id);
                c.cat.apply(Entry::Version(v));
            }
        }
        // sent, so that none is looked for or closed later
        c.cat.close_open();
        c.save().map_err(|e| e.to_string())
    })
    .unwrap();
    d.lock(Why::Asked);
    std::thread::sleep(Duration::from_millis(500));
    let mut out = Vec::new();
    out.push(("unlock", cost(|| d.unlock(Some(PIN)).unwrap())));
    // what it does behind Home is over
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(d.with_client(|c| Ok(c.list().len())).unwrap(), files as usize + 1);
    out.push(("first save", cost(|| d.save_file("movies/prefs", b"0").unwrap())));
    // its name comes before every photo's
    let mut saves: Vec<Cost> = (0..31).map(|i| cost(|| d.save_file("movies/prefs", format!("{i}").as_bytes()).unwrap())).collect();
    // the one in the middle: the uploader looks at the library now and then
    saves.sort_by_key(|c| c.peak);
    let peak = saves[15].peak;
    saves.sort_by_key(|c| c.time);
    out.push(("a save", Cost { peak, ..saves[15] }));
    // a reader in the middle of its reading
    out.push(("a save beside a reader", d.with_client(|_| Ok(cost(|| d.save_file("movies/prefs", b"beside").unwrap()))).unwrap()));
    out.push(("a listing", cost(|| d.with_client(|c| Ok(c.list())).unwrap())));
    out.push(("the whole written", cost(|| d.with_client_mut(|c| c.save().map_err(|e| e.to_string())).unwrap())));
    out.push(("a file opened", cost(|| d.get_file("movies/prefs").unwrap())));
    d.lock(Why::Asked);
    out
}

#[test]
fn a_library_is_held_once() {
    let all = [1000u32, 100_000].map(|files| {
        let costs = library(files);
        println!("| {files} files | kept | at most | taken | written | time |");
        for (what, c) in &costs {
            println!("| {what} | {:.1} MB | {:.1} MB | {:.1} MB | {} | {:.2?} |", c.kept as f64 / 1e6, c.peak as f64 / 1e6, c.taken as f64 / 1e6, c.written, c.time);
        }
        costs
    });
    let of = |i: usize, what: &str| all[i].iter().find(|c| c.0 == what).unwrap().1;
    for what in ["first save", "a save", "a save beside a reader"] {
        let (few, many) = (of(0, what), of(1, what));
        assert!(many.peak < few.peak + 256 * KB && many.written < few.written + 4096, "{what}: {few:?}, then {many:?}");
    }
}
