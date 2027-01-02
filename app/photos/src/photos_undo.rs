//! Undo of what was just done to photos (docs/design/photos.md, Everyday
//! use). A change answers with a word of its own; given back within a minute,
//! that word takes back just that change, of just those photos. Only so is a
//! photo shown again without Hidden's check: the person had it on the screen,
//! and nothing but the word does it. Held in this sitting's memory, so a lock
//! ends it, and good for once.
use crate::photos_many::What;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use std::time::{Duration, Instant};

type Id = [u8; 32];

/// How long a change can be taken back.
const FOR: Duration = Duration::from_secs(60);

struct Done { word: String, back: What, ids: Vec<Id>, at: Instant }

#[derive(Default)]
struct Lately(Vec<Done>);
impl OfSitting for Lately {
    const APP: &'static str = "photos";
}

fn lately<R>(device: &Device, f: impl FnOnce(&mut Vec<Done>) -> R) -> Option<R> {
    device.this_sitting().and_then(|s| s.memory(|l: &mut Lately| {
        l.0.retain(|d| d.at.elapsed() < FOR);
        f(&mut l.0)
    }))
}

/// These were changed, and `back` is what takes it back: the word for it.
/// `with`: the word of a change this one goes on with, which then takes back
/// both. None when there is nothing to take back.
pub(crate) fn did(device: &Device, back: What, ids: &[Id], with: Option<&str>) -> Option<String> {
    lately(device, |l| {
        if let Some(d) = l.iter_mut().find(|d| Some(d.word.as_str()) == with && d.back == back) {
            d.ids.extend(ids);
            d.at = Instant::now();
            return Some(d.word.clone());
        }
        if ids.is_empty() { return None; }
        let word = hex::encode(commonty_storage::crypto::random_bytes::<16>().ok()?);
        l.push(Done { word: word.clone(), back, ids: ids.to_vec(), at: Instant::now() });
        Some(word)
    }).flatten()
}

/// Not all of it could be taken back: the same word for the rest.
pub(crate) fn left(device: &Device, word: &str, back: What, ids: Vec<Id>) {
    lately(device, |l| l.push(Done { word: word.into(), back, ids, at: Instant::now() }));
}

/// What a word takes back, and no longer after this.
pub(crate) fn take(device: &Device, word: &str) -> Result<(What, Vec<Id>), String> {
    lately(device, |l| l.iter().position(|d| d.word == word).map(|i| l.remove(i))).flatten()
        .map(|d| (d.back, d.ids)).ok_or_else(|| "this can no longer be taken back here".into())
}

#[cfg(all(test, unix, not(target_os = "android")))]
pub(crate) mod tests {
    use super::*;
    use crate::photos::PhotosExt;
    use commonty_app_device::testing::{alone, PIN};
    use serde_json::{json, Value};

    // a device with photos, Hidden not open
    pub(crate) fn device(dir: &std::path::Path, n: u8) -> (Device, Vec<Value>) {
        crate::register();
        let d = alone(dir);
        d.unlock(Some(PIN)).unwrap();
        let jpeg = |n: u8| {
            let mut out = Vec::new();
            image::RgbImage::from_pixel(64, 48, image::Rgb([n * 40, 120, 30])).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).unwrap();
            out
        };
        let r = d.photos_add((0..n).map(|i| (format!("{i}.jpg"), jpeg(i), 1_798_135_325 + i64::from(i))).collect()).unwrap();
        let ids = r.as_array().unwrap().iter().map(|a| a["id"].clone()).collect();
        (d, ids)
    }
    // as if what was done had been done so long ago
    fn later(d: &Device, by: Duration) {
        d.this_sitting().unwrap().memory(|l: &mut Lately| for x in &mut l.0 { x.at = x.at.checked_sub(by).unwrap(); }).unwrap();
    }
    fn count(d: &Device, view: &str) -> u64 {
        d.photos(&json!({ "do": "summary", "view": view })).unwrap().as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum()
    }
    fn many(d: &Device, what: &str, on: bool, ids: &[Value]) -> Value { d.photos(&json!({ "do": "many", "what": what, "on": on, "ids": ids })).unwrap() }
    fn undo(d: &Device, done: &Value) -> Result<Value, String> { d.photos(&json!({ "do": "undo", "of": done["undo"] })) }
    fn open(d: &Device) { d.photos_open_hidden(&Some(zeroize::Zeroizing::new(PIN.into()))).unwrap(); }

    #[test]
    fn what_was_just_hidden_comes_back_by_its_own_word_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 3);
        let (one, two) = (many(&d, "hide", true, &ids[..1]), many(&d, "hide", true, &ids[1..2]));
        // asked for plainly it needs Hidden open, as ever
        assert!(d.photos(&json!({ "do": "hide", "id": ids[0], "on": false })).is_err());
        assert!(d.photos(&json!({ "do": "many", "what": "hide", "on": false, "ids": [ids[0]] })).is_err());
        assert!(d.photos(&json!({ "do": "undo", "of": "0".repeat(32) })).is_err() && d.photos(&json!({ "do": "undo" })).is_err());
        assert_eq!(undo(&d, &one).unwrap()["changed"], json!([ids[0]]));
        assert_eq!(count(&d, "timeline"), 2);
        assert!(undo(&d, &one).is_err(), "good for once");
        later(&d, FOR);
        assert!(undo(&d, &two).is_err(), "a minute has passed");
        assert_eq!(count(&d, "timeline"), 2);
    }

    #[test]
    fn a_hidden_photo_put_in_trash_comes_back_to_hidden_after_it_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 1);
        many(&d, "hide", true, &ids);
        open(&d);
        let gone = many(&d, "trash", true, &ids);
        d.photos_close_hidden().unwrap();
        undo(&d, &gone).unwrap();
        assert_eq!((count(&d, "timeline"), count(&d, "trash")), (0, 0), "hidden still");
        open(&d);
        assert_eq!(count(&d, "hidden"), 1);
    }

    // a Live Photo's film is hidden, in Trash and back together with it
    #[test]
    fn what_is_shown_as_part_of_a_photo_goes_and_comes_with_it() {
        use commonty_photos_core::facts::{As, Facts, With};
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 2);
        let key = |v: &Value| commonty_photos_core::fingerprint::parse(v.as_str().unwrap()).unwrap();
        let (photo, film) = (key(&ids[0]), key(&ids[1]));
        let (b, p) = (crate::photos::Store(&d), crate::photos::library_of(&d).unwrap());
        p.write().change(&b, &film, 1, |l| l.set_facts(&film, &Facts { with: Some(With { of: photo, part: As::Motion }), ..Facts::default() })).unwrap();
        let so = |i: &Id| { let lib = p.read(); let x = lib.library().get(i).unwrap(); (x.hidden, x.trashed.is_some()) };
        for (what, is) in [("hide", (true, false)), ("trash", (false, true))] {
            let done = many(&d, what, true, &ids[..1]);
            assert_eq!((so(&photo), so(&film)), (is, is), "{what}");
            undo(&d, &done).unwrap();
            assert_eq!((so(&photo), so(&film)), ((false, false), (false, false)), "{what} undone");
        }
    }

    #[test]
    fn a_lock_ends_what_can_be_taken_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 1);
        let hidden = many(&d, "hide", true, &ids);
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(undo(&d, &hidden).is_err());
        d.unlock(Some(PIN)).unwrap();
        assert!(undo(&d, &hidden).is_err());
    }

    #[test]
    fn undo_is_of_the_photos_changed_and_of_every_part_asked_for() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 4);
        many(&d, "favourite", true, &ids[..1]);
        let first = many(&d, "favourite", true, &ids[..2]);
        assert_eq!(first["changed"], json!([ids[1]]), "one was a favourite already");
        // gone on with: one word for both parts
        let on = d.photos(&json!({ "do": "many", "what": "favourite", "ids": ids[2..], "with": first["undo"] })).unwrap();
        assert_eq!(on["undo"], first["undo"]);
        assert_eq!(count(&d, "favourites"), 4);
        undo(&d, &on).unwrap();
        assert_eq!(count(&d, "favourites"), 1);
        assert_eq!(many(&d, "favourite", true, &ids[..1])["undo"], Value::Null, "nothing to take back");
    }

    #[test]
    fn a_moving_half_goes_with_its_photo_and_comes_back_with_it() {
        use commonty_photos_core::facts::{As, Facts, With};
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 2);
        let key = |v: &Value| -> Id { hex::decode(v.as_str().unwrap()).unwrap().try_into().unwrap() };
        let (photo, half) = (key(&ids[0]), key(&ids[1]));
        let p = crate::photos::library_of(&d).unwrap();
        let with = Facts { with: Some(With { of: photo, part: As::Motion }), ..Facts::default() };
        p.write().change(&crate::photos::Store(&d), &half, 1, |l| l.set_facts(&half, &with)).unwrap();
        let of_half = || p.read().library().get(&half).map(|i| (i.hidden, i.trashed.is_some())).unwrap();
        for (what, gone) in [("hide", (true, false)), ("trash", (false, true))] {
            let done = many(&d, what, true, &ids[..1]);
            assert_eq!((of_half(), &done["changed"]), (gone, &json!([ids[0]])), "{what}");
            undo(&d, &done).unwrap();
            assert_eq!(of_half(), (false, false), "{what} taken back");
        }
    }

    #[test]
    fn archived_photos_leave_the_timeline_alone_and_come_back_with_one_undo() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 4);
        many(&d, "favourite", true, &ids[..1]);
        many(&d, "hide", true, &ids[3..]);
        open(&d);
        assert!(d.photos(&json!({ "do": "many", "what": "archive", "ids": ids })).is_err(), "a hidden one is never archived");
        assert_eq!(count(&d, "archive"), 0, "nothing was changed");
        d.photos_close_hidden().unwrap();
        let before = many(&d, "archive", true, &ids[1..2]);
        let done = many(&d, "archive", true, &ids[..3]);
        assert_eq!(done["changed"], json!([ids[0], ids[2]]), "one was archived already");
        assert_eq!((count(&d, "timeline"), count(&d, "archive"), count(&d, "favourites")), (0, 3, 1));
        // found all the same by its words
        let found = d.photos(&json!({ "do": "open", "view": "search/jpg" })).unwrap();
        assert_eq!(found["summary"].as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>(), 3);
        undo(&d, &done).unwrap();
        assert_eq!((count(&d, "timeline"), count(&d, "archive")), (2, 1));
        undo(&d, &before).unwrap();
        assert_eq!((count(&d, "timeline"), count(&d, "archive")), (3, 0));
    }

    #[test]
    fn many_are_refused_whole_when_one_is_hidden_or_they_are_too_many() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 3);
        many(&d, "hide", true, &ids[2..]);
        for what in ["trash", "restore", "favourite", "hide", "archive"] { assert!(d.photos(&json!({ "do": "many", "what": what, "ids": ids })).is_err(), "{what}"); }
        assert_eq!((count(&d, "timeline"), count(&d, "trash"), count(&d, "favourites")), (2, 0, 0), "nothing was changed");
        let long: Vec<&Value> = ids[..2].iter().cycle().take(crate::photos_many::MOST + 1).collect();
        assert!(d.photos(&json!({ "do": "many", "what": "trash", "ids": long })).unwrap_err().contains("at most"));
        assert!(d.photos(&json!({ "do": "many", "what": "caption", "ids": ids[..2] })).is_err());
        assert_eq!(many(&d, "trash", true, &ids[..2])["changed"].as_array().unwrap().len(), 2);
        assert_eq!(many(&d, "restore", true, &ids[..1])["changed"], json!(ids[..1]));
        assert_eq!((count(&d, "timeline"), count(&d, "trash")), (1, 1));
    }
}
