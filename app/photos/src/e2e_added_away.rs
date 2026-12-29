//! Photos added while no box answers (docs/design/photos.md, Import): in the
//! library at once, there after a restart, and sent once a box answers
use crate::prelude::*;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{again, second, until_whole, with_slow_box, PIN, PLACE};
use serde_json::json;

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

// the bytes a photo was added as, its tile and its picture read with it
fn whole(d: &Device, id: &str, film: bool) -> Vec<u8> {
    let token = d.photos(&json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    // a film of no frames has neither
    for kind in ["g", "s"].into_iter().filter(|_| !film) {
        d.photo_bytes(&format!("/{token}/{kind}/{id}")).unwrap_or_else(|e| panic!("{kind}: {e}"));
    }
    let p = crate::photos::library_of(d).unwrap();
    let id = hex::decode(id).unwrap().try_into().unwrap();
    let lib = p.read();
    lib.original(&crate::photos::Store(d), &id, false).unwrap()
}

#[test]
fn a_photo_added_with_no_box_is_in_at_once_and_sent_later() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("d");
    let (d, slow) = with_slow_box(&dir);
    // one of the same month on the box, its bytes no more on this device
    let before = d.photos_add(vec![("before.jpg".into(), jpeg(1), 1_700_000_000)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    until_whole(&d);
    assert!(commonty_app_device::testing::let_go(d.read_copy().unwrap().dir()) > 0);
    slow.off(true);
    // the first photo again, two new ones, and a film too large to hold whole
    let mut film = Vec::new();
    for (kind, body) in [(b"ftyp", b"isom\0\0\0\0isom".to_vec()), (b"mdat", vec![7; commonty_photos_store::library::BIG as usize])] {
        film.extend((body.len() as u32 + 8).to_be_bytes());
        film.extend(kind);
        film.extend(body);
    }
    let files = [("same.jpg", jpeg(1)), ("one.jpg", jpeg(2)), ("two.jpg", jpeg(3)), ("film.mp4", film)];
    let paths = files.iter().map(|(name, bytes)| {
        let at = tmp.path().join(name);
        std::fs::write(&at, bytes).unwrap();
        std::fs::File::open(&at).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_100)).unwrap();
        at
    });
    let added = d.photos_add_paths(paths.collect()).unwrap();
    let ids: Vec<String> = added.as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap_or_else(|| panic!("{added}")).to_string()).collect();
    assert_eq!(ids.len(), 4);
    let there = |d: &Device| {
        // the first one's pieces are on the box already, and no more here
        for (id, (name, bytes)) in ids.iter().zip(&files).skip(1) {
            assert!(whole(d, id, name.ends_with("mp4")) == *bytes, "{name}");
        }
        let p = crate::photos::library_of(d).unwrap();
        let mut names: Vec<String> = p.read().library().items.values().map(|i| i.name.clone()).collect();
        names.sort();
        assert_eq!(names, ["before.jpg", "film.mp4", "one.jpg", "same.jpg", "two.jpg"]);
    };
    there(&d);
    // started again, and still no box
    d.lock(Why::Asked);
    drop(d);
    let d = again(&dir);
    d.unlock(Some(PIN)).unwrap();
    there(&d);
    // the box is back: another device reads them, and the older one's tile
    slow.off(false);
    d.with_client_mut(|c| {
        c.attach(PLACE, "r", "h", "box", std::sync::Arc::new(commonty_app_device::net::Reach::new(slow.clone())));
        Ok(())
    })
    .unwrap();
    until_whole(&d);
    let other = second(&d, &tmp.path().join("other"), &slow);
    let content = |id: &str| {
        let p = crate::photos::library_of(&d).unwrap();
        let lib = p.read();
        lib.library().items[id].content.clone()
    };
    for (id, (name, _)) in ids.iter().zip(&files).chain([(&before, &("before.jpg", jpeg(1)))]) {
        let stored = format!("photos/o/{}", content(id));
        let there = other.get(&stored).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(there == d.get_file(&stored).unwrap(), "{name}");
    }
}
