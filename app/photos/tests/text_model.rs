//! The text in a photo, the whole way with the real model in its process (docs/design/photos.md, Text in photos)
#![cfg(target_os = "linux")]
#[path = "../../../core/ai/engine/tests/common/mod.rs"]
mod common;

use commonty_ai_device::worker;
use commonty_ai_reading::models;
use commonty_ai_runtime::store::Store;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};
use commonty_app_photos::photos::PhotosExt;
use commonty_app_photos::{photos_reader::Step, photos_words::picture};
use serde_json::{json, Value};
use std::time::Instant;

/// Not a test by itself: the model's process of the others
#[test]
fn the_engine() {
    if let Some(mut out) = common::engine_out() {
        std::process::exit(worker::serve_to(&mut out));
    }
}

#[test]
fn a_photo_is_read_when_it_is_opened_and_found_by_its_words() {
    let _one = common::alone();
    let _ = worker::INSTEAD.set(std::sync::Arc::new(common::as_engine));
    commonty_app_photos::register();
    commonty_app_reading::register();
    let dir = tempfile::tempdir().unwrap();
    let d = alone(dir.path());
    d.unlock(Some(PIN)).unwrap();
    let m = &models::all()[0];
    for (f, at) in m.files().into_iter().zip(common::reading_model()) {
        Store::new(&dir.path().join("models")).unwrap().receive(f, &mut std::fs::File::open(at).unwrap(), &mut |_| ()).unwrap();
    }
    let page = image::load_from_memory(include_bytes!("../../../core/ai/engine/tests/data/page.png")).unwrap().to_rgb8();
    let photo = |n: u32| {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92 - n as u8).encode_image(&page).unwrap();
        (format!("{n}.jpg"), out, 1_798_135_325 + i64::from(n) * 86_400)
    };
    let ids: Vec<String> = d.photos_add(vec![photo(0), photo(1), photo(2)]).unwrap().as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().into()).collect();
    let ask = |v: Value| d.photos(&v).unwrap();
    let found = |q: &str| ask(json!({ "do": "open", "view": format!("search/{q}") }))["first"]["entries"].as_array().map_or(0, Vec::len);
    let open = |id: &str| {
        let began = Instant::now();
        let v = ask(json!({ "do": "words", "id": id, "read": true }));
        println!("{} lines after {} ms", v["lines"].as_array().map_or(0, Vec::len), began.elapsed().as_millis());
        v
    };
    assert_eq!(open(&ids[0])["lines"][0]["text"], "Green Lane Bakery");
    assert_eq!(open(&ids[1])["lines"][0]["text"], "Green Lane Bakery");
    assert_eq!(found("bakery"), 2);
    // the other one by the background, and after a lock by a process of its own
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    let mut step = Step::begin(&d).unwrap().expect("its files are here");
    for id in step.wants(&d).unwrap() {
        let p = picture(&d, &id).unwrap().unwrap();
        assert!(step.look(&d, p.item, p.width as usize, p.height as usize, &p.rgb, &|| true).unwrap());
    }
    step.keep(&d).unwrap();
    assert_eq!(found("bakery"), 3);
    d.lock(Why::Asked);
    assert!(step.look(&d, serde_json::from_value(json!({ "id": ids[0], "fp": ids[0], "content": ids[0], "taken": 0, "bytes": 1, "width": 1, "height": 1, "media": 0, "name": "", "kind": "" })).unwrap(), 1, 1, &[0; 3], &|| true).is_err(), "nothing reads after a lock");
}
