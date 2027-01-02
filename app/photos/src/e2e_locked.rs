//! A phone sends while it is locked, and what an unlock makes of it
//! (photos_locked.rs), on made-up devices with a box on this disk
use crate::e2e::APhone;
use crate::e2e_filing::*;
use crate::photos_locked::{run, turn, Keys, Ran, Run, Sealing, To};
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::sending::DropBox;
use std::cell::Cell;
use std::sync::Arc;

const DAY: u64 = 86_400;

// the phone's own key: here only not the plain bytes
pub(crate) struct Key;
impl Keys for Key {
    fn seal(&self, _: &str, plain: &[u8]) -> Result<Vec<u8>, String> { Ok([b"k", &plain.iter().map(|b| b ^ 0x5a).collect::<Vec<_>>()[..]].concat()) }
    fn open(&self, _: &str, sealed: &[u8]) -> Result<Vec<u8>, String> { Ok(sealed.strip_prefix(b"k").ok_or("not this key's")?.iter().map(|b| b ^ 0x5a).collect()) }
}

// a box with room for so many bytes of uploads
struct AtDisk(DirStore, u64);
impl DropBox for AtDisk {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        if self.0.exists(name)? && self.0.get(name)? != bytes { return Err(std::io::ErrorKind::AlreadyExists.into()); }
        let held: u64 = self.0.sizes("drops/")?.iter().map(|(_, n)| n).sum();
        if !self.0.exists(name)? && held + bytes.len() as u64 > self.1 { return Err(std::io::ErrorKind::PermissionDenied.into()); }
        self.0.put(name, bytes)
    }
    fn whole(&self, name: &str, _: u64, hash: &[u8; 32]) -> std::io::Result<bool> { Ok(self.0.get(name).is_ok_and(|b| blake3::hash(&b).as_bytes() == hash)) }
}

struct Phone { t: Two, gallery: APhone, now: Cell<u64>, left: Cell<usize>, room: Cell<u64> }
fn phone() -> Phone {
    let t = two();
    let gallery = APhone::new();
    gallery.says(|n| *n = crate::photos_phone::Now { allowed: "all".into(), unmetered: true, charging: false, saver: false, mark: "1".into(), whole: true });
    t.laptop.phone_backup_set(&gallery, &serde_json::json!({ "on": true })).unwrap();
    Phone { t, gallery, now: Cell::new(commonty_app_device::device::now()), left: Cell::new(0), room: Cell::new(u64::MAX) }
}
impl Phone {
    fn d(&self) -> &Device { &self.t.laptop }
    // what the unlocked phone does at each look
    fn unlocked(&self) {
        self.d().phone_backup_pass(&self.gallery, self.now.get() as i64);
    }
    // a run while locked, with this many steps
    fn locked(&self, steps: usize) -> Ran { self.locked_before(steps, None) }
    fn locked_before(&self, steps: usize, before: Option<i64>) -> Ran {
        let left = Cell::new(steps);
        self.run(before, &|| { let n = left.get(); left.set(n.saturating_sub(1)); n > 0 })
    }
    fn run(&self, before: Option<i64>, going: &dyn Fn() -> bool) -> Ran {
        let folder = self.t._w.tmp.path().join("box");
        let reach = |to: &To| -> Vec<(u64, Box<dyn DropBox>)> { assert!(to.shows.starts_with("adder."), "nothing to show a relay"); to.boxes.iter().map(|(p, _)| (*p, Box::new(AtDisk(DirStore::open(&folder).unwrap(), self.room.get())) as Box<dyn DropBox>)).collect() };
        run(&self.d().dir, &Key, &self.gallery, &reach, &Run { now: self.now.get(), before, going, left: &|n| self.left.set(n) }).unwrap()
    }
    fn set(&self, v: serde_json::Value) -> Result<serde_json::Value, String> { self.d().phone_backup_set(&self.gallery, &v) }
    // a pass of the unlocked phone that stands at its next file until `f` is done
    fn during(&self, f: impl FnOnce()) {
        let ((tell, told), (answer, wait)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
        *self.gallery.opened.lock().unwrap() = Some((tell, wait));
        let (d, gallery, now) = (self.d(), &self.gallery, self.now.get() as i64);
        std::thread::scope(|s| {
            // its own here: when `f` fails the pass goes on, and the test ends
            let answer = answer;
            s.spawn(move || d.phone_backup_pass(gallery, now));
            told.recv().unwrap();
            f();
            answer.send(()).unwrap();
        });
    }
    fn parts(&self) -> usize { self.t.store.list("drops/").unwrap().len() }
    fn uploads(&self) -> usize { self.t.store.list("drops/").unwrap().iter().filter(|n| n.ends_with("/header")).count() }
    fn kept(&self) -> Vec<std::path::PathBuf> { std::fs::read_dir(self.d().dir.join("photos/locked")).unwrap().map(|f| f.unwrap().path()).filter(|f| f.is_file()).collect() }
    fn records(&self) -> usize { self.kept().iter().filter(|f| f.file_name().is_some_and(|n| n.len() == 32)).count() }
    fn filed_in(&self) { self.t.until(&self.t.other, "never filed in", || self.t.left() == 0); for d in [&*self.t.other, self.d()] { let _ = d.sync_now(); crate::photos::read_again(d); } }
}

#[test]
fn a_locked_phones_photos_are_filed_in_by_another_device_and_sent_once() {
    let p = phone();
    // before any unlock since it was turned on there is nothing to send with
    p.gallery.has("DCIM/Camera", "a.jpg", &jpeg(10));
    p.locked(100);
    assert_eq!(p.t.left(), 0);
    p.unlocked();
    assert_eq!(count(p.d()), 1, "sent by the unlocked phone itself");
    p.unlocked();
    // locked: the new one alone, with nothing of it plain at the box or here
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.gallery.has("Pictures/Screenshots", "shot.png", b"not chosen");
    // not while the unlocked app's backup goes on
    let theirs = turn(&p.d().dir, true).unwrap();
    p.locked(100);
    assert_eq!(p.t.left(), 0);
    drop(theirs);
    p.locked(100);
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
    // stopped once its first part is there, no header yet
    p.run(None, &|| p.parts() == 0);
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
    p.locked(100);
    assert_eq!(p.t.left(), 0, "a month without an unlock");
    p.now.set(now);
    p.d().phone_backup_set(&p.gallery, &serde_json::json!({ "on": false })).unwrap();
    p.unlocked();
    p.locked(100);
    assert_eq!(p.t.left(), 0, "turned off");
    p.d().phone_backup_set(&p.gallery, &serde_json::json!({ "on": true })).unwrap();
    assert!(p.d().phone_locked_settle(&p.gallery, &Key, now));
    // set up, and locked before anything went up
    p.locked(100);
    assert_eq!(p.uploads(), 1);
}

#[test]
fn a_locked_phone_holds_back_no_other_file_for_one_that_is_gone() {
    let p = phone();
    p.unlocked();
    // a video gone on the way, and one the gallery still lists
    p.gallery.has("DCIM/Camera", "gone.jpg", &jpeg(20));
    assert_eq!(p.run(None, &|| p.parts() == 0), Ran::Stopped);
    assert_eq!((p.parts(), p.uploads()), (1, 0));
    std::fs::remove_file(p.gallery.dir.path().join("gone.jpg")).unwrap();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(30));
    p.locked(100);
    assert_eq!(p.uploads(), 1);
    // the unlock finds no file for it, and keeps the other
    p.gallery.listed.lock().unwrap().retain(|l| l.name != "gone.jpg");
    p.gallery.says(|n| n.mark.push('.'));
    p.t.until(&p.t.other, "the other was never filed in", || p.parts() == 1);
    // no device can make a photo of its one part, which goes
    p.t.until(p.d(), "a record stays", || { p.unlocked(); p.records() == 0 });
    let _ = p.d().sync_now();
    crate::photos::read_again(p.d());
    assert_eq!((count(p.d()), p.parts()), (1, 0), "parts left, or a photo of them");
}

#[test]
fn a_run_that_did_not_wait_takes_no_photo_newer_than_itself() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.gallery.has("DCIM/Camera", "new.jpg", &jpeg(30));
    let now = p.now.get() as i64;
    p.gallery.listed.lock().unwrap()[0].modified = now - 5;
    assert_eq!(p.locked_before(100, Some(now - 5)), Ran::Later);
    assert_eq!((p.uploads(), p.left.get()), (1, 0));
    assert_eq!(p.locked(100), Ran::All);
    assert_eq!(p.uploads(), 2);
}

#[test]
fn the_phone_is_told_what_is_left_to_send_by_itself() {
    let p = phone();
    for n in 0..3 { p.gallery.has("DCIM/Camera", &format!("{n}.jpg"), &jpeg(20 + n)); }
    p.gallery.has("Pictures/Screenshots", "shot.png", b"not chosen");
    // before it sends any, as this pass may be cut short
    p.unlocked();
    let plan = p.gallery.plan.lock().unwrap().clone();
    assert!(plan.on && plan.wifi && !plan.charging);
    assert_eq!((plan.files, plan.bytes), (3, (0..3).map(|n| jpeg(20 + n).len() as u64).sum()));
    p.unlocked();
    assert_eq!(p.gallery.plan.lock().unwrap().files, 0);
    p.d().phone_backup_set(&p.gallery, &serde_json::json!({ "on": false })).unwrap();
    p.unlocked();
    assert!(!p.gallery.plan.lock().unwrap().on);
    assert_eq!(p.locked(100), Ran::Off);
}

#[test]
fn a_keystore_that_does_not_answer_sends_nothing_twice() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.locked(100);
    // what was sent while locked is not known now: the unlocked phone waits
    p.gallery.no_key.store(true, std::sync::atomic::Ordering::SeqCst);
    p.unlocked();
    assert_eq!((count(p.d()), p.uploads()), (0, 1));
    p.gallery.no_key.store(false, std::sync::atomic::Ordering::SeqCst);
    p.gallery.says(|n| n.saver = true);
    p.gallery.has("DCIM/Camera", "c.jpg", &jpeg(30));
    assert_eq!(p.locked(100), Ran::Waits, "battery saver");
    p.gallery.says(|n| n.charging = true);
    assert_eq!(p.locked(100), Ran::All);
    assert_eq!(p.uploads(), 2);
}

#[test]
fn a_record_opens_under_its_own_name_and_key_alone() {
    let (a, b) = (Sealing([1; 32].into()), Sealing([2; 32].into()));
    let sealed = a.seal("state", b"kept").unwrap();
    assert_eq!(a.open("state", &sealed).unwrap(), b"kept");
    assert!(a.open("known", &sealed).is_err() && b.open("state", &sealed).is_err());
}

// A large file cut off: eight parts are there, and the last one is missing
fn film(p: &Phone) {
    p.gallery.has("DCIM/Camera", "film.mp4", &vec![7; 8 * commonty_storage::dropped::PART + 5]);
    assert_eq!(p.run(None, &|| p.parts() < 8), Ran::Stopped);
    assert_eq!((p.parts(), p.uploads()), (8, 0));
}

#[test]
fn a_large_file_cut_off_goes_on_across_an_unlock() {
    let p = phone();
    p.unlocked();
    film(&p);
    let half = p.t.store.list("drops/").unwrap();
    p.unlocked();
    // giving it up begins with its name on the list
    let given_up = p.d().with_client(|c| {
        let all = c.drops().unfinished().unwrap();
        Ok(c.filed(&all[0].adder).unwrap().items.contains_key(&all[0].item))
    });
    assert_eq!(given_up, Ok(false));
    p.unlocked();
    assert_eq!(p.t.store.list("drops/").unwrap(), half);
    assert_eq!(count(p.d()), 0, "sent twice");
    assert_eq!(p.gallery.plan.lock().unwrap().files, 1, "the phone goes on by itself");
    assert_eq!(p.locked(100), Ran::All);
    assert_eq!((p.parts(), p.uploads()), (10, 1));
    assert!(half.iter().all(|n| p.t.store.exists(n).unwrap()), "begun again");
}

// whether the film is given up at the next unlock, which begins with its name
// on the list
fn given_up(p: &Phone) -> bool {
    let u = p.d().with_client(|c| Ok(c.drops().unfinished().unwrap().pop().unwrap())).unwrap();
    p.unlocked();
    p.d().with_client(|c| Ok(c.filed(&u.adder).unwrap().items.contains_key(&u.item))).unwrap()
}
// the most this phone's last grant lets it put down
fn may_put(p: &Phone, most: u64) {
    let at = p.d().dir.join("photos/locked/state");
    let mut v: serde_json::Value = serde_json::from_slice(&Key.open("state", &std::fs::read(&at).unwrap()).unwrap()).unwrap();
    assert!(v["may"]["most"].as_u64().unwrap() > most);
    v["may"]["most"] = most.into();
    std::fs::write(&at, Key.seal("state", v.to_string().as_bytes()).unwrap()).unwrap();
}

#[test]
fn a_large_file_the_boxes_have_no_room_for_holds_back_no_other_and_is_given_up() {
    const PART: u64 = commonty_storage::dropped::PART as u64;
    let p = phone();
    p.unlocked();
    p.room.set(10 * PART - PART / 2);
    p.gallery.has("DCIM/Camera", "film.mp4", &vec![7; 12 * PART as usize]);
    assert_eq!((p.locked(100), p.parts()), (Ran::NoBox, 9));
    // what it has sent counts for it until a run finds no room
    assert!(!given_up(&p));
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    assert_eq!((p.locked(100), p.uploads()), (Ran::NoBox, 1));
    p.gallery.has("DCIM/Camera", "c.jpg", &jpeg(30));
    assert_eq!((p.locked(100), p.uploads()), (Ran::NoBox, 2));
    p.t.until(&p.t.other, "the photos were never filed in", || p.uploads() == 0);
    // the page says so, before the open app has sent it
    assert!(p.d().phone_locked_settle(&p.gallery, &Key, p.now.get()));
    assert_eq!(said(&p), serde_json::json!([{ "name": "film.mp4", "why": "room" }]));
    p.t.until(p.d(), "a part stays", || { let _ = p.d().phone_locked_settle(&p.gallery, &Key, p.now.get()); p.parts() == 0 && p.records() == 0 });
    // nor does a locked phone begin it again, with room or not
    p.room.set(u64::MAX);
    assert_eq!((p.locked(100), p.parts()), (Ran::All, 0));
    // and the ordinary backup does
    p.unlocked();
    assert_eq!((count(p.d()), said(&p)), (3, serde_json::json!([])));
    let all = p.d().with_client(|c| Ok(c.list_under("photos/e/"))).unwrap();
    let film = all.iter().filter_map(|e| p.d().photos_original(&serde_json::json!({ "id": &e.name["photos/e/".len()..] })).ok()).find(|(name, _)| name == "film.mp4");
    assert!(film.unwrap().1 == vec![7; 12 * PART as usize], "not the film as it was");
}
// what the page says was given up
fn said(p: &Phone) -> serde_json::Value { p.d().phone_backup_view(&p.gallery).unwrap()["gaveUp"].clone() }

#[test]
fn a_large_file_goes_on_only_while_it_gets_further_and_its_rest_fits() {
    const PART: u64 = commonty_storage::dropped::PART as u64;
    // a week in which no box took more of it
    let p = phone();
    p.unlocked();
    film(&p);
    p.now.set(p.now.get() + 6 * DAY);
    assert!(!given_up(&p));
    p.now.set(p.now.get() + 2 * DAY);
    assert!(p.d().phone_locked_settle(&p.gallery, &Key, p.now.get()));
    assert_eq!(said(&p), serde_json::json!([{ "name": "film.mp4", "why": "away" }]));
    p.t.until(p.d(), "the open app does not send it", || { p.unlocked(); count(p.d()) == 1 });
    assert_eq!(said(&p), serde_json::json!([]));
    // more than the grant lets it put down
    let p = phone();
    p.unlocked();
    film(&p);
    may_put(&p, 8 * PART);
    assert!(given_up(&p));
    // on the list already: another device has dealt with it
    let p = phone();
    p.unlocked();
    film(&p);
    let u = p.d().with_client(|c| Ok(c.drops().unfinished().unwrap().pop().unwrap())).unwrap();
    p.d().by("photos").with_client_mut_bg(|c| c.note_given_up(&u.adder, 4_000_000_000, u.item).map(|_| ()).map_err(|e| e.to_string())).unwrap();
    p.t.until(p.d(), "its record stays", || { p.unlocked(); p.records() == 0 });
}

#[test]
fn a_locked_phone_does_not_begin_what_it_may_not_put_down() {
    let p = phone();
    p.unlocked();
    may_put(&p, 100_000);
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.gallery.has("DCIM/Camera", "film.mp4", &vec![7; 100_001]);
    assert_eq!((p.locked(100), p.parts(), p.uploads()), (Ran::All, 2, 1));
}

#[test]
fn a_file_dated_in_the_future_goes_as_one_of_today() {
    let p = phone();
    p.unlocked();
    p.gallery.says(|n| n.whole = false);
    p.gallery.has("DCIM/Camera", "ahead.jpg", &jpeg(20));
    let now = p.now.get() as i64;
    p.gallery.listed.lock().unwrap()[0].modified = now + 400 * DAY as i64;
    assert_eq!((p.locked_before(100, Some(now)), p.uploads()), (Ran::All, 1));
}

#[test]
fn a_run_ends_while_it_reads_a_large_file_through() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "film.mp4", &vec![7; 8 * commonty_storage::dropped::PART]);
    // the first time it is asked is before it lists anything
    let asked = Cell::new(0);
    assert_eq!(p.run(None, &|| { asked.set(asked.get() + 1); asked.get() < 4 }), Ran::Stopped);
    assert_eq!((asked.get(), p.records(), p.parts()), (4, 0, 0), "read on, or begun");
}

#[test]
fn the_parts_of_an_upload_given_up_go_from_the_boxes() {
    let p = phone();
    p.unlocked();
    // small: the unlocked phone sends it itself
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.run(None, &|| p.parts() == 0);
    assert_eq!(p.parts(), 1);
    p.t.until(p.d(), "a part stays", || { p.unlocked(); p.parts() == 0 });
    assert_eq!(p.records(), 0);
    // large, and its folder let go; then the backup turned off
    for v in [serde_json::json!({ "at": 0, "chosen": false }), serde_json::json!({ "on": false })] {
        p.set(serde_json::json!({ "on": true })).unwrap();
        p.set(serde_json::json!({ "at": 0, "chosen": true })).unwrap();
        film(&p);
        p.set(v).unwrap();
        p.t.until(p.d(), "a large one's parts stay", || { p.unlocked(); p.parts() == 0 });
    }
    // large, and its record is lost: nothing can go on with it
    // (a new grant first, with no film there for the unlocked phone to send)
    p.set(serde_json::json!({ "on": true })).unwrap();
    p.gallery.listed.lock().unwrap().retain(|l| l.name != "film.mp4");
    p.gallery.says(|n| n.mark.push('.'));
    p.unlocked();
    film(&p);
    let record = p.kept().into_iter().find(|f| f.file_name().is_some_and(|n| n.len() == 32)).unwrap();
    std::fs::write(record, b"damaged").unwrap();
    p.set(serde_json::json!({ "on": false })).unwrap();
    p.t.until(p.d(), "nobody's parts stay", || { p.unlocked(); p.parts() == 0 });
    assert_eq!(count(p.d()), 1);
}

#[test]
fn another_device_clears_a_lost_phones_parts_once_its_grant_is_over() {
    for (ends, left) in [(4_000_000_000, 1), (1_000_000_000, 0)] {
        let t = two();
        t.half_sent(ends);
        t.other.photos_file_in();
        assert_eq!(t.left(), left, "{ends}");
    }
}

#[test]
fn a_lost_phones_parts_go_once_a_box_that_was_away_is_back() {
    let t = two();
    t.half_sent(1_000_000_000);
    let (here, away) = (t._w.tmp.path().join("box"), t._w.tmp.path().join("away"));
    std::fs::rename(&here, &away).unwrap();
    t.other.photos_file_in();
    std::fs::rename(&away, &here).unwrap();
    assert_eq!(t.left(), 1);
    t.until(&t.other, "its part stays", || t.left() == 0);
}

#[test]
fn a_turn_ends_though_a_process_being_started_has_its_file_open() {
    let dir = tempfile::tempdir().unwrap();
    let held = turn(dir.path(), true).unwrap().unwrap();
    // as a fork has it until it runs its program
    let _copy = held.0.try_clone().unwrap();
    assert!(turn(dir.path(), false).unwrap().is_none());
    drop(held);
    assert!(turn(dir.path(), false).unwrap().is_some());
}

#[test]
fn a_run_ends_when_the_unlocked_backup_waits_for_its_turn() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "film.mp4", &vec![7; 3 * commonty_storage::dropped::PART + 5]);
    let (dir, waits) = (p.d().dir.clone(), Cell::new(None));
    let ran = p.run(None, &|| {
        if p.parts() == 1 && waits.take().is_none() {
            let d = dir.clone();
            waits.set(Some(std::thread::spawn(move || turn(&d, true).unwrap().is_some())));
            let began = std::time::Instant::now();
            while !crate::photos_locked::wanted(&dir) { assert!(began.elapsed().as_secs() < 20, "it never waited"); std::thread::yield_now(); }
        }
        true
    });
    assert_eq!((ran, p.parts()), (Ran::Busy, 1));
    assert!(waits.take().unwrap().join().unwrap());
    assert_eq!(p.locked(100), Ran::All, "nobody waits any more");
}

// The pass reads the settings after the person's change is begun and before
// it is written
#[test]
fn a_file_begun_while_a_setting_is_written_stops_too() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    let pair = || { let ((tell, told), (answer, wait)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel()); ((tell, wait), told, answer) };
    let ((asks, asked, go), (opens, opened, read)) = (pair(), pair());
    // the phone is asked a second time where the pass proper begins
    *p.gallery.asked.lock().unwrap() = Some((1, asks));
    *p.gallery.opened.lock().unwrap() = Some(opens);
    let (d, gallery, now) = (p.d(), &p.gallery, p.now.get() as i64);
    let choice = d.dir.join("photos/locked/choice");
    std::thread::scope(|s| {
        let (go, read) = (go, read);
        let (begun, now_write) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
        s.spawn(move || d.phone_backup_pass(gallery, now));
        asked.recv().unwrap();
        let set = s.spawn(move || crate::photos_phone::set(d, gallery, &serde_json::json!({ "on": false }), || { begun.0.send(()).unwrap(); now_write.1.recv().unwrap(); }).unwrap());
        // the old choice is gone, and the new setting not there
        begun.1.recv().unwrap();
        assert!(!choice.exists());
        go.send(()).unwrap();
        opened.recv().unwrap();
        now_write.0.send(()).unwrap();
        set.join().unwrap();
        read.send(()).unwrap();
    });
    assert_eq!(count(p.d()), 0);
    p.unlocked();
    assert_eq!(count(p.d()), 0);
}

#[test]
fn a_phone_that_is_no_longer_the_accounts_keeps_nothing_to_send_with() {
    use std::sync::atomic::Ordering::SeqCst;
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.run(None, &|| p.parts() == 0);
    assert!(p.records() == 1 && p.gallery.plan.lock().unwrap().on);
    p.gallery.may_forget.store(true, SeqCst);
    p.d().phone_locked_left(&p.gallery);
    assert_eq!(p.kept(), Vec::<std::path::PathBuf>::new());
    assert!(p.gallery.forgot.load(SeqCst) && !p.gallery.plan.lock().unwrap().on);
    assert_eq!((p.locked(100), p.parts()), (Ran::Off, 1));
}

#[test]
fn a_phone_removed_by_another_device_keeps_nothing_and_makes_nothing_anew() {
    use std::sync::atomic::Ordering::SeqCst;
    let t = two();
    // the phone as the app itself finds it
    let (d, here) = (&t.other, Arc::new(APhone::new()));
    here.says(|n| *n = crate::photos_phone::Now { allowed: "all".into(), unmetered: true, mark: "1".into(), whole: true, ..Default::default() });
    here.may_forget.store(true, SeqCst);
    crate::photos_phone::tests::HERE.lock().unwrap().insert(d.dir.clone(), here.clone());
    let kept = || std::fs::read_dir(d.dir.join("photos/locked")).unwrap().map(|f| f.unwrap()).filter(|f| f.path().is_file()).map(|f| f.file_name()).collect::<Vec<_>>();
    let look = || d.phone_backup_pass(&*here, commonty_app_device::device::now() as i64);
    d.phone_backup_set(&*here, &serde_json::json!({ "on": true })).unwrap();
    look();
    assert!(!kept().is_empty() && here.plan.lock().unwrap().on);
    let me = d.with_client(|c| Ok(c.device_key().public())).unwrap();
    t.laptop.sync_now().unwrap().unwrap();
    t.laptop.with_client_mut(|c| {
        let id = c.account().devices().iter().find(|m| m.sign == me).map(|m| format!("{:x}", m.id)).unwrap();
        c.revoke(&id).map(|_| ()).map_err(|e| e.to_string())
    }).unwrap();
    assert!(d.sync_now().unwrap().is_err());
    assert_eq!(kept(), Vec::<std::ffi::OsString>::new());
    assert!(here.forgot.load(SeqCst) && !here.plan.lock().unwrap().on);
    // a look before the app has locked
    assert!(d.photos_unlocked().is_ok());
    look();
    assert_eq!(kept(), Vec::<std::ffi::OsString>::new());
    assert!(!here.plan.lock().unwrap().on);
}

#[test]
fn what_was_sent_is_kept_for_a_locked_phone_without_a_name() {
    let p = phone();
    p.gallery.has("DCIM/Camera", "IMG_7.jpg", &jpeg(10));
    p.unlocked();
    let plain = Key.open("known", &std::fs::read(p.d().dir.join("photos/locked/known")).unwrap()).unwrap();
    assert_eq!(plain.len(), 32 + 16, "one file");
    assert!(!plain.windows(5).any(|w| w == b"IMG_7"));
    assert_eq!(p.locked(100), Ran::All);
    // gone from the gallery, and back out of the phone's trash: not new
    let was = std::mem::take(&mut *p.gallery.listed.lock().unwrap());
    p.gallery.says(|n| n.mark.push('.'));
    p.unlocked();
    *p.gallery.listed.lock().unwrap() = was;
    assert_eq!((p.locked(100), p.parts()), (Ran::All, 0));
}

// What the person lets go of is not sent by the locked phone, from the moment
// it is said to be saved
#[test]
fn a_backup_turned_off_during_a_pass_sends_nothing_while_locked() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "a.jpg", &jpeg(10));
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.during(|| {
        p.set(serde_json::json!({ "on": false })).unwrap();
        // at once, and not at the next pass
        assert!(!p.gallery.plan.lock().unwrap().on);
        p.d().lock(commonty_app_core::lock::Why::Asked);
    });
    assert_eq!(p.locked(100), Ran::Off);
    assert_eq!(p.parts(), 0);
}

#[test]
fn a_folder_or_network_let_go_of_during_a_pass_is_not_sent_from_while_locked() {
    let p = phone();
    p.gallery.has("Pictures/Trip", "t.jpg", &jpeg(10));
    p.unlocked();
    let v = p.set(serde_json::json!({ "at": 1, "chosen": true })).unwrap();
    assert_eq!(v["folders"][0]["on"], true, "{v}");
    p.unlocked();
    for (n, folder) in [(0, "DCIM/Camera"), (1, "Pictures/Trip"), (2, "Pictures/Trip")] { p.gallery.has(folder, &format!("{n}.jpg"), &jpeg(20 + n)); }
    p.gallery.says(|n| n.unmetered = false);
    p.set(serde_json::json!({ "wifi": false })).unwrap();
    p.during(|| {
        p.set(serde_json::json!({ "wifi": true })).unwrap();
        p.set(serde_json::json!({ "at": 1, "chosen": false })).unwrap();
        p.d().lock(commonty_app_core::lock::Why::Asked);
    });
    assert_eq!(p.locked(100), Ran::Waits, "not on Wi-Fi");
    assert_eq!(p.parts(), 0);
    p.gallery.says(|n| n.unmetered = true);
    assert_eq!(p.locked(100), Ran::All);
    assert!(p.uploads() <= 1, "the camera's alone");
}

#[test]
fn a_folder_is_sent_from_while_locked_only_once_it_is_on_the_list() {
    let p = phone();
    p.unlocked();
    // turned up since the choice was kept
    p.gallery.has("Pictures/Screenshots", "shot.png", b"not chosen");
    p.gallery.has("DCIM/Other", "other.jpg", &jpeg(30));
    assert_eq!(p.locked(100), Ran::All);
    assert_eq!(p.parts(), 0);
    // the camera's own is one of the list, and is turned off as any other
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    p.set(serde_json::json!({ "at": 0, "chosen": false })).unwrap();
    assert_eq!(p.locked(100), Ran::All);
    assert!(p.t.store.list("drops/").unwrap().iter().filter(|n| n.ends_with("/header")).count() <= 1, "DCIM/Other at most");
}

#[test]
fn a_large_file_on_its_way_stops_when_the_choice_changes_and_is_not_gone_on_with() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "film.mp4", &vec![7; 3 * commonty_storage::dropped::PART + 5]);
    let changes = |v: serde_json::Value| {
        let (asked, before) = (Cell::new(false), p.parts());
        p.run(None, &|| {
            if p.parts() > before && !asked.replace(true) { p.set(v.clone()).unwrap(); }
            true
        })
    };
    assert_eq!(changes(serde_json::json!({ "at": 0, "chosen": false })), Ran::Stopped);
    assert_eq!((p.parts(), p.uploads()), (1, 0));
    // nor by the next run, while the folder is not chosen
    p.locked(100);
    assert_eq!(p.parts(), 1);
    p.set(serde_json::json!({ "at": 0, "chosen": true })).unwrap();
    assert_eq!(changes(serde_json::json!({ "on": false })), Ran::Stopped);
    assert_eq!((p.parts(), p.uploads()), (2, 0));
    assert_eq!(p.locked(100), Ran::Off);
}

#[test]
fn a_crash_while_the_choice_is_saved_sends_nothing() {
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    // what the disk has once the old choice is gone and no more was written
    let r = crate::photos_locked::chosen_anew(p.d(), &p.gallery, || {
        assert_eq!(p.locked(100), Ran::Off);
        Err("no room".into())
    });
    assert!(r.is_err());
    assert_eq!(p.parts(), 0);
    // the setting was not changed, and holds again
    assert_eq!(p.locked(100), Ran::All);
    assert_eq!(p.uploads(), 1);
}

#[test]
fn a_choice_that_cannot_be_kept_leaves_no_older_one() {
    use std::sync::atomic::Ordering::SeqCst;
    let p = phone();
    p.unlocked();
    p.gallery.has("DCIM/Camera", "b.jpg", &jpeg(20));
    // it can't be sealed: none is there
    p.gallery.no_key.store(true, SeqCst);
    p.set(serde_json::json!({ "charging": true })).unwrap();
    assert_eq!(p.locked(100), Ran::Off);
    p.gallery.no_key.store(false, SeqCst);
    p.unlocked();
    // the old record can't be taken away: a folder stands in its place
    let choice = p.d().dir.join("photos/locked/choice");
    std::fs::rename(&choice, choice.with_extension("was")).unwrap();
    std::fs::create_dir_all(choice.join("in the way")).unwrap();
    // nor the key: then it is not saved, and the person is told
    assert!(p.set(serde_json::json!({ "on": false })).is_err());
    assert_eq!(p.d().phone_backup_view(&p.gallery).unwrap()["on"], true);
    // the key goes, and the phone's jobs with it: now it holds
    p.gallery.may_forget.store(true, SeqCst);
    assert_eq!(p.set(serde_json::json!({ "on": false })).unwrap()["on"], false);
    assert!(p.gallery.forgot.load(SeqCst) && !p.gallery.plan.lock().unwrap().on);
    assert_eq!(p.parts(), 0);
}

// The unlocked phone's own sending: a file on its way stops, and is no photo
#[test]
fn a_file_the_unlocked_phone_has_begun_stops_and_is_no_photo() {
    use crate::photos::Bring;
    use commonty_photos_store::{library::Upload, Added};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let p = phone();
    p.unlocked();
    // a picture with 20 MB after its end
    let mut bytes = jpeg(77);
    blake3::Hasher::new().finalize_xof().fill({ let n = bytes.len(); bytes.resize(n + (20 << 20), 0); &mut bytes[n..] });
    let up = |name: &str| Bring::Whole(Upload { name: name.into(), bytes: bytes.clone(), from: None, modified: 1_700_000_000, given: Default::default() });
    let stored = || p.t.store.list("pieces/").unwrap().iter().map(|n| p.t.store.get(n).unwrap().len()).sum::<usize>();
    let before = stored();
    // stopped in the middle, asked between two reads of it; straight to the
    // boxes, and where it is saved on the phone first
    for here in [false, true] {
        let asked = Arc::new(AtomicUsize::new(0));
        let n = asked.clone();
        let went = p.d().photos_bring_while(vec![up("large.jpg")], true, here, Arc::new(move || n.fetch_add(1, SeqCst) < 4));
        assert!(went.map_or(true, |w| matches!(w.0[0].0, Added::Failed(_))));
        assert!(asked.load(SeqCst) > 4, "stopped before it was under way");
        assert_eq!(count(p.d()), 0);
    }
    for _ in 0..2 { for d in [p.d(), &*p.t.other] { let _ = d.sync_now(); crate::photos::read_again(d); } }
    assert_eq!((count(p.d()), count(&p.t.other)), (0, 0));
    assert!(stored() - before < bytes.len(), "all of it went up");
    // and nothing of the half one is in the way of the whole
    assert!(matches!(p.d().photos_bring_with(vec![up("large.jpg")], true).unwrap().0[0].0, Added::Entry { .. }));
    assert_eq!(count(p.d()), 1);
}

// Saved on the phone before "off" it is the library's, and goes on to the
// boxes; after "off" none is taken in
#[test]
fn a_photo_in_the_library_before_off_still_goes_up_and_none_is_taken_in_after() {
    use crate::photos::Bring;
    use commonty_photos_store::library::Upload;
    let p = phone();
    p.unlocked();
    let up = Upload { name: "before.jpg".into(), bytes: jpeg(50), from: None, modified: 1_700_000_000, given: Default::default() };
    p.d().photos_bring_while(vec![Bring::Whole(up)], true, true, Arc::new(|| true)).unwrap();
    assert_eq!(count(p.d()), 1, "in the library");
    p.gallery.has("DCIM/Camera", "after.jpg", &jpeg(60));
    // off while the next one is being read
    p.during(|| { p.set(serde_json::json!({ "on": false })).unwrap(); });
    p.unlocked();
    p.t.until(&p.t.other, "the photo saved before never came", || { let _ = p.d().sync_now(); let _ = p.t.other.sync_now(); crate::photos::read_again(&p.t.other); count(&p.t.other) == 1 });
    assert_eq!((count(p.d()), p.parts()), (1, 0));
}
