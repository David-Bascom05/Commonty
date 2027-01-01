//! Home-loss protection turned on (src/protection.rs) for boxes that stored
//! without it: what they hold is taken into retention where it lies, the
//! account becomes protected, every file from before still opens, and what
//! waited to be sent is sent
#![cfg(all(unix, feature = "home-loss-protection"))]
use commonty_storage::boxes::{atomic_write, DirStore, MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::retention_rpc::{serve_listener, Disk};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len).map(|_| { s ^= s << 13; s ^= s >> 7; s ^= s << 17; s as u8 }).collect()
}

fn attach(c: &mut Client, i: usize, s: Arc<dyn PieceStore>) {
    c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), s);
}

// the retention service over the box's folder, as the box runs it
fn served(root: &Path, at: &Path) -> Arc<DirStore> {
    let authority = Arc::new(DirStore::create_local(root).unwrap());
    let socket = at.join("sock");
    let listener = UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || serve_listener(listener, vec![Some(Arc::new(Disk::new(authority, 0)))]).unwrap());
    let state = at.join("state");
    std::fs::create_dir_all(&state).unwrap();
    Arc::new(DirStore::remote(&state, &socket, 0))
}

#[test]
fn boxes_with_data_from_before_become_protected() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    // before: boxes that keep no retention
    let plain: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in plain.iter().enumerate() {
        attach(&mut c, i, b.clone());
    }
    for i in 0..8 {
        c.put(&format!("f{i}"), &data(20_000, i)).unwrap();
        c.sync().unwrap();
    }
    c.put("f0", b"replaced").unwrap();
    c.delete("f1").unwrap();
    c.sync().unwrap();
    assert!(!c.protection_status().established && !c.account().protected());
    // a change made on the way that no box has yet
    c.put("f2", b"unsent").unwrap();
    c.put("unsent", &data(20_000, 50)).unwrap();
    // the same files on a disk, as the release without it left them
    let mut boxes = Vec::new();
    for (i, b) in plain.iter().enumerate() {
        let root = dir.path().join(format!("box{i}"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("commonty-box"), b"commonty storage box\n").unwrap();
        for name in b.list("").unwrap() {
            assert!(!name.contains("recovery/"), "{name}");
            atomic_write(&root, &name, &b.get(&name).unwrap(), None).unwrap();
        }
        let at = dir.path().join(format!("at{i}"));
        std::fs::create_dir_all(&at).unwrap();
        boxes.push(served(&root, &at));
    }
    // turned on
    for (i, b) in boxes.iter().enumerate() {
        assert!(b.retention_capability().unwrap());
        attach(&mut c, i, b.clone());
    }
    c.clock = Some(1_100_000);
    c.put("after", &data(20_000, 99)).unwrap();
    c.sync().unwrap();
    let status = c.commit_recovery().unwrap();
    assert!(status.established && status.current_protected, "{status:?}");
    assert!(c.account().protected());
    for b in &boxes {
        assert!(b.list("recovery/commits/").unwrap().iter().chain(&b.list("").unwrap()).any(|n| n.contains("recovery/commits/")));
    }
    // what is deleted from now on is kept: the box still has its bytes
    let pieces: Vec<Vec<String>> = boxes.iter().map(|b| b.list("pieces/").unwrap()).collect();
    for (b, names) in boxes.iter().zip(&pieces) {
        for n in names {
            b.delete(n).unwrap();
            assert!(!b.retained_versions_for_name(n).unwrap().is_empty(), "{n}");
        }
    }
    assert_eq!(c.get("f0").unwrap(), b"replaced");
    assert_eq!(c.get("f2").unwrap(), b"unsent");
    assert_eq!(c.get("unsent").unwrap(), data(20_000, 50));
    for i in 3..8 {
        assert_eq!(c.get(&format!("f{i}")).unwrap(), data(20_000, i));
    }
    assert_eq!(c.get("after").unwrap(), data(20_000, 99));
}
