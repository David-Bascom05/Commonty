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

    let found = |q: &str| d.movies(&json!({ "do": "find", "query": q })).unwrap()["hits"].clone();
    assert_eq!(found("test 2024"), json!([{ "id": id, "kind": "film", "name": "Quiet Test", "year": 2024, "video": null }]));

    d.movies(&json!({ "do": "trash", "id": id })).unwrap();
    assert!(films().is_empty());
    assert_eq!(found("quiet"), json!([]), "in Trash it is not found");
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

// Locked while a film is going up, then unlocked, or the app begun anew: the
// import goes on by itself, and each film is there once
#[test]
fn an_import_a_lock_stopped_goes_on_after_the_unlock() {
    use commonty_app_device::testing::{again, PIN};
    use std::time::{Duration, Instant};
    crate::register();
    let until = |what: &str, f: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !f() { assert!(t.elapsed() < Duration::from_secs(20), "{what}"); std::thread::sleep(Duration::from_millis(20)); }
    };
    for anew in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let from = tempfile::tempdir().unwrap();
        let first = crate::e2e_no_wait::film(from.path());
        // a file whose bytes do not come until they are written: the import stands at it
        let stands = from.path().join("Slow Test (2023).mp4");
        assert!(std::process::Command::new("mkfifo").arg(&stands).status().unwrap().success());
        let last = from.path().join("Third Test (2022).mp4");
        std::fs::write(&last, [std::fs::read(&first).unwrap(), vec![3; 100]].concat()).unwrap();
        let mut d = that_knows(tmp.path(), KNOWN[0]);
        d.movies_import_picked(vec![first.clone(), stands.clone(), last], false).unwrap();
        let bytes = [std::fs::read(&first).unwrap(), vec![2; 100]].concat();
        std::thread::scope(|threads| {
        let adds = threads.spawn(|| d.movies_import_run(&json!({ "titles": [{ "at": 0 }, { "at": 1 }, { "at": 2 }] })));
        until("the second film's turn", &|| d.movies_import_state()["current"] == "Slow Test (2023).mp4");
        d.lock(commonty_app_core::lock::Why::Asked);
        // its bytes come now, to an import that is over
        while !adds.is_finished() {
            use std::os::unix::fs::OpenOptionsExt;
            if let Ok(mut f) = std::fs::OpenOptions::new().write(true).custom_flags(0o4000).open(&stands) { let _ = std::io::Write::write_all(&mut f, &bytes); }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = adds.join().unwrap();
        });
        let whole = from.path().join("whole");
        std::fs::write(&whole, &bytes).unwrap();
        std::fs::rename(&whole, &stands).unwrap();
        if anew { drop(d); d = again(tmp.path()); }
        d.unlock(Some(PIN)).unwrap();
        let films = || d.movies(&json!({ "do": "open" })).unwrap()["films"].as_array().unwrap().len();
        until("the films left are added by themselves", &|| films() == 3 && d.movies_import_state()["running"] == false);
        let st = d.movies_import_state();
        assert_eq!((&st["errors"], &st["already"], &st["done"]), (&json!([]), &json!([]), &json!(2)), "{st}");
        assert_eq!(st["waiting"], false);
        // said once, by the first page that opens
        assert_eq!(st["unsaid"], true);
        d.movies(&json!({ "do": "importSaid" })).unwrap();
        assert_eq!(d.movies_import_state()["unsaid"], false);
        // nothing is left to go on with
        d.movies_resume();
        assert_eq!(d.movies_import_state()["done"], 2);
    }
}

// A file at which the app ended at every start is left out in the end, and
// said; one that is no longer where it was, too
#[test]
fn an_import_does_not_try_one_file_for_ever() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let from = tempfile::tempdir().unwrap();
    let film = crate::e2e_no_wait::film(from.path());
    let d = that_knows(tmp.path(), KNOWN[0]);
    crate::movies::left_by_starts(&d, "me", &[(&film, 5), (&from.path().join("Gone Test (2020).mp4"), 1)]);
    assert_eq!(d.movies_import_state()["waiting"], true);
    d.movies_resume();
    let st = d.movies_import_state();
    let errors = st["errors"].as_array().unwrap();
    assert!(errors.len() == 2 && errors[0] == "Quiet Test (2024).mp4: not added in 5 tries; import it again", "{st}");
    assert_eq!((&st["waiting"], &st["unsaid"]), (&json!(false), &json!(true)));
    // four starts are not too many
    crate::movies::left_by_starts(&d, "me", &[(&film, 4)]);
    d.movies_resume();
    assert_eq!(d.movies_import_state()["errors"], json!([]));
    assert_eq!(d.movies(&json!({ "do": "open" })).unwrap()["films"].as_array().unwrap().len(), 1);
}

// Files for a shared library that does not open now wait, with nothing said
#[test]
fn an_import_for_a_library_that_does_not_open_waits() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let from = tempfile::tempdir().unwrap();
    let film = crate::e2e_no_wait::film(from.path());
    let d = that_knows(tmp.path(), KNOWN[0]);
    crate::movies::left_by_starts(&d, &"ab".repeat(32), &[(&film, 1)]);
    for _ in 0..2 {
        d.movies_resume();
        let st = d.movies_import_state();
        assert_eq!((&st["errors"], &st["waiting"], &st["unsaid"], &st["running"]), (&json!([]), &json!(true), &json!(false), &json!(false)), "{st}");
    }
}
