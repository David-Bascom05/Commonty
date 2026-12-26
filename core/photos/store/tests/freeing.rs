// What arrives, or is known of and not here yet, while photos leave Trash
// for good: decided for each again right before it goes.
use commonty_photos_store::library::Upload;
use commonty_photos_store::{Added, Blobs, Given, Photos, Shared};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;

const T: i64 = 1_700_000_000;
const DAY: i64 = 86_400;
const SETTINGS: &str = "photos/settings";
type Id = [u8; 32];

// every write a new stamp, as a version's number is
#[derive(Default)]
struct Mem(Mutex<(u64, Files)>);
type Files = BTreeMap<String, (u64, Vec<u8>)>;
impl Blobs for Mem {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().1.get(n).map(|v| v.1.clone()).ok_or_else(|| "not found".into()) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { let mut m = self.0.lock().unwrap(); m.0 += 1; let s = m.0; m.1.insert(n.into(), (s, b.to_vec())); Ok(()) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().1.remove(n); Ok(()) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().1.iter().filter(|(k, _)| k.starts_with(p)).map(|(k, v)| (k.clone(), v.0.to_string())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

// the storage of a device that knows of a newer version of `coming`, not here
// yet; and what another device writes there right before an entry is deleted
type Meanwhile<'a> = Box<dyn FnMut(&str) + Send + 'a>;
struct Behind<'a> { mem: &'a Mem, coming: String, meanwhile: Mutex<Option<Meanwhile<'a>>> }
fn behind<'a>(mem: &'a Mem, coming: &str) -> Behind<'a> { Behind { mem, coming: coming.into(), meanwhile: Mutex::new(None) } }
fn meanwhile<'a>(mem: &'a Mem, f: impl FnMut(&str) + Send + 'a) -> Behind<'a> { Behind { mem, coming: String::new(), meanwhile: Mutex::new(Some(Box::new(f))) } }
impl Behind<'_> { fn now(&self, n: &str) { if n.starts_with("photos/e/") { if let Some(f) = self.meanwhile.lock().unwrap().as_mut() { f(n); } } } }
impl Blobs for Behind<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.mem.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.now(n); self.mem.delete(n) }
    fn delete_if(&self, n: &str, stamp: &str) -> Result<bool, String> { self.now(n); self.mem.delete_if(n, stamp) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
    fn coming(&self, p: &str) -> bool { !self.coming.is_empty() && self.coming.starts_with(p) }
}

// three photos, the first two in Trash since T
fn world() -> (tempfile::TempDir, Mem, Shared, Vec<Id>) {
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let mut p = Photos::open(dir.path(), [1; 32], [2; 32]).unwrap();
    let up = |n: u8| Upload { name: format!("{n}.jpg"), bytes: commonty_photos_render::sample(64, 48, n), from: None, modified: T, given: Given::default() };
    let ids: Vec<Id> = p.add(&mem, [10, 110, 210].map(up).into(), T).unwrap().iter().map(|a| match a { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }).collect();
    for id in &ids[..2] { p.change(&mem, id, T, |l| l.trash(id, T)).unwrap(); }
    p.set_trash_days(&mem, 30).unwrap();
    (dir, mem, Shared::new(p), ids)
}
fn entry(id: &Id) -> String { format!("photos/e/{}", hex::encode(id)) }
fn there(mem: &Mem, ids: &[Id]) -> Vec<bool> { ids.iter().map(|id| mem.get(&entry(id)).is_ok()).collect() }
fn count(mem: &Mem, p: &str) -> usize { mem.list(p).unwrap().len() }
// another device's save of an entry
fn saved(mem: &Mem, name: &str, trashed: Option<i64>, at: i64) {
    let mut v: serde_json::Value = serde_json::from_slice(&mem.get(name).unwrap()).unwrap();
    v["trashed"] = trashed.into();
    v["changed"] = at.into();
    mem.put(name, &serde_json::to_vec(&v).unwrap()).unwrap();
}
// Trash emptied as it shows
fn empty(l: &Shared, now: i64) -> usize { let shown = l.read().trash_shown(false); l.write().empty(now, None, &shown).unwrap() }

#[test]
fn nothing_goes_by_time_while_trash_time_is_on_its_way() {
    let (_d, mem, lib, ids) = world();
    assert!(lib.weekly(&behind(&mem, SETTINGS), T + 40 * DAY).is_err());
    assert_eq!((there(&mem, &ids), count(&mem, "photos/gone/")), (vec![true; 3], 0));
    // tried again once it is here, not a week later
    lib.weekly(&mem, T + 40 * DAY).unwrap().unwrap();
    assert_eq!(there(&mem, &ids), [false, false, true]);
}

#[test]
fn a_photo_changed_on_another_device_stays_in_trash_until_that_is_here() {
    for by_hand in [true, false] {
        let (_d, mem, lib, ids) = world();
        let b = behind(&mem, &entry(&ids[0]));
        let mut now = T + 40 * DAY;
        if by_hand {
            assert_eq!(empty(&lib, now), 2);
            assert_eq!(lib.emptied(&b, Some(now + 1), now + 1).unwrap(), 1);
        } else {
            assert!(lib.weekly(&b, now).is_err());
        }
        assert_eq!(there(&mem, &ids), [true, false, true], "by hand {by_hand}");
        now += 2;
        if by_hand { assert_eq!(lib.emptied(&mem, Some(now), now).unwrap(), 1); } else { lib.weekly(&mem, now).unwrap().unwrap(); }
        assert_eq!(there(&mem, &ids), [false, false, true], "by hand {by_hand}");
    }
}

#[test]
fn no_original_is_freed_while_a_change_that_may_refer_to_it_is_on_its_way() {
    for coming in ["photos/e/other", "photos/a/trip", "photos/gone/other"] {
        let (_d, mem, lib, _) = world();
        lib.weekly(&mem, T + 40 * DAY).unwrap().unwrap();
        assert_eq!((count(&mem, "photos/o/"), count(&mem, "photos/gone/")), (3, 2));
        assert!(lib.weekly(&behind(&mem, coming), T + 90 * DAY).is_err());
        assert_eq!(count(&mem, "photos/o/"), 3, "{coming}");
        assert_eq!(lib.weekly(&mem, T + 90 * DAY).unwrap().unwrap().originals, 2);
    }
}

#[test]
fn a_restore_that_arrives_as_the_entry_goes_is_kept() {
    for by_hand in [true, false] {
        let (_d, mem, lib, ids) = world();
        let mut first = true;
        let b = meanwhile(&mem, |n| if std::mem::take(&mut first) { saved(&mem, n, None, T + 5) });
        let now = T + 40 * DAY;
        let gone = if by_hand { empty(&lib, now); lib.emptied(&b, Some(now + 1), now + 1).unwrap() } else { lib.weekly(&b, now).unwrap().unwrap().left_trash };
        assert_eq!((gone, there(&mem, &ids).iter().filter(|t| **t).count(), count(&mem, "photos/gone/")), (1, 2, 1), "by hand {by_hand}");
    }
}

#[test]
fn a_longer_time_in_trash_that_arrives_during_the_pass_is_kept_to() {
    let (_d, mem, lib, ids) = world();
    let b = meanwhile(&mem, |_| mem.put(SETTINGS, br#"{"trash_days":90}"#).unwrap());
    // it comes as the first one goes: the second stays
    assert_eq!(lib.weekly(&b, T + 40 * DAY).unwrap().unwrap().left_trash, 1);
    assert_eq!(there(&mem, &ids).iter().filter(|t| **t).count(), 2);
}

// storage on which Trash's time is there and, once `lost`, cannot be read;
// `after`: only from the first entry's going on, with a longer time saved then
struct Unread<'a> { mem: &'a Mem, lost: AtomicBool, after: bool }
impl Blobs for Unread<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { if n == SETTINGS && self.lost.load(SeqCst) { Err("no box answers".into()) } else { self.mem.get(n) } }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
    fn delete_if(&self, n: &str, stamp: &str) -> Result<bool, String> {
        if self.after && !self.lost.swap(true, SeqCst) { self.mem.put(SETTINGS, br#"{"trash_days":90}"#).unwrap(); }
        self.mem.delete_if(n, stamp)
    }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

#[test]
fn trash_time_that_cannot_be_read_frees_nothing() {
    let (_d, mem, lib, ids) = world();
    assert!(lib.weekly(&Unread { mem: &mem, lost: true.into(), after: false }, T + 40 * DAY).is_err());
    assert_eq!((there(&mem, &ids), count(&mem, "photos/gone/")), (vec![true; 3], 0));
    // nor after the first has left: the second stays
    let b = Unread { mem: &mem, lost: false.into(), after: true };
    assert_eq!(lib.weekly(&b, T + 40 * DAY).unwrap().unwrap().left_trash, 1);
    assert_eq!(there(&mem, &ids).iter().filter(|t| **t).count(), 2);
}

#[test]
fn emptying_trash_with_hidden_closed_leaves_a_hidden_photo() {
    for lost in [false, true] {
        let (_d, mem, lib, ids) = world();
        lib.write().change(&mem, &ids[1], T, |l| l.hide(&ids[1], true)).unwrap();
        mem.put(SETTINGS, br#"{"trash_days":90}"#).unwrap();
        let now = T + 40 * DAY;
        assert_eq!(empty(&lib, now), 1);
        assert_eq!(lib.emptied(&Unread { mem: &mem, lost: lost.into(), after: false }, Some(now + 1), now + 1).unwrap(), 1);
        assert_eq!(there(&mem, &ids), [false, true, true], "Trash's time unread: {lost}");
    }
}

#[test]
fn emptying_trash_takes_what_was_shown_as_it_was_shown() {
    let (_d, mem, lib, ids) = world();
    let shown = lib.read().trash_shown(false);
    assert_eq!(shown.len(), 2);
    // put back and in again by another device, and one more put in
    for (id, at) in [(&ids[0], T + 50), (&ids[2], T + 60)] { saved(&mem, &entry(id), Some(at), at); }
    lib.refresh(&mem).unwrap();
    assert_eq!(lib.write().empty(T + 70, None, &shown).unwrap(), 1);
    assert_eq!(lib.emptied(&mem, Some(T + 71), T + 71).unwrap(), 1);
    assert_eq!(there(&mem, &ids), [true, false, true]);
    // both are in Trash as it stands now, and go once they were shown
    assert_eq!(empty(&lib, T + 80), 2);
    assert_eq!(lib.emptied(&mem, Some(T + 81), T + 81).unwrap(), 2);
}
