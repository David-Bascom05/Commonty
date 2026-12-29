//! What a store of 100,000 entries holds on the heap, on two devices: live
//! after each step and the most at any time, counted by the allocator.
//! `-- --nocapture` prints them.
mod once;

use commonty_records_store::app::{Db, Indexes, Set, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use once::Once;

struct Count;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

fn took(more: usize) {
    MOST.fetch_max(LIVE.fetch_add(more, Relaxed) + more, Relaxed);
}

// SAFETY: every call goes to the system's allocator as it came
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        took(l.size());
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        took(size);
        LIVE.fetch_sub(l.size(), Relaxed);
        System.realloc(p, l, size)
    }
}

#[global_allocator]
static HEAP: Count = Count;

fn mb() -> (usize, usize) {
    (LIVE.load(Relaxed) >> 20, MOST.load(Relaxed) >> 20)
}

const MAIL: Table = Table::new("mail", 1);
const F: [Text; 5] = [Text::new("subject"), Text::new("from"), Text::new("date"), Text::new("file"), Text::new("read")];
const TAGS: Set = Set::new("tags");
const ENTRIES: usize = 100_000;
/// MB, for both devices together. Never raised: what grows past these is mended
const HELD: usize = 20;
const MOST_HELD: usize = 250;

#[test]
fn two_devices_of_100_000_entries() {
    // debug builds take minutes; the budgets are held in release
    if cfg!(debug_assertions) {
        return;
    }
    let dir = tempfile::TempDir::new().unwrap();
    // on disk: what a box holds is not the devices' memory
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let open = |who: u8| {
        let mut ring = Ring::default();
        ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
        let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
        Db::open(&dir.path().join(who.to_string()), keys, Box::new(|_| Standing::Now), Indexes::default().by_value(&MAIL, F[1]).words(&MAIL, F[0])).unwrap()
    };
    let start = mb().0;
    let say = |what: &str| {
        let (live, most) = mb();
        println!("{what:28} live {:>5} MB, most {:>5} MB", live - start, most - start);
    };
    let (mut one, mut two) = (open(1), open(2));
    one.sync(&boxes).unwrap();
    two.sync(&boxes).unwrap();
    for first in (0..ENTRIES).step_by(1000) {
        one.edit(&MAIL, |e| {
            for i in first..first + 1000 {
                let id = e.new_record();
                e.put(id, F[0], format!("Re: the message about number {i}"));
                e.put(id, F[1], format!("sender{}@example.org", i % 50));
                e.put(id, F[2], "2026-12-23T04:00");
                e.put(id, F[3], "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4");
                e.put(id, F[4], "0");
                e.add(id, TAGS, "inbox");
            }
        })
        .unwrap();
    }
    say("one wrote");
    one.sync(&boxes).unwrap();
    say("one synced");
    two.sync(&boxes).unwrap();
    say("two synced");
    one.checkpoint(&boxes).unwrap();
    say("one offered");
    for (what, two_turn) in [("two agrees", true), ("one settles", false), ("two settles", true), ("one again", false)] {
        if two_turn { &mut two } else { &mut one }.sync(&boxes).unwrap();
        say(what);
    }
    let (live, most) = mb();
    assert!(live - start <= HELD, "{} MB held", live - start);
    assert!(most - start <= MOST_HELD, "{} MB at most", most - start);
    drop(two);
    say("two closed");
    drop(one);
    say("both closed");
    let one = open(1);
    assert!(!one.list(&MAIL, 50).is_empty());
    say("first list");
    drop(one.store().unwrap());
    say("opened");
}
