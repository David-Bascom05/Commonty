//! People's model on a device, for real: a file of the person's own, its
//! process, and a lock while it looks (docs/design/photos-people.md)
#![cfg(target_os = "linux")]
#[path = "../../../core/ai/faces/tests/common/mod.rs"]
mod common;

use commonty_ai_device::worker;
use commonty_ai_faces::models;
use commonty_ai_runtime::list::ModelFile;
use commonty_ai_runtime::store::Store;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{alone, PIN};
use commonty_app_photos::photos::PhotosExt;
use commonty_app_photos::photos_people_look::{Blind, Step};
use commonty_app_photos::photos_people_model::{eyes, give, within};
use commonty_shared_take::picked::Picked;
use common::engine::{as_engine, engine_out};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::MutexGuard;

/// Not a test by itself: the model's process of the others
#[test]
fn the_engine() {
    if let Some(mut out) = engine_out() {
        std::process::exit(worker::serve_to(&mut out));
    }
}

struct Here {
    d: Device,
    dir: tempfile::TempDir,
    _one: MutexGuard<'static, ()>,
}

/// A device that has what finds faces, and nothing that compares them
fn here() -> Here {
    let one = common::engine::alone();
    let _ = worker::INSTEAD.set(std::sync::Arc::new(as_engine));
    commonty_app_photos::register();
    let dir = tempfile::tempdir().unwrap();
    let d = alone(dir.path());
    d.unlock(Some(PIN)).unwrap();
    for (file, at) in [(models::finder(), common::finder()), (models::points(), common::points())] {
        put(&dir.path().join("models"), &file, &at);
    }
    Here { d, dir, _one: one }
}

fn put(to: &Path, file: &ModelFile, from: &Path) {
    Store::new(to).unwrap().receive(file, &mut std::fs::File::open(from).unwrap(), &mut |_| ()).unwrap();
}

impl Here {
    fn state(&self) -> Value { self.d.photos(&json!({ "do": "peopleModel" })).unwrap() }
    fn file(&self, name: &str, bytes: &[u8]) -> Picked {
        let p = self.dir.path().join(name);
        std::fs::write(&p, bytes).unwrap();
        Picked::at(p)
    }
    fn kept(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.dir.path().join("models/people")).into_iter().flatten().map(|e| e.unwrap().path()).collect()
    }
}

/// SFace with a maker's words at its end: `metadata_props`, each a name and a value
fn mine(words: &[(&str, &str)]) -> Vec<u8> {
    let mut b = std::fs::read(common::sface()).unwrap();
    for (k, v) in words {
        let mut one = vec![10, k.len() as u8];
        one.extend(k.as_bytes());
        one.extend([18, v.len() as u8]);
        one.extend(v.as_bytes());
        b.extend([14 << 3 | 2, one.len() as u8]);
        b.extend(one);
    }
    b
}

#[test]
fn a_file_of_ones_own_looks_and_a_lock_ends_it_with_the_picture() {
    let h = here();
    let s = give(&h.d, &h.file("my faces.onnx", &mine(&[("commonty.surely", "0.5"), ("commonty.maybe", "0.38")]))).unwrap();
    let id = s["chosen"].as_str().unwrap().to_string();
    assert_eq!(s["here"], true);
    assert!(s["models"].as_array().unwrap().iter().any(|m| m["id"] == json!(id) && m["name"] == "my faces.onnx" && m["own"] == true), "{s}");
    assert!(h.state()["getting"].is_null() || h.state()["here"] == true);
    let mut on = eyes(&h.d, &id).unwrap().expect("it is here");
    let p = common::beside(&[common::light(), common::dark()]);
    let seen = on.look(p.w, p.h, &p.bytes).unwrap();
    assert_eq!((on.id(), seen.len()), (id.as_str(), 2));
    // a picture that is none is its own fault, and the next is looked at
    assert!(matches!(on.look(p.w, p.h, &p.bytes[1..]), Err(Blind::Photo(_))));
    assert_eq!(on.look(p.w, p.h, &p.bytes).unwrap().len(), 2);
    h.d.lock(Why::Asked);
    assert!(matches!(on.look(p.w, p.h, &p.bytes), Err(Blind::Gone(_))), "nothing looks after a lock");
    h.d.unlock(Some(PIN)).unwrap();
    assert!(matches!(on.look(p.w, p.h, &p.bytes), Err(Blind::Gone(_))), "nor does what began before it");
    assert_eq!(eyes(&h.d, &id).unwrap().unwrap().look(p.w, p.h, &p.bytes).unwrap().len(), 2);
}

// Threat: what looks within the app (a phone) goes on with a picture after a lock, or opens a file nobody vouches for
#[test]
fn what_looks_within_the_app_ends_with_the_lock_and_opens_no_file_of_ones_own() {
    let h = here();
    let sface = models::by_id("sface").unwrap().file;
    put(&h.dir.path().join("models/people"), &sface, &common::sface());
    let p = common::light();
    let mut on = within(&h.d, &sface.sha256).unwrap().unwrap();
    assert_eq!(on.look(p.w, p.h, &p.bytes).unwrap().len(), 1);
    assert_eq!(on.id(), sface.sha256);
    h.d.lock(Why::Asked);
    assert!(matches!(on.look(p.w, p.h, &p.bytes), Err(Blind::Gone(_))));
    h.d.unlock(Some(PIN)).unwrap();
    assert!(matches!(on.look(p.w, p.h, &p.bytes), Err(Blind::Gone(_))));
    assert_eq!(within(&h.d, &sface.sha256).unwrap().unwrap().look(p.w, p.h, &p.bytes).unwrap().len(), 1);
    let s = give(&h.d, &h.file("mine.onnx", &mine(&[("by", "me")]))).unwrap();
    assert!(within(&h.d, s["chosen"].as_str().unwrap()).unwrap().is_none());
}

// Threat: a file that is no model, or a broken one
#[test]
fn a_file_that_is_no_model_is_said_and_changes_nothing() {
    let h = here();
    let before = h.state()["chosen"].clone();
    let whole = mine(&[]);
    for (name, bytes) in [("cut", &whole[..whole.len() / 2]), ("words", b"rm -rf /".as_slice()), ("empty", b"")] {
        let e = give(&h.d, &h.file(name, bytes)).unwrap_err();
        assert!(e.starts_with("This file is not a model"), "{name}: {e}");
        assert_eq!((h.state()["chosen"].clone(), h.kept().len()), (before.clone(), 0), "{name}");
    }
    // one that finds faces compares none
    assert!(give(&h.d, &h.file("finder", &std::fs::read(common::finder()).unwrap())).is_err());
    assert_eq!(h.state()["chosen"], before);
}

#[test]
fn another_choice_and_the_switch_leave_no_file_that_is_not_used() {
    let h = here();
    let (aura, sface) = (models::by_id("auraface").unwrap().file, models::by_id("sface").unwrap().file);
    assert_eq!(h.state()["chosen"], json!(aura.sha256), "the default");
    let own = h.dir.path().join("models/people");
    put(&own, &sface, &common::sface());
    // the same file picked by hand is Commonty's own: its likeness is known
    let s = give(&h.d, &h.file("x.onnx", &std::fs::read(common::sface()).unwrap())).unwrap();
    assert_eq!((s["chosen"].clone(), s["here"].clone()), (json!(sface.sha256), json!(true)));
    assert!(s["models"].as_array().unwrap().iter().all(|m| m["own"] != true));
    assert!(own.join(&sface.sha256).exists());
    h.d.photos(&json!({ "do": "switch", "key": "people", "on": false })).unwrap();
    assert!(!own.join(&sface.sha256).exists(), "off, it takes no room");
}

/// The one drawn head, much narrower and dark: somebody else
fn other() -> common::Rgb {
    let p = common::dark();
    let i = image::RgbImage::from_raw(p.w as u32, p.h as u32, p.bytes).unwrap();
    let i = image::imageops::thumbnail(&i, p.w as u32 * 6 / 10, p.h as u32);
    common::Rgb { w: i.width() as usize, h: i.height() as usize, bytes: i.into_raw() }
}

/// Two made-up heads on made-up photos, each a little other: one, the other, in turn, and both
fn photos() -> Vec<Vec<u8>> {
    let of = |all: &[common::Rgb], n: u32| {
        let p = common::beside(all);
        let i = image::RgbImage::from_raw(p.w as u32, p.h as u32, p.bytes).unwrap();
        let (w, h) = (i.width() * (20 - n) / 20, i.height() * (20 - n) / 20);
        let i = image::imageops::brighten(&image::imageops::thumbnail(&i, w, h), n as i32 * 6 - 9);
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(&i).unwrap();
        out
    };
    let mut all = Vec::new();
    for n in 0..3 {
        all.push(of(&[common::light()], n));
        all.push(of(&[other()], n));
    }
    all.push(of(&[common::light(), other()], 1));
    all
}

/// The whole way: photos added, looked at by the model in its process, grouped, named and found. SFace takes the two
/// drawn heads for one (drawn ones are more alike than people are), so it is given one of them alone
fn named_and_found(h: &Here, model: &str, two: bool) {
    let all: Vec<_> = photos().into_iter().enumerate().filter(|(n, _)| two || [0, 2, 4].contains(n)).map(|(_, p)| p).collect();
    let files = all.iter().enumerate().map(|(n, b)| (format!("{n}.jpg"), b.clone(), 1_798_135_325 + n as i64 * 86_400)).collect();
    let ids: Vec<Value> = h.d.photos_add(files).unwrap().as_array().unwrap().iter().map(|a| a["id"].clone()).collect();
    let mut step = Step::begin(&h.d).unwrap().unwrap();
    assert_eq!(step.model, model);
    let mut on = eyes(&h.d, &step.model).unwrap().expect("its files are here");
    for id in step.wants(&h.d).unwrap() {
        let n = ids.iter().position(|i| *i == json!(hex::encode(id))).unwrap();
        let p = image::load_from_memory(&all[n]).unwrap().to_rgb8();
        step.look(&h.d, &id, p.width() as usize, p.height() as usize, &p, &mut *on).unwrap();
    }
    step.keep(&h.d).unwrap();
    let ask = |v: Value| h.d.photos(&v).unwrap();
    let people = ask(json!({ "do": "people" }))["people"].as_array().unwrap().clone();
    assert_eq!(people.iter().map(|p| p["count"].as_u64().unwrap()).collect::<Vec<_>>(), if two { vec![4, 4] } else { vec![3] });
    for (photo, name) in [(0, "Ada"), (1, "Bo")].into_iter().take(people.len()) {
        let who = ask(json!({ "do": "peopleIn", "id": ids[photo] }));
        ask(json!({ "do": "personName", "key": who[0]["key"], "name": name }));
    }
    let found = |q: &str| {
        let s = ask(json!({ "do": "open", "view": format!("search/{q}") }));
        s["summary"].as_array().unwrap().iter().map(|m| m["n"].as_u64().or(m["count"].as_u64()).unwrap()).sum::<u64>()
    };
    assert_eq!((found("ada"), found("bo"), found("ada bo")), if two { (4, 4, 1) } else { (3, 0, 0) });
    assert_eq!(h.state()["seen"], all.len());
}

#[test]
fn a_drawn_person_is_grouped_named_and_found_by_the_real_model() {
    let h = here();
    let sface = models::by_id("sface").unwrap().file;
    put(&h.dir.path().join("models/people"), &sface, &common::sface());
    h.d.photos(&json!({ "do": "peopleModelChoose", "model": sface.sha256 })).unwrap();
    named_and_found(&h, &sface.sha256, false);
}

#[test]
#[ignore = "fetches 261 MB from the address of the default model"]
fn the_default_model_comes_from_its_address_and_does_the_same() {
    let h = here();
    let id = h.state()["chosen"].as_str().unwrap().to_string();
    let began = std::time::Instant::now();
    while eyes(&h.d, &id).unwrap().is_none() {
        let s = h.state();
        assert!(s["failed"].is_null() && began.elapsed().as_secs() < 400, "{s}");
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    named_and_found(&h, &id, true);
}
