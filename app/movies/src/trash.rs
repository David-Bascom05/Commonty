//! What is removed can be found and brought back
use crate::prelude::*;
use commonty_app_device::testing::{that_knows, KNOWN};
use serde_json::json;

#[test]
fn a_removed_film_is_listed_and_comes_back() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = that_knows(tmp.path(), KNOWN[0]);
    d.movies_import_picked(vec![crate::e2e_no_wait::film(tmp.path())], false).unwrap();
    d.movies_import_run(&json!({ "titles": [{ "at": 0 }] })).unwrap();
    let films = || d.movies(&json!({ "do": "open" })).unwrap()["films"].as_array().unwrap().clone();
    let trash = || d.movies(&json!({ "do": "trashed" })).unwrap()["titles"].as_array().unwrap().clone();
    let id = films()[0].clone();
    assert!(trash().is_empty());

    d.movies(&json!({ "do": "trash", "id": id })).unwrap();
    assert!(films().is_empty());
    let there = trash();
    assert_eq!(there.len(), 1);
    assert_eq!((&there[0]["id"], &there[0]["name"], &there[0]["year"]), (&id, &json!("Quiet Test"), &json!(2024)));
    assert!(there[0]["trashed"].as_i64().unwrap() > 0);

    d.movies(&json!({ "do": "restore", "id": id })).unwrap();
    assert_eq!(films(), [id]);
    assert!(trash().is_empty());
}

// picked again once it is in: said, and no second film or version
#[test]
fn a_film_added_twice_is_there_once() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = that_knows(tmp.path(), KNOWN[0]);
    let mut already = Vec::new();
    for _ in 0..2 {
        d.movies_import_picked(vec![crate::e2e_no_wait::film(tmp.path())], false).unwrap();
        d.movies_import_run(&json!({ "titles": [{ "at": 0 }] })).unwrap();
        let st = d.movies_import_state();
        assert_eq!((&st["done"], &st["errors"]), (&json!(1), &json!([])));
        already.push(st["already"].clone());
    }
    assert_eq!(already, [json!([]), json!(["Quiet Test (2024).mp4"])]);
    let home = d.movies(&json!({ "do": "open" })).unwrap();
    assert_eq!(home["films"].as_array().unwrap().len(), 1);
    let title = d.movies(&json!({ "do": "title", "id": home["films"][0] })).unwrap();
    assert_eq!(title["videos"].as_array().map(Vec::len), Some(1), "{title}");
}
