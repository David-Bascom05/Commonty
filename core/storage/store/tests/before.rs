// A device set up again: what its earlier storage never sent is in the new one.
use commonty_storage::boxes::{Faults, MemStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use std::path::Path;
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
    assert_eq!((t.taken, t.unread.len()), (5, 0), "{t:?}");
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
}
