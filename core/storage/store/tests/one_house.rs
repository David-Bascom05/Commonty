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

// A closed account on a box that runs for others too (closing.rs): all that is
// kept of it goes, pinned or waiting for its ninety days, and the others' files,
// commits and ninety days go on as they were
#[test]
fn a_closed_accounts_space_is_freed_and_the_others_keep_theirs() {
    use commonty_storage::retention_rpc::Usage;
    let t = TempDir::new().unwrap();
    let all = boxes(t.path(), &["one", "two", "three"]);
    let person = |name: &str| {
        let (mut c, _) = Client::init(&t.path().join(name), name).unwrap();
        // each in a space of their own, as the piece server gives it
        let owner = c.account().owner;
        for (i, b) in all.iter().enumerate() {
            c.attach(100 + i as u64, "eu", &b.home, &format!("box{i}"), std::sync::Arc::new(commonty_storage::boxes::Scoped::new(b.store.clone(), &owner)));
        }
        c.set_recovery_time_policy(&commonty_storage::time_evidence::fake::policy(7)).unwrap();
        for round in 0..4u8 {
            for i in 0..5u8 { c.put(&format!("f{i}"), &vec![i ^ (round << 4); 30_000]).unwrap(); }
            if round > 1 { c.delete("f4").unwrap(); }
            assert_eq!(wrong(&c.sync().unwrap()), None);
            assert!(c.commit_recovery().unwrap().established);
        }
        c
    };
    let (mut stays, gone) = (person("stays"), person("gone"));
    let owner = gone.account().owner;
    let space = |k: [u8; 32]| format!("o/{}", hex::encode(k));
    let used = |b: &house::House, k: [u8; 32]| -> Usage {
        loop {
            match b.authority.retained_usage() {
                Ok(rows) => return rows.get(&space(k)).cloned().unwrap_or_default(),
                Err(e) => { assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock, "{e}"); std::thread::sleep(std::time::Duration::from_millis(5)); },
            }
        }
    };
    let start = 1_900_000_000;
    for b in &all {
        b.clean_up(start);
        let his = used(b, owner);
        let kept = || -> Vec<_> {
            let mut all: Vec<_> = b.authority.retained_versions().unwrap().into_iter().map(|v| (v.name, v.digest)).filter(|v| !v.0.starts_with(&space(owner))).collect();
            all.sort();
            all
        };
        let hers = kept();
        assert!(his.payload_bytes > 100_000 && his.metadata_bytes > 0);
        let before = b.bytes();
        commonty_storage::closing::erase(&b.authority, &owner, &mut || ()).unwrap();
        assert!(before - b.bytes() > his.payload_bytes, "{} of {} freed", before - b.bytes(), his.payload_bytes);
        let left = b.authority.retained_versions().unwrap().into_iter().filter(|v| v.name.starts_with(&space(owner))).count();
        assert_eq!((left, used(b, owner).payload_bytes), (0, 0));
        assert!(hers.len() > 20 && kept() == hers);
        for (name, digest) in hers { b.authority.read_retained(&name, &digest).unwrap(); }
        let said = b.clean_up(start + 1).warnings;
        assert!(said.is_empty(), "{said:?}");
    }
    stays.put("after", b"after").unwrap();
    assert_eq!(wrong(&stays.sync().unwrap()), None);
    assert!(stays.commit_recovery().unwrap().current_protected);
    for _ in 0..50 {
        let v = stays.verify_recovery_ciphertext().unwrap();
        if v.success { break; }
        assert!(v.pending, "{v:?}");
    }
    for b in &all {
        let s = b.clean_up(start + 91 * house::DAY);
        assert!(s.reclaimed > 0 && s.warnings.is_empty(), "{s:?}");
    }
    assert_eq!(stays.get("f3").unwrap(), vec![3 ^ (3 << 4); 30_000]);
}

// every chunk a commit or a certificate names
fn lists(v: &serde_json::Value, out: &mut std::collections::BTreeSet<String>) {
    match v {
        serde_json::Value::Object(o) => {
            if let (Some(serde_json::Value::String(d)), true) = (o.get("digest"), o.contains_key("len")) { out.insert(format!("recovery/metadata/{d}")); }
            o.values().for_each(|v| lists(v, out));
        },
        serde_json::Value::Array(a) => a.iter().for_each(|v| lists(v, out)),
        _ => (),
    }
}

// What a commit alone had a use for goes with it: after years a box keeps of
// the protection's own only what the last commit names
#[test]
fn a_commits_chunks_and_certificates_go_with_it() {
    let t = TempDir::new().unwrap();
    let all = boxes(t.path(), &["one", "two", "three"]);
    let (mut c, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    attach(&mut c, &all);
    let start = 1_900_000_000;
    for round in 0..3u64 {
        for i in 0..12 {
            c.put(&format!("f{i}"), format!("{round} {i}").as_bytes()).unwrap();
            assert_eq!(wrong(&c.sync().unwrap()), None);
        }
        assert!(c.commit_recovery().unwrap().current_protected);
        for quarter in 0..3 {
            for b in &all {
                b.tend(start + (round * 3 + quarter) * 91 * DAY);
            }
        }
        for b in &all {
            let kept = |kind: &str| -> Vec<String> { b.authority.retained_versions().unwrap().into_iter().map(|v| v.name).filter(|n| n.starts_with(kind)).collect() };
            let (commits, certificates) = (kept("recovery/commits/"), kept("recovery/certificates/"));
            assert!(commits.len() == 1 && (1..=2).contains(&certificates.len()), "round {round}: {commits:?} {certificates:?}");
            assert_eq!(std::fs::read_dir(b.root.join(".retained-v1/certificates")).unwrap().count(), certificates.len());
            let mut named = std::collections::BTreeSet::new();
            for n in commits.iter().chain(&certificates) {
                lists(&serde_json::from_slice(&b.authority.get(n).unwrap()).unwrap(), &mut named);
            }
            let chunks: std::collections::BTreeSet<String> = kept("recovery/metadata/").into_iter().collect();
            assert!(!chunks.is_empty());
            assert_eq!(chunks, named, "round {round}");
        }
    }
    // and all of it comes back with the key and any two disks
    for lost in 0..3 {
        let disks: Vec<_> = all.iter().enumerate().filter(|(i, _)| *i != lost).map(|(_, b)| b.root.clone()).collect();
        assert_eq!(recovery::export(&disks, &Keys::from_recovery(&key).unwrap(), &t.path().join(format!("out{lost}"))).unwrap(), 36, "every version of each");
    }
    // nor does the device miss them: a save after it, and one after a restart
    c.put("after", b"after").unwrap();
    assert_eq!(wrong(&c.sync().unwrap()), None);
    drop(c);
    let mut c = Client::open(&t.path().join("laptop")).unwrap();
    attach(&mut c, &all);
    c.put("again", b"again").unwrap();
    assert_eq!(wrong(&c.sync().unwrap()), None);
    assert!(c.commit_recovery().unwrap().current_protected);
}
