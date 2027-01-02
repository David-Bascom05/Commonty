//! Collages for programs (photos_collage_agent.rs): one made, every part of
//! it set, saved as a file; and what a program does not reach stays out.
use crate::photos_agent::PhotosAgentExt;
use crate::e2e_collage::{ask, with};
use commonty_agent::proto::{Grant, Request};
use commonty_agent::server::Reply;
use commonty_app_device::device::Device;
use serde_json::{json, Value};

fn program(d: &Device, grant: &Grant, v: Value) -> Result<(Value, Vec<u8>), String> {
    let r: Request = serde_json::from_value(v).unwrap();
    r.check()?;
    match d.photos_agent(r, "p", grant, None, &mut |_| panic!("nothing to ask"))? {
        Reply::Json(v) => Ok((v, Vec::new())),
        Reply::Then(v, mut parts) => { let mut b = Vec::new(); for p in &mut parts { std::io::Read::read_to_end(p, &mut b).unwrap(); } Ok((v, b)) }
        _ => panic!("no such answer"),
    }
}
fn all() -> Grant { serde_json::from_value(json!({ "write": true, "albums": null })).unwrap() }
fn only(album: &str) -> Grant { serde_json::from_value(json!({ "write": true, "albums": [album] })).unwrap() }

#[test]
fn a_program_makes_a_collage_sets_every_part_and_saves_it() {
    let (_tmp, d, ids) = with(4);
    let made = program(&d, &all(), json!({ "do": "photos.collage", "ids": ids[..3], "template": "birthday", "size": "a4", "title": "Gran" })).unwrap().0;
    assert!(made["photos"] == 3 && made["title"] == "Gran", "{made}");
    let id = made["id"].clone();
    // it is in the library, as any other photo
    assert!(program(&d, &all(), json!({ "do": "photos.get", "id": made["photo"], "what": "original" })).unwrap().1.starts_with(&[0xFF, 0xD8]));
    let (list, _) = program(&d, &all(), json!({ "do": "photos.collages" })).unwrap();
    assert!(list["collages"][0]["id"] == id && list["templates"].as_array().unwrap().iter().any(|t| t["id"] == "birthday") && list["sizes"].as_array().unwrap().iter().any(|s| s["id"] == "a4"));
    // another shape, a photo more; what is not named stays
    program(&d, &all(), json!({ "do": "photos.collage", "of": id, "ids": [ids[3]], "size": "square" })).unwrap();
    let mut c = program(&d, &all(), json!({ "do": "photos.collages", "of": id })).unwrap().0["collage"].clone();
    assert!(c["pages"][0]["tiles"].as_array().unwrap().len() == 4 && c["size"]["w"] == c["size"]["h"] && c["title"] == "Gran" && c["pages"][0]["template"] == "birthday", "{c}");
    // and any part, in the whole of it given back
    c["pages"][0]["gap"] = 0.05.into();
    c["pages"][0]["pieces"].as_array_mut().unwrap().push(json!({ "id": "w9", "kind": "words", "text": "80!", "size": 0.1, "at": { "x": 0.5, "y": 0.5 } }));
    program(&d, &all(), json!({ "do": "photos.collage", "of": id, "set": c })).unwrap();
    let now = program(&d, &all(), json!({ "do": "photos.collages", "of": id })).unwrap().0["collage"].clone();
    assert!((now["pages"][0]["gap"].as_f64().unwrap() - 0.05).abs() < 1e-6 && now["pages"][0]["pieces"].as_array().unwrap().iter().any(|p| p["text"] == "80!"));
    for (kind, starts) in [("pdf", &b"%PDF"[..]), ("png", &b"\x89PNG"[..]), ("jpeg", &[0xFF, 0xD8][..])] {
        let (said, bytes) = program(&d, &all(), json!({ "do": "photos.collages", "of": id, "as": kind })).unwrap();
        assert!(bytes.starts_with(starts) && said["size"] == bytes.len(), "{kind}");
    }
    // photos alone make no video
    assert!(program(&d, &all(), json!({ "do": "photos.collages", "of": id, "as": "mp4" })).is_err());
    // as many originals as it has photos, each asked for before any is drawn
    let save = |taken: &mut dyn FnMut() -> Result<(), String>| crate::photos_collage_agent::file(&d, &all(), id.as_str().unwrap(), "jpeg", None, taken);
    let mut n = 0;
    assert!(save(&mut || { n += 1; Ok(()) }).is_ok() && n == 4);
    assert_eq!(save(&mut || Err("no more".into())).unwrap_err(), "no more");
    // one that may only read makes and changes none
    let reads: Grant = serde_json::from_value(json!({ "write": false, "albums": null })).unwrap();
    assert!(program(&d, &reads, json!({ "do": "photos.collage", "ids": ids })).is_err());
    assert!(program(&d, &reads, json!({ "do": "photos.collage", "of": id, "title": "x" })).is_err());
    assert!(program(&d, &reads, json!({ "do": "photos.collages", "of": id })).is_ok());
}

#[test]
fn a_collage_gives_a_program_nothing_it_does_not_reach() {
    let (_tmp, d, ids) = with(4);
    let album = "ab".repeat(16);
    ask(&d, json!({ "do": "albumNew", "album": album, "name": "Trip" }));
    ask(&d, json!({ "do": "albumAdd", "album": album, "ids": ids[..2] }));
    let some = only(&album);
    assert!(program(&d, &some, json!({ "do": "photos.collage", "ids": ids })).is_err(), "a photo of no album of its");
    let theirs = program(&d, &some, json!({ "do": "photos.collage", "ids": ids[..2] })).unwrap().0["id"].clone();
    let other = program(&d, &all(), json!({ "do": "photos.collage", "ids": ids })).unwrap().0["id"].clone();
    // one with a photo it does not reach is not there for it
    let list = program(&d, &some, json!({ "do": "photos.collages" })).unwrap().0;
    assert!(list["collages"].as_array().unwrap().len() == 1 && list["collages"][0]["id"] == theirs, "{list}");
    for v in [json!({ "do": "photos.collages", "of": other }), json!({ "do": "photos.collages", "of": other, "as": "jpeg" }), json!({ "do": "photos.collage", "of": other, "title": "x" })] {
        assert_eq!(program(&d, &some, v).unwrap_err(), "no such collage");
    }
    // nor can one be written into a collage that it gives back
    let c = program(&d, &some, json!({ "do": "photos.collages", "of": theirs })).unwrap().0["collage"].clone();
    for (key, value) in [("photo", json!(ids[3])), ("kept", json!("ab".repeat(32)))] {
        let mut bad = c.clone();
        bad["pages"][0]["tiles"][0][key] = value.clone();
        assert_eq!(program(&d, &some, json!({ "do": "photos.collage", "of": theirs, "set": bad })).unwrap_err(), "no such photo", "{key}");
        if key == "kept" { assert!(program(&d, &all(), json!({ "do": "photos.collage", "of": theirs, "set": bad })).is_err()); }
    }
    let mut bad = c;
    bad["pages"][0]["pieces"] = json!([{ "id": "s", "kind": "sticker", "of": format!("pic:{}", "ab".repeat(32)), "at": { "x": 0.5, "y": 0.5, "w": 0.2 } }]);
    assert_eq!(program(&d, &some, json!({ "do": "photos.collage", "of": theirs, "set": bad })).unwrap_err(), "no such sticker");
    // and a Hidden photo's is there for no program
    ask(&d, json!({ "do": "hide", "id": ids[0], "on": true }));
    assert!(program(&d, &all(), json!({ "do": "photos.collages" })).unwrap().0["collages"].as_array().unwrap().is_empty());
    assert!(program(&d, &all(), json!({ "do": "photos.collages", "of": other })).is_err());
    assert!(program(&d, &all(), json!({ "do": "photos.collage", "ids": ids })).is_err());
}
