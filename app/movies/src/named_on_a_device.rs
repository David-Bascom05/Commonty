//! Films by the names Files shows, from a library on a device (movies_named.rs)
use crate::prelude::*;
use commonty_app_device::testing::{that_knows, KNOWN};
use serde_json::json;

#[test]
fn a_film_that_came_in_has_a_name_in_files_until_it_is_in_trash() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = that_knows(tmp.path(), KNOWN[0]);
    d.movies_import_picked(vec![crate::e2e_no_wait::film(tmp.path())], false).unwrap();
    d.movies_import_run(&json!({ "titles": [{ "at": 0 }] })).unwrap();
    let named = || d.movies(&json!({ "do": "named" })).unwrap().as_array().unwrap().clone();
    let of = named();
    assert_eq!(of.len(), 1);
    assert_eq!(of[0]["name"], "Movies/Quiet Test (2024)/Quiet Test (2024).mp4");
    assert!(of[0]["size"].as_u64().unwrap() > 0 && of[0]["time"].as_i64().unwrap() > 0);
    d.movies(&json!({ "do": "trash", "id": of[0]["title"] })).unwrap();
    assert!(named().is_empty());
}
