//! Turned on, back to a release without it, and on again, over the same disks
//! and the same device's folder (src/protection.rs). Two builds do it, one
//! after the other, so each step is a test of its own that a script runs:
//! .github/storage/going_back.sh. Files open at every step, saves go on, what
//! waited to be sent is sent, and nothing held is destroyed by going back.
#![cfg(target_os = "linux")]
#[path = "support/house.rs"]
mod house;
use commonty_storage::Client;
use house::{attach, House};
use std::path::{Path, PathBuf};

const START: u64 = 1_800_000_000;

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len).map(|_| { s ^= s << 13; s ^= s >> 7; s ^= s << 17; s as u8 }).collect()
}

fn at() -> PathBuf {
    std::env::var_os("GOING_BACK").expect("run by .github/storage/going_back.sh").into()
}

fn boxes(t: &Path) -> Vec<House> {
    house::boxes(t, &["one", "two", "three"])
}

fn open(t: &Path, boxes: &[House], step: u64) -> Client {
    let mut c = Client::open(&t.join("laptop")).unwrap();
    c.clock = Some(START + step * 7200);
    attach(&mut c, boxes);
    c
}

#[cfg(not(feature = "home-loss-protection"))]
fn bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir).map_or(0, |d| d.map(|e| {
        let p = e.unwrap().path();
        if p.is_dir() { bytes(&p) } else { p.metadata().unwrap().len() }
    }).sum())
}

#[cfg(feature = "home-loss-protection")]
#[test]
#[ignore = "step 1 of .github/storage/going_back.sh"]
fn step_1_with_the_protection() {
    let (t, boxes) = (at(), boxes(&at()));
    let (mut c, key) = Client::init(&t.join("laptop"), "laptop").unwrap();
    std::fs::write(t.join("key"), key).unwrap();
    c.clock = Some(START);
    attach(&mut c, &boxes);
    for i in 0..8 { c.put(&format!("f{i}"), &data(40_000, i)).unwrap(); }
    c.sync().unwrap();
    c.put("f0", b"replaced").unwrap();
    c.delete("f1").unwrap();
    c.sync().unwrap();
    assert!(c.commit_recovery().unwrap().current_protected);
    assert!(c.account().protected());
    drop(c);
    // saved with no box in reach: still to be sent
    let mut c = open(&t, &[], 0);
    c.put("waiting", &data(40_000, 20)).unwrap();
}

#[cfg(not(feature = "home-loss-protection"))]
#[test]
#[ignore = "step 2 of .github/storage/going_back.sh"]
fn step_2_without_it() {
    let (t, boxes) = (at(), boxes(&at()));
    let held: u64 = (0..3).map(|i| bytes(&t.join(format!("box{i}/.retained-v1")))).sum();
    let mut c = open(&t, &boxes, 1);
    assert_eq!(c.get("f0").unwrap(), b"replaced");
    assert_eq!(c.get("waiting").unwrap(), data(40_000, 20));
    c.put("f2", b"replaced without it").unwrap();
    c.delete("f3").unwrap();
    c.put("new", &data(40_000, 30)).unwrap();
    let r = c.sync().unwrap();
    assert_eq!(r.flush, None);
    assert_eq!(c.waiting_uploads(), 0);
    assert!(c.account().protected(), "the account keeps its mark");
    let said = c.status().warnings;
    assert!(!said.iter().any(|s| s.contains("RECOVERY") || s.contains("VERIFICATION")), "{said:?}");
    // a new device from the key alone
    let key = std::fs::read_to_string(t.join("key")).unwrap();
    let mut phone = Client::recover(&t.join("phone"), "phone", &key).unwrap();
    phone.clock = c.clock;
    attach(&mut phone, &boxes);
    phone.sync().unwrap();
    for (n, want) in [("f0", b"replaced".to_vec()), ("f2", b"replaced without it".to_vec()), ("f4", data(40_000, 4)), ("waiting", data(40_000, 20)), ("new", data(40_000, 30))] {
        assert_eq!(phone.get(n).unwrap(), want, "{n}");
    }
    assert!(phone.get("f3").is_err());
    // what was held is left alone: a release that does not know it does not
    // destroy it either
    let after: u64 = (0..3).map(|i| bytes(&t.join(format!("box{i}/.retained-v1")))).sum();
    assert!(after >= held, "{after} of {held} bytes held");
}

#[cfg(feature = "home-loss-protection")]
#[test]
#[ignore = "step 3 of .github/storage/going_back.sh"]
fn step_3_with_it_again() {
    let (t, boxes) = (at(), boxes(&at()));
    let mut c = open(&t, &boxes, 2);
    for (n, want) in [("f0", b"replaced".to_vec()), ("f2", b"replaced without it".to_vec()), ("f4", data(40_000, 4)), ("waiting", data(40_000, 20)), ("new", data(40_000, 30))] {
        assert_eq!(c.get(n).unwrap(), want, "{n}");
    }
    c.put("again", &data(40_000, 40)).unwrap();
    let r = c.sync().unwrap();
    assert_eq!(r.flush, None);
    let s = c.commit_recovery().unwrap();
    assert!(s.established && s.current_protected, "{s:?}");
    // all that the commits from before name is still there, the files the
    // release without it replaced and deleted too
    for _ in 0..20 {
        let v = c.verify_recovery_ciphertext().unwrap();
        if v.success { break; }
        assert!(v.pending, "{v:?}");
    }
    let key = commonty_storage::keys::Keys::from_recovery(&std::fs::read_to_string(t.join("key")).unwrap()).unwrap();
    for lost in 0..3 {
        let disks: Vec<_> = (0..3).filter(|i| *i != lost).map(|i| t.join(format!("box{i}"))).collect();
        let out = t.join(format!("out{lost}"));
        commonty_storage::recovery::export(&disks, &key, &out).unwrap();
        let mut found = std::collections::BTreeSet::new();
        for version in std::fs::read_dir(&out).unwrap() {
            for f in std::fs::read_dir(version.unwrap().path()).unwrap() { found.insert(std::fs::read(f.unwrap().path()).unwrap()); }
        }
        for (what, want) in [("before", data(40_000, 4)), ("deleted without it", data(40_000, 3)), ("replaced without it", data(40_000, 2)), ("saved without it", data(40_000, 30)), ("waiting", data(40_000, 20)), ("after", data(40_000, 40))] {
            assert!(found.contains(&want), "{what}, without home {lost}");
        }
    }
}
