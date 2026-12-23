// A device set up again: what its earlier storage never sent is in the new one.
use commonty_storage::boxes::{Faults, MemStore, PieceStore};
use commonty_storage::client::{Client, ALL_SENT};
use commonty_storage::keys::Keys;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tempfile::TempDir;

// more than is held at once
const BIG: u32 = 20 << 20;

struct World {
    dir: TempDir,
    store: Arc<MemStore>,
    recovery: String,
}

impl World {
    fn client(&self, name: &str) -> Client {
        let mut c = Client::create(&self.dir.path().join(name), name, Keys::from_recovery(&self.recovery).unwrap()).unwrap();
        self.reach(&mut c);
        c
    }
    fn reach(&self, c: &mut Client) {
        c.attach(1, "r", "h", "b", self.store.clone());
        c.sync().unwrap();
    }
    fn copy(&self, from: &str, to: &str) -> Client {
        fn tree(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for e in std::fs::read_dir(from).unwrap().flatten() {
                if e.path().is_dir() { tree(&e.path(), &to.join(e.file_name())) } else { std::fs::copy(e.path(), to.join(e.file_name())).unwrap(); }
            }
        }
        tree(&self.dir.path().join(from), &self.dir.path().join(to));
        Client::open(&self.dir.path().join(to)).unwrap()
    }
}

// the old storage, with saves nobody has, and another device's meanwhile
fn world(big: u32) -> (World, Client) {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(MemStore::new(1 << 40));
    let (mut old, recovery) = Client::init(&dir.path().join("old"), "phone").unwrap();
    let w = World { dir, store, recovery };
    w.reach(&mut old);
    for (n, b) in [("sent", "one"), ("changed", "one"), ("changed by both", "one"), ("deleted", "one"), ("deleted, changed there", "one")] {
        old.put(n, b.as_bytes()).unwrap();
    }
    old.sync().unwrap();
    let mut other = w.client("other");
    // from here the phone reaches no box
    old.put("new", b"only here").unwrap();
    let big: Vec<u8> = (0..big / 4).flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
    old.put("big", &big).unwrap();
    old.put("changed", b"two").unwrap();
    old.put("changed", b"three").unwrap();
    old.put("changed by both", b"the phone's").unwrap();
    old.delete("deleted").unwrap();
    old.delete("deleted, changed there").unwrap();
    old.put("made and deleted", b"x").unwrap();
    old.delete("made and deleted").unwrap();
    other.put("changed by both", b"the laptop's").unwrap();
    other.put("deleted, changed there", b"two").unwrap();
    other.sync().unwrap();
    (w, old)
}

fn check(c: &Client, big: u32) {
    let texts = |n: &str| { let mut t: Vec<Vec<u8>> = c.heads_of(n).iter().map(|v| c.read_version(v).unwrap()).collect(); t.sort(); t };
    assert_eq!(texts("new"), [b"only here".to_vec()]);
    assert_eq!(texts("sent"), [b"one".to_vec()]);
    assert_eq!(texts("changed"), [b"three".to_vec()]);
    assert_eq!(texts("changed by both"), [b"the laptop's".to_vec(), b"the phone's".to_vec()], "side by side");
    assert_eq!(texts("deleted"), Vec::<Vec<u8>>::new());
    assert_eq!(texts("deleted, changed there"), [b"two".to_vec()], "a change outlives a delete made without it");
    assert_eq!(texts("made and deleted"), Vec::<Vec<u8>>::new());
    assert_eq!(c.get("big").unwrap().len(), big as usize);
}

#[test]
fn what_was_never_sent_is_taken_in_once() {
    let (w, old) = world(BIG);
    let mut new = w.client("new");
    let t = new.take_unsent(&old).unwrap();
    assert_eq!((t.taken, t.unread.len()), (7, 0), "{t:?}");
    check(&new, BIG);
    assert!(new.unsent(), "it waits for the boxes");
    assert_eq!(new.take_unsent(&old).unwrap().taken, 0, "nothing twice");
    new.sync().unwrap();
    check(&w.client("third"), BIG);
}

#[test]
fn stopped_at_any_step_and_begun_again_it_is_the_same() {
    let (w, old) = world(4096);
    drop(w.client("base"));
    let mut steps = 0;
    loop {
        let name = format!("try{steps}");
        let mut c = w.copy("base", &name);
        let faults = Arc::new(Faults::default());
        c.faults = Some(faults.clone());
        faults.crash_after(steps);
        let done = c.take_unsent(&old).is_ok();
        drop(c);
        let mut c = Client::open(&w.dir.path().join(&name)).unwrap();
        w.reach(&mut c);
        assert!(c.take_unsent(&old).unwrap().unread.is_empty());
        check(&c, 4096);
        if done {
            break;
        }
        steps += 1;
    }
    assert!(steps > 8, "only {steps} steps");
}

// a file whose bytes are gone there is named, and the rest comes
#[test]
fn a_file_the_old_storage_cannot_give_is_named() {
    let (w, old) = world(4096);
    let mut new = w.client("new");
    for e in std::fs::read_dir(w.dir.path().join("old/cache")).unwrap().flatten() {
        std::fs::write(e.path(), b"").unwrap();
    }
    let t = new.take_unsent(&old).unwrap();
    assert!(t.unread.contains(&"new".to_string()) && t.unread.contains(&"big".to_string()), "{t:?}");
    assert!(new.heads_of("deleted").is_empty());
    // no other device waits for what never comes
    assert!(!new.on_its_way("new") && new.heads_of("new").is_empty());
}

// The earlier storage reached one box, this one another: whatever was sent
// and changed there since is not brought back, whichever comes first
#[test]
fn what_another_box_has_is_the_same_version_not_a_second_one() {
    let w = World { dir: TempDir::new().unwrap(), store: Arc::new(MemStore::new(1 << 40)), recovery: String::new() };
    let far = Arc::new(MemStore::new(1 << 40));
    let at_far = |c: &mut Client| {
        c.attach(2, "s", "i", "far", far.clone());
        c.sync().unwrap();
    };
    let (mut old, recovery) = Client::init(&w.dir.path().join("old"), "phone").unwrap();
    let w = World { recovery, ..w };
    w.reach(&mut old);
    old.put("both", b"one").unwrap();
    old.sync().unwrap();
    drop(old);
    // only the far box now
    let mut old = Client::open(&w.dir.path().join("old")).unwrap();
    at_far(&mut old);
    old.put("both", b"two").unwrap();
    old.put("deleted there", b"x").unwrap();
    old.put("replaced there", b"x").unwrap();
    old.sync().unwrap();
    let mut other = Client::create(&w.dir.path().join("other"), "other", Keys::from_recovery(&w.recovery).unwrap()).unwrap();
    at_far(&mut other);
    other.delete("deleted there").unwrap();
    other.put("replaced there", b"y").unwrap();
    other.put("both", b"three").unwrap();
    other.sync().unwrap();
    let mut new = w.client("new");
    assert!(new.heads_of("deleted there").is_empty(), "this box never heard of it");
    assert!(new.take_unsent(&old).unwrap().unread.is_empty());
    at_far(&mut new);
    let texts = |c: &Client, n: &str| c.heads_of(n).iter().map(|v| c.read_version(v).unwrap()).collect::<Vec<_>>();
    for c in [&new, &w.client("later")] {
        assert_eq!(texts(c, "deleted there"), Vec::<Vec<u8>>::new());
        assert_eq!(texts(c, "replaced there"), [b"y".to_vec()]);
        assert_eq!(texts(c, "both"), [b"three".to_vec()]);
    }
}

// a box that takes catalogs, and pieces only while `open`
struct Slow(Arc<MemStore>, AtomicBool);

impl PieceStore for Slow {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        let small = ["index/", "account", "rec/", "keeps/"].iter().any(|p| n.starts_with(p));
        if small || self.1.load(Ordering::SeqCst) { self.0.put(n, b) } else { Err(io::Error::other("the link is slow")) }
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.0.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.0.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.0.list(p) }
    fn free(&self) -> io::Result<u64> { self.0.free() }
}

// A catalog is told while its files are still going up: everybody knows the
// version, and its content is in the earlier storage alone
#[test]
fn what_was_told_and_never_went_up_is_taken_in() {
    let (w, _) = world(4096);
    let (mut old, slow) = (w.client("slow"), Arc::new(Slow(w.store.clone(), AtomicBool::new(false))));
    old.attach(1, "r", "h", "b", slow);
    old.put("going up", b"only its name is there").unwrap();
    let _ = old.sync();
    let mut new = w.client("new");
    assert!(new.on_its_way("going up"), "its name was told");
    let t = new.take_unsent(&old).unwrap();
    assert!(t.taken == 1 && t.unread.is_empty(), "{t:?}");
    assert_eq!(new.get("going up").unwrap(), b"only its name is there");
    new.sync().unwrap();
    assert_eq!(w.client("later").get("going up").unwrap(), b"only its name is there");
}

// The earlier device is taken off the account, before its storage is taken
// in or after: a device that hears of both only later has everything
#[test]
fn taken_off_first_or_taken_in_first_every_device_has_it_all() {
    for off_first in [true, false] {
        let (w, old) = world(4096);
        let mut later = w.client("later");
        let mut new = w.client("new");
        if off_first {
            new.revoke("phone").unwrap();
        }
        assert!(new.take_unsent(&old).unwrap().unread.is_empty());
        if !off_first {
            new.revoke("phone").unwrap();
        }
        new.sync().unwrap();
        later.sync().unwrap();
        check(&new, 4096);
        check(&later, 4096);
        check(&w.client("last"), 4096);
    }
}

// What a device told the boxes is the account's, also when the one that
// takes it off had not heard of it yet
#[test]
fn a_device_taken_off_leaves_what_it_had_told() {
    let (w, mut old) = world(4096);
    let mut other = w.client("another");
    old.sync().unwrap();
    other.revoke("phone").unwrap();
    other.sync().unwrap();
    check(&w.client("later"), 4096);
}

// Only a storage's own word says that all in it was sent, and a change takes
// it away before it is made
#[test]
fn all_sent_is_said_after_a_send_and_taken_back_before_a_change() {
    let (w, mut old) = world(4096);
    let note = w.dir.path().join("old").join(ALL_SENT);
    let send = |c: &mut Client| {
        let count = c.writes().now().count;
        c.seal_open().unwrap();
        c.sync().unwrap();
        c.send_catalog(count).unwrap();
    };
    assert!(!note.exists() && old.unsent());
    send(&mut old);
    assert!(note.exists() && !old.unsent());
    // at every step of a save: the note is gone before the save is there
    let mut steps = 0;
    loop {
        let mut c = w.copy("old", &format!("save{steps}"));
        let faults = Arc::new(Faults::default());
        c.faults = Some(faults.clone());
        faults.crash_after(steps);
        let done = c.put("more", b"x").is_ok();
        drop(c);
        let at = w.dir.path().join(format!("save{steps}"));
        let c = Client::open(&at).unwrap();
        assert!(c.heads_of("more").is_empty() || !at.join(ALL_SENT).exists(), "step {steps}");
        if done {
            break;
        }
        steps += 1;
    }
    // a storage of an earlier version says nothing: not known
    for f in [ALL_SENT, "unsent"] {
        let _ = std::fs::rename(w.dir.path().join("old").join(f), w.dir.path().join(f));
    }
    assert!(old.unsent());
    send(&mut old);
    assert!(note.exists() && !old.unsent());
}
