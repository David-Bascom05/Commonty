// What a device keeps of the boxes' files to read with none of them
// (docs/design/storage.md, Kept on this device). Each test is the code side of
// a threat in that section's table
use commonty_storage::boxes::MemStore;
use commonty_storage::client::{forget_here, Client};
use commonty_storage::keys::Keys;
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

struct World {
    _first: TempDir,
    dir: TempDir,
    keys: Keys,
    boxes: Vec<Arc<MemStore>>,
}

const FILES: &[(&str, usize)] = &[("a/one", 300_000), ("a/two", 5_000_000), ("b", 300_000), ("c", 300_000), ("d", 300_000)];

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{}", i % 3), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

// a second device of the owner of `FILES`: it has the list, and no file
fn world() -> (World, Client) {
    let first = TempDir::new().unwrap();
    let (mut c, rk) = Client::init(&first.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    for (i, (n, len)) in FILES.iter().enumerate() {
        c.put(n, &data(*len, i as u64 + 1)).unwrap();
        c.flush().unwrap();
    }
    c.sync().unwrap();
    let dir = TempDir::new().unwrap();
    let w = World { _first: first, dir, keys: Keys::from_recovery(&rk).unwrap(), boxes };
    let mut r = Client::create(&w.dir.path().join("dev"), "phone", Keys::from_master(*w.keys.master())).unwrap();
    r.clock = Some(1_000_100);
    attach(&mut r, &w.boxes);
    r.sync().unwrap();
    (w, r)
}

fn offline(w: &World, on: bool) {
    for b in &w.boxes {
        b.offline.store(on, Ordering::SeqCst);
    }
}

fn bytes(n: &str) -> Vec<u8> {
    let i = FILES.iter().position(|(f, _)| *f == n).unwrap();
    data(FILES[i].1, i as u64 + 1)
}

fn bring(c: &Client, names: &[&str]) -> HashSet<[u8; 32]> {
    let ids = names.iter().flat_map(|n| c.pieces_of(n).unwrap()).map(|p| p.id).collect();
    for n in names {
        for r in c.not_here(n).unwrap() {
            c.bring_here(&r).unwrap();
        }
        assert!(c.not_here(n).unwrap().is_empty() && c.is_here(n), "{n}");
    }
    ids
}

fn chunks(dir: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir.join("dev/here")).map(|d| d.map(|e| e.unwrap().path()).collect()).unwrap_or_default()
}

// Whole, in part, and by a plan, also after the app was started again
#[test]
fn what_is_kept_is_read_with_no_box() {
    let (w, c) = world();
    let kept = bring(&c, &["a/one", "a/two"]);
    c.keep_only(kept.clone());
    offline(&w, true);
    let check = |c: &Client| {
        for n in ["a/one", "a/two"] {
            assert!(c.get(n).unwrap() == bytes(n), "{n}");
            assert!(c.plan(n).unwrap().range(1000, 5000).unwrap() == bytes(n)[1000..6000], "{n} by its plan");
        }
        assert!(c.get("b").is_err(), "never here");
        assert!(c.read_copy().get("a/two").unwrap() == bytes("a/two"));
    };
    check(&c);
    drop(c);
    let c = Client::open(&w.dir.path().join("dev")).unwrap();
    check(&c);
}

// Nothing a person keeps goes for what was read since, however little may
// stay, nor before it is said what is kept
#[test]
fn what_is_kept_never_makes_room() {
    let (w, c) = world();
    let kept = bring(&c, &["a/one"]);
    c.lately_most(0);
    assert!(c.is_here("a/one"), "not said yet what is kept");
    c.keep_only(kept);
    c.lately_most(2_000_000);
    for n in ["b", "c", "d"] {
        assert!(c.get_opened(n).unwrap() == bytes(n));
    }
    let (here, lately) = c.here_bytes();
    assert!(here >= 300_000 && lately >= 900_000, "{here} kept, {lately} lately");
    c.let_go_lately(u64::MAX);
    assert_eq!(c.here_bytes(), (here, 0));
    c.lately_most(0);
    offline(&w, true);
    assert!(c.get("a/one").unwrap() == bytes("a/one"));
    assert!(c.get("b").is_err());
}

// What was opened stays within its limit, the least recently read goes first,
// and one large file does not push out the others
#[test]
fn what_was_opened_lately_stays_within_the_limit() {
    let (w, c) = world();
    c.keep_only(HashSet::new());
    c.lately_most(1_300_000);
    for n in ["a/one", "b", "c"] {
        c.get_opened(n).unwrap();
    }
    // read again: now the last to go
    c.get_opened("a/one").unwrap();
    c.get_opened("a/two").unwrap();
    assert!(!c.is_here("a/two"), "a large one");
    c.get("d").unwrap();
    assert!(!c.is_here("d"), "read by the app for itself");
    c.lately_most(700_000);
    assert!(c.here_bytes().1 <= 700_000);
    offline(&w, true);
    assert!(c.get("a/one").is_ok() && c.get("c").is_ok() && c.get("b").is_err());
}

// What is let go of is only opened lately from then on
#[test]
fn let_go_it_goes_with_the_rest() {
    let (_w, c) = world();
    let kept = bring(&c, &["a/two"]);
    c.keep_only(kept);
    c.lately_most(0);
    assert!(c.is_here("a/two"));
    c.keep_only(HashSet::new());
    assert!(!c.is_here("a/two"));
    assert_eq!(c.here_bytes(), (0, 0));
}

// A copy spoiled on the disk is never shown, and is asked for again
#[test]
fn a_spoiled_copy_is_refused() {
    let (w, c) = world();
    let kept = bring(&c, &["b"]);
    c.keep_only(kept);
    for f in chunks(w.dir.path()) {
        let mut b = std::fs::read(&f).unwrap();
        let at = b.len() / 2;
        b[at] ^= 1;
        std::fs::write(&f, b).unwrap();
    }
    offline(&w, true);
    assert!(c.get("b").is_err());
    offline(&w, false);
    assert!(c.get("b").unwrap() == bytes("b"));
    assert!(!c.not_here("b").unwrap().is_empty(), "to be brought again");
    bring(&c, &["b"]);
    // cut short by a power cut, found at the next start
    drop(c);
    for f in chunks(w.dir.path()) {
        std::fs::File::options().write(true).open(f).unwrap().set_len(10).unwrap();
    }
    let c = Client::open(&w.dir.path().join("dev")).unwrap();
    assert!(!c.is_here("b") && !c.not_here("b").unwrap().is_empty());
}

// Nothing of a file is on the disk in the clear, and a locked copy opens nothing
#[test]
fn it_is_sealed_on_the_disk() {
    let (w, c) = world();
    let mut copy = c.read_copy();
    let locked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    copy.revoked = Some(locked.clone());
    bring(&c, &["b"]);
    let part = &bytes("b")[1000..1032];
    for f in chunks(w.dir.path()) {
        assert!(!std::fs::read(&f).unwrap().windows(32).any(|x| x == part));
    }
    assert!(copy.get("b").is_ok());
    locked.store(true, Ordering::SeqCst);
    offline(&w, true);
    assert!(copy.get("b").is_err());
}

// A removed device has none of it
#[test]
fn forgotten_nothing_stays() {
    let (w, c) = world();
    bring(&c, &["b"]);
    drop(c);
    forget_here(&w.dir.path().join("dev")).unwrap();
    assert!(chunks(w.dir.path()).is_empty());
    forget_here(&w.dir.path().join("dev")).unwrap();
}

// Read after the lock: only a file that is all here, and that one alone
#[test]
fn a_file_that_is_here_is_read_after_the_lock() {
    let (w, c) = world();
    let copy = c.read_copy();
    assert!(copy.here_file("a/two").unwrap().is_none(), "not here yet");
    bring(&c, &["a/two"]);
    let f = copy.here_file("a/two").unwrap().unwrap();
    offline(&w, true);
    drop((copy, c));
    assert_eq!(f.len(), 5_000_000);
    let (mut out, mut buf) = (Vec::new(), vec![0; 70_000]);
    loop {
        match f.read_at(out.len() as u64, &mut buf).unwrap() {
            0 => break,
            n => out.extend_from_slice(&buf[..n]),
        }
    }
    assert!(out == bytes("a/two"));
    // changed on the disk, or gone with the device's removal: an error
    for p in chunks(w.dir.path()) {
        let mut b = std::fs::read(&p).unwrap();
        b[100] ^= 1;
        std::fs::write(&p, b).unwrap();
    }
    assert!(f.read_at(0, &mut buf).is_err());
    forget_here(&w.dir.path().join("dev")).unwrap();
    assert!(f.read_at(0, &mut buf).is_err());
}
