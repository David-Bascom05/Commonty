//! A phone sends while it is locked, and what an unlock makes of it
//! (photos_locked.rs), on made-up devices with a box on this disk
use crate::e2e::APhone;
use crate::e2e_filing::*;
use crate::photos_locked::{run, turn, After, Keys, To};
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::sending::DropBox;
use std::cell::Cell;

const DAY: u64 = 86_400;

// the phone's own key: here only not the plain bytes
pub(crate) struct Key;
impl Keys for Key {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String> { Ok([b"k", &plain.iter().map(|b| b ^ 0x5a).collect::<Vec<_>>()[..]].concat()) }
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, String> { Ok(sealed.strip_prefix(b"k").ok_or("not this key's")?.iter().map(|b| b ^ 0x5a).collect()) }
}

struct AtDisk(DirStore);
impl DropBox for AtDisk {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        if self.0.exists(name)? && self.0.get(name)? != bytes { return Err(std::io::ErrorKind::AlreadyExists.into()); }
        self.0.put(name, bytes)
    }
    fn whole(&self, name: &str, _: u64, hash: &[u8; 32]) -> std::io::Result<bool> { Ok(self.0.get(name).is_ok_and(|b| blake3::hash(&b).as_bytes() == hash)) }
}

struct Phone { t: Two, gallery: APhone, now: Cell<u64> }
fn phone() -> Phone {
    let t = two();
    let gallery = APhone { dir: tempfile::tempdir().unwrap(), listed: Default::default(), now: Default::default(), lists: Default::default(), opened: Default::default() };
    gallery.says(|n| *n = crate::photos_phone::Now { allowed: "all".into(), unmetered: true, charging: false, mark: "1".into(), whole: true });
    t.laptop.phone_backup_set(&gallery, &serde_json::json!({ "on": true })).unwrap();
    Phone { t, gallery, now: Cell::new(commonty_app_device::device::now()) }
}
impl Phone {
    fn d(&self) -> &Device { &self.t.laptop }
    // what the unlocked phone does at each look
    fn unlocked(&self) {
        self.d().phone_backup_pass(&self.gallery, self.now.get() as i64);
    }
    // a run while locked, with this many steps
    fn locked(&self, steps: usize) -> After {
        let left = Cell::new(steps);
        let folder = self.t._w.tmp.path().join("box");
        let reach = |to: &To| -> Vec<(u64, Box<dyn DropBox>)> { assert!(to.shows.starts_with("adder."), "nothing to show a relay"); to.boxes.iter().map(|(p, _)| (*p, Box::new(AtDisk(DirStore::open(&folder).unwrap())) as Box<dyn DropBox>)).collect() };
        let going = || { let n = left.get(); left.set(n.saturating_sub(1)); n > 0 };
        run(&self.d().dir, &Key, &self.gallery, &reach, self.now.get(), &going).unwrap()
    }
    fn uploads(&self) -> usize { self.t.store.list("drops/").unwrap().iter().filter(|n| n.ends_with("/header")).count() }
    fn kept(&self) -> Vec<std::path::PathBuf> { std::fs::read_dir(self.d().dir.join("photos/locked")).unwrap().map(|f| f.unwrap().path()).filter(|f| f.is_file()).collect() }
    fn records(&self) -> usize { self.kept().len() - 1 }
    fn filed_in(&self) { self.t.until(&self.t.other, "never filed in", || self.t.left() == 0); for d in [&*self.t.other, self.d()] { let _ = d.sync_now(); crate::photos::read_again(d); } }
}

#[test]
fn a_locked_phones_photos_are_filed_in_by_another_device_and_sent_once() {
    let p = phone();
    // before any unlock since it was turned on there is nothing to send with
    p.gallery.has("DCIM/Camera", "a.jpg", &jpeg(10));
    assert_eq!(p.locked(100), After::Nothing);
    assert_eq!(p.t.left(), 0);
    p.unlocked();
    assert_eq!(count(p.d()), 1, "sent by the unlocked phone itself");
    p.unlocked();
    // locked: the new one alone, with nothing of it plain at the box or here
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.gallery.has("Pictures/Screenshots", "shot.png", b"not chosen");
    // not while the unlocked app's backup goes on
    let theirs = turn(&p.d().dir, true).unwrap();
    assert_eq!((p.locked(100), p.t.left()), (After::Left, 0));
    drop(theirs);
    assert_eq!(p.locked(100), After::Done);
    assert_eq!(p.uploads(), 1);
    p.locked(100);
    assert_eq!(p.uploads(), 1, "and once");
    for f in p.kept() { assert_eq!(std::fs::read(f).unwrap()[0], b'k', "kept without the phone's key"); }
    p.filed_in();
    assert_eq!(count(&p.t.other), 2);
    p.unlocked();
    p.unlocked();
    assert_eq!((count(p.d()), p.records()), (2, 0));
    let v = p.d().phone_backup_view(&p.gallery).unwrap();
    assert_eq!((&v["total"], &v["there"]), (&2.into(), &2.into()), "{v}");
}

#[test]
fn a_photo_sent_while_locked_and_deleted_since_stays_gone() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.locked(100);
    // unlocked before anybody filed it in: the phone leaves it to the filing
    p.unlocked();
    assert_eq!((count(p.d()), p.uploads()), (0, 1));
    p.filed_in();
    for e in p.t.other.with_client(|c| Ok(c.list_under("photos/e/"))).unwrap() { p.t.other.with_client_mut(|c| c.delete(&e.name).map_err(|e| e.to_string())).unwrap(); }
    for _ in 0..3 { let _ = p.t.other.sync_now(); let _ = p.d().sync_now(); crate::photos::read_again(p.d()); }
    p.unlocked();
    p.unlocked();
    p.locked(100);
    assert_eq!((count(p.d()), p.uploads()), (0, 0));
}

#[test]
fn a_file_half_sent_is_given_up_at_the_unlock_and_sent_by_the_unlocked_phone() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    // stopped after its first part, no header yet
    assert_eq!(p.locked(1), After::Left);
    assert_eq!((p.t.left(), p.uploads()), (1, 0));
    let half = p.t.store.list("drops/").unwrap();
    p.t.until(p.d(), "never sent", || { p.unlocked(); count(p.d()) == 1 });
    // the locked phone does not go on with it
    p.locked(100);
    assert!(p.t.store.list("drops/").unwrap().iter().all(|n| half.contains(n)));
    assert_eq!(count(p.d()), 1);
}

#[test]
fn an_upload_lost_at_every_box_is_sent_again_after_a_week_and_not_before() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.locked(100);
    let all: Vec<_> = p.t.store.list("drops/").unwrap().into_iter().map(|n| { let b = p.t.store.get(&n).unwrap(); (n, b) }).collect();
    for (n, _) in &all { p.t.store.delete(n).unwrap(); }
    p.unlocked();
    p.now.set(p.now.get() + 6 * DAY);
    p.unlocked();
    assert_eq!(count(p.d()), 0);
    assert!(p.d().with_client(|c| Ok(c.list_under(".commonty/phone-uploads/"))).unwrap().is_empty(), "given up too early");
    p.now.set(p.now.get() + DAY);
    p.t.until(p.d(), "never sent again", || { p.unlocked(); count(p.d()) == 1 });
    // the lost copy turns up after all: it is cleared, and there is one photo
    p.t.put(&all);
    p.filed_in();
    p.t.until(&p.t.other, "the other device never saw it", || { let _ = p.t.other.sync_now(); crate::photos::read_again(&p.t.other); count(&p.t.other) > 0 });
    p.filed_in();
    assert_eq!((count(p.d()), count(&p.t.other)), (1, 1));
}

#[test]
fn a_locked_phone_goes_by_the_persons_settings_and_the_grants_end() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.gallery.says(|n| n.unmetered = false);
    p.locked(100);
    assert_eq!(p.t.left(), 0, "not on Wi-Fi");
    p.gallery.says(|n| n.unmetered = true);
    let now = p.now.get();
    p.now.set(now + 30 * DAY);
    assert_eq!(p.locked(100), After::Nothing);
    assert_eq!(p.t.left(), 0, "a month without an unlock");
    p.now.set(now);
    p.d().phone_backup_set(&p.gallery, &serde_json::json!({ "on": false })).unwrap();
    p.unlocked();
    p.locked(100);
    assert_eq!(p.t.left(), 0, "turned off");
    p.d().phone_backup_set(&p.gallery, &serde_json::json!({ "on": true })).unwrap();
    assert!(p.d().phone_locked_settle(&Key, now));
    // set up, and locked before anything went up
    p.locked(100);
    assert_eq!(p.uploads(), 1);
}
