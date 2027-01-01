//! A shared album's photo in the viewer, and saved to one's own Photos
//! (photos-shared-albums.md, A shared photo), on the test family.
use crate::e2e_family::{jpeg, Family};
use crate::prelude::*;
use commonty_app_device::device::Device;
use serde_json::{json, Value};

#[test]
fn a_shared_photo_is_zoomed_and_saved_once_as_it_was_taken_and_says_nothing_of_where() {
    let (w, ann, ravi) = Family::new();
    let ask = |d: &Device, what: &str, id: &str| d.photos(&json!({ "do": what, "album": w.album, "id": id }));

    // ann adds one whose file says where it was taken
    let mut located = jpeg(40);
    let tiff = located_tiff();
    let app1: Vec<u8> = [&[0xff, 0xe1][..], &u16::try_from(tiff.len() + 8).unwrap().to_be_bytes(), b"Exif\0\0", &tiff].concat();
    located.splice(2..2, app1);
    assert!(commonty_photos_core::exif::read(&located).lat.is_some(), "the test's photo has a place");
    let id = ann.photos_add(vec![("where.jpg".into(), located.clone(), 1_700_000_100)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    ann.photos(&json!({ "do": "sharedAdd", "album": w.album, "ids": [id] })).unwrap();
    w.sync(&ravi);

    // its details: the camera's, and nothing of where
    let d = ask(&ravi, "sharedDetails", &id).unwrap();
    assert_eq!((&d["width"], &d["bytes"], &d["camera"]), (&json!(64), &json!(located.len()), &json!("Apple iPhone 15")));
    let keys: Vec<&String> = d.as_object().unwrap().keys().collect();
    assert!(!keys.iter().any(|k| ["lat", "lon", "place", "near", "name"].contains(&k.as_str())), "{keys:?}");

    // its own pixels, only while it is the one zoomed into
    let token = crate::photos::session_token(&ravi).unwrap();
    let piece = |id: &str| ravi.photo_bytes(&format!("/{token}/a/{}/d/0/0-0/{id}", w.album));
    assert!(piece(&id).is_err());
    assert_eq!(ask(&ravi, "sharedDeep", &id).unwrap(), json!({ "width": 64, "height": 48 }));
    assert!(piece(&id).unwrap().0.starts_with(&[0xff, 0xd8]));
    assert!(piece(&w.photo).is_err(), "another photo's pixels");
    ask(&ravi, "sharedDeepDone", &id).unwrap();
    assert!(piece(&id).is_err());

    // saved twice it is one photo, byte for byte, dated as in the album
    let first = ask(&ravi, "sharedSave", &id).unwrap();
    assert_eq!(ask(&ravi, "sharedSave", &id).unwrap(), first);
    let mine = first["id"].as_str().unwrap().to_string();
    assert_ne!(mine, id, "the album's own id says where it came from");
    let count = |d: &Device| d.photos(&json!({ "do": "summary" })).unwrap().as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>();
    assert_eq!(count(&ravi), 1);
    assert_eq!(ravi.photos_original(&json!({ "id": mine })).unwrap().1, located);
    let taken = |d: &Device, v: Value| d.photos(&v).unwrap()["taken"].clone();
    assert_eq!(taken(&ravi, json!({ "do": "details", "id": mine })), d["taken"]);

    // in Trash it stays there, and the person is told; gone, it can be saved anew
    ravi.photos(&json!({ "do": "trash", "id": mine })).unwrap();
    assert_eq!(ask(&ravi, "sharedSave", &id).unwrap(), json!({ "id": mine, "trashed": true }));
    assert_eq!(count(&ravi), 0);
    ravi.photos(&json!({ "do": "emptyTrash" })).unwrap();
    assert_eq!(ask(&ravi, "sharedSave", &id).unwrap()["trashed"], false);
    assert_eq!(count(&ravi), 1);

    // it is his: out of the album, it stays in his library
    ann.photos(&json!({ "do": "sharedRemove", "album": w.album, "ids": [id] })).unwrap();
    w.sync(&ravi);
    assert_eq!(count(&ravi), 1);
    for what in ["sharedSave", "sharedDetails", "sharedDeep"] { assert!(ask(&ravi, what, &id).is_err(), "{what} of one no longer there"); }
}

// Apple, iPhone 15, and the GPS of Boston (little-endian EXIF)
fn located_tiff() -> Vec<u8> {
    fn entry(b: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32) {
        b.extend(tag.to_le_bytes()); b.extend(kind.to_le_bytes()); b.extend(count.to_le_bytes()); b.extend(value.to_le_bytes());
    }
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    b.extend(3u16.to_le_bytes());
    entry(&mut b, 0x010f, 2, 6, 50);
    entry(&mut b, 0x0110, 2, 10, 56);
    entry(&mut b, 0x8825, 4, 1, 100);
    b.extend(0u32.to_le_bytes());
    b.extend(b"Apple\0iPhone 15\0");
    b.resize(100, 0);
    b.extend(4u16.to_le_bytes());
    entry(&mut b, 1, 2, 2, u32::from(b'N'));
    entry(&mut b, 2, 5, 3, 200);
    entry(&mut b, 3, 2, 2, u32::from(b'W'));
    entry(&mut b, 4, 5, 3, 224);
    b.resize(200, 0);
    for (n, d) in [(42u32, 1u32), (21, 1), (0, 1), (71, 1), (3, 1), (0, 1)] { b.extend(n.to_le_bytes()); b.extend(d.to_le_bytes()); }
    b
}
