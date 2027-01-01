//! Home-loss protection where all boxes stand in one house: the fleet as it is
//! (docs/design/storage.md, Home-loss protection). Saves and reads go on, what
//! is deleted or replaced is held for 90 days of signed time whoever asks, and
//! any one box can be lost.
#![cfg(all(target_os = "linux", feature = "home-loss-protection"))]
#[path = "support/house.rs"]
mod house;
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::Keys;
use commonty_storage::{recovery, Client};
use house::{attach, boxes, DAY};
use tempfile::TempDir;

const ONE: [&str; 3] = ["here", "here", "here"];

fn wrong(r: &commonty_storage::client::SyncReport) -> Option<&String> {
    r.flush.as_ref()
}

#[test]
fn three_boxes_in_one_house_save_hold_and_survive_a_box() {
    let t = TempDir::new().unwrap();
    let all = boxes(t.path(), &ONE);
    let (mut c, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    attach(&mut c, &all);
    for i in 0..6 {
        c.put(&format!("f{i}"), &vec![i as u8; 30_000]).unwrap();
        let r = c.sync().unwrap();
        assert_eq!(wrong(&r), None);
    }
    let s = c.protection_status();
    assert!(!s.established && !c.account().protected(), "one house is no protection against losing it: {s:?}");
    // one box gone with its disk: the other two give everything back, and the
    // recovery key with their disks alone does
    for lost in 0..3 {
        let disks: Vec<_> = all.iter().enumerate().filter(|(i, _)| *i != lost).map(|(_, b)| b.root.clone()).collect();
        let out = t.path().join(format!("out{lost}"));
        assert_eq!(recovery::export(&disks, &Keys::from_recovery(&key).unwrap(), &out).unwrap(), 6, "without box {lost}");
    }
}

// Whoever asks, the owner's own device included: a file deleted, purged and
// cleaned up, and its pieces deleted by name, comes back with the recovery key
// until 90 days of signed time have passed, and then its space is freed
#[test]
fn nothing_deleted_goes_before_ninety_days_and_then_it_goes() {
    let t = TempDir::new().unwrap();
    let all = boxes(t.path(), &ONE);
    let (mut c, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    attach(&mut c, &all);
    c.put("gone", &vec![9; 30_000]).unwrap();
    assert_eq!(wrong(&c.sync().unwrap()), None);
    c.put("stays", b"stays").unwrap();
    assert_eq!(wrong(&c.sync().unwrap()), None);
    let pieces: Vec<Vec<String>> = all.iter().map(|b| b.store.list("pieces/").unwrap()).collect();
    c.delete("gone").unwrap();
    c.purge("gone", "gone").unwrap();
    assert_eq!(wrong(&c.sync().unwrap()), None);
    for _ in 0..3 {
        c.gc().unwrap();
    }
    for (b, names) in all.iter().zip(&pieces) {
        names.iter().for_each(|n| b.store.delete(n).unwrap());
    }
    let every: Vec<_> = all.iter().collect();
    let start = 1_800_000_000;
    for b in &all {
        b.clean_up(start);
        b.clean_up(start + 89 * DAY);
    }
    let names = back(&every, &key, &t.path().join("day 89"));
    assert!(names.contains("gone") && names.contains("stays"), "day 89: {names:?}");
    for b in &all {
        b.clean_up(start + 91 * DAY);
        assert_eq!(b.store.list("pieces/").unwrap().len(), 1, "its space is free again");
    }
    let names = back(&every, &key, &t.path().join("day 91"));
    assert!(!names.contains("gone") && names.contains("stays"), "day 91: {names:?}");
    assert_eq!(c.get("stays").unwrap(), b"stays");
}

// the names in every box's folder that a recovery makes of each file: what a
// person gets back with the recovery key and these disks alone
fn back(all: &[&house::House], key: &str, out: &std::path::Path) -> std::collections::BTreeSet<String> {
    let disks: Vec<_> = all.iter().map(|b| b.root.clone()).collect();
    recovery::export(&disks, &Keys::from_recovery(key).unwrap(), out).unwrap();
    let mut names = std::collections::BTreeSet::new();
    for version in std::fs::read_dir(out).unwrap() {
        for f in std::fs::read_dir(version.unwrap().path()).unwrap() {
            names.insert(f.unwrap().file_name().into_string().unwrap());
        }
    }
    names
}

// one box of three off, each in turn: the save is kept, read back and
// committed, and nobody is told it failed
#[test]
fn a_box_that_is_off_holds_no_save_back() {
    for off in 0..3 {
        let t = TempDir::new().unwrap();
        let all = boxes(t.path(), &ONE);
        let (mut c, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut c, &all);
        c.put("before", b"before").unwrap();
        assert_eq!(wrong(&c.sync().unwrap()), None);
        all[off].store.switch(false);
        c.put("meanwhile", b"meanwhile").unwrap();
        let r = c.sync().unwrap();
        assert_eq!(wrong(&r), None);
        assert_eq!(c.get("meanwhile").unwrap(), b"meanwhile");
        let on: Vec<_> = all.iter().enumerate().filter(|(i, _)| *i != off).map(|(_, b)| b).collect();
        let names = back(&on, &key, &t.path().join("out"));
        assert!(names.contains("meanwhile") && names.contains("before"), "box {off} off: {names:?}");
    }
}

// homes two and three come: what was saved before is protected by itself,
// and any one house can be lost
#[test]
fn two_more_homes_protect_what_was_there_before() {
    let t = TempDir::new().unwrap();
    let mut all = boxes(t.path(), &ONE);
    let (mut c, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    c.clock = Some(1_800_000_000);
    attach(&mut c, &all);
    for i in 0..4 {
        c.put(&format!("f{i}"), &vec![i as u8; 30_000]).unwrap();
        assert_eq!(wrong(&c.sync().unwrap()), None);
    }
    all.push(house::one(t.path(), 3, "there"));
    attach(&mut c, &all);
    c.put("two homes", b"two").unwrap();
    assert_eq!(wrong(&c.sync().unwrap()), None);
    assert!(!c.account().protected(), "two homes are one too few");
    all.push(house::one(t.path(), 4, "yonder"));
    attach(&mut c, &all);
    // nothing is saved: the hourly try finds the homes
    c.clock = Some(c.clock.unwrap() + 3601);
    assert_eq!(wrong(&c.sync().unwrap()), None);
    let s = c.protection_status();
    assert!(s.established && s.current_protected, "{s:?}");
    for lost in ["here", "there", "yonder"] {
        let left: Vec<_> = all.iter().filter(|b| b.home != lost).collect();
        let names = back(&left, &key, &t.path().join(format!("without {lost}")));
        assert_eq!(names.len(), 5, "without {lost}: {names:?}");
    }
}
// The notes a device kept of its commits had a limit that some 258 saves
// reached; from then on no save was committed, and nothing said so
#[test]
fn every_save_is_committed_however_many_came_before() {
    let t = TempDir::new().unwrap();
    let all = boxes(t.path(), &ONE);
    let (mut c, _) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    attach(&mut c, &all);
    for i in 0..270 {
        c.put(&format!("f{i}"), format!("file {i}").as_bytes()).unwrap();
        assert_eq!(wrong(&c.sync().unwrap()), None, "save {i}");
    }
    assert_eq!(all[0].store.list("recovery/commits/").unwrap().len(), 270);
}

// A fleet that was in one house for a while gets its homes: every earlier save
// comes under the protection, a few a sync, the newest first, and a device
// that stops in between goes on where it was. Then a box off for an hour has
// none of them gone through again
#[test]
fn earlier_saves_come_under_the_protection_a_few_at_a_time() {
    let t = TempDir::new().unwrap();
    let mut all = boxes(t.path(), &ONE);
    let dir = t.path().join("laptop");
    let (mut c, key) = Client::init(&dir, "laptop").unwrap();
    attach(&mut c, &all);
    const SAVES: usize = 12;
    for i in 0..SAVES {
        c.put(&format!("f{i}"), &vec![i as u8; 9_000]).unwrap();
        assert_eq!(wrong(&c.sync().unwrap()), None, "save {i}");
    }
    for home in ["second", "third"] { all.push(house::one(t.path(), all.len(), home)); }
    attach(&mut c, &all);
    c.put("with the homes", b"with the homes").unwrap();
    let mut syncs = 0;
    while !c.protection_status().current_protected {
        // a restart between any two
        drop(c);
        c = Client::open(&dir).unwrap();
        attach(&mut c, &all);
        c.flush_budget = Some(std::time::Duration::ZERO);
        c.sync().unwrap();
        syncs += 1;
        assert!(syncs < SAVES * 4, "{:?}", c.protection_status());
    }
    assert!(syncs > SAVES / 2, "all in {syncs} syncs: one sync did it all, however long it took");
    for lost in ["here", "second", "third"] {
        let disks: Vec<_> = all.iter().filter(|b| b.home != lost).map(|b| b.root.clone()).collect();
        assert_eq!(recovery::export(&disks, &Keys::from_recovery(&key).unwrap(), &t.path().join(format!("out {lost}"))).unwrap(), SAVES + 1, "without {lost}");
    }
    c.flush_budget = None;
    let admissions = |all: &[house::House]| all.iter().map(|b| b.store.taken().get("admit_recovery_certificate").map_or(0, |n| n.0)).sum::<u64>();
    c.put("after", b"after").unwrap();
    admissions(&all);
    c.sync().unwrap();
    let usual = admissions(&all);
    all[4].store.switch(false);
    c.put("while one is off", b"while one is off").unwrap();
    c.sync().unwrap();
    all[4].store.switch(true);
    c.put("and back", b"and back").unwrap();
    c.sync().unwrap();
    let took = admissions(&all);
    assert!(took <= usual * 4, "{took} admissions for two saves, {usual} for one: the earlier saves were gone through again");
}
// a box that never comes back, each of the three in turn, and a new one in
// its place: saves are committed again, and when two more homes come the
// account is protected, its old files included
#[test]
fn a_box_gone_for_good_stops_neither_commits_nor_protection() {
    for gone in 0..3 {
        let t = TempDir::new().unwrap();
        let mut all = boxes(t.path(), &ONE);
        let (mut c, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut c, &all);
        c.put("before", b"before").unwrap();
        assert_eq!(wrong(&c.sync().unwrap()), None);
        all[gone].store.switch(false);
        all.push(house::one(t.path(), 3, "here"));
        attach(&mut c, &all);
        c.put("after", b"after").unwrap();
        let r = c.sync().unwrap();
        assert_eq!(wrong(&r), None);
        let left: Vec<_> = all.iter().enumerate().filter(|(i, _)| *i != gone).map(|(_, b)| b).collect();
        let names = back(&left, &key, &t.path().join("out"));
        assert!(names.contains("after"), "box {gone} gone: {names:?}");
        all.push(house::one(t.path(), 4, "there"));
        all.push(house::one(t.path(), 5, "yonder"));
        attach(&mut c, &all);
        c.put("last", b"last").unwrap();
        for _ in 0..3 {
            let r = c.sync().unwrap();
            eprintln!("box {gone} gone, homes come: {:?}", r);
        }
        let s = c.commit_recovery().unwrap();
        assert!(s.established && s.current_protected, "box {gone} gone: {s:?}");
    }
}


// over the years every box is replaced, one at a time: saves are committed
// all along, and the account can still become protected
#[test]
fn every_box_replaced_over_the_years_leaves_saves_committed() {
    let t = TempDir::new().unwrap();
    let mut all = boxes(t.path(), &ONE);
    let (mut c, _) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    c.clock = Some(1_800_000_000);
    for gone in 0..4 {
        attach(&mut c, &all);
        c.put(&format!("with {gone}"), b"here").unwrap();
        assert_eq!(wrong(&c.sync().unwrap()), None, "before box {gone} goes");
        all[gone].store.switch(false);
        all.push(house::one(t.path(), 3 + gone, "here"));
        attach(&mut c, &all);
        for day in 0..3 {
            c.clock = Some(c.clock.unwrap() + DAY);
            c.put(&format!("without {gone}, day {day}"), b"here").unwrap();
            assert_eq!(wrong(&c.sync().unwrap()), None, "box {gone} gone, day {day}");
            // what the boxes do among themselves: the lost pieces made again
            c.repair(true).unwrap();
        }
    }
    all.push(house::one(t.path(), 7, "there"));
    all.push(house::one(t.path(), 8, "yonder"));
    attach(&mut c, &all);
    c.clock = Some(c.clock.unwrap() + DAY);
    c.put("last", b"last").unwrap();
    for _ in 0..3 { c.sync().unwrap(); }
    let s = c.commit_recovery().unwrap();
    assert!(s.established && s.current_protected, "{s:?}");
}

// every box full: what is there is read and can be deleted, a save waits on
// the device and is not lost, and goes once there is room
#[test]
fn full_boxes_keep_what_they_have_and_a_save_waits_for_room() {
    let t = TempDir::new().unwrap();
    let all = boxes(t.path(), &ONE);
    let (mut c, _) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    attach(&mut c, &all);
    c.put("there", &vec![1; 30_000]).unwrap();
    c.put("unwanted", &vec![2; 30_000]).unwrap();
    assert_eq!(wrong(&c.sync().unwrap()), None);
    let held: Vec<u64> = all.iter().map(|b| b.bytes()).collect();
    let full: Vec<_> = (0..3).map(|i| house::keeping(t.path(), i, "here", u64::MAX / 2)).collect();
    attach(&mut c, &full);
    c.put("later", &vec![3; 30_000]).unwrap();
    c.delete("unwanted").unwrap();
    for _ in 0..2 {
        let r = c.sync();
        eprintln!("full: {r:?}; {} waiting; {:?}", c.waiting_uploads(), c.status().warnings);
    }
    assert!(c.waiting_uploads() > 0 || c.unsent(), "nobody may think it is sent");
    assert_eq!(c.get("there").unwrap(), vec![1; 30_000]);
    drop(c);
    let mut c = Client::open(&t.path().join("laptop")).unwrap();
    assert_eq!(c.get("later").unwrap(), vec![3; 30_000], "kept over a restart");
    let room = boxes(t.path(), &ONE);
    for (b, before) in room.iter().zip(held) { assert!(b.bytes() >= before, "what was held stays held"); }
    attach(&mut c, &room);
    for _ in 0..2 { assert_eq!(wrong(&c.sync().unwrap()), None); }
    assert_eq!(c.waiting_uploads(), 0);
    assert!(c.get("unwanted").is_err());
}
