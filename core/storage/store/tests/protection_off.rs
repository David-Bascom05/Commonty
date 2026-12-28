//! A build without home-loss protection (src/protection.rs) stores as release
//! 0.46 did: nothing is kept beside the files, nothing is committed, marked or
//! waited for. Whoever makes a commit, a certificate or the account's mark in
//! such a build fails here
#![cfg(not(feature = "home-loss-protection"))]
use commonty_storage::boxes::{DirStore, Faults, MemStore, PieceStore};
use commonty_storage::client::{Client, Protection};
use commonty_storage::keys::Keys;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use tempfile::TempDir;

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len).map(|_| { s ^= s << 13; s ^= s >> 7; s ^= s << 17; s as u8 }).collect()
}

// every file on the disk, from the store's folder
fn files(root: &Path) -> BTreeSet<String> {
    fn walk(root: &Path, at: &Path, out: &mut BTreeSet<String>) {
        for e in std::fs::read_dir(at).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() { walk(root, &p, out) } else { out.insert(p.strip_prefix(root).unwrap().display().to_string()); }
        }
    }
    let mut out = BTreeSet::new();
    walk(root, root, &mut out);
    out
}

// nothing kept: the account's chain is remembered against an older one
// (retention.rs, check_account_put), and no file's bytes
fn kept(root: &Path) -> Vec<String> {
    files(root).into_iter().filter(|n| n.starts_with(".retained-v1/") && !n.starts_with(".retained-v1/accounts/")).collect()
}

struct World {
    dir: TempDir,
    root: Keys,
    boxes: Vec<Arc<DirStore>>,
    c: Client,
}

fn attach(c: &mut Client, boxes: &[Arc<DirStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

fn world() -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, key) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<_> = (0..3).map(|i| Arc::new(DirStore::create(&dir.path().join(format!("box{i}"))).unwrap())).collect();
    attach(&mut c, &boxes);
    World { dir, root: Keys::from_recovery(&key).unwrap(), boxes, c }
}

impl World {
    fn nothing_was_made(&self) {
        for b in &self.boxes {
            assert_eq!(kept(b.root()), Vec::<String>::new());
            let all = b.list("").unwrap();
            assert!(!all.iter().any(|n| n.contains("recovery/")), "a commit, a certificate or their parts: {all:?}");
        }
        assert!(!self.c.account().protected(), "the account is marked for good");
        assert!(matches!(self.c.protection_state(), Ok(Protection::BestEffort)));
        let made: Vec<_> = files(&self.dir.path().join("dev")).into_iter().filter(|n| n.starts_with("recovery-") && n != "recovery-pending").collect();
        assert!(made.is_empty(), "{made:?}");
    }
}

#[test]
fn a_box_keeps_the_files_and_nothing_beside_them() {
    let dir = TempDir::new().unwrap();
    let s = DirStore::create(dir.path()).unwrap();
    s.put("a/one", b"1").unwrap();
    s.put("a/two", b"2").unwrap();
    s.put("a/two", b"replaced").unwrap();
    s.put("a/two", b"replaced").unwrap();
    s.delete("a/one").unwrap();
    s.delete("a/one").unwrap();
    let left: Vec<_> = files(dir.path()).into_iter().filter(|n| n != "commonty-box").collect();
    assert_eq!(left, ["a/two"]);
    assert_eq!(s.get("a/two").unwrap(), b"replaced");
    assert!(!s.retention_capability().unwrap() && !s.retention_protected("").unwrap());
    // and takes none of the protection's own records, however they are asked
    let owner = format!("o/{}/", "ab".repeat(32));
    for space in ["", owner.as_str(), "s/x/files/y/"] {
        let (commit, cert) = (format!("{space}recovery/commits/{}", "0".repeat(64)), format!("{space}recovery/certificates/{}", "0".repeat(64)));
        assert!(s.put(&commit, b"x").is_err() && s.put(&cert, b"x").is_err());
        assert!(s.commit_recovery(&commit, b"x", &[]).is_err());
        assert!(s.admit_recovery_certificate(&cert, b"{}").is_err());
        assert!(s.latch_protection(space).is_err());
    }
    assert_eq!(kept(dir.path()), Vec::<String>::new());
}

// Cut short at any step of its writing, a value is whole: the old or the new
#[test]
fn a_crash_at_any_step_of_a_write_leaves_one_whole_value() {
    let steps = {
        let dir = TempDir::new().unwrap();
        let f = Arc::new(Faults::default());
        let s = DirStore::create(dir.path()).unwrap().with_faults(f.clone());
        s.put("a/x", b"old").unwrap();
        let before = f.steps.load(SeqCst);
        s.put("a/x", b"the new one").unwrap();
        f.steps.load(SeqCst) - before
    };
    assert!(steps > 3, "{steps}");
    for at in 0..steps {
        let dir = TempDir::new().unwrap();
        DirStore::create(dir.path()).unwrap().put("a/x", b"old").unwrap();
        let f = Arc::new(Faults::default());
        let s = DirStore::open(dir.path()).unwrap().with_faults(f.clone());
        f.crash_after(at);
        assert!(s.put("a/x", b"the new one").is_err());
        drop(s);
        let s = DirStore::open(dir.path()).unwrap();
        let held = s.get("a/x").unwrap();
        assert!(held == b"old" || held == b"the new one", "step {at}: {held:?}");
        s.put("a/x", b"the new one").unwrap();
        assert_eq!(s.get("a/x").unwrap(), b"the new one");
    }
}

// Three homes: what would be protected is stored, and nothing says or waits
#[test]
fn an_account_in_three_homes_is_never_marked_and_waits_for_nothing() {
    let mut w = world();
    for i in 0..5 {
        w.c.put(&format!("f{i}"), &data(20_000, i)).unwrap();
        let r = w.c.sync().unwrap();
        assert!(r.flush.is_none(), "{:?}", r.flush);
        let f = w.c.flush().unwrap();
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
        assert!(!w.c.commit_recovery().unwrap().established);
    }
    w.c.put("f0", b"replaced").unwrap();
    w.c.delete("f1").unwrap();
    w.c.sync().unwrap();
    assert!(w.c.holds_safely(), "mail's other copy may go");
    // nor is a check called overdue that has nothing to read
    let said = w.c.status().warnings;
    assert!(!said.iter().any(|s| s.contains("VERIFICATION")), "{said:?}");
    w.nothing_was_made();
    // a new device has it all
    let t = TempDir::new().unwrap();
    let mut r = Client::create(&t.path().join("dev"), "reader", Keys::from_master(*w.root.master())).unwrap();
    r.clock = Some(1_000_000);
    attach(&mut r, &w.boxes);
    r.sync().unwrap();
    assert_eq!(r.get("f0").unwrap(), b"replaced");
    assert_eq!(r.get("f4").unwrap(), data(20_000, 4));
    w.nothing_was_made();
}

// Whether an account is protected could only be told with every box there: a
// new device with one away waited for it with every save
#[test]
fn a_new_device_stores_with_a_box_away() {
    let boxes: Vec<Arc<MemStore>> = (0..4).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    let on = |c: &mut Client| {
        for (i, b) in boxes.iter().enumerate() {
            c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
        }
    };
    let dir = TempDir::new().unwrap();
    let (mut first, key) = Client::init(&dir.path().join("first"), "laptop").unwrap();
    first.clock = Some(1_000_000);
    on(&mut first);
    first.put("a", &data(50_000, 1)).unwrap();
    first.sync().unwrap();
    boxes[3].offline.store(true, SeqCst);
    let mut new = Client::recover(&dir.path().join("new"), "phone", &key).unwrap();
    new.clock = Some(1_000_100);
    on(&mut new);
    let _ = new.sync();
    new.put("b", &data(50_000, 2)).unwrap();
    let _ = new.sync();
    assert_eq!(new.waiting_uploads(), 0, "still waiting for a box to say");
    assert!(!new.unsent() || new.cat.bundles.values().all(|b| b.stripe.is_some()));
    first.clock = Some(1_000_200);
    let _ = first.sync();
    assert_eq!(first.get("b").unwrap(), data(50_000, 2));
}

// The service that owns a box's files, asked as an app with the protection
// asks it: what would keep, promise or sign anything is refused, and writes
// nothing; files go in and out as ever, up to the last byte of the disk
#[cfg(unix)]
#[test]
fn the_files_service_takes_none_of_the_protections_requests() {
    use commonty_storage::retention_rpc::{serve_listener, Disk};
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("box");
    let owned = Arc::new(DirStore::create_local(&root).unwrap());
    let socket = dir.path().join("sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    // a reserve is a promise to the protection: none is held back
    let disk = Arc::new(Disk::new(owned, u64::MAX));
    std::thread::spawn(move || serve_listener(listener, vec![Some(disk)]).unwrap());
    let s = DirStore::remote(&dir.path().join("state"), &socket, 0);
    let owner = format!("o/{}/", "ab".repeat(32));
    s.put(&format!("{owner}pieces/ab/x"), b"1").unwrap();
    assert!(s.free().unwrap() > 0);
    assert!(!s.retention_capability().unwrap() && !s.retention_protected(&owner).unwrap());
    let commit = format!("{owner}recovery/commits/{}", "0".repeat(64));
    let refused = [
        ("commit", s.commit_recovery(&commit, b"x", &[]).is_err()),
        ("certificate", s.admit_recovery_certificate(&format!("{owner}recovery/certificates/{}", "0".repeat(64)), b"{}").is_err()),
        ("latch", s.latch_protection(&owner).is_err()),
        ("latch's receipt", s.protection_receipt(&owner).is_err()),
        ("receipt", s.recovery_receipt(&commit, 1).is_err()),
        ("proof of expiry", s.retirement_proof(&commit).is_err()),
        ("reservation", s.reserve_capacity(&owner, 1 << 20).is_err()),
        ("identity", s.authority_key().is_err()),
        ("shared challenge", s.shared_challenge("s/a/files/b/").is_err()),
        ("shared authorization", s.authorize_shared("s/a/files/b/", [0; 32], b"{}").is_err()),
    ];
    assert_eq!(refused.iter().filter(|(_, r)| !r).collect::<Vec<_>>(), Vec::<&(&str, bool)>::new());
    s.delete(&format!("{owner}pieces/ab/x")).unwrap();
    s.delete(&format!("{owner}pieces/ab/x")).unwrap();
    assert_eq!(files(&root).into_iter().filter(|n| n != "commonty-box").collect::<Vec<_>>(), Vec::<String>::new());
}

// A program strangers talk to (members' sites) is given the store's socket to
// read by: a fault in it must not change or take away anybody's files
#[cfg(target_os = "linux")]
#[test]
fn an_account_that_may_only_read_changes_nothing() {
    use commonty_storage::retention_rpc::{serve_listener_to, Accounts, Disk};
    use std::os::unix::fs::MetadataExt;
    let me = std::fs::metadata("/proc/self").unwrap().uid();
    let dir = TempDir::new().unwrap();
    let store = Arc::new(DirStore::create_local(&dir.path().join("box")).unwrap());
    let name = format!("o/{}/pieces/ab/x", "ab".repeat(32));
    store.put(&name, b"hers").unwrap();
    let ask = |socket: &str, readers: Vec<u32>| {
        let socket = dir.path().join(socket);
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let disk = Arc::new(Disk::new(store.clone(), 0));
        std::thread::spawn(move || serve_listener_to(listener, vec![Some(disk)], Accounts { readers, public: vec![] }).unwrap());
        DirStore::remote(&dir.path().join("state"), &socket, 0)
    };
    let reader = ask("reader", vec![me]);
    assert_eq!(reader.get(&name).unwrap(), b"hers");
    assert_eq!(reader.get_range(&name, 1, 2).unwrap(), b"er");
    assert_eq!(reader.list("o/").unwrap(), std::slice::from_ref(&name));
    assert_eq!(reader.delete(&name).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(reader.put(&name, b"another's").unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(store.get(&name).unwrap(), b"hers");
    // everybody else's as before
    ask("other", vec![me + 1]).put(&name, b"hers, later").unwrap();
    assert_eq!(store.get(&name).unwrap(), b"hers, later");
}
