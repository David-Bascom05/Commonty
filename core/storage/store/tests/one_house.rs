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
