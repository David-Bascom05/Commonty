//! Whether a sync was whole (`SyncReport::whole`): every box of the account
//! gave its list, and every other device's catalog there was read
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use std::sync::Arc;
use tempfile::TempDir;

fn attach(c: &mut Client, i: u64, b: &Arc<MemStore>) {
    c.attach(i, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), b.clone());
}

fn two(tmp: &TempDir, b: &Arc<MemStore>) -> (Client, Client) {
    let (mut a, _) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
    attach(&mut a, 1, b);
    a.sync().unwrap();
    let there = tmp.path().join("phone");
    let place = BoxRec { place: 1, path: "mem:1".into(), region: "r1".into(), home: "h1".into(), name: "b1".into() };
    let code = request_join(&there, "phone", b.clone(), &place).unwrap();
    a.approve(&code).unwrap();
    let (mut p, _) = finish_join(&there, b.clone()).unwrap();
    attach(&mut p, 1, b);
    p.sync().unwrap();
    assert!(a.sync().unwrap().whole);
    (a, p)
}

#[test]
fn a_box_known_but_not_reached_makes_a_sync_not_whole() {
    let tmp = TempDir::new().unwrap();
    let (first, other) = (Arc::new(MemStore::new(1 << 30)), Arc::new(MemStore::new(1 << 30)));
    let (mut a, mut p) = two(&tmp, &first);
    // one the other device added: this one learns of it in the very sync
    attach(&mut p, 2, &other);
    p.sync().unwrap();
    assert!(!a.sync().unwrap().whole, "learned in this sync, and not asked");
    assert!(!a.sync().unwrap().whole, "known, and no way to it");
    attach(&mut a, 2, &other);
    assert!(a.sync().unwrap().whole);
    // taken off the account it counts no more, reached or not
    drop(a);
    let mut a = Client::open(&tmp.path().join("laptop")).unwrap();
    attach(&mut a, 1, &first);
    assert!(!a.sync().unwrap().whole);
    a.set_drained([(2, 0)].into()).unwrap();
    assert!(a.sync().unwrap().whole);
}

#[test]
fn a_device_s_catalog_that_does_not_open_makes_a_sync_not_whole() {
    let tmp = TempDir::new().unwrap();
    let b = Arc::new(MemStore::new(1 << 30));
    let (mut a, mut p) = two(&tmp, &b);
    p.put("beans.txt", b"beans").unwrap();
    p.sync().unwrap();
    let theirs = format!("index/{:016x}", p.cat.device);
    let good = b.get(&theirs).unwrap();
    b.put(&theirs, b"something else").unwrap();
    // a name of no device of the account is nobody's word
    b.put("index/00000000000000ff", b"made up").unwrap();
    assert!(!a.sync().unwrap().whole);
    b.put(&theirs, &good).unwrap();
    assert!(a.sync().unwrap().whole);
    assert_eq!(a.get("beans.txt").unwrap(), b"beans");
}

/// What a sync says it took in: as far as the boxes that answered tell
#[test]
fn a_sync_tells_what_it_took_in() {
    let tmp = TempDir::new().unwrap();
    let (first, other) = (Arc::new(MemStore::new(1 << 30)), Arc::new(MemStore::new(1 << 30)));
    let (mut a, mut p) = two(&tmp, &first);
    attach(&mut p, 2, &other);
    p.put("beans.txt", b"beans").unwrap();
    p.sync().unwrap();
    // one of two boxes: what it says was read
    let r = a.sync().unwrap();
    assert!(r.took_in());
    assert_eq!((r.boxes, r.listed, r.unread), (2, 1, 0));
    attach(&mut a, 2, &other);
    // a catalog one box does not give readable, and the other does
    let theirs = format!("index/{:016x}", p.cat.device);
    p.put("peas.txt", b"peas").unwrap();
    p.sync().unwrap();
    first.put(&theirs, b"something else").unwrap();
    first.put("index/00000000000000ff", b"made up").unwrap();
    let r = a.sync().unwrap();
    assert!(r.took_in());
    assert_eq!(a.get("peas.txt").unwrap(), b"peas");
    // and none does
    p.put("corn.txt", b"corn").unwrap();
    p.sync().unwrap();
    first.put(&theirs, b"something else").unwrap();
    other.put(&theirs, b"something else").unwrap();
    let r = a.sync().unwrap();
    assert!(!r.took_in());
    assert_eq!((r.listed, r.unread), (2, 1));
    // no box gives a list
    first.offline.store(true, std::sync::atomic::Ordering::SeqCst);
    other.offline.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(!a.sync().unwrap().took_in());
}
