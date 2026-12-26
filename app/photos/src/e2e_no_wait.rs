//! An album made while a sync waits for a box that says nothing
use crate::prelude::*;
use commonty_app_device::testing::{again, with_slow_box, PIN};
use serde_json::json;
use std::time::{Duration, Instant};

#[test]
fn an_album_is_made_while_a_sync_waits_for_a_box() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(tmp.path());
    d.photos(&json!({ "do": "albums" })).unwrap();
    slow.hold();
    let syncing = d.clone();
    let sync = std::thread::spawn(move || syncing.sync_now());
    commonty_app_device::testing::until_a_sync_waits(&d, &slow);
    let began = Instant::now();
    d.photos(&json!({ "do": "albumNew", "album": "0123456789abcdef0123456789abcdef", "name": "Summer" })).unwrap();
    assert!(began.elapsed() < Duration::from_secs(4), "waited {:?}", began.elapsed());
    assert!(slow.waiting() > 0, "the box had not answered yet");
    let shown = |d: &commonty_app_device::device::Device| d.photos(&json!({ "do": "albums" })).unwrap().to_string().contains("Summer");
    assert!(shown(&d), "not on the screen at once");
    slow.release();
    sync.join().unwrap();
    // it gave way, and another is due: nothing is refused for that
    d.photos(&json!({ "do": "albumNew", "album": "1123456789abcdef0123456789abcdef", "name": "Autumn" })).unwrap();
    // the app stopped before any box heard of it
    drop(d);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    assert!(shown(&d), "gone with the app");
}

// However little this device knows of how new its view is, what a person
// makes, marks or adds is taken
#[test]
fn a_change_is_taken_however_old_the_view_is() {
    crate::register();
    use commonty_app_device::testing::{that_knows, KNOWN};
    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, 60]));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).unwrap();
    let mut refused = Vec::new();
    for how in KNOWN {
        let tmp = tempfile::tempdir().unwrap();
        let d = that_knows(tmp.path(), how);
        let album = "0123456789abcdef0123456789abcdef";
        let mut said = |what: &str, r: Result<(), String>| {
            if let Err(e) = r {
                refused.push(format!("{how:?}, {what}: {e}"));
            }
        };
        said("album", d.photos(&json!({ "do": "albumNew", "album": album, "name": "Summer" })).map(|_| ()));
        let added = d.photos_add(vec![("beach.jpg".into(), jpeg.clone(), 1_700_000_000)]);
        let id = added.as_ref().ok().and_then(|a| a[0]["id"].as_str().map(str::to_string));
        said("import", id.clone().map(|_| ()).ok_or(format!("{added:?}")));
        let Some(id) = id else { continue };
        said("favourite", d.photos(&json!({ "do": "favourite", "id": id, "on": true })).map(|_| ()));
        said("into the album", d.photos(&json!({ "do": "albumAdd", "album": album, "ids": [id] })).map(|_| ()));
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}
