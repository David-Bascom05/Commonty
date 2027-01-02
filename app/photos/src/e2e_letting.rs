//! An original goes, stays and comes back (photos-records.md, When an original
//! may go), on real devices, records and a real box.
use crate::e2e_family::Family;
use crate::photos::{library_of, Store};
use crate::prelude::*;
use commonty_app_device::device::{now, Device};
use commonty_photos_store::letting::Freed;
use serde_json::json;

const DAY: i64 = 86_400;

fn adds(d: &Device, n: u8) -> String {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_pixel(640, 480, image::Rgb([n, 90, 40]))).unwrap();
    d.photos_add(vec![(format!("{n}.jpg"), out, 1_700_000_500)]).unwrap()[0]["id"].as_str().unwrap().to_string()
}
fn original(d: &Device, id: &str) -> String {
    format!("photos/o/{}", library_of(d).unwrap().read().get(&commonty_photos_core::fingerprint::parse(id).unwrap(), false).unwrap().content)
}
fn there(d: &Device, name: &str) -> bool { d.with_client(|c| Ok(!c.list_under(name).is_empty())).unwrap() }
fn pass(d: &Device, at: i64) -> Freed {
    let letting = library_of(d).unwrap().read().letting();
    letting.run(&Store(d), at).unwrap()
}

// Otherwise: a member's album shows a photo that is nowhere any more, or a
// photo that is in the library has lost its original for good
#[test]
fn what_an_album_shows_keeps_its_original_and_one_that_is_missing_comes_back() {
    let (w, ann, ravi) = Family::new();
    let [alone, shared, kept] = [20, 90, 160].map(|n| adds(&ann, n));
    ann.photos(&json!({ "do": "sharedAdd", "album": w.album, "ids": [shared] })).unwrap();
    let names = [&alone, &shared, &kept].map(|i| original(&ann, i));
    let bytes = ann.photos_original(&json!({ "id": kept })).unwrap().1;
    ann.photos(&json!({ "do": "trash", "id": alone })).unwrap();
    ann.photos(&json!({ "do": "trash", "id": shared })).unwrap();
    ann.photos(&json!({ "do": "emptyTrash" })).unwrap();
    assert!(names.iter().all(|n| there(&ann, n)), "nothing goes at once");

    let began = now() as i64;
    let mut gone = None;
    // (a look counts for three days at the most)
    for day in (0..=42).step_by(3) {
        pass(&ann, began + day * DAY);
        if gone.is_none() && !there(&ann, &names[0]) { gone = Some(day); }
    }
    assert!(gone.is_some_and(|d| d >= 30), "{gone:?}");
    assert!(there(&ann, &names[1]), "the album shows it");
    ravi.photos(&json!({ "do": "sharedSync", "album": w.album })).unwrap();
    ravi.shared_original(&w.album, &shared).unwrap();

    // as another device left it that did not know of a photo put back
    ann.with_client_mut(|c| c.delete(&names[2]).map_err(|e| e.to_string())).unwrap();
    assert!(!there(&ann, &names[2]));
    let did = pass(&ann, began + 43 * DAY);
    assert_eq!((did.back, did.lost), (1, 0));
    assert_eq!(ann.photos_original(&json!({ "id": kept })).unwrap().1, bytes);

    // taken out of the album, nothing needs it
    ann.photos(&json!({ "do": "sharedRemove", "album": w.album, "ids": [shared] })).unwrap();
    pass(&ann, began + 44 * DAY);
    assert!(!there(&ann, &names[1]));
}
