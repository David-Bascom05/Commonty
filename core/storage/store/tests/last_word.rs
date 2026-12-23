// A device taken off the account: what it had told the boxes stays, and what
// it writes afterwards replaces nothing.
#[path = "support/door.rs"]
mod door;

use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::{Client, FleetConfig};
use commonty_storage::keys::{FileDeviceKey, Keys};
use door::Door;
use std::sync::Arc;
use tempfile::TempDir;

struct World {
    dir: TempDir,
    recovery: String,
    near: Arc<Door>,
    far: Arc<Door>,
}

const T: u64 = 1_798_000_000;
const FOLDER: &str = "From phone, removed Dec 23";

impl World {
    // the phone has made the account, with three files everybody knows
    fn new() -> (World, Client) {
        let dir = TempDir::new().unwrap();
        let (mut phone, recovery) = Client::init(&dir.path().join("phone"), "phone").unwrap();
        phone.clock = Some(T);
        let w = World { dir, recovery, near: Door::new(Arc::new(MemStore::new(1 << 40))), far: Door::new(Arc::new(MemStore::new(1 << 40))) };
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
    fn index_of(&self, c: &Client, b: &Door) -> bool {
        let id = c.devices().iter().find(|d| d.1 == "phone").unwrap().0;
        b.inner.exists(&format!("index/{id:016x}")).unwrap()
    }
}

fn texts(c: &Client, n: &str) -> Vec<String> {
    let mut t: Vec<String> = c.heads_of(n).iter().map(|v| String::from_utf8(c.read_version(v).unwrap_or_else(|e| panic!("{n}: {e:?}"))).unwrap()).collect();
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
    // these two syncs only until a device finds pieces laid out anew by
    // itself: with both boxes there the files were laid out on both
    for c in [&mut third, &mut other] {
        c.sync().unwrap();
    }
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

// Another device changes the account in the same moment, so the boxes are a
// link ahead of the one that removes: they have the removal all the same
#[test]
fn a_box_a_link_ahead_has_the_removal() {
    let (w, mut phone) = World::new();
    let (mut other, mut third) = (w.client("other"), w.client("third"));
    drop(w.client("fourth"));
    edits(&mut phone);
    // straight to the boxes, past the doors
    third.attach(1, "r", "h", "near", w.near.inner.clone());
    third.attach(2, "s", "i", "far", w.far.inner.clone());
    w.near.after(door::Account::Put, move || drop(third.revoke("fourth").unwrap()));
    other.revoke("phone").unwrap();
    assert!(!w.index_of(&other, &w.near) && !w.index_of(&other, &w.far), "taken in and away at once");
    for at in [0, 4000, 8000] {
        other.clock = Some(T + at);
        other.sync().unwrap();
    }
    for c in [&other, &w.client("later")] {
        assert_eq!(names(c), ["changed", "kept", "new"], "each in its place, no folder");
        assert_eq!(texts(c, "changed"), ["two"]);
    }
}

// A box that was away since before the device was added holds an account that
// does not list it, and has not heard of the removal. Right after it is asked
// for its account it is given the one with the device on it, and the device
// writes there: into the folder, nothing to its place
#[test]
fn a_box_from_before_the_device_was_added_has_no_removal() {
    let (w, phone) = World::new();
    drop(phone);
    let mut other = w.client("other");
    w.near.away(true);
    let id = w.client("taken").cat.device;
    let at = w.dir.path().join("taken");
    other.sync().unwrap();
    let (near, far) = (w.near.clone(), w.far.clone());
    // the near box is asked first, and is back once the far one has the removal
    w.far.after(door::Account::Put, move || {
        near.away(false);
        let (there, near_again) = (near.clone(), near.clone());
        near.after(door::Account::Read, move || {
            far.away(true);
            // as the app opens it: it stores on whichever box is there, also
            // in an account protected against losing a home
            let secret: [u8; 32] = std::fs::read(at.join("device-key")).unwrap().try_into().unwrap();
            let mut taken = Client::open_with(&at, Arc::new(FileDeviceKey::from_secret(secret)), FleetConfig::app(None)).unwrap();
            taken.clock = Some(T);
            taken.attach(1, "r", "h", "near", near_again.clone());
            taken.attach(2, "s", "i", "far", far.clone());
            for n in ["kept", "passwords/bank"] {
                taken.put(n, b"the thief's").unwrap();
            }
            taken.delete("deleted").unwrap();
            assert_eq!(taken.sync().unwrap().flush, None, "its files are on that box");
            assert!(there.inner.exists(&format!("index/{:016x}", taken.cat.device)).unwrap());
            far.away(false);
        });
    });
    other.revoke("taken").unwrap();
    assert!(w.near.inner.exists(&format!("index/{id:016x}")).unwrap(), "left there: it could have come after the removal");
    assert_eq!((names(&other), texts(&other, "kept")), (vec!["changed".into(), "deleted".into(), "kept".into()], vec!["one".to_string()]));
    for at in [0, 4000] {
        other.clock = Some(T + at);
        other.sync().unwrap();
    }
    for c in [&other, &w.client("later")] {
        assert_eq!(names(c), ["From taken, removed Dec 23/kept", "From taken, removed Dec 23/passwords/bank", "changed", "deleted", "kept"]);
        assert_eq!(texts(c, "kept"), ["one"]);
    }
    assert!(!w.near.inner.exists(&format!("index/{id:016x}")).unwrap());
}

// One large film does not keep the small texts out. What stays on the box is
// looked at again, and what came once, deleted since or not, comes no more
#[test]
fn what_fits_is_taken_past_what_does_not() {
    const DAY: u64 = 86_400;
    let (w, mut phone) = World::new();
    let mut other = w.client("other");
    w.far.away(true);
    other.revoke("phone").unwrap();
    other.sync().unwrap();
    w.near.away(true);
    w.far.away(false);
    let film: Vec<u8> = (0..1u32 << 20).flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
    for (n, b) in [("a film", &film[..]), ("b", b"small"), ("c", b"small too")] {
        phone.put(n, b).unwrap();
        // each in a bundle of its own
        phone.sync().unwrap();
    }
    w.near.away(false);
    other.limit = Some(other.kept_bytes() + (1 << 20));
    let later = |c: &mut Client, at: u64| {
        c.clock = Some(T + at);
        c.sync().unwrap();
    };
    later(&mut other, 0);
    later(&mut other, 4000);
    let small = [format!("{FOLDER}/b"), format!("{FOLDER}/c"), "changed".into(), "deleted".into(), "kept".into()];
    assert_eq!(names(&other), small);
    assert!(w.index_of(&other, &w.far), "the film is still to come");
    other.delete(&small[1]).unwrap();
    later(&mut other, DAY);
    later(&mut other, 2 * DAY);
    assert_eq!(names(&other), [0, 2, 3, 4].map(|i| small[i].clone()), "nothing twice, nothing back");
    other.limit = None;
    later(&mut other, 3 * DAY);
    assert_eq!(other.get("From phone, removed Dec 26/a film").unwrap(), film);
    assert_eq!(names(&other).len(), 5);
    assert!(!w.index_of(&other, &w.far));
}
