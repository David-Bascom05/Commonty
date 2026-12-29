//! A photo is never lost, whatever stops the phone and wherever
//! (docs/design/add-key.md): every point at which a run while locked, the
//! unlock after it or the filing touches the phone's disk, its gallery or a
//! box is stopped at, one after the other, in each way there is. Afterwards
//! the phone goes on as it would, and the photo is in the library once
use crate::e2e::APhone;
use crate::e2e_filing::*;
use crate::e2e_locked::Key;
use crate::photos_filing::PhotosFilingExt;
use crate::photos_locked::{run, Keys, PhotosLockedExt, To};
use crate::photos_phone::{Listed, Now, Phone, Picking};
use crate::prelude::*;
use commonty_app_core::lock::Why;
use commonty_app_device::device::now;
use commonty_app_device::testing::PIN;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::sending::DropBox;
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// Android ends the process just before the point
    KilledBefore,
    /// and just after it: what was written or sent is there, unheard of
    KilledAfter,
    /// no box answers from there on
    NoNetwork,
    /// a box got it and its answer was lost, and none answers from there on
    AnswerLost,
    /// told to end: the app was unlocked, or Android's time for it is over
    Ended,
}
const HOWS: [How; 5] = [How::KilledBefore, How::KilledAfter, How::NoNetwork, How::AnswerLost, How::Ended];

// counts the points, and stops at one
#[derive(Clone)]
struct Stop { at: usize, how: How, met: Arc<AtomicUsize> }
struct Killed;
impl Stop {
    fn new(at: usize, how: How) -> Stop { Stop { at, how, met: Arc::default() } }
    fn over(&self) -> bool { self.met.load(SeqCst) > self.at }
    fn point<T>(&self, f: impl FnOnce() -> T) -> T {
        let here = self.met.fetch_add(1, SeqCst) == self.at;
        // no message of a panic: it is a process that is gone
        if here && self.how == How::KilledBefore { std::panic::resume_unwind(Box::new(Killed)) }
        let r = f();
        if here && self.how == How::KilledAfter { std::panic::resume_unwind(Box::new(Killed)) }
        r
    }
    fn net<T>(&self, f: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
        let gone = || Err(std::io::ErrorKind::TimedOut.into());
        if self.over() && matches!(self.how, How::NoNetwork | How::AnswerLost) { return gone(); }
        let r = self.point(f);
        match self.how {
            How::AnswerLost if self.over() => gone(),
            _ => r,
        }
    }
    // whether it was killed; what is not our stop goes on as a panic
    fn run(&self, f: impl FnOnce()) {
        if let Err(e) = catch_unwind(AssertUnwindSafe(f)) { if !e.is::<Killed>() { std::panic::resume_unwind(e) } }
    }
}

// each file kept is sealed before it is written and opened after it is read
struct Sealing(Stop);
impl Keys for Sealing {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String> { self.0.point(|| Key.seal(plain)) }
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, String> { self.0.point(|| Key.open(sealed)) }
}
struct Box_(DirStore, Stop);
impl DropBox for Box_ {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.1.net(|| {
            if self.0.exists(name)? && self.0.get(name)? != bytes { return Err(std::io::ErrorKind::AlreadyExists.into()); }
            self.0.put(name, bytes)
        })
    }
    fn whole(&self, name: &str, _: u64, hash: &[u8; 32]) -> std::io::Result<bool> {
        self.1.net(|| Ok(self.0.get(name).is_ok_and(|b| blake3::hash(&b).as_bytes() == hash)))
    }
}
struct Stopping<'a>(&'a APhone, Stop);
impl Phone for Stopping<'_> {
    fn keys(&self) -> Option<&dyn Keys> { None }
    fn now(&self) -> Result<Now, String> { self.1.point(|| self.0.now()) }
    fn list(&self) -> Result<Vec<Listed>, String> { self.1.point(|| self.0.list()) }
    fn open(&self, uri: &str) -> Picking { self.1.point(|| self.0.open(uri)) }
}

struct World { t: Two, gallery: APhone, sent: Vec<Vec<u8>> }
impl World {
    fn new() -> World {
        let t = two();
        let gallery = APhone { dir: tempfile::tempdir().unwrap(), listed: Default::default(), now: Default::default(), lists: Default::default(), opened: Default::default() };
        gallery.says(|n| *n = Now { allowed: "all".into(), unmetered: true, charging: false, mark: "1".into(), whole: true });
        t.laptop.phone_backup_set(&gallery, &json!({ "on": true })).unwrap();
        let w = World { t, gallery, sent: vec![] };
        w.look();
        w
    }
    // what the unlocked phone does at each look (lib.rs, after_unlock)
    fn look(&self) {
        self.t.laptop.phone_backup_pass(&self.gallery, now() as i64);
        self.t.laptop.photos_file_in();
    }
    // a new photo, of one part or of two
    fn taken(&mut self, parts: usize) {
        let n = self.sent.len();
        let mut b = jpeg((n * 7 % 251) as u8);
        b.extend((n as u32).to_le_bytes());
        if parts == 2 { b.resize(commonty_storage::dropped::PART + 1000, 7); }
        self.gallery.has("DCIM/Camera", &format!("{n}.jpg"), &b);
        self.sent.push(b);
    }
    fn locked(&self, stop: &Stop) {
        let folder = self.t._w.tmp.path().join("box");
        let reach = |to: &To| -> Vec<(u64, Box<dyn DropBox>)> { to.boxes.iter().map(|(p, _)| (*p, Box::new(Box_(DirStore::open(&folder).unwrap(), stop.clone())) as Box<dyn DropBox>)).collect() };
        let going = || stop.how != How::Ended || !stop.over();
        stop.run(|| { let _ = run(&self.t.laptop.dir, &Sealing(stop.clone()), &Stopping(&self.gallery, stop.clone()), &reach, now(), &going); });
    }
    // looks until every photo taken is there: once, and as it was
    fn all_there(&self, what: &str) {
        let began = std::time::Instant::now();
        let there = || count(&self.t.laptop) as usize;
        while there() < self.sent.len() {
            assert!(began.elapsed() < std::time::Duration::from_secs(20), "{what}: a photo is lost, {} of {}", there(), self.sent.len());
            self.look();
        }
        assert_eq!(there(), self.sent.len(), "{what}: there twice");
    }
    // the phone is through with them too, with no record of any left
    fn settled(&self, what: &str) {
        let began = std::time::Instant::now();
        let records = || std::fs::read_dir(self.t.laptop.dir.join("photos/locked")).unwrap().flatten().filter(|f| f.file_name().len() == 32).count();
        while records() > 0 {
            assert!(began.elapsed() < std::time::Duration::from_secs(20), "{what}: the phone never settles it");
            self.look();
        }
    }
    // each upload still at the box: on the list of those filed in, in the
    // library, and both its files read back from the box
    fn left(&self) -> Vec<(bool, bool, String)> {
        let d = &self.t.laptop;
        let drops = d.with_client(|c| Ok(c.drops())).unwrap();
        drops.waiting().iter().map(|w| {
            let on_list = d.with_client(|c| c.filed(&w.adder).map(|f| f.items.contains_key(&w.item)).map_err(|e| e.to_string())).unwrap();
            let kept = crate::photos::library_of(d).unwrap().read().kept_in(&crate::photos_filing::photo_id(w));
            let back = kept.as_ref().map(|f| d.with_client(|c| c.read_back(f).map(|w| w.is_some()).map_err(|e| e.to_string())));
            (on_list, kept.is_some(), format!("{back:?} may clear {:?}", d.with_client(|c| c.may_clear(&w.adder, &w.item).map(|l| l.is_some()).map_err(|e| e.to_string()))))
        }).collect()
    }
    // at the end, when each photo sent was cleared from the box too
    fn whole(&self) {
        let began = std::time::Instant::now();
        while self.t.store.list("drops/").unwrap().iter().any(|n| n.ends_with("/header")) {
            assert!(began.elapsed() < std::time::Duration::from_secs(20), "left at the box: {:?}, unsent {:?}, sending {}, its last error {:?}", self.left(),
                self.t.laptop.with_client(|c| Ok((c.unsent(), c.waiting_uploads()))), self.t.laptop.uploading(), self.t.laptop.sender.status().error);
            self.look();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(count(&self.t.laptop) as usize, self.sent.len(), "there twice once cleared");
        let mut want: Vec<[u8; 32]> = self.sent.iter().map(|b| *blake3::hash(b).as_bytes()).collect();
        let mut got: Vec<[u8; 32]> = originals(&self.t.laptop).iter().map(|b| *blake3::hash(b).as_bytes()).collect();
        want.sort();
        got.sort();
        assert!(got == want, "not byte for byte");
    }
}

fn originals(d: &commonty_app_device::device::Device) -> Vec<Vec<u8>> {
    let ask = |v: Value| d.photos(&v).unwrap();
    let months: Vec<Value> = ask(json!({ "do": "summary" })).as_array().unwrap().iter().map(|m| m["month"].clone()).collect();
    let all: Vec<Value> = months.into_iter().flat_map(|m| ask(json!({ "do": "month", "month": m })).as_array().unwrap().clone()).collect();
    all.iter().map(|e| d.photos_original(&json!({ "id": e["id"] })).unwrap().1).collect()
}

// a run is stopped at each point it has, until one has no such point
fn at_every_point(w: &mut World, how: How, mut stopped: impl FnMut(&mut World, &Stop)) -> usize {
    let began = std::time::Instant::now();
    for at in 0.. {
        assert!(at < 200, "no end of points");
        let stop = Stop::new(at, how);
        stopped(w, &stop);
        w.all_there(&format!("{how:?} at {at}"));
        w.settled(&format!("{how:?} at {at}"));
        if !stop.over() { eprintln!("{how:?}: {at} points in {:?}", began.elapsed()); return at; }
    }
    unreachable!()
}

#[test]
fn photos_stopped_at_any_point_while_locked_is_in_the_library_once() {
    let mut w = World::new();
    for (how, parts) in HOWS.into_iter().flat_map(|h| [(h, 1), (h, 2)]) {
        // the unlock comes right after
        let points = at_every_point(&mut w, how, |w, stop| { w.taken(parts); w.locked(stop); });
        assert!(points > 10, "{how:?}: {points} points only");
    }
    w.whole();
}

#[test]
fn photos_stopped_and_gone_on_with_while_locked_is_in_the_library_once() {
    let mut w = World::new();
    for how in HOWS {
        // another run while still locked, itself stopped at the same point
        at_every_point(&mut w, how, |w, stop| { w.taken(1); w.locked(stop); w.locked(&Stop::new(stop.at, stop.how)); w.locked(&Stop::new(usize::MAX, how)); });
    }
    w.whole();
}

#[test]
fn photos_stopped_at_any_point_of_the_unlock_after_it_is_in_the_library_once() {
    let mut w = World::new();
    for how in [How::KilledBefore, How::KilledAfter] {
        // one sent whole and one half sent: both are settled at the unlock
        at_every_point(&mut w, how, |w, stop| {
            w.taken(1);
            w.locked(&Stop::new(usize::MAX, how));
            w.taken(1);
            w.locked(&Stop::new(9, How::NoNetwork));
            stop.run(|| { w.t.laptop.phone_locked_settle(&Sealing(stop.clone()), now()); });
        });
    }
    w.whole();
}

#[test]
fn photos_locked_at_any_moment_of_the_filing_is_in_the_library_once() {
    let mut w = World::new();
    // 0 to 200 ms after it began: a filing takes about 50
    for ms in (0..40).map(|n| n * 5) {
        w.taken(1);
        w.locked(&Stop::new(usize::MAX, How::Ended));
        let d = w.t.laptop.clone();
        let filing = std::thread::spawn(move || d.photos_file_in());
        std::thread::sleep(std::time::Duration::from_millis(ms));
        w.t.laptop.lock(Why::Asked);
        // the lock ends it by itself, before any unlock
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !filing.is_finished() {
            assert!(std::time::Instant::now() < end, "locked {ms} ms into the filing: it never ended");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        filing.join().unwrap();
        w.t.laptop.unlock(Some(PIN)).unwrap();
        // the app starts it at each unlock
        let sending = w.t.laptop.clone();
        std::thread::spawn(move || sending.upload_loop());
        w.all_there(&format!("locked {ms} ms into the filing"));
    }
    w.whole();
}

#[test]
fn photos_whose_record_on_the_phone_is_damaged_or_gone_are_in_the_library_once() {
    let mut w = World::new();
    let all = usize::MAX;
    for damaged in [true, false] {
        for state in [true, false] {
            // one sent whole and one half sent
            for sent in [all, 9] {
                w.taken(1);
                w.locked(&Stop::new(sent, How::NoNetwork));
                for f in std::fs::read_dir(w.t.laptop.dir.join("photos/locked")).unwrap().flatten() {
                    if !f.path().is_file() || (f.file_name() == "state") != state { continue; }
                    // as it reads too when the phone's key is gone
                    if damaged { std::fs::write(f.path(), b"another key's").unwrap() } else { std::fs::remove_file(f.path()).unwrap() }
                }
                let what = format!("damaged {damaged}, state {state}, {sent} points");
                w.all_there(&what);
                w.settled(&what);
            }
        }
    }
    w.whole();
}
