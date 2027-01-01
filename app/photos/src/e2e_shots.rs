//! What a phone's shot has besides its picture, through the app (photos.md,
//! Photo types): the film in a motion photo, and a RAW shown with its photo
use crate::prelude::*;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::with_slow_box;
use serde_json::{json, Value};

fn jpeg(shade: u8) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, shade]))).unwrap();
    out
}

// a film of a second as small as one is read, its index last as a phone writes it
fn mp4() -> Vec<u8> {
    let b = |k: &[u8], d: &[u8]| [&((d.len() + 8) as u32).to_be_bytes()[..], k, d].concat();
    let mut head = vec![0u8; 100];
    (head[14], head[18]) = (3, 3);
    [b(b"ftyp", b"isom\0\0\0\0"), b(b"mdat", b"film"), b(b"moov", &b(b"mvhd", &head))].concat()
}

#[test]
fn a_shots_film_plays_and_its_raw_is_one_tile_with_it() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, _slow) = with_slow_box(&tmp.path().join("d"));
    let ask = |v: Value| d.photos(&v).unwrap();
    let film = mp4();
    let picture = jpeg(90);
    let says = format!("http://ns.adobe.com/xap/1.0/\0<rdf:li><Container:Item Item:Semantic=\"MotionPhoto\" Item:Length=\"{}\"/></rdf:li>", film.len());
    let motion = [&picture[..2], b"\xff\xe1", &(says.len() as u16 + 2).to_be_bytes(), says.as_bytes(), &picture[2..], &film].concat();
    let raw = commonty_photos_core::raw::sample(&jpeg(40), 1, "2024:05:18 14:30:12");
    // (a file copied long after: the name says when)
    let add = |name: &str, bytes: &[u8]| d.photos_add(vec![(name.into(), bytes.to_vec(), 1_800_000_000)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    let moving = add("PXL_20240518_143100500.MP.jpg", &motion);
    let (shown, kept) = (add("PXL_20240518_143012123.RAW-01.COVER.jpg", &jpeg(60)), add("PXL_20240518_143012123.RAW-02.ORIGINAL.dng", &raw));

    let month = ask(json!({ "do": "month", "month": 202405 }));
    let listed: Vec<(&str, i64)> = month.as_array().unwrap().iter().map(|e| (e["id"].as_str().unwrap(), e["taken"].as_i64().unwrap())).collect();
    assert_eq!(listed, [(moving.as_str(), 1_716_042_660), (shown.as_str(), 1_716_042_612)], "{month}");

    // each leads to the other, and both files are as they came
    for (a, b) in [(&shown, &kept), (&kept, &shown)] {
        let others = ask(json!({ "do": "details", "id": a }))["shots"].clone();
        assert!(others.as_array().unwrap().len() == 1 && others[0]["id"] == **b, "{others}");
    }
    // of three, each leads to the next and round
    let before = add("PXL_20240518_143012123.RAW-03.ORIGINAL.jpg", &jpeg(200));
    let next = |id: &str| ask(json!({ "do": "details", "id": id }))["shots"][0]["id"].as_str().unwrap().to_string();
    let round = [next(&shown), next(&next(&shown)), next(&next(&next(&shown)))];
    assert!(round[2] == shown && round.contains(&kept) && round.contains(&before), "{round:?}");
    assert_eq!(d.photos_original(&json!({ "id": kept })).unwrap().1, raw);
    // and go to Trash, and come back, together
    ask(json!({ "do": "trash", "id": shown }));
    assert!(!ask(json!({ "do": "details", "id": kept }))["trashed"].is_null());
    ask(json!({ "do": "restore", "id": shown }));
    assert!(ask(json!({ "do": "details", "id": kept }))["trashed"].is_null());

    // the film, whole and in parts, its index moved to the front
    let token = ask(json!({ "do": "session" }))["token"].as_str().unwrap().to_string();
    let play = |id: &str, from: u64, n: u64| d.video_bytes(&format!("/{token}/m/{id}"), from, n);
    let all = play(&moving, 0, 1 << 20).unwrap();
    assert_eq!((all.bytes.len(), all.total), (film.len(), film.len() as u64));
    assert!(all.bytes.windows(4).position(|w| w == b"moov") < all.bytes.windows(4).position(|w| w == b"mdat"));
    assert_eq!(play(&moving, 8, 4).unwrap().bytes, all.bytes[8..12]);
    assert!(play(&moving, 1 << 20, 4).is_err() && play(&shown, 0, 4).is_err(), "past its end, and of one that has none");
    // threat: the film of a hidden photo, played once, is asked for when
    // Hidden is closed or the device is locked
    ask(json!({ "do": "hide", "id": moving, "on": true }));
    assert!(play(&moving, 0, 4).is_err());
    d.lock(Why::Asked);
    assert!(play(&moving, 0, 4).is_err());
}
