//! A collage as a video: what moves in it, and what must not
use crate::e2e_collage::{ask, with};
use crate::photos::PhotosExt;
use crate::photos_mend::PhotosMendExt;
use commonty_storage_ffmpeg::{clip::{Clip, Want}, film::{film, Shape}, still::available};
use serde_json::{json, Value};
use std::sync::Arc;

// red at first, then blue, over a band of thin bars
fn red_then_blue() -> Vec<u8> {
    film(Shape { wide: 320, high: 240, fps: 10, pictures: 40 }, None, |n| Ok((0..320 * 240).flat_map(|i| if i / 320 > 190 { [if i % 320 / 8 % 2 == 0 { 10 } else { 245 }; 3] } else if n < 20 { [220, 20, 20] } else { [20, 20, 220] }).collect())).unwrap()
}
// the middle of a made video, at so many tenths of a second
fn middle(mp4: Vec<u8>, at: usize) -> [u8; 3] {
    let held = Arc::new(mp4);
    let total = held.len() as u64;
    let mut c = Clip::open(total, Arc::new(move |at, len| held.get(at as usize..(at + len).min(total) as usize).map(<[u8]>::to_vec).ok_or_else(|| "past".into())), Want { wide: 64, high: 64, fps: 10, pictures: 60 }).unwrap();
    let p = std::iter::from_fn(|| c.picture()).nth(at).unwrap();
    let i = (32 * 64 + 32) * 3;
    [p[i], p[i + 1], p[i + 2]]
}
// how much the light differs along a line near its foot
fn bars(mp4: Vec<u8>) -> u8 {
    let held = Arc::new(mp4);
    let total = held.len() as u64;
    let mut c = Clip::open(total, Arc::new(move |at, len| held.get(at as usize..(at + len).min(total) as usize).map(<[u8]>::to_vec).ok_or_else(|| "past".into())), Want { wide: 540, high: 540, fps: 10, pictures: 9 }).unwrap();
    let p = std::iter::from_fn(|| c.picture()).nth(8).unwrap();
    let line: Vec<u8> = (150..390).map(|x| p[(490 * 540 + x) * 3]).collect();
    line.iter().max().unwrap() - line.iter().min().unwrap()
}
fn red(p: [u8; 3]) -> bool { p[0] > 150 && p[2] < 90 }
fn blue(p: [u8; 3]) -> bool { p[2] > 150 && p[0] < 90 }

#[test]
fn a_video_and_a_motion_photo_play_in_it_and_what_is_hidden_never_shows() {
    if !available() { eprintln!("no contained ffmpeg here: not tried"); return; }
    let (_tmp, d, ids) = with(2);
    let movie = red_then_blue();
    let green = { let mut out = Vec::new(); image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_pixel(640, 480, image::Rgb([20, 200, 20]))).unwrap(); out };
    let added = d.photos_add(vec![("a.mp4".into(), movie.clone(), 1_727_200_800), ("PXL_1.MP.jpg".into(), [&green[..], &movie[..]].concat(), 1_727_200_900), ("PXL_2.MP.jpg".into(), [&green[..], b"and no film"].concat(), 1_727_200_950)]).unwrap();
    let new: Vec<String> = added.as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap_or_else(|| panic!("{added}")).to_string()).collect();
    let (video, motion, empty) = (&new[0], &new[1], &new[2]);
    // the video gets a picture of its own first (photos_mend.rs)
    let began = std::time::Instant::now();
    while crate::photos_mend::mending_now(&d.dir) { assert!(began.elapsed().as_secs() < 60); std::thread::sleep(std::time::Duration::from_millis(50)); }
    d.photos_mend();
    let one = |id: &str| ask(&d, json!({ "do": "collageNew", "ids": [id], "size": "square" }))["collage"].clone();
    let moves = |c: &Value| ask(&d, json!({ "do": "collageMoves", "collage": c }))["moves"].as_u64().unwrap();
    let play = |c: &Value| -> Result<Vec<u8>, String> {
        use base64::Engine as _;
        d.photos(&json!({ "do": "collagePlay", "collage": c, "page": c["pages"][0]["id"] })).map(|v| base64::engine::general_purpose::STANDARD.decode(v["mp4"].as_str().unwrap()).unwrap())
    };
    for id in [video, motion] {
        let c = one(id);
        assert_eq!(moves(&c), 1);
        let mp4 = play(&c).unwrap();
        assert!(red(middle(mp4.clone(), 8)) && blue(middle(mp4.clone(), 30)), "{id}");
        // as sharp as it is, where its entry does not say how large it is
        assert!(bars(mp4) > 150, "{id}");
    }
    // photos alone, and one whose name alone says it moves
    assert_eq!(play(&one(&ids[0])).unwrap_err(), "nothing in this collage moves");
    assert_eq!(play(&one(empty)).unwrap_err(), "nothing in this collage moves");
    // something covered in the collage, or in the photo since: it stands still
    let cover = json!({ "markup": [{ "kind": "cover", "rect": { "x": 0.4, "y": 0.4, "w": 0.2, "h": 0.2 }, "color": "#FFFFFF" }] });
    let mut c = one(motion);
    c["pages"][0]["tiles"][0]["edit"] = cover.clone();
    assert!(moves(&c) == 0 && play(&c).is_err());
    let bare = one(motion);
    d.photos(&json!({ "do": "edit", "id": motion, "recipe": cover })).unwrap();
    assert!(ask(&d, json!({ "do": "edits", "id": motion }))["edits"]["markup"].is_array());
    assert!(play(&bare).is_err());
    // another edit is in every picture of it
    let mut c = one(video);
    c["pages"][0]["tiles"][0]["edit"] = json!({ "saturation": -1.0 });
    let p = middle(play(&c).unwrap(), 8);
    assert!(p[0].abs_diff(p[2]) < 20, "{p:?}");
    // saved whole, page after page: the second comes once the first is over
    let mut c = ask(&d, json!({ "do": "collageNew", "ids": [video], "size": "square", "title": "Ours" }));
    c["collage"] = ask(&d, json!({ "do": "collageChange", "collage": c["collage"], "change": { "do": "page" }, "ids": [ids[0]] }))["collage"].clone();
    ask(&d, json!({ "do": "collageSave", "id": c["id"], "was": null, "collage": c["collage"] }));
    let (name, mp4) = d.photos_download(&json!({ "collage": c["id"], "as": "mp4" })).unwrap();
    assert_eq!(name, "Ours.mp4");
    assert!(red(middle(mp4.clone(), 8)) && { let p = middle(mp4, 50); !red(p) && !blue(p) });
    // Hidden: nothing of it, to the window or a program
    ask(&d, json!({ "do": "hide", "id": video, "on": true }));
    assert!(d.photos_download(&json!({ "collage": c["id"], "as": "mp4" })).is_err() && play(&c["collage"]).is_err());
}
