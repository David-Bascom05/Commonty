// A sync with nothing new does the same work however many files there are.
// Work is counted as the bytes it asks the allocator for: every walk over
// the catalog (hashing it, the health figures, the wanted ratios, the views,
// a copy of it under a read copy) asks for more the more files there are.
// One test in this file, so nothing else is counted
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

struct Counting;
static ASKED: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ASKED.fetch_add(l.size() as u64, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

// bytes asked for by one sync with nothing new, a read copy held as the app
// holds one
fn idle(files: usize) -> u64 {
    let t = tempfile::TempDir::new().unwrap();
    let (mut c, _) = Client::init(&t.path().join("a"), "a").unwrap();
    for i in 0..3 {
        let b = Arc::new(MemStore::default());
        b.capacity.store(1 << 34, Ordering::SeqCst);
        c.attach(100 + i, "claimed", "claimed", &format!("box{i}"), b);
    }
    for i in 0..files {
        c.put(&format!("d{}/file{i}", i / 100), format!("contents of {i}").as_bytes()).unwrap();
    }
    c.sync().unwrap();
    c.sync().unwrap();
    let held = c.read_copy();
    let before = ASKED.load(Ordering::SeqCst);
    c.sync().unwrap();
    let asked = ASKED.load(Ordering::SeqCst) - before;
    drop(held);
    // and what is kept is worked out again after a change
    let was = c.health();
    c.put("one more", &[1; 100]).unwrap();
    c.sync().unwrap();
    assert!(c.health().current_bytes > was.current_bytes);
    asked
}

#[test]
fn a_sync_with_nothing_new_does_no_more_work_for_more_files() {
    let (few, many) = (idle(100), idle(3000));
    assert!(many < few + few / 4, "{few} bytes at 100 files, {many} at 3000");
}
