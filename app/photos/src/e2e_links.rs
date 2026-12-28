//! An album as a stranger gets it through a link, with the door's own program
//! and two boxes (commonty_app_device::testing::links).
use crate::prelude::*;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::links::*;
use commonty_photos_core::exif;
use serde_json::{json, Value};

fn jpeg(shade: u8, place: bool) -> Vec<u8> {
    let img = image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([x as u8, y as u8, shade]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    if place {
        let tiff = tiff();
        let len = (tiff.len() as u16 + 8).to_be_bytes();
        out.splice(2..2, [&[0xff, 0xe1][..], &len, b"Exif\0\0", &tiff].concat());
    }
    out
}

// taken in 2026 at 46.5 N 9.25 E
fn tiff() -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    let entry = |b: &mut Vec<u8>, (tag, kind, count, value): (u16, u16, u32, u32)| {
        b.extend([&tag.to_le_bytes()[..], &kind.to_le_bytes(), &count.to_le_bytes(), &value.to_le_bytes()].concat());
    };
    b.extend(2u16.to_le_bytes());
    [(0x0132, 2, 20, 100), (0x8825, 4, 1, 130)].into_iter().for_each(|e| entry(&mut b, e));
    b.resize(100, 0);
    b.extend(b"2026:07:12 10:00:00\0");
    b.resize(130, 0);
    b.extend(4u16.to_le_bytes());
    let word = |w: &[u8; 4]| u32::from_le_bytes(*w);
    [(1, 2, 2, word(b"N\0\0\0")), (2, 5, 3, 200), (3, 2, 2, word(b"E\0\0\0")), (4, 5, 3, 224)].into_iter().for_each(|e| entry(&mut b, e));
    b.resize(200, 0);
    [46u32, 1, 30, 1, 0, 1, 9, 1, 15, 1, 0, 1].into_iter().for_each(|n| b.extend(n.to_le_bytes()));
    b
}

// ftyp, a moov with the place as a phone writes it, and the film
fn film() -> Vec<u8> {
    let boxed = |kind: &[u8; 4], body: &[u8]| [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat();
    let udta = boxed(b"udta", &boxed(b"\xa9xyz", b"\0\x12\x15\xc7+46.5000+009.2500/"));
    [boxed(b"ftyp", b"isom\0\0\0\0isom"), boxed(b"moov", &udta), boxed(b"mdat", &vec![7; 5 << 20])].concat()
}

#[test]
fn an_album_opens_for_a_stranger_as_its_owner_sees_it_and_never_says_where() {
    crate::register();
    let w = world();
    let d = &w.ann;
    let photos = |v: Value| d.photos(&v).unwrap();
    let (plain, film) = (jpeg(60, true), film());
    assert!(exif::read(&plain).lat.is_some());
    let added = d.photos_add(vec![
        ("beach.jpg".into(), plain.clone(), 1_700_000_000),
        ("beach.jpg".into(), jpeg(90, true), 1_700_000_100),
        ("house.jpg".into(), jpeg(120, true), 1_700_000_200),
        ("secret.jpg".into(), jpeg(200, true), 1_700_000_300),
        ("deleted.jpg".into(), jpeg(220, true), 1_700_000_400),
        ("beside.jpg".into(), jpeg(240, true), 1_700_000_500),
        ("dive.mp4".into(), film.clone(), 1_700_000_600),
    ]).unwrap();
    let id = |n: usize| added[n]["id"].as_str().unwrap_or_else(|| panic!("{added}")).to_string();
    // a blur over the house's number
    let blur = json!({ "markup": [{ "kind": "blur", "rect": { "x": 0.2, "y": 0.2, "w": 0.5, "h": 0.5 }, "size": 0.1 }] });
    photos(json!({ "do": "edit", "id": id(2), "recipe": blur.clone() }));
    let album = "a".repeat(32);
    photos(json!({ "do": "albumNew", "album": album, "name": "Lake" }));
    photos(json!({ "do": "albumAdd", "album": album, "ids": [id(0), id(1), id(2), id(3), id(4), id(6)] }));
    photos(json!({ "do": "hide", "id": id(3) }));
    photos(json!({ "do": "trash", "id": id(4) }));
    sync(d);

    let link_id = ask(d, json!({ "do": "make", "app": "photos", "from": [format!("album/{album}")] }))["made"].as_str().unwrap().to_string();
    let address = ready(d, &link_id)["address"].as_str().unwrap().to_string();
    let (list, got) = opened(w.site, &address, None).unwrap();
    assert_eq!((list.kind.as_str(), list.title.as_str()), ("photos", "Lake"));
    let mut names: Vec<&str> = list.items.iter().map(|i| i.name.as_str()).collect();
    names.sort_unstable();
    // not the hidden one, the deleted one, nor the one beside the album
    assert_eq!(names, ["beach (2).jpg", "beach.jpg", "dive.mp4", "house-edited.jpg"]);
    // whole, with its date, and not where
    // (both are of the same second: either may be the first)
    let beach = [&got["beach.jpg"], &got["beach (2).jpg"]].into_iter().find(|b| b.len() == plain.len()).unwrap();
    let said = exif::read(beach);
    assert!((said.lat, said.lon) == (None, None) && said.taken.is_some());
    assert!(got.contains_key("beach.jpg#tile") && got.contains_key("beach.jpg#screen"));
    // the video too, and else as it was
    let dive = &got["dive.mp4"];
    assert!(dive.len() == film.len() && dive.ends_with(&film[film.len() - (5 << 20)..]));
    assert!(dive.windows(18).any(|w| w == b"+00.0000+000.0000/") && !dive.windows(8).any(|w| w == b"+46.5000"));
    // the blur is in every picture of it: across it, no line of the photo is left
    for what in ["house-edited.jpg", "house-edited.jpg#tile", "house-edited.jpg#screen"] {
        let img = image::load_from_memory(&got[what]).unwrap().to_rgb8();
        let at = |x: f32| img.get_pixel((img.width() as f32 * x) as u32, (img.height() as f32 * 0.45) as u32).0[0] as i32;
        let (inside, outside) = ((at(0.44) - at(0.45)).abs(), (at(0.90) - at(0.95)).abs());
        assert!(inside <= 4 && outside > 8, "{what}: {inside} {outside}");
    }

    // another device that never showed Photos knows as well what is in it, and
    // sends no emptier album over this one
    sync(d);
    sync(&w.phone);
    let there = link(&w.phone, &link_id).unwrap();
    assert_eq!((there["state"].as_str(), there["files"].as_u64()), (Some("ready"), Some(4)));

    // the edit is undone and a photo leaves the album: the same link shows it so
    assert_eq!(photos(json!({ "do": "edit", "id": id(2), "recipe": null, "over": blur }))["ok"], true);
    photos(json!({ "do": "albumRemove", "album": album, "ids": [id(0)] }));
    let names = || opened(w.site, &address, None).map(|(l, _)| l.items.into_iter().map(|i| i.name).collect::<Vec<_>>()).unwrap();
    until("the link follows the album", || {
        d.links_now();
        let n = names();
        (n.contains(&"house.jpg".to_string()) && n.contains(&"beach.jpg".to_string()) && n.len() == 3).then_some(())
    });

    // some photos of the library, and one alone
    let two = ask(d, json!({ "do": "make", "app": "photos", "from": [format!("photo/{}", id(0)), format!("photo/{}", id(5))] }))["made"].as_str().unwrap().to_string();
    assert_eq!((ready(d, &two)["title"].as_str(), ready(d, &two)["files"].as_u64()), (Some("2 photos"), Some(2)));
    let hidden = d.links(&serde_json::from_value(json!({ "do": "make", "app": "photos", "from": [format!("photo/{}", id(3))] })).unwrap());
    assert!(hidden.is_err(), "a hidden photo is in no link");
    d.lock(Why::Asked);
    w.rt.shutdown_background();
}
