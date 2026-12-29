//! "Keep on this device" as Photos has it (docs/design/photos.md, Kept on this
//! device): what is kept opens with no box, an album follows what is put into
//! it, and a hidden photo is never kept
use crate::prelude::*;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{again, until_whole, with_room, with_slow_box, PIN};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// noise, so that no two are alike and none is small
fn jpeg(seed: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(640, 480, |x, y| {
        let n = (x + y * 640 + seed * 1_000_003).wrapping_mul(2_654_435_761);
        image::Rgb([(n >> 8) as u8, (n >> 16) as u8, (n >> 24) as u8])
    });
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}

fn here(d: &Device, what: &str, id: &str) -> Result<Value, String> {
    d.here(&json!({ "do": what, "things": [{ "app": "photos", "id": id, "title": "Kept" }] }))
}

fn kept(d: &Device, id: &str) -> Value {
    with_room(here(d, "list", "").unwrap())["things"].as_array().unwrap().iter().find(|t| t["id"] == id).cloned().unwrap_or_default()
}

// `originals` photos of it, and all of each on this device
fn whole(d: &Device, id: &str, originals: usize) -> bool {
    let files = crate::photos_here::kept_files(d, id).unwrap().unwrap_or_default();
    let t = kept(d, id);
    files.iter().filter(|f| f.starts_with("photos/o/")).count() == originals
        && here(d, "list", "").unwrap()["busy"] == false
        && t["files"] == files.len()
        && t["have"] == t["bytes"]
        && t["bytes"].as_u64() > Some(0)
}

struct Home {
    d: Device,
    slow: std::sync::Arc<commonty_app_device::testing::Slow>,
    tmp: tempfile::TempDir,
    ids: Vec<String>,
}

// a device with three photos of three months, all of it on the box
fn home() -> Home {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("d"));
    // nothing stays only because it was opened
    d.set_setting("cacheMb", &json!(0)).unwrap();
    let files = (0..3u32).map(|i| (format!("{i}.jpg"), jpeg(i), 1_700_000_000 - i64::from(i) * 40 * 86_400)).collect();
    let ids = d.photos_add(files).unwrap().as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
    until_whole(&d);
    Home { d, slow, tmp, ids }
}

fn away(h: &Home) {
    h.slow.off(true);
    let cache = h.d.read_copy().unwrap().dir().join("cache");
    for f in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        std::fs::remove_file(f.path()).unwrap();
    }
}

// the device started again, and what Photos keeps of what was looked at gone:
// only what is kept is left to open
fn restarted(h: Home) -> (Device, Vec<String>, tempfile::TempDir) {
    h.d.lock(Why::Asked);
    let dir = h.tmp.path().join("d");
    drop(h.d);
    let d = again(&dir);
    d.unlock(Some(PIN)).unwrap();
    (d, h.ids, h.tmp)
}

// its tile, its picture on the screen, and the file as it was added
fn opens(d: &Device, id: &str) -> [bool; 3] {
    let token = d.photos(&json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    let pic = |kind: &str| d.photo_bytes(&format!("/{token}/{kind}/{id}")).is_ok();
    [pic("g"), pic("s"), d.photos_original(&json!({ "id": id })).is_ok()]
}

#[test]
fn a_kept_photo_opens_with_no_box_and_after_a_restart() {
    let h = home();
    let id = format!("p/{}", h.ids[1]);
    here(&h.d, "keep", &id).unwrap();
    until("kept", || whole(&h.d, &id, 1));
    away(&h);
    let (d, ids, _tmp) = restarted(h);
    assert_eq!(opens(&d, &ids[1]), [true; 3]);
    let (_, original) = d.photos_original(&json!({ "id": ids[1] })).unwrap();
    assert!(original == jpeg(1), "as it was added");
    assert!(!opens(&d, &ids[2])[2], "one that is not kept is not here");
}

const LAKE: &str = "1a4e1a4e1a4e1a4e1a4e1a4e1a4e1a4e";

#[test]
fn an_album_follows_and_a_hidden_photo_is_not_kept() {
    let h = home();
    let ask = |v: Value| h.d.photos(&v).unwrap();
    let lake = format!("a/{LAKE}");
    ask(json!({ "do": "albumNew", "album": LAKE, "name": "Lake" }));
    ask(json!({ "do": "albumAdd", "album": LAKE, "ids": [h.ids[0]] }));
    here(&h.d, "keep", &lake).unwrap();
    until("the first", || whole(&h.d, &lake, 1));
    ask(json!({ "do": "albumAdd", "album": LAKE, "ids": [h.ids[1], h.ids[2]] }));
    until("the others", || whole(&h.d, &lake, 3));
    ask(json!({ "do": "hide", "id": h.ids[2], "on": true }));
    until("without the hidden one", || whole(&h.d, &lake, 2));
    let hidden = format!("p/{}", h.ids[2]);
    assert!(here(&h.d, "keep", &hidden).is_err(), "a hidden photo is not kept");
    for none in ["hidden", "trash", "a/none", "a/", "p/12", "lake"] {
        assert!(here(&h.d, "keep", none).is_err(), "{none}");
    }
    away(&h);
    assert_eq!(opens(&h.d, &h.ids[0]), [true; 3]);
    assert_eq!(opens(&h.d, &h.ids[1]), [true; 3]);
}

#[test]
fn all_photos_kept_are_those_added_later_too() {
    let h = home();
    here(&h.d, "keep", "timeline").unwrap();
    until("three", || whole(&h.d, "timeline", 3));
    let late = h.d.photos_add(vec![("late.jpg".into(), jpeg(9), 1_700_000_500)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    until_whole(&h.d);
    until("the fourth", || whole(&h.d, "timeline", 4));
    // in Trash it is let go of, and kept again once it is back
    h.d.photos(&json!({ "do": "trash", "id": late })).unwrap();
    until("without it", || whole(&h.d, "timeline", 3));
    h.d.photos(&json!({ "do": "restore", "id": late })).unwrap();
    until("with it again", || whole(&h.d, "timeline", 4));
}

fn on_disk(d: &Device) -> usize {
    std::fs::read_dir(d.read_copy().unwrap().dir().join("here")).map_or(0, |l| l.count())
}

#[test]
fn a_library_not_read_yet_lets_go_of_nothing() {
    let h = home();
    here(&h.d, "keep", "timeline").unwrap();
    until("three", || whole(&h.d, "timeline", 3));
    let had = on_disk(&h.d);
    assert!(had > 0);
    away(&h);
    // the device's own record of the library is lost, and no box to read it from
    let (cache, aside) = (h.tmp.path().join("d/photos/cache"), h.tmp.path().join("aside"));
    h.d.lock(Why::Asked);
    std::fs::rename(&cache, &aside).unwrap();
    h.d.unlock(Some(PIN)).unwrap();
    let d = &h.d;
    assert!(crate::photos_here::kept_files(d, "timeline").is_err(), "an empty library was taken for the whole");
    d.here_soon();
    until("looked", || here(d, "list", "").unwrap()["busy"] == false);
    assert_eq!((on_disk(d), kept(d, "timeline")["gone"] == true), (had, false));
    // read again, all of it is still here
    d.lock(Why::Asked);
    std::fs::remove_dir_all(&cache).unwrap();
    std::fs::rename(&aside, &cache).unwrap();
    d.unlock(Some(PIN)).unwrap();
    for id in &h.ids {
        assert_eq!(opens(d, id), [true; 3]);
    }
}
