//! Undo of what the page just did to photos (docs/design/photos.md, Everyday
//! use). Taking one out of Hidden, or back from Hidden's Trash, needs Hidden
//! open; the Undo beside "Hidden" and "Moved to Trash" needs it not, for a
//! minute and for those very photos: the person had them on the screen. Held
//! in this sitting's memory, so a lock ends it.
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use std::collections::HashMap;
use std::time::{Duration, Instant};

type Id = [u8; 32];

/// How long a change can be taken back without Hidden open.
pub(crate) const FOR: Duration = Duration::from_secs(60);

/// Each photo changed, with the one thing that takes it back and when it was changed (not by
/// the clock, which a person can set back)
#[derive(Default)]
struct Lately(HashMap<Id, (&'static str, Instant)>);
impl OfSitting for Lately {
    const APP: &'static str = "photos";
}

// what a request does, when it is one that can be taken back or takes back
fn named(what: &str, on: bool) -> Option<&'static str> {
    match (what, on) { ("hide", true) => Some("hide"), ("hide", false) => Some("unhide"), ("trash", _) => Some("trash"), ("restore", _) => Some("restore"), _ => None }
}

/// The page did this to them (`what`: "hide" on or off, "trash", "restore"):
/// what takes it back may be asked for a minute.
pub(crate) fn did(device: &Device, what: &str, on: bool, ids: &[Id]) {
    let back = match named(what, on) { Some("hide") => "unhide", Some("trash") => "restore", _ => "" };
    device.this_sitting().and_then(|s| s.memory(|l: &mut Lately| {
        l.0.retain(|_, (_, t)| t.elapsed() < FOR);
        // anything else done to one since ends what could be taken back
        for i in ids { if back.is_empty() { l.0.remove(i); } else { l.0.insert(*i, (back, Instant::now())); } }
    }));
}

/// Whether this only takes back what was just done, to every one of them.
pub(crate) fn may(device: &Device, what: &str, on: bool, ids: &[Id]) -> bool {
    let Some(what) = named(what, on) else { return false };
    !ids.is_empty() && device.this_sitting().and_then(|s| s.memory(|l: &mut Lately| ids.iter().all(|i| l.0.get(i).is_some_and(|(back, t)| *back == what && t.elapsed() < FOR)))).unwrap_or(false)
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::photos::PhotosExt;
    use commonty_app_device::testing::{alone, PIN};
    use serde_json::{json, Value};

    // a device with photos, Hidden not open
    fn device(dir: &std::path::Path, n: u8) -> (Device, Vec<Value>) {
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
        d.this_sitting().unwrap().memory(|l: &mut Lately| for (_, t) in l.0.values_mut() { *t = t.checked_sub(by).unwrap(); }).unwrap();
    }
    fn count(d: &Device, view: &str) -> u64 {
        d.photos(&json!({ "do": "summary", "view": view })).unwrap().as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum()
    }

    #[test]
    fn what_was_just_hidden_comes_back_without_the_pin_and_nothing_else_does() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 3);
        let hide = |i: usize, on: bool| d.photos(&json!({ "do": "hide", "id": ids[i], "on": on }));
        hide(0, true).unwrap();
        hide(1, true).unwrap();
        later(&d, FOR);
        hide(2, true).unwrap();
        assert!(hide(0, false).is_err() && hide(1, false).is_err(), "a minute has passed");
        // no other thing may be done to it meanwhile, nor may it be read
        for what in ["trash", "favourite", "restore", "details"] { assert!(d.photos(&json!({ "do": what, "id": ids[2] })).is_err(), "{what}"); }
        hide(2, false).unwrap();
        assert_eq!(count(&d, "timeline"), 1);
        assert!(hide(0, false).is_err());
    }

    #[test]
    fn a_hidden_photo_put_in_trash_comes_back_to_hidden_after_it_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 1);
        d.photos(&json!({ "do": "hide", "id": ids[0], "on": true })).unwrap();
        let open = || d.photos_open_hidden(&Some(zeroize::Zeroizing::new(PIN.into()))).unwrap();
        open();
        d.photos(&json!({ "do": "trash", "id": ids[0] })).unwrap();
        d.photos_close_hidden().unwrap();
        assert!(d.photos(&json!({ "do": "hide", "id": ids[0], "on": false })).is_err(), "only what takes the last change back");
        d.photos(&json!({ "do": "restore", "id": ids[0] })).unwrap();
        assert_eq!(count(&d, "timeline"), 0, "hidden still");
        open();
        assert_eq!(count(&d, "hidden"), 1);
    }

    #[test]
    fn a_lock_ends_what_can_be_taken_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = device(tmp.path(), 1);
        let hide = |on: bool| d.photos(&json!({ "do": "hide", "id": ids[0], "on": on }));
        hide(true).unwrap();
        d.lock(commonty_app_core::lock::Why::Asked);
        d.unlock(Some(PIN)).unwrap();
        assert!(hide(false).is_err());
    }
}
