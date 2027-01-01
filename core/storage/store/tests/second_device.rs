//! Protection on a box's real retention authority: a second device's saves,
//! and homes learned after the first save. Both fail on the code they were
//! written against (2026-12-23): the box refuses the device's home assignment
#![cfg(target_os = "linux")]
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::keys::Keys;
use commonty_storage::locate::box_place;
use commonty_storage::recovery_certificate::{Assignment, Binding, ASSIGNMENT_NAME};
use commonty_storage::{recovery, Client};
use std::collections::BTreeMap;
use std::sync::Arc;

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, "eu", &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

fn three() -> Vec<Arc<MemStore>> {
    (0..3).map(|_| Arc::new(MemStore::retaining(256 << 20))).collect()
}

// a file sent straight to the boxes, as an import sends it
fn direct(c: &mut Client, name: &str, bytes: &[u8]) -> Result<(), String> {
    let said = |e: commonty_storage::Error| e.to_string();
    let mut d = c.direct_begin().map_err(said)?;
    c.direct_file(&mut d, name, bytes.len() as u64).map_err(said)?;
    let full = c.direct_add(&mut d, bytes).map_err(said)?;
    for up in full.into_iter().chain(c.direct_last(&mut d)) {
        let p = up.prepare().map_err(said)?;
        c.start_upload(&p).map_err(said)?;
        p.send().map_err(said)?;
        c.finish_upload(p).map_err(said)?;
    }
    c.direct_commit(d).map(|_| ()).map_err(said)
}

fn protected(c: &mut Client, who: &str) {
    let s = c.commit_recovery().unwrap_or_else(|e| panic!("{who}'s recovery commit: {e}"));
    assert!(s.established && s.current_protected, "{who}: {s:?}");
    assert!(c.holds_safely(), "{who} holds mail safely");
}

// the first device is lost: the owner goes on with one set up from the key
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_replacement_devices_saves_are_protected() {
    let t = tempfile::TempDir::new().unwrap();
    let boxes = three();
    let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    attach(&mut laptop, &boxes);
    laptop.put("before", b"one").unwrap();
    laptop.sync().unwrap();
    protected(&mut laptop, "the laptop");
    drop(laptop);
    let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
    attach(&mut phone, &boxes);
    phone.sync().unwrap();
    phone.put("after", b"two").unwrap();
    phone.sync().unwrap();
    protected(&mut phone, "the phone");
    direct(&mut phone, "video", &vec![7; 100_000]).unwrap();
}

// both in use, saving in turns: neither shuts the other out
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn two_devices_in_use_are_both_protected() {
    let t = tempfile::TempDir::new().unwrap();
    let boxes = three();
    let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    attach(&mut laptop, &boxes);
    laptop.put("before", b"one").unwrap();
    laptop.sync().unwrap();
    let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
    attach(&mut phone, &boxes);
    phone.sync().unwrap();
    for i in 0..4 {
        phone.put(&format!("phone{i}"), b"two").unwrap();
        phone.sync().unwrap();
        protected(&mut phone, "the phone");
        laptop.put(&format!("laptop{i}"), b"three").unwrap();
        laptop.sync().unwrap();
        protected(&mut laptop, "the laptop");
    }
}

// every device and one house lost: the recovery key and two boxes' disks give
// back what any device saved
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn the_recovery_tool_restores_what_a_second_device_saved() {
    let t = tempfile::TempDir::new().unwrap();
    let boxes = three();
    let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    attach(&mut laptop, &boxes);
    laptop.put("before", b"one").unwrap();
    laptop.sync().unwrap();
    let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
    attach(&mut phone, &boxes);
    phone.sync().unwrap();
    for i in 0..5 {
        phone.put(&format!("after{i}"), format!("page {i}").as_bytes()).unwrap();
        phone.sync().unwrap();
    }
    let disks: Vec<_> = boxes[1..].iter().map(|b| b.disk().expect("a real authority")).collect();
    let n = recovery::export(&disks, &Keys::from_recovery(&key).unwrap(), &t.path().join("out")).unwrap();
    assert_eq!(n, 6, "versions restored of six files saved");
}

// one device, no pins: it saves while two boxes count as one home; then the
// boxes work out that they are three
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn homes_learned_after_the_first_save_protect() {
    let t = tempfile::TempDir::new().unwrap();
    let boxes = three();
    let (mut c, _) = Client::init(&t.path().join("c"), "laptop").unwrap();
    let keys: Vec<[u8; 32]> = (1..=3u8).map(|i| [i; 32]).collect();
    for (i, k) in keys.iter().enumerate() {
        c.attach(box_place(k), "unknown", "unknown", &format!("box{i}"), boxes[i].clone());
    }
    c.set_worker_key([5; 32]).unwrap();
    let homes = |ids: [&str; 3]| -> BTreeMap<[u8; 32], String> { keys.iter().copied().zip(ids.iter().map(|s| s.to_string())).collect() };
    c.set_observed_homes(homes(["obs:aa", "obs:aa", "obs:bb"])).unwrap();
    c.put("a", b"one").unwrap();
    c.sync().unwrap();
    c.set_observed_homes(homes(["obs:aa", "obs:cc", "obs:bb"])).unwrap();
    c.put("b", b"two").unwrap();
    c.sync().unwrap();
    protected(&mut c, "the device");
    direct(&mut c, "video", &vec![7; 100_000]).unwrap();
}

// the worst day: every device and one house lost. A new device with the
// recovery key reads it all from the two homes left and does not call a new
// save protected until a third home is there
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn with_two_homes_left_everything_reads_and_a_third_protects_again() {
    let t = tempfile::TempDir::new().unwrap();
    let mut boxes = three();
    let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    attach(&mut laptop, &boxes);
    laptop.put("file", b"kept").unwrap();
    laptop.sync().unwrap();
    protected(&mut laptop, "the laptop");
    drop(laptop);
    let mut new = Client::recover(&t.path().join("new"), "new", &key).unwrap();
    attach(&mut new, &boxes[..2]);
    new.sync().unwrap();
    assert_eq!(new.get("file").unwrap(), b"kept");
    new.put("since", b"two homes").unwrap();
    new.sync().unwrap();
    let status = new.protection_status();
    assert!(!status.current_protected, "protected in two homes: {status:?}");
    assert_eq!(new.get("since").unwrap(), b"two homes");
    // a new house, with a new box
    boxes[2] = Arc::new(MemStore::retaining(256 << 20));
    new.attach(103, "eu", "home3", "box3", boxes[2].clone());
    new.sync().unwrap();
    new.sync().unwrap();
    protected(&mut new, "with a third home");
    assert_eq!(new.get("file").unwrap(), b"kept");
}

// a box names boxes by key, the homes as each device works them out
fn observed(c: &mut Client, boxes: &[Arc<MemStore>], homes: &[&str]) {
    let keys: Vec<[u8; 32]> = (1..=boxes.len() as u8).map(|i| [i; 32]).collect();
    if c.cat.boxes.len() < boxes.len() {
        for (i, k) in keys.iter().enumerate() {
            c.attach(box_place(k), "unknown", "unknown", &format!("box{i}"), boxes[i].clone());
        }
        c.set_worker_key([5; 32]).unwrap();
    }
    sees(c, homes);
}

fn sees(c: &mut Client, homes: &[&str]) {
    c.set_observed_homes((1..=homes.len() as u8).map(|i| [i; 32]).zip(homes.iter().map(|h| h.to_string())).collect()).unwrap();
}

fn numbered(b: &MemStore) -> u64 {
    serde_json::from_slice::<Assignment>(&b.get(ASSIGNMENT_NAME).unwrap()).unwrap().epoch
}

// Two devices that see different homes, or the same under other names, commit
// in turn: they settle on one assignment and sign no more of them, in one
// home's best effort and under protection
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn two_devices_that_see_different_homes_settle_on_one_assignment() {
    for (mine, theirs, protects) in [
        (["obs:aa", "obs:aa", "obs:aa", "obs:aa"], ["obs:aa", "obs:aa", "obs:bb", "obs:bb"], false),
        (["obs:aa", "obs:bb", "obs:cc", "obs:dd"], ["obs:a2", "obs:b2", "obs:c2", "obs:d2"], true),
        (["obs:aa", "obs:bb", "obs:cc", "obs:cc"], ["obs:aa", "obs:bb", "obs:cc", "obs:dd"], true),
    ] {
        let t = tempfile::TempDir::new().unwrap();
        let boxes: Vec<_> = (0..4).map(|_| Arc::new(MemStore::retaining(256 << 20))).collect();
        let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        observed(&mut laptop, &boxes, &mine);
        laptop.put("before", b"one").unwrap();
        laptop.sync().unwrap();
        let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
        observed(&mut phone, &boxes, &theirs);
        phone.sync().unwrap();
        let mut turn = |i: usize| {
            for (c, who) in [(&mut phone, "phone"), (&mut laptop, "laptop")] {
                c.sync().unwrap();
                c.put(&format!("{who}{i}"), who.as_bytes()).unwrap();
                c.sync().unwrap();
                let s = c.commit_recovery().unwrap_or_else(|e| panic!("{who} {i}, {theirs:?}: {e}"));
                assert_eq!(s.current_protected, protects, "{who} {i}: {s:?}");
            }
        };
        (0..2).for_each(&mut turn);
        let settled = numbered(&boxes[0]);
        (2..5).for_each(&mut turn);
        assert_eq!(numbered(&boxes[0]), settled, "{mine:?} and {theirs:?}: signed over each other");
    }
}

// A removed device's assignment on a box that plays along: neither its number
// nor its homes stop the others
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn what_a_removed_device_numbers_or_binds_stops_nobody() {
    for (epoch, above) in [(u64::MAX, None), (40, Some(41))] {
        let t = tempfile::TempDir::new().unwrap();
        let boxes = three();
        let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &boxes);
        laptop.put("before", b"one").unwrap();
        laptop.sync().unwrap();
        protected(&mut laptop, "the laptop");
        let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
        attach(&mut phone, &boxes);
        phone.sync().unwrap();
        // as it was, with boxes of its own making
        let made: Vec<Binding> = (0..3).map(|i| Binding { authority: [i + 1; 32], place: 100 + u64::from(i), home: 7, region: 1 }).collect();
        let forged = Assignment::issue(epoch, laptop.account(), made, laptop.device_key().as_ref()).unwrap();
        phone.revoke("laptop").unwrap();
        boxes[0].put(ASSIGNMENT_NAME, &serde_json::to_vec(&forged).unwrap()).unwrap();
        phone.put("after", b"two").unwrap();
        phone.sync().unwrap();
        protected(&mut phone, "the phone");
        let now = numbered(&boxes[1]);
        assert!(above.map_or(now < 40, |n| now == n), "numbered {now} after {epoch}");
    }
}

// A self-check that stays failed runs again with other boxes or homes, not at
// every commit: it reads the library
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_check_that_failed_runs_again_for_other_homes_and_not_for_the_same() {
    let t = tempfile::TempDir::new().unwrap();
    let boxes: Vec<_> = (0..4).map(|_| Arc::new(MemStore::retaining(256 << 20))).collect();
    let (mut c, _) = Client::init(&t.path().join("c"), "laptop").unwrap();
    observed(&mut c, &boxes, &["obs:aa", "obs:bb", "obs:cc", "obs:dd"]);
    c.put("a", b"one").unwrap();
    c.sync().unwrap();
    protected(&mut c, "the device");
    let record = t.path().join("c/recovery-synthetic-verification");
    // failed just now, so no period makes it due
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    std::fs::write(&record, format!(r#"{{"checked_at":{now},"checked_versions":0,"cursor":0,"success":false,"last_success":0,"skipped":false}}"#)).unwrap();
    let ran = || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&record).unwrap()).unwrap()["success"] == true;
    c.put("b", b"two").unwrap();
    c.sync().unwrap();
    protected(&mut c, "the device");
    assert!(!ran(), "the same boxes: it would fail again");
    sees(&mut c, &["obs:aa", "obs:bb", "obs:cc", "obs:cc"]);
    c.put("d", b"three").unwrap();
    c.sync().unwrap();
    protected(&mut c, "the device");
    assert!(ran(), "other homes");
}

// A box that was away when a device's word of what it covers was replaced
// loses the old one when it is back
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_box_that_was_away_keeps_no_old_marks() {
    let t = tempfile::TempDir::new().unwrap();
    let boxes: Vec<_> = (0..4).map(|_| Arc::new(MemStore::retaining(256 << 20))).collect();
    let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    attach(&mut laptop, &boxes);
    laptop.put("before", b"one").unwrap();
    laptop.sync().unwrap();
    let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
    attach(&mut phone, &boxes);
    phone.sync().unwrap();
    for i in 0..3 {
        boxes[3].offline.store(i == 1, std::sync::atomic::Ordering::SeqCst);
        phone.put(&format!("phone{i}"), b"two").unwrap();
        phone.sync().unwrap();
    }
    phone.sync().unwrap();
    let of = format!("index/covered.{:016x}.", phone.cat.device);
    let kept = boxes[3].list("index/").unwrap().into_iter().filter(|n| n.starts_with(&of)).count();
    assert!(kept <= 1, "{kept} marks");
}
