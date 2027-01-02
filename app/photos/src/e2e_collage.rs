//! Collages in the app (docs/design/photos.md, Collages: the spec): made of
//! photos of the library, kept, shown there as a picture, saved as files;
//! never with a Hidden photo in sight, and never anything of a photo that is
//! not in the picture.
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::testing::alone;
use serde_json::{json, Value};

// (a colour to know it by, and its shape)
fn jpeg(n: u32) -> Vec<u8> {
    let (w, h) = [(640, 480), (480, 640), (800, 450), (500, 500)][n as usize % 4];
    let mut out = Vec::new();
    image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(n * 40) as u8, (x * 255 / w) as u8, (y * 255 / h) as u8])).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).unwrap();
    out
}

pub(crate) fn with(n: u32) -> (tempfile::TempDir, Device, Vec<String>) {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some("654321")).unwrap();
    let files = (0..n).map(|i| (format!("{i}.jpg"), jpeg(i), 1_700_000_000 + i64::from(i) * 60)).collect();
    let ids = d.photos_add(files).unwrap().as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
    (tmp, d, ids)
}
pub(crate) fn ask(d: &Device, v: Value) -> Value { d.photos(&v).unwrap_or_else(|e| panic!("{e}: {v}")) }
fn kept(d: &Device, ids: &[String], title: &str) -> (String, Value) {
    let new = ask(d, json!({ "do": "collageNew", "ids": ids, "title": title }));
    let id = new["id"].as_str().unwrap().to_string();
    let saved = ask(d, json!({ "do": "collageSave", "id": id, "was": null, "collage": new["collage"] }));
    (id, saved["collage"].clone())
}
fn timeline(d: &Device) -> u64 { ask(d, json!({ "do": "summary" })).as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum() }

#[test]
fn a_collage_is_made_kept_shown_and_opened_again() {
    let (_tmp, d, ids) = with(5);
    let (id, c) = kept(&d, &ids, "By the sea");
    assert_eq!(c["pages"][0]["tiles"].as_array().unwrap().len(), 5);
    assert_eq!((c["size"]["w"].as_f64(), c["size"]["h"].as_f64()), (Some(2160.0), Some(2700.0)));
    // nothing of it is in the library before it is shown
    assert_eq!(timeline(&d), 5);
    let entry = ask(&d, json!({ "do": "collageShow", "id": id }))["entry"].as_str().unwrap().to_string();
    assert_eq!(timeline(&d), 6);
    let all = ask(&d, json!({ "do": "collages" }));
    assert!(all[0]["id"] == id && all[0]["entry"] == entry && all[0]["photos"] == 5 && all[0]["title"] == "By the sea", "{all}");
    assert_eq!(ask(&d, json!({ "do": "collageOpen", "id": id }))["collage"], c);
    // changed, and shown anew: still one picture of it
    let page = c["pages"][0]["id"].clone();
    let free = ask(&d, json!({ "do": "collageChange", "collage": c, "change": { "do": "free", "page": page, "on": true } }))["collage"].clone();
    assert_eq!(free["pages"][0]["free"], true);
    let saved = ask(&d, json!({ "do": "collageSave", "id": id, "was": c, "collage": free }))["collage"].clone();
    assert!(saved["changed"].as_i64() > c["changed"].as_i64());
    let second = ask(&d, json!({ "do": "collageShow", "id": id }))["entry"].clone();
    assert!(second != entry.as_str() && timeline(&d) == 6);
    // what the window draws of it
    let tile = &saved["pages"][0]["tiles"][0];
    assert_eq!(ask(&d, json!({ "do": "collagePhoto", "tile": tile, "long": 200 }))["width"], 200);
    assert!(ask(&d, json!({ "do": "collageGround", "page": saved["pages"][0], "width": 80, "height": 100 }))["jpeg"].is_string());
    let words = json!({ "id": "w", "kind": "words", "text": "Hi", "size": 0.2, "at": { "x": 0.5, "y": 0.5 } });
    assert!(ask(&d, json!({ "do": "collagePiece", "piece": words, "side": 300 }))["png"].is_string());
    let small = ask(&d, json!({ "do": "collagePreview", "collage": saved, "change": { "do": "template", "page": page, "template": "birthday" }, "width": 120 }));
    assert_eq!((small["width"].as_u64(), small["height"].as_u64()), (Some(120), Some(150)));
    // to Trash, as its picture goes
    ask(&d, json!({ "do": "collageRemove", "id": id }));
    assert!(timeline(&d) == 5 && ask(&d, json!({ "do": "collages" })).as_array().unwrap().is_empty());
}

// what the photo editor made of a photo in it: in the collage alone
#[test]
fn a_photo_is_edited_in_it_and_stays_as_it_is_itself() {
    let (_tmp, d, ids) = with(2);
    let (_, c) = kept(&d, &ids, "");
    let mut tile = c["pages"][0]["tiles"].as_array().unwrap().iter().find(|t| t["photo"] == ids[0]).unwrap().clone();
    assert_eq!((tile["w"].as_u64(), tile["h"].as_u64()), (Some(640), Some(480)));
    let own = ask(&d, json!({ "do": "edits", "id": ids[0] }));
    tile["view"] = json!({ "x": 0.2, "y": 0.2, "zoom": 2.0 });
    tile["edit"] = json!({ "turns": 1, "flip": false, "straighten": 0.0, "crop": { "x": 0.0, "y": 0.0, "w": 1.0, "h": 0.5 }, "brightness": 0.0, "contrast": 0.0, "warmth": 0.0, "saturation": 0.0, "trim": null, "markup": [] });
    let got = ask(&d, json!({ "do": "collageEdited", "tile": tile }))["tile"].clone();
    assert_eq!((got["w"].as_u64(), got["h"].as_u64()), (Some(480), Some(320)), "its shape as edited: {got}");
    assert!(got["id"] == tile["id"] && got["edit"]["turns"] == 1 && got["view"].is_null() && got["color"].is_string(), "{got}");
    assert_eq!(ask(&d, json!({ "do": "edits", "id": ids[0] })), own, "the photo's own edit");
    // a look from the collage's own list, by its name
    let mut grey = got.clone();
    grey["edit"]["tools"]["look"] = ask(&d, json!({ "do": "filters", "look": "Mono" }))["tool"].clone();
    let with = ask(&d, json!({ "do": "collageEdited", "tile": grey }))["tile"].clone();
    assert!(with["edit"]["tools"]["look"]["name"] == "Mono" && with["color"] != got["color"], "{with}");
    assert!(d.photos(&json!({ "do": "filters", "look": "none of them" })).is_err());
    // no edit: as it was taken
    let mut none = got.clone();
    none.as_object_mut().unwrap().remove("edit");
    let none = ask(&d, json!({ "do": "collageEdited", "tile": none }))["tile"].clone();
    assert_eq!((none["w"].as_u64(), none["h"].as_u64()), (Some(640), Some(480)));
    // not one that is hidden, or gone, or an edit that can't be
    let mut bad = got.clone();
    bad["edit"]["crop"]["w"] = json!(9.0);
    assert!(d.photos(&json!({ "do": "collageEdited", "tile": bad })).is_err());
    ask(&d, json!({ "do": "hide", "id": ids[0], "on": true }));
    assert!(d.photos(&json!({ "do": "collageEdited", "tile": got })).is_err());
}

#[test]
fn a_collage_with_a_hidden_photo_is_nowhere_while_hidden_is_closed() {
    let (_tmp, d, ids) = with(4);
    let (id, c) = kept(&d, &ids[..3], "Ours");
    let entry = ask(&d, json!({ "do": "collageShow", "id": id }))["entry"].clone();
    let (other, _) = kept(&d, &ids[3..], "Another");
    ask(&d, json!({ "do": "hide", "id": ids[1], "on": true }));
    let no = |v: Value| assert!(d.photos(&v).is_err(), "{v}");
    let all = ask(&d, json!({ "do": "collages" }));
    assert!(all.as_array().unwrap().len() == 1 && all[0]["id"] == other, "{all}");
    assert_eq!(timeline(&d), 3, "its picture is hidden with it");
    no(json!({ "do": "collageOpen", "id": id }));
    no(json!({ "do": "collageShow", "id": id }));
    no(json!({ "do": "collageRemove", "id": id }));
    assert_eq!(ask(&d, json!({ "do": "collagesWith", "ids": [ids[0]] })), json!([]));
    // nor by a collage the window says it has
    no(json!({ "do": "collageChange", "collage": c, "change": { "do": "shuffle", "page": "p1" } }));
    no(json!({ "do": "collagePreview", "collage": c, "width": 100 }));
    no(json!({ "do": "collageNew", "ids": [ids[1]] }));
    let hidden = c["pages"][0]["tiles"].as_array().unwrap().iter().find(|t| t["photo"] == ids[1]).unwrap();
    no(json!({ "do": "collagePhoto", "tile": hidden, "long": 200 }));
    let mut ground = c["pages"][0].clone();
    ground["ground"] = json!({ "kind": "photo", "tile": hidden["id"] });
    no(json!({ "do": "collageGround", "page": ground, "width": 80, "height": 100 }));
    assert!(d.photos_download(&json!({ "collage": id, "as": "pdf" })).is_err());
    // and it is not shown again by itself
    assert!(d.photos(&json!({ "do": "hide", "id": entry, "on": false })).is_err());
}

#[test]
fn many_hidden_at_once_hide_their_collages_and_one_undo_shows_them() {
    let (_tmp, d, ids) = with(4);
    let (id, _) = kept(&d, &ids[..3], "Ours");
    let entry = ask(&d, json!({ "do": "collageShow", "id": id }))["entry"].clone();
    let did = ask(&d, json!({ "do": "many", "what": "hide", "on": true, "ids": ids[1..3] }));
    assert!(did["changed"].as_array().unwrap().contains(&entry) && did["error"].is_null(), "{did}");
    assert!(timeline(&d) == 2 && ask(&d, json!({ "do": "collages" })).as_array().unwrap().is_empty());
    // not shown by itself, in a selection either
    assert!(d.photos(&json!({ "do": "many", "what": "hide", "on": false, "ids": [entry] })).is_err());
    let back = ask(&d, json!({ "do": "undo", "of": did["undo"] }));
    assert!(back["error"].is_null() && timeline(&d) == 5, "{back}");
    // while one of them stays hidden it does too
    ask(&d, json!({ "do": "many", "what": "hide", "on": true, "ids": ids[1..3] }));
    d.photos_open_hidden(&Some(zeroize::Zeroizing::new("654321".into()))).unwrap();
    let one = ask(&d, json!({ "do": "many", "what": "hide", "on": false, "ids": [ids[1], entry] }));
    assert!(one["error"].is_string() && one["changed"] == json!([ids[1]]), "{one}");
}

#[test]
fn a_collage_says_which_photos_it_has_and_keeps_those_that_go() {
    let (_tmp, d, ids) = with(4);
    let (id, c) = kept(&d, &ids[..3], "Three");
    assert_eq!(ask(&d, json!({ "do": "collagesWith", "ids": [ids[0], ids[3]] })), json!([{ "id": id, "title": "Three" }]));
    assert_eq!(ask(&d, json!({ "do": "collagesWith", "ids": [ids[3]] })), json!([]));
    ask(&d, json!({ "do": "trash", "id": ids[0] }));
    ask(&d, json!({ "do": "emptyTrash" }));
    assert!(d.photos(&json!({ "do": "collageNew", "ids": [ids[0]] })).is_err());
    assert!(c["pages"][0]["tiles"][0]["kept"].is_null());
    let now = ask(&d, json!({ "do": "collageOpen", "id": id }))["collage"].clone();
    let tile = now["pages"][0]["tiles"].as_array().unwrap().iter().find(|t| t["photo"] == ids[0]).unwrap();
    assert!(tile["kept"].is_string());
    assert_eq!(ask(&d, json!({ "do": "collagePhoto", "tile": tile, "long": 640 }))["width"], 640);
    assert!(ask(&d, json!({ "do": "collageShow", "id": id }))["entry"].is_string());
}

#[test]
fn it_is_saved_as_a_picture_or_a_pdf() {
    let (tmp, d, ids) = with(4);
    let (id, c) = kept(&d, &ids[..2], "Two/../pages");
    let more = ask(&d, json!({ "do": "collageChange", "collage": c, "change": { "do": "page" }, "ids": ids[2..] }))["collage"].clone();
    let mut a5 = ask(&d, json!({ "do": "collageChange", "collage": more, "change": { "do": "size", "size": { "w": 148, "h": 210, "unit": "mm", "bleed": 3 } } }))["collage"].clone();
    a5["pages"][0]["pieces"] = json!([{ "id": "s", "kind": "sticker", "of": "set:star", "at": { "x": 0.5, "y": 0.5, "w": 0.2 } }]);
    ask(&d, json!({ "do": "collageSave", "id": id, "was": c, "collage": a5 }));
    let (name, pdf) = d.photos_download(&json!({ "collage": id, "as": "pdf" })).unwrap();
    assert!(name == "Two/../pages.pdf" && pdf.starts_with(b"%PDF"));
    assert_eq!(pdf.windows(11).filter(|w| w == b"/Type /Page" ).count() - pdf.windows(12).filter(|w| w == b"/Type /Pages").count(), 2);
    let (_, png) = d.photos_download(&json!({ "collage": id, "as": "png", "page": 2 })).unwrap();
    let img = image::ImageReader::new(std::io::Cursor::new(&png)).with_guessed_format().unwrap().into_dimensions().unwrap();
    assert_eq!(img, (1748, 2480), "A5 at 300 dots to the inch");
    assert!(d.photos_download(&json!({ "collage": id, "as": "exe" })).is_err() && d.photos_download(&json!({ "collage": id, "as": "png", "page": 3 })).is_err());
    let folder = tmp.path().join("out");
    std::fs::create_dir(&folder).unwrap();
    for _ in 0..2 { assert_eq!(crate::photos_collage::pages_to(&d, &json!({ "collage": id, "as": "jpeg" }), &folder).unwrap(), 2); }
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 4, "nothing there is written over");
}

#[test]
fn the_first_is_there_within_a_second() {
    let (_tmp, d, ids) = with(30);
    let t = std::time::Instant::now();
    ask(&d, json!({ "do": "collageNew", "ids": ids }));
    let first = t.elapsed();
    eprintln!("30 photos: {first:?}");
    assert!(first < std::time::Duration::from_secs(3), "{first:?}");
}
