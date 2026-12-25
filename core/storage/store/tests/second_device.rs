//! Protection on a box's real retention authority: a second device's saves,
//! and homes learned after the first save. Both fail on the code they were
//! written against (2026-12-23): the box refuses the device's home assignment
#![cfg(target_os = "linux")]
use commonty_storage::boxes::MemStore;
use commonty_storage::keys::Keys;
use commonty_storage::locate::box_place;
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
