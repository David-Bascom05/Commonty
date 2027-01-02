//! When an original may go, and how one comes back: each attack named in
//! docs/design/photos-records.md, Attacked before it was built.
mod common;
use common::{device, jpeg, Device, Mem};
use commonty_photos_store::letting::{Freed, Old, Originals, There};
use commonty_photos_store::library::{Added, Given, Upload};
use commonty_photos_store::parts::{Needs, Part, Stays};
use commonty_photos_store::{Blobs, Photos};
use commonty_records_store::app::{Kept, Set, Table, Text};
use std::collections::BTreeSet;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Mutex;
use tempfile::TempDir;

const T: i64 = 1_700_000_000;
const DAY: i64 = 86_400;
const ENTRIES: Table = Table::new("photos.entries", 1);
type Id = [u8; 32];

fn up(name: &str, bytes: Vec<u8>) -> Upload { Upload { name: name.into(), bytes, from: None, modified: T, given: Given::default() } }
fn add(p: &mut Photos, b: &dyn Blobs, seed: u32) -> Id {
    match &p.add(b, vec![up(&format!("{seed}.jpg"), jpeg(seed))], T).unwrap()[0] { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }
}
fn delete(p: &mut Photos, b: &dyn Blobs, id: &Id, now: i64) {
    p.change(b, id, now, |l| l.trash(id, now)).unwrap();
    assert_eq!(p.purge(b, now, true, true).unwrap(), 1);
}
fn run(p: &Photos, b: &dyn Originals, now: i64) -> Result<Freed, String> { p.letting().run(b, now) }
/// A pass each day, from `from` for `days`; how many originals went, and when the first did.
fn daily(p: &Photos, b: &dyn Originals, from: i64, days: i64) -> (usize, Option<i64>) {
    let (mut n, mut first) = (0, None);
    for day in 0..=days {
        let went = run(p, b, from + day * DAY).unwrap().originals;
        if went > 0 { first.get_or_insert(day); }
        n += went;
    }
    (n, first)
}
fn originals(b: &Mem) -> usize { b.names().iter().filter(|n| n.starts_with("photos/o/")).count() }

struct Two { b: Mem, one: Device, two: Device }
fn two() -> Two {
    let b = Mem::default();
    let (one, two) = (device(&b, &b.world.dir()), device(&b, &b.world.dir()));
    Two { one, two, b }
}

#[test]
fn an_original_goes_after_cores_hold_and_only_with_everybody_heard() {
    let Two { b, mut one, .. } = two();
    let (x, y) = (add(&mut one, &b, 1), add(&mut one, &b, 2));
    delete(&mut one, &b, &x, T);
    b.deaf.store(true, SeqCst);
    assert_eq!(daily(&one, &b, T, 60), (0, None), "not everybody was heard");
    b.deaf.store(false, SeqCst);
    b.half.store(true, SeqCst);
    assert_eq!(run(&one, &b, T + 61 * DAY).unwrap().originals, 0, "nor at the one sync that counts");
    b.half.store(false, SeqCst);
    assert_eq!(run(&one, &b, T + 61 * DAY).unwrap(), Freed { originals: 1, ..Freed::default() });
    assert_eq!(originals(&b), 1);
    assert_eq!(one.original(&b, &y, false).unwrap(), jpeg(2));

    let Two { b, mut one, .. } = two();
    let x = add(&mut one, &b, 1);
    delete(&mut one, &b, &x, T);
    assert_eq!(daily(&one, &b, T, 60), (1, Some(33)));
}

#[test]
fn a_twin_keeps_the_original() {
    let Two { b, mut one, .. } = two();
    let (x, y) = (add(&mut one, &b, 1), add(&mut one, &b, 1));
    assert_eq!(originals(&b), 1);
    delete(&mut one, &b, &x, T);
    assert_eq!(daily(&one, &b, T, 60).0, 0);
    delete(&mut one, &b, &y, T + 60 * DAY);
    assert_eq!(daily(&one, &b, T + 60 * DAY, 32).0, 0, "counted from the later");
    assert_eq!(daily(&one, &b, T + 93 * DAY, 1).0, 1);
}

// its words came and where it is did not, or a later version put it somewhere
// this one does not know
#[test]
fn a_doubt_is_needed() {
    let Two { b, mut one, .. } = two();
    let (x, y) = (add(&mut one, &b, 1), add(&mut one, &b, 2));
    let app = b.world.home(&one.dir).app("photos");
    let r = |id: &Id| -> [u8; 16] { id[..16].try_into().unwrap() };
    let held = Set::new("in");
    app.edit(&ENTRIES, |e| {
        // nowhere, and nobody says it was deleted
        for m in ["library", "kept"] { e.remove(r(&x), held, m); }
        for m in ["library", "kept"] { e.remove(r(&y), held, m); }
        e.add(r(&y), held, "vault");
        e.put(r(&y), Text::new("gone"), "1 someone");
    }).unwrap();
    one.refresh(&b).unwrap();
    assert!(one.library().get(&x).is_some_and(|i| i.trashed.is_none()) && one.library().get(&y).is_some());
    assert_eq!(daily(&one, &b, T, 60).0, 0);

    // a record of no form known here stops the pass for every original
    let z = add(&mut one, &b, 3);
    delete(&mut one, &b, &z, T);
    app.edit(&ENTRIES, |e| e.put([7; 16], Text::new("file"), "not a file")).unwrap();
    assert!(run(&one, &b, T).is_err());
    one.refresh(&b).unwrap();
    assert_eq!(one.unread(), 1);
}

#[test]
fn never_leans_on_a_deleted_original() {
    let Two { b, mut one, mut two, .. } = two();
    let x = add(&mut one, &b, 1);
    two.refresh(&b).unwrap();
    delete(&mut one, &b, &x, T);
    let y = add(&mut one, &b, 1);
    assert_eq!(originals(&b), 2, "a file of its own");
    // the other leaned on it before it heard: then both need it
    let z = add(&mut two, &b, 1);
    two.refresh(&b).unwrap();
    assert_eq!(daily(&two, &b, T, 60).0, 0);
    delete(&mut two, &b, &z, T + 60 * DAY);
    assert_eq!(daily(&two, &b, T + 60 * DAY, 60).0, 1);
    one.refresh(&b).unwrap();
    assert_eq!(one.original(&b, &y, false).unwrap(), jpeg(1));
}

/// Storage in which something happens the moment a pass asks for the last time
struct Then<'a> { b: &'a Mem, then: Mutex<Option<Box<dyn FnOnce() + Send + 'a>>> }
impl Blobs for Then<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.b.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.b.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.b.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.b.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}
impl Originals for Then<'_> {
    fn heard_all(&self) -> bool { self.b.heard_all() }
    fn heard(&self) -> bool { if let Some(f) = self.then.lock().unwrap().take() { f() } self.b.heard() }
    fn needs(&self) -> Result<Needs, String> { self.b.needs() }
    fn versions(&self, n: &str) -> Result<Vec<There>, String> { self.b.versions(n) }
    fn let_go(&self, n: &str, v: &str) -> Result<bool, String> { self.b.let_go(n, v) }
    fn history(&self, n: &str) -> Result<Vec<Old>, String> { self.b.history(n) }
    fn old_range(&self, n: &str, v: &str, o: u64, l: u64) -> Result<Vec<u8>, String> { self.b.old_range(n, v, o, l) }
    fn put_back(&self, n: &str, v: &str) -> Result<(), String> { self.b.put_back(n, v) }
}

#[test]
fn frees_only_what_it_judged() {
    let Two { b, mut one, .. } = two();
    let x = add(&mut one, &b, 1);
    let name = b.names().into_iter().find(|n| n.starts_with("photos/o/")).unwrap();
    delete(&mut one, &b, &x, T);
    assert_eq!(daily(&one, &b, T, 32).0, 0);
    let at = Then { b: &b, then: Mutex::new(Some(Box::new(|| b.put(&name, b"stored a moment ago").unwrap()))) };
    assert_eq!(run(&one, &at, T + 40 * DAY).unwrap().originals, 0);
    assert_eq!(b.get(&name).unwrap(), b"stored a moment ago");
}

#[test]
fn put_back_while_it_frees() {
    let Two { b, mut one, .. } = two();
    let (x, y) = (add(&mut one, &b, 1), add(&mut one, &b, 2));
    delete(&mut one, &b, &x, T);
    delete(&mut one, &b, &y, T);
    assert_eq!(daily(&one, &b, T, 32).0, 0);
    let app = b.world.home(&one.dir).app("photos");
    let back = || app.edit(&ENTRIES, |e| for m in ["library", "kept"] { e.add(x[..16].try_into().unwrap(), Set::new("in"), m); }).unwrap();
    let at = Then { b: &b, then: Mutex::new(Some(Box::new(back))) };
    assert_eq!(run(&one, &at, T + 40 * DAY).unwrap().originals, 1, "the other one's alone");
    one.refresh(&b).unwrap();
    assert_eq!(one.original(&b, &x, false).unwrap(), jpeg(1));
}

#[test]
fn a_date_to_come_frees_nothing() {
    let Two { b, mut one, mut two, .. } = two();
    let (x, y) = (add(&mut one, &b, 1), add(&mut one, &b, 2));
    two.refresh(&b).unwrap();
    delete(&mut one, &b, &x, T);
    delete(&mut two, &b, &y, T + 30_000 * DAY);
    b.world.sync_all();
    for day in 0..60 { assert!(run(&one, &b, T + day * DAY).is_err()); }
    assert_eq!(originals(&b), 2);
}

#[test]
fn trash_is_watched() {
    let Two { b, mut one, mut two, .. } = two();
    let x = add(&mut one, &b, 1);
    two.refresh(&b).unwrap();
    // by a clock of 1999
    two.change(&b, &x, 900_000_000, |l| l.trash(&x, 900_000_000)).unwrap();
    one.refresh(&b).unwrap();
    for day in 0..30 { assert_eq!(one.purge(&b, T + day * DAY, false, false).unwrap(), 0, "day {day}"); }
    assert_eq!(one.purge(&b, T + 30 * DAY, false, false).unwrap(), 1);
    // this device's own clock a year ahead: one look counts three days at most
    let y = add(&mut one, &b, 2);
    one.change(&b, &y, T, |l| l.trash(&y, T)).unwrap();
    assert_eq!(one.purge(&b, T, false, false).unwrap(), 0);
    assert_eq!(one.purge(&b, T + 365 * DAY, false, false).unwrap(), 0);
}

#[test]
fn the_watch_lost_starts_anew() {
    let Two { b, mut one, .. } = two();
    let x = add(&mut one, &b, 1);
    delete(&mut one, &b, &x, T);
    assert_eq!(daily(&one, &b, T, 32).0, 0);
    let watch = std::fs::read_dir(&one.dir).unwrap().map(|e| e.unwrap().path()).find(|p| p.file_name().unwrap().to_string_lossy().contains("watch_gone")).unwrap();
    std::fs::write(watch, b"damaged").unwrap();
    assert_eq!(daily(&one, &b, T + 33 * DAY, 32).0, 0);
    assert_eq!(daily(&one, &b, T + 66 * DAY, 1).0, 1);
}

#[test]
fn an_empty_store_frees_nothing() {
    let Two { b, mut one, .. } = two();
    add(&mut one, &b, 1);
    let (other, d) = (Mem::default(), TempDir::new().unwrap());
    let empty = device(&other, d.path());
    assert_eq!(daily(&empty, &b, T, 60).0, 0);
    assert_eq!(originals(&b), 1);
}

// neither knew of the other, and the clocks are years apart: it stays
#[test]
fn a_putting_back_that_did_not_know_of_the_deletion_stands() {
    for first in [true, false] {
        let Two { b, mut one, mut two, .. } = two();
        let x = add(&mut one, &b, 1);
        one.change(&b, &x, T, |l| l.trash(&x, T)).unwrap();
        two.refresh(&b).unwrap();
        let back = |two: &mut Device| two.change(&b, &x, T - 3000 * DAY, |l| l.restore(&x)).unwrap();
        if first { back(&mut two); }
        assert_eq!(one.purge(&b, T + DAY, true, false).unwrap(), 1);
        if !first { back(&mut two); }
        one.refresh(&b).unwrap();
        two.refresh(&b).unwrap();
        for p in [&one, &two] { assert!(p.library().get(&x).unwrap().trashed.is_none()); }
        assert_eq!(daily(&one, &b, T, 60).0, 0);
    }
}

// its new days in Trash are not ended by who deleted it from the time before
#[test]
fn one_put_back_and_in_trash_again_is_not_deleted_by_who_knew_of_neither() {
    let Two { b, mut one, mut two, .. } = two();
    let x = add(&mut one, &b, 1);
    one.change(&b, &x, T, |l| l.trash(&x, T)).unwrap();
    two.refresh(&b).unwrap();
    two.change(&b, &x, T + DAY, |l| l.restore(&x)).unwrap();
    two.change(&b, &x, T + 2 * DAY, |l| l.trash(&x, T + 2 * DAY)).unwrap();
    assert_eq!(one.purge(&b, T + 3 * DAY, true, false).unwrap(), 1);
    one.refresh(&b).unwrap();
    two.refresh(&b).unwrap();
    for p in [&one, &two] { assert_eq!(p.library().get(&x).unwrap().trashed, Some(T + 2 * DAY)); }
    assert_eq!(daily(&one, &b, T, 60).0, 0);
}

#[test]
fn a_device_long_away_puts_back_and_the_original_comes_from_the_history() {
    let Two { b, mut one, mut two, .. } = two();
    let (x, y) = (add(&mut one, &b, 1), add(&mut one, &b, 2));
    one.change(&b, &x, T, |l| l.trash(&x, T)).unwrap();
    two.refresh(&b).unwrap();
    let away = two.dir.clone();
    b.world.stop(&away);
    drop(two);
    one.purge(&b, T, true, false).unwrap();
    assert_eq!(daily(&one, &b, T, 60).0, 1);
    assert!(one.original(&b, &y, false).is_ok());
    // it knew of none of that
    let boxed = b.world.home(&away);
    let mut two = Photos::open(&away, [3; 32], [9; 32], b.world.facts(&away)).unwrap();
    two.change(&b, &x, T + 61 * DAY, |l| l.restore(&x)).unwrap();
    drop(boxed);
    // what lies under its name in the history and is not this photo's file is
    // never taken for it
    let name = b.of().iter().find(|(n, f)| n.starts_with("photos/o/") && f.now.is_none()).unwrap().0.clone();
    b.put(&name, &[b.get(&b.names().into_iter().find(|n| n.starts_with("photos/o/")).unwrap()).unwrap(), vec![1]].concat()).unwrap();
    // another whole file, as long as this one
    let mut other = jpeg(1);
    *other.last_mut().unwrap() ^= 1;
    b.put(&name, &commonty_photos_core::kept::keep(&other, &[])).unwrap();
    b.delete(&name).unwrap();
    b.deaf.store(true, SeqCst);
    assert_eq!(run(&one, &b, T + 62 * DAY).unwrap().back, 0, "it may be on its way");
    b.deaf.store(false, SeqCst);
    assert_eq!(run(&one, &b, T + 62 * DAY).unwrap(), Freed { back: 1, ..Freed::default() });
    one.refresh(&b).unwrap();
    assert_eq!(one.original(&b, &x, false).unwrap(), jpeg(1));
    // nowhere at all: said, and the photo stays
    b.of().remove(&name);
    assert_eq!(run(&one, &b, T + 63 * DAY).unwrap(), Freed { lost: 1, ..Freed::default() });
    assert!(one.library().get(&x).is_some());
}

// a large video is checked read in parts, in both the forms it is kept in
#[test]
fn a_large_video_comes_back_from_the_history() {
    let bx = |kind: &[u8; 4], body: &[u8]| [&((body.len() + 8) as u32).to_be_bytes()[..], kind, body].concat();
    let (ftyp, media) = (bx(b"ftyp", b"isom\0\0\x02\0isomiso2mp41"), vec![7u8; 129 << 20]);
    let stco = bx(b"stco", &[&[0u8; 4][..], &1u32.to_be_bytes(), &((ftyp.len() + 8) as u32).to_be_bytes()].concat());
    let moov = bx(b"moov", &bx(b"trak", &bx(b"mdia", &bx(b"minf", &bx(b"stbl", &stco)))));
    for file in [[&ftyp[..], &bx(b"mdat", &media), &moov].concat(), [&ftyp[..], &bx(b"mdat", &media)].concat()] {
        let Two { b, mut one, mut two, .. } = two();
        let Added::Entry { id, .. } = one.add(&b, vec![up("a.mp4", file.clone())], T).unwrap()[0] else { panic!() };
        one.change(&b, &id, T, |l| l.trash(&id, T)).unwrap();
        two.refresh(&b).unwrap();
        two.change(&b, &id, T, |l| l.restore(&id)).unwrap();
        one.purge(&b, T, true, false).unwrap();
        let name = b.names().into_iter().find(|n| n.starts_with("photos/o/")).unwrap();
        b.delete(&name).unwrap();
        assert_eq!(run(&one, &b, T).unwrap().back, 1);
        assert!(two.original(&b, &id, false).unwrap() == file);
    }
}

#[test]
fn what_a_shared_album_reads_stays_and_one_not_read_stops_the_pass() {
    let Two { b, mut one, .. } = two();
    let x = add(&mut one, &b, 1);
    delete(&mut one, &b, &x, T);
    *b.shared.lock().unwrap() = Ok([x].into());
    assert_eq!(daily(&one, &b, T, 60).0, 0);
    *b.shared.lock().unwrap() = Err("an album could not be read".into());
    assert!(run(&one, &b, T + 61 * DAY).is_err());
    *b.shared.lock().unwrap() = Ok(BTreeSet::new());
    assert_eq!(run(&one, &b, T + 62 * DAY).unwrap().originals, 1);
}

// deleted for good its pictures go, a pass that broke off finished by the
// next; put back it gets them again from its original
#[test]
fn a_deleted_photos_pictures_go_and_come_again() {
    let Two { b, mut one, mut two, .. } = two();
    let (x, y) = (add(&mut one, &b, 1), add(&mut one, &b, 2));
    one.change(&b, &x, T, |l| l.trash(&x, T)).unwrap();
    two.refresh(&b).unwrap();
    two.change(&b, &x, T, |l| l.restore(&x)).unwrap();
    one.purge(&b, T, true, false).unwrap();
    // stopped here: another start does it
    let dir = one.dir.clone();
    b.world.stop(&dir);
    let mut one = device(&b, &dir);
    one.tidy(&b).unwrap();
    assert!(!b.names().iter().any(|n| (n.starts_with("photos/s/") || n.starts_with("photos/h/")) && n.ends_with(&hex::encode(x))));
    assert!(one.has_tile(&y));
    one.refresh(&b).unwrap();
    assert!(one.library().get(&x).is_some() && !one.has_tile(&x));
    assert_eq!(one.unpictured(&b).unwrap(), vec![x]);
    let bytes = one.original(&b, &x, false).unwrap();
    one.add_frame(&b, &x, &bytes).unwrap();
    assert!(one.has_tile(&x) && one.unpictured(&b).unwrap().is_empty());
}

// A pack of tiles that is there and does not read says nothing of originals,
// and still nothing goes while this device cannot read all there is
#[test]
fn while_anything_of_the_library_does_not_read_nothing_goes() {
    let Two { b, mut one, .. } = two();
    let (x, _) = (add(&mut one, &b, 1), add(&mut one, &b, 2));
    delete(&mut one, &b, &x, T);
    assert_eq!(daily(&one, &b, T, 32).0, 0);
    b.put("photos/p/g/202311-9", b"broken").unwrap();
    one.refresh(&b).unwrap();
    assert_eq!(one.unread(), 1);
    assert!(run(&one, &b, T + 40 * DAY).unwrap_err().contains("could not be read"));
    b.delete("photos/p/g/202311-9").unwrap();
    one.refresh(&b).unwrap();
    assert_eq!(run(&one, &b, T + 41 * DAY).unwrap().originals, 1);
    // so does an edit of a file this device has not heard of
    let y = add(&mut one, &b, 4);
    let edit = |text: &str| b.world.home(&one.dir).app("photos").edit(&ENTRIES, |e| e.put(y[..16].try_into().unwrap(), Kept::new("edits"), text)).unwrap();
    edit(&format!("{} {{\"turns\":1}}", "ab".repeat(32)));
    assert!(run(&one, &b, T + 42 * DAY).unwrap_err().contains("does not read"));
    // but not one that does not read and names none: it is of the photo's own
    for text in ["no edit", ""] { edit(text); run(&one, &b, T + 42 * DAY).unwrap(); }
    // so does a photo's place in an album that does not read
    let y = add(&mut one, &b, 3);
    delete(&mut one, &b, &y, T + 50 * DAY);
    assert_eq!(daily(&one, &b, T + 50 * DAY, 32).0, 0);
    b.world.home(&one.dir).app("photos").edit(&Table::new("photos.in", 1), |e| { e.put([9; 16], Text::new("album"), "no id"); e.add([9; 16], Set::new("in"), "kept"); }).unwrap();
    assert!(run(&one, &b, T + 90 * DAY).is_err());
}

// The same file imported here between the judging and the letting go: it is
// never the file that goes
#[test]
fn the_same_file_imported_while_the_pass_runs_keeps_an_original() {
    let Two { b, mut one, .. } = two();
    let x = add(&mut one, &b, 1);
    delete(&mut one, &b, &x, T);
    assert_eq!(daily(&one, &b, T, 32).0, 0);
    let (pass, mut y) = (one.letting(), None);
    let at = Then { b: &b, then: Mutex::new(Some(Box::new(|| y = Some(add(&mut one, &b, 1))))) };
    assert_eq!(pass.run(&at, T + 40 * DAY).unwrap().originals, 1);
    drop(at);
    assert_eq!(one.original(&b, &y.unwrap(), false).unwrap(), jpeg(1));
    // and once the first is freed, under its name again
    let z = add(&mut one, &b, 1);
    assert_eq!(daily(&one, &b, T + 41 * DAY, 60).0, 0);
    assert_eq!(one.original(&b, &z, false).unwrap(), jpeg(1));
}

// Another device, which never heard of the photo, imported the same file under
// the same name. Its file came, and what it says of it did not: nothing tells
// this device that anybody wants the file but that it was not there before
#[test]
fn another_devices_original_that_came_before_its_fact_stays() {
    // saved after the deletion; and by a clock that is years behind, a day
    // before the hold ends
    for (came, saved) in [(10, T + 10 * DAY), (32, T - 1000 * DAY)] {
        let Two { b, mut one, mut two } = two();
        let x = add(&mut one, &b, 1);
        let name = b.names().into_iter().find(|n| n.starts_with("photos/o/")).unwrap();
        delete(&mut one, &b, &x, T);
        assert_eq!(daily(&one, &b, T, came).0, 0);
        b.now.store(saved, SeqCst);
        b.put(&name, &b.get(&name).unwrap()).unwrap();
        // one saved after the deletion never goes, however long that lasts
        let days = if saved > T { 90 } else { 29 };
        assert_eq!(daily(&one, &b, T + came * DAY, days).0, 0, "{came}");
        // its storage, as it was when it added the photo
        let apart = Mem { world: b.world.clone(), ..Mem::default() };
        let y = add(&mut two, &apart, 1);
        assert!(apart.names().contains(&name));
        one.refresh(&b).unwrap();
        assert_eq!(daily(&one, &b, T + (came + days + 1) * DAY, 60).0, 0);
        assert_eq!(one.original(&b, &y, false).unwrap(), jpeg(1));
    }
}

// What a part of Photos says is asked before a photo leaves Trash and before
// an original goes, and what it cannot say stops both
#[derive(Default)]
struct Says { stays: Mutex<Option<BTreeSet<Id>>>, needs: Mutex<Option<BTreeSet<String>>>, gone: Mutex<Vec<Id>> }
impl Part for Says {
    fn stays(&self, _: &dyn Blobs, _: &commonty_photos_core::library::Library, leaving: &[Id]) -> Result<Stays, String> {
        self.stays.lock().unwrap().clone().map(|s| Stays { photos: leaving.iter().copied().filter(|i| s.contains(i)).collect(), failed: None }).ok_or("its picture was not kept".into())
    }
    fn gone(&self, _: &dyn Blobs, _: &commonty_photos_core::library::Library, _: &commonty_photos_core::library::Library, ids: &[Id]) { self.gone.lock().unwrap().extend(ids); }
    fn needs(&self, _: &dyn Blobs) -> Result<Needs, String> { self.needs.lock().unwrap().clone().map(|contents| Needs { contents, ..Needs::default() }).ok_or("a collage does not read".into()) }
}

#[test]
fn every_part_is_asked_before_a_photo_leaves_trash_and_before_an_original_goes() {
    let b = Mem::default();
    let says = std::sync::Arc::new(Says::default());
    let mut p = device(&b, &b.world.dir()).p;
    p.ask(says.clone());
    let (x, y) = (add(&mut p, &b, 1), add(&mut p, &b, 2));
    for i in [x, y] { p.change(&b, &i, T, |l| l.trash(&i, T)).unwrap(); }
    let p = commonty_photos_store::Shared::new(p);
    assert!(p.purge(&b, T, true, true).is_err() && p.write().purge(&b, T, true, true).is_err());
    assert_eq!(p.read().library().items.len(), 2);
    *says.stays.lock().unwrap() = Some([x].into());
    assert_eq!(p.purge(&b, T, true, true).unwrap(), 1);
    assert_eq!(*says.gone.lock().unwrap(), [y]);
    assert!(p.read().library().get(&x).unwrap().trashed.is_some());
    // the once a day pass asks too, when its time is over
    *says.needs.lock().unwrap() = Some(BTreeSet::new());
    for day in 0..=31 { assert_eq!(p.daily(&b, T + day * DAY).unwrap().unwrap().left_trash, 0); }
    *says.stays.lock().unwrap() = Some(BTreeSet::new());
    assert_eq!(p.write().purge(&b, T, true, true).unwrap(), 1);

    let l = p.read().letting();
    *says.needs.lock().unwrap() = None;
    for day in 32..70 { assert!(day < 66 || l.run(&b, T + day * DAY).is_err()); let _ = l.run(&b, T + day * DAY); }
    assert_eq!(originals(&b), 2);
    let all = || b.names().into_iter().filter_map(|n| n.strip_prefix("photos/o/").map(String::from)).collect::<BTreeSet<_>>();
    *says.needs.lock().unwrap() = Some(all());
    assert_eq!(l.run(&b, T + 71 * DAY).unwrap().originals, 0);
    *says.needs.lock().unwrap() = Some(BTreeSet::new());
    assert_eq!(l.run(&b, T + 72 * DAY).unwrap().originals, 2);
}

// Two approvals made apart, each keeping the other's photo: what they took
// between them is on its way back, and never leaves Trash for good
#[test]
fn what_two_approvals_took_between_them_never_leaves_trash() {
    use commonty_photos_core::approval;
    let Two { b, mut one, mut two } = two();
    let (x, y) = (add(&mut one, &b, 1), add(&mut one, &b, 2));
    two.refresh(&b).unwrap();
    for (p, go, kept) in [(&mut one, x, y), (&mut two, y, x)] {
        p.change(&b, &go, T, |l| { l.trash(&go, T)?; approval::goes(l.items.get_mut(&go).unwrap(), &[kept]); Ok(()) }).unwrap();
    }
    one.refresh(&b).unwrap();
    assert_eq!(one.purge(&b, T + 1, true, true).unwrap(), 0);
    // one of them put there by hand is a person's, and so is the other then
    one.change(&b, &x, T + 2, |l| { approval::forgets(l.items.get_mut(&x).unwrap()); Ok(()) }).unwrap();
    assert_eq!(one.purge(&b, T + 3, true, true).unwrap(), 2);
}

// A saved copy lies over its original's bytes: they stay until the copy is a
// file of its own, and that it stays, whatever a device that did not know of
// it writes of the file before
#[test]
fn a_copy_keeps_its_originals_bytes_until_it_has_its_own() {
    use commonty_photos_core::{copies::original_of, recipe::Recipe};
    let Two { b, mut one, mut two } = two();
    let x = add(&mut one, &b, 1);
    let pictures = one.copied(&b, &x, false).unwrap();
    let copy = one.copy(&b, &x, &Recipe { turns: 1, ..Recipe::default() }, pictures, T).unwrap();
    delete(&mut one, &b, &x, T);
    assert_eq!(daily(&one, &b, T, 60).0, 0, "the copy is drawn from it");
    two.refresh(&b).unwrap();
    let (shared, now) = (commonty_photos_store::Shared::new(one.p.clone()), T + 60 * DAY);
    assert_eq!(commonty_photos_store::copies::write_out_all(&shared, &b, &commonty_photos_pieces::Bare, now), 1);
    // away, the other device reads the date in the file it still has
    two.p.change_own(&b, &copy, now, |l| l.redate(&copy, Some((T - 5 * DAY, None))).map(drop)).unwrap();
    for p in [&mut one, &mut two] { p.refresh(&b).unwrap(); }
    for p in [&one, &two] {
        let i = p.get(&copy, false).unwrap();
        assert!(original_of(i).is_none() && i.edits.is_none() && (i.width, i.height) == (480, 640), "{i:?}");
        assert_ne!(p.original(&b, &copy, false).unwrap(), jpeg(1));
    }
    assert_eq!(daily(&one, &b, now, 60).0, 1, "what it was made from goes, for nothing needs it");
    assert_eq!(originals(&b), 1);
    assert!(two.original(&b, &copy, false).is_ok());
}

// what is stored not known, a new one goes nowhere: every name was held to be
// taken once, and the search for a free one never ended
#[test]
fn a_photo_added_while_storage_does_not_list_is_said_not_to_be_added() {
    struct Unlisted(Mem);
    impl Blobs for Unlisted {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
        fn list(&self, _: &str) -> Result<Vec<(String, String)>, String> { Err("away".into()) }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    let (say, said) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let b = Unlisted(Mem::default());
        let mut p = device(&b.0, &b.0.world.dir());
        let added = p.add(&b, vec![up("1.jpg", jpeg(1))], T);
        let _ = say.send((added.map(|a| matches!(a[..], [Added::Failed(_)])), b.0.names().len()));
    });
    assert_eq!(said.recv_timeout(std::time::Duration::from_secs(60)).expect("it never ended"), (Ok(true), 0));
}
