// A device taken off the account: what it had told the boxes stays, and what
// it writes afterwards replaces nothing.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tempfile::TempDir;

// a box that can be away
struct Box2(MemStore, AtomicBool);

impl Box2 {
    fn new() -> Arc<Box2> {
        Arc::new(Box2(MemStore::new(1 << 40), AtomicBool::new(false)))
    }
    fn away(&self, on: bool) {
        self.1.store(on, Ordering::SeqCst);
    }
    fn there(&self) -> io::Result<&MemStore> {
        if self.1.load(Ordering::SeqCst) { Err(io::Error::other("away")) } else { Ok(&self.0) }
    }
}

impl PieceStore for Box2 {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.there()?.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.there()?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.there()?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.there()?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.there()?.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.there()?.list(p) }
    fn free(&self) -> io::Result<u64> { self.there()?.free() }
}

struct World {
    dir: TempDir,
    recovery: String,
    near: Arc<Box2>,
    far: Arc<Box2>,
}

const T: u64 = 1_798_000_000;
const FOLDER: &str = "From phone, removed Dec 23";

impl World {
    // the phone has made the account, with three files everybody knows
    fn new() -> (World, Client) {
        let dir = TempDir::new().unwrap();
        let (mut phone, recovery) = Client::init(&dir.path().join("phone"), "phone").unwrap();
        phone.clock = Some(T);
        let w = World { dir, recovery, near: Box2::new(), far: Box2::new() };
        w.reach(&mut phone);
        for n in ["changed", "deleted", "kept"] {
            phone.put(n, b"one").unwrap();
        }
        phone.sync().unwrap();
        (w, phone)
    }
    fn reach(&self, c: &mut Client) {
        c.attach(1, "r", "h", "near", self.near.clone());
        c.attach(2, "s", "i", "far", self.far.clone());
        c.sync().unwrap();
    }
    fn client(&self, name: &str) -> Client {
        let mut c = Client::create(&self.dir.path().join(name), name, Keys::from_recovery(&self.recovery).unwrap()).unwrap();
        c.clock = Some(T);
        self.reach(&mut c);
        c
    }
    fn index_of(&self, c: &Client, b: &Box2) -> bool {
        let id = c.devices().iter().find(|d| d.1 == "phone").unwrap().0;
        b.0.exists(&format!("index/{id:016x}")).unwrap()
    }
}

fn texts(c: &Client, n: &str) -> Vec<String> {
    let mut t: Vec<String> = c.heads_of(n).iter().map(|v| String::from_utf8(c.read_version(v).unwrap()).unwrap()).collect();
    t.sort();
    t
}

fn names(c: &Client) -> Vec<String> {
    let mut l: Vec<String> = c.list().iter().map(|f| f.path.clone()).collect();
    l.sort();
    l
}

fn edits(phone: &mut Client) {
    phone.put("new", b"by the phone").unwrap();
    phone.put("changed", b"two").unwrap();
    phone.delete("deleted").unwrap();
    phone.sync().unwrap();
}

// The one that removes it had heard of nothing since: all of it stays, at
// its place, with the phone's own delete, on every device
#[test]
fn what_a_device_told_before_its_removal_stays() {
    let (w, mut phone) = World::new();
    let (mut other, mut third) = (w.client("other"), w.client("third"));
    edits(&mut phone);
    other.revoke("phone").unwrap();
    // before the other has told anything of it, and an hour later
    third.sync().unwrap();
    third.clock = Some(T + 4000);
    third.sync().unwrap();
    other.sync().unwrap();
    third.sync().unwrap();
    for c in [&other, &third, &w.client("later")] {
        assert_eq!(names(c), ["changed", "kept", "new"]);
        assert_eq!((texts(c, "changed"), texts(c, "new")), (vec!["two".to_string()], vec!["by the phone".to_string()]));
    }
    assert!(!w.index_of(&other, &w.near) && !w.index_of(&other, &w.far));
}

// It told a box that was away at the removal, and only that one. Back again,
// its files are in the folder, once, by whoever finds it first
#[test]
fn a_box_that_was_away_gives_a_folder() {
    let (w, mut phone) = World::new();
    let (mut other, mut third) = (w.client("other"), w.client("third"));
    w.near.away(true);
    edits(&mut phone);
    w.near.away(false);
    w.far.away(true);
    other.revoke("phone").unwrap();
    other.sync().unwrap();
    assert_eq!(names(&other), ["changed", "deleted", "kept"], "the box that knows more is away");
    w.far.away(false);
    // that box gets the removal at a sync; nothing is taken in at once
    third.sync().unwrap();
    other.sync().unwrap();
    assert_eq!(names(&other), ["changed", "deleted", "kept"]);
    assert!(w.index_of(&other, &w.far));
    for c in [&mut third, &mut other] {
        c.clock = Some(T + 4000);
        c.sync().unwrap();
    }
    assert!(!w.index_of(&other, &w.far), "it is gone from the box");
    third.sync().unwrap();
    for c in [&other, &third, &w.client("later")] {
        assert_eq!(names(c), [format!("{FOLDER}/changed"), format!("{FOLDER}/new"), "changed".into(), "deleted".into(), "kept".into()]);
        assert_eq!((texts(c, "changed"), texts(c, &format!("{FOLDER}/changed"))), (vec!["one".to_string()], vec!["two".to_string()]));
        assert_eq!((texts(c, &format!("{FOLDER}/new")), texts(c, "deleted")), (vec!["by the phone".to_string()], vec!["one".to_string()]));
    }
}

// A thief with the phone and a box that has not heard of the removal: a file
// in the folder at most, never one an app would read, however many
#[test]
fn a_thief_adds_to_the_folder_and_nowhere_else() {
    let (w, mut phone) = World::new();
    let mut other = w.client("other");
    w.far.away(true);
    other.revoke("phone").unwrap();
    other.put("kept", b"mine, later").unwrap();
    other.sync().unwrap();
    // the phone reaches the far box alone
    w.near.away(true);
    w.far.away(false);
    for n in ["kept", "changed", "passwords/bank", "mail/rules"] {
        phone.put(n, b"the thief's").unwrap();
    }
    phone.delete("deleted").unwrap();
    phone.sync().unwrap();
    w.near.away(false);
    for at in [0, 4000, 8000] {
        other.clock = Some(T + at);
        other.sync().unwrap();
    }
    for c in [&other, &w.client("later")] {
        let mut all: Vec<String> = ["changed", "kept", "mail/rules", "passwords/bank"].iter().map(|n| format!("{FOLDER}/{n}")).collect();
        all.extend(["changed", "deleted", "kept"].map(String::from));
        assert_eq!(names(c), all);
        assert_eq!((texts(c, "kept"), texts(c, "changed"), texts(c, "deleted")), (vec!["mine, later".to_string()], vec!["one".to_string()], vec!["one".to_string()]));
    }
}

// It cannot fill the account: what has no room is not taken, and stays on
// the box until there is some
#[test]
fn what_has_no_room_is_not_taken() {
    let (w, mut phone) = World::new();
    let mut other = w.client("other");
    w.far.away(true);
    other.revoke("phone").unwrap();
    other.sync().unwrap();
    w.near.away(true);
    w.far.away(false);
    let much: Vec<u8> = (0..1u32 << 20).flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
    phone.put("much", &much).unwrap();
    phone.sync().unwrap();
    w.near.away(false);
    let before = other.kept_bytes();
    other.limit = Some(before + (1 << 20));
    for at in [0, 4000, 8000] {
        other.clock = Some(T + at);
        other.sync().unwrap();
        assert_eq!((names(&other).len(), other.kept_bytes()), (3, before));
        assert!(w.index_of(&other, &w.far), "it stays there");
    }
    other.put("mine", b"still room").unwrap();
    other.limit = Some(before + (64 << 20));
    other.clock = Some(T + 12_000);
    other.sync().unwrap();
    assert_eq!(other.get(&format!("{FOLDER}/much")).unwrap(), much);
    assert!(!w.index_of(&other, &w.far));
}
