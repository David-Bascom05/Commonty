// The cache, eviction and pinning (files-drive.md), and the lock's plan
// (Locked)
use commonty_drive::cache::{default_budget, Cache, NoRoom, Pins, Room, MB};
use commonty_drive::names::System;
use commonty_drive::tree::{build, File, Id, Sources, Tree};
use commonty_storage_core::index::VersionId;
use proptest::prelude::*;
use std::collections::BTreeSet;

const GB: u64 = 1000 * MB;

fn tree(files: &[(&str, u64)]) -> Tree {
    let files = files
        .iter()
        .enumerate()
        .map(|(i, (p, size))| File { path: p.as_bytes().to_vec(), version: Some(VersionId { device: 1, seq: i as u64 }), size: *size, time: 0, conflict: false })
        .collect();
    build(&Sources { files, ..Default::default() }, System::Linux)
}

fn id(p: &str) -> Id {
    Id::own(p.as_bytes(), false)
}

#[test]
fn default_budget_is_5gb_or_a_tenth() {
    assert_eq!(default_budget(2000 * GB), 5000 * MB);
    assert_eq!(default_budget(32 * GB), 32 * GB / 10);
}

#[test]
fn least_recently_opened_goes_first() {
    let mut c = Cache::new(300 * MB, Pins::default());
    let room = Room { free: 500 * GB, total: 1000 * GB };
    for (p, size) in [("a", 100), ("b", 100), ("c", 100)] {
        c.opened(&id(p), size * MB);
        c.closed(&id(p));
    }
    c.opened(&id("a"), 100 * MB);
    c.closed(&id("a"));
    assert!(c.evict(room).is_empty(), "within the budget");
    c.opened(&id("d"), 100 * MB);
    c.closed(&id("d"));
    assert_eq!(c.evict(room), [id("b")]);
    c.set_budget(100 * MB);
    assert_eq!(c.evict(room), [id("c"), id("a")]);
    // under a tenth of the disk free, even within the budget
    c.set_budget(10 * GB);
    c.opened(&id("e"), 100 * MB);
    c.closed(&id("e"));
    assert_eq!(c.evict(Room { free: 50 * GB, total: 1000 * GB }), [id("d"), id("e")]);
}

// one budget shared with the other recent caches: what they hold comes off
// the drive's share, and pinned files count against neither
#[test]
fn a_shared_budget_takes_what_others_hold() {
    let t = tree(&[("p", 400 * MB)]);
    let mut c = Cache::new(500 * MB, Pins::default());
    let room = Room { free: 500 * GB, total: 1000 * GB };
    c.pin(&t, &id("p"), room).unwrap();
    c.fetched(&id("p"), 400 * MB);
    for n in ["a", "b", "c"] {
        c.opened(&id(n), 100 * MB);
        c.closed(&id(n));
    }
    assert!(c.evict(room).is_empty(), "300 MB of recent files within 500 MB");
    c.set_others(300 * MB);
    assert_eq!(c.share(), 200 * MB);
    assert_eq!(c.evict(room), [id("a")]);
    c.set_others(600 * MB);
    assert_eq!(c.evict(room), [id("b"), id("c")]);
    assert!(c.is_kept(&id("p")));
}

// "Free up space": unpinned and its bytes taken off now, counted by none
#[test]
fn freed_up_is_no_longer_kept_or_counted() {
    let t = tree(&[("p", 400 * MB), ("q", 100 * MB)]);
    let mut c = Cache::new(GB, Pins::default());
    c.pin(&t, &id("p"), Room { free: 500 * GB, total: 1000 * GB }).unwrap();
    c.fetched(&id("p"), 400 * MB);
    c.opened(&id("q"), 100 * MB);
    c.closed(&id("q"));
    c.unpin(&t, &id("p"));
    assert_eq!(c.recent_bytes(), 500 * MB, "unpinned: in the budget until freed");
    c.freed(&id("p"));
    assert!(!c.is_kept(&id("p")) && c.is_kept(&id("q")));
    assert_eq!((c.recent_bytes(), c.kept_bytes()), (100 * MB, 100 * MB));
}

#[test]
fn a_pin_that_does_not_fit_says_so() {
    let t = tree(&[("Big/a.mov", 60 * GB), ("Big/b.mov", 50 * GB), ("small.txt", MB)]);
    let mut c = Cache::new(GB, Pins::default());
    let room = Room { free: 150 * GB, total: 1000 * GB };
    assert_eq!(c.pin(&t, &id("small.txt"), room), Ok(vec![id("small.txt")]));
    c.opened(&id("x"), GB / 2);
    let big = Id::own(b"Big", true);
    let err = c.pin(&t, &big, room).unwrap_err();
    assert_eq!(err, NoRoom { pinned: MB, free: 50 * GB, needed: 110 * GB });
    assert_eq!(err.to_string(), "Not enough room: 1 MB kept, 50.0 GB free");
    assert!(c.is_kept(&id("x")), "nothing kept is evicted for it");
    assert!(!c.pinned(&big));
    assert_eq!(c.pin(&t, &big, Room { free: 400 * GB, total: 1000 * GB }).unwrap(), [id("Big/a.mov"), id("Big/b.mov")]);
    assert_eq!(c.pinned_bytes(&t), 110 * GB + MB);
}

#[test]
fn a_pinned_folder_pins_what_comes_later() {
    let t = tree(&[("Trip/1.jpg", MB)]);
    let mut c = Cache::new(GB, Pins::default());
    let room = Room { free: 500 * GB, total: 1000 * GB };
    let trip = Id::own(b"Trip", true);
    c.pin(&t, &trip, room).unwrap();
    c.fetched(&id("Trip/1.jpg"), MB);
    let later = tree(&[("Trip/1.jpg", MB), ("Trip/2.jpg", MB), ("Other/3.jpg", MB)]);
    let a = c.arrived(&later);
    assert_eq!(a.fetch, [id("Trip/2.jpg")]);
    assert!(c.pinned(&id("Trip/2.jpg")) && !c.pinned(&id("Other/3.jpg")));
    c.unpin(&later, &trip);
    assert!(c.pins().files.is_empty() && c.pins().folders.is_empty());
    assert!(c.is_kept(&id("Trip/1.jpg")), "unpinned: kept within the budget");
}

// threat: a grant taken back (and a revoked device's kept files). What
// leaves the tree leaves the device at once, pinned or not
#[test]
fn threat_grant_taken_back_drops_kept_files_pinned_or_not() {
    let t = tree(&[("a", MB), ("b", MB)]);
    let mut c = Cache::new(GB, Pins::default());
    c.pin(&t, &id("a"), Room { free: 500 * GB, total: 1000 * GB }).unwrap();
    c.fetched(&id("a"), MB);
    c.opened(&id("b"), MB);
    let a = c.arrived(&tree(&[]));
    assert_eq!(a.drop, [id("a"), id("b")]);
    assert!(c.kept().is_empty() && c.pins().files.is_empty());
}

// threat: hydrated or pinned files read from a stolen laptop. At the lock,
// on Windows and macOS, every kept file leaves the disk, pinned ones too;
// the pinned come back at the unlock from their sealed copies
#[test]
fn threat_stolen_laptop_lock_dehydrates_everything_pinned_too() {
    let t = tree(&[("pinned", MB), ("recent", MB), ("open", MB), ("changed", MB)]);
    for sys in [System::Windows, System::MacOs] {
        let mut c = Cache::new(GB, Pins::default());
        c.pin(&t, &id("pinned"), Room { free: 500 * GB, total: 1000 * GB }).unwrap();
        c.fetched(&id("pinned"), MB);
        c.opened(&id("recent"), MB);
        c.closed(&id("recent"));
        c.opened(&id("open"), MB);
        c.staged(&id("changed"), MB);
        let plan = c.lock(sys);
        assert_eq!(plan.dehydrate, [id("changed"), id("pinned"), id("recent")]);
        assert_eq!(plan.seal_first, [id("changed")]);
        assert_eq!(plan.still_open, [id("open")]);
        assert_eq!(plan.restore, [id("pinned")]);
        assert_eq!(c.closed(&id("open")), Some(false), "taken off as soon as it is closed");
        assert!(c.kept().is_empty());
        assert!(c.pinned(&id("pinned")), "the pin stays throughout");
        assert_eq!(c.unlock(), [id("pinned")]);
    }
    // Linux and Android keep only sealed chunks: nothing to take off
    let mut c = Cache::new(GB, Pins::default());
    c.opened(&id("recent"), MB);
    assert_eq!(c.lock(System::Linux), Default::default());
    assert!(c.is_kept(&id("recent")));
}

#[derive(Clone, Debug)]
enum Step {
    Open(u8),
    Close(u8),
    Pin(u8),
    Unpin(u8),
    Budget(u64),
    Stage(u8),
    Stored(u8),
    UploadFailed(u8),
    Free(u64),
    Others(u64),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (0..12u8).prop_map(Step::Open),
        3 => (0..12u8).prop_map(Step::Close),
        1 => (0..12u8).prop_map(Step::Pin),
        1 => (0..12u8).prop_map(Step::Unpin),
        1 => (0..2000u64).prop_map(Step::Budget),
        1 => (0..12u8).prop_map(Step::Stage),
        1 => (0..12u8).prop_map(Step::Stored),
        1 => (0..12u8).prop_map(Step::UploadFailed),
        1 => (0..1000u64).prop_map(Step::Free),
        1 => (0..1000u64).prop_map(Step::Others),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    // random opens, pins, unpins, budget changes, commits and failed
    // uploads: never a pinned, unsaved or open file evicted, and within the
    // budget whenever what may go is enough
    #[test]
    fn eviction_respects_pins(steps in prop::collection::vec(step(), 1..80)) {
        let names: Vec<String> = (0..12).map(|i| format!("f{i}")).collect();
        let sizes: Vec<u64> = (0..12).map(|i| (i as u64 % 5 + 1) * 100 * MB).collect();
        let t = tree(&names.iter().map(String::as_str).zip(sizes.iter().copied()).collect::<Vec<_>>());
        let mut c = Cache::new(500 * MB, Pins::default());
        let mut room = Room { free: 500 * GB, total: 1000 * GB };
        let mut open: Vec<u32> = vec![0; 12];
        for s in steps {
            match s {
                Step::Open(i) => { c.opened(&id(&names[i as usize]), sizes[i as usize]); open[i as usize] += 1; }
                Step::Close(i) => if open[i as usize] > 0 { c.closed(&id(&names[i as usize])); open[i as usize] -= 1; },
                Step::Pin(i) => { let _ = c.pin(&t, &id(&names[i as usize]), room); }
                Step::Unpin(i) => c.unpin(&t, &id(&names[i as usize])),
                Step::Budget(mb) => c.set_budget(mb * MB),
                Step::Stage(i) => c.staged(&id(&names[i as usize]), sizes[i as usize]),
                Step::Stored(i) => c.stored(&id(&names[i as usize])),
                Step::UploadFailed(i) => c.upload_failed(&id(&names[i as usize])),
                Step::Free(gb) => room.free = gb * GB,
                Step::Others(mb) => c.set_others(mb * MB),
            }
            let keep: BTreeSet<Id> = names.iter().map(|n| id(n)).filter(|i| c.pinned(i) || c.is_open(i) || c.is_unsaved(i)).collect();
            let kept_before: BTreeSet<Id> = c.kept().into_iter().map(|k| k.0).collect();
            let evicted = c.evict(room);
            for e in &evicted {
                prop_assert!(!keep.contains(e), "{e:?} evicted though pinned, open or unsaved");
                prop_assert!(kept_before.contains(e));
            }
            for k in &keep {
                prop_assert_eq!(kept_before.contains(k), c.is_kept(k));
            }
            let evictable_left = c.kept().iter().any(|(i, _, pinned)| !pinned && !c.is_open(i) && !c.is_unsaved(i));
            if evictable_left {
                prop_assert!(c.recent_bytes() <= c.share(), "over the budget with {} left to evict", c.recent_bytes());
            }
        }
    }
}
