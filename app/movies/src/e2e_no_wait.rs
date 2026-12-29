//! A change is taken however little this device knows of how new its view is
use crate::prelude::*;
use commonty_app_device::testing::{that_knows, KNOWN};
use serde_json::json;

// an mp4 as far as Movies looks at one here: its type box and some bytes
pub(crate) fn film(at: &std::path::Path) -> std::path::PathBuf {
    let film = at.join("Quiet Test (2024).mp4");
    let mut b = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
    b.extend([7; 4096]);
    std::fs::write(&film, b).unwrap();
    film
}

#[test]
fn a_change_is_taken_however_old_the_view_is() {
    crate::register();
    let mut refused = Vec::new();
    for how in KNOWN {
        let tmp = tempfile::tempdir().unwrap();
        let d = that_knows(tmp.path(), how);
        d.movies_import_picked(vec![film(tmp.path())], false).unwrap();
        d.movies_import_run(&json!({ "titles": [{ "at": 0 }] })).unwrap();
        let home = d.movies(&json!({ "do": "open" })).unwrap();
        let Some(title) = home["films"][0].as_str().map(str::to_string) else {
            refused.push(format!("{how:?}, film: {}", d.movies_import_state()["errors"]));
            continue;
        };
        for a in [json!({ "do": "list", "id": title, "on": true }), json!({ "do": "rename", "id": title, "name": "Another" }), json!({ "do": "trash", "id": title }), json!({ "do": "restore", "id": title })] {
            if let Err(e) = d.movies(&a) {
                refused.push(format!("{how:?}, {}: {e}", a["do"]));
            }
        }
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

// Beside a box that says nothing, with the film's records on this device or
// only there, what a person changes is done at once and stands after a restart
#[test]
fn a_film_is_changed_beside_a_box_that_says_nothing() {
    use commonty_app_device::testing::{again, let_go, until_whole, with_slow_box, PIN};
    crate::register();
    let mut wrong = Vec::new();
    for (here, what) in [true, false].into_iter().flat_map(|h| ["list", "rate", "rename", "trash", "restore"].map(|w| (h, w))) {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = with_slow_box(tmp.path());
        d.movies_import_picked(vec![film(tmp.path())], false).unwrap();
        d.movies_import_run(&json!({ "titles": [{ "at": 0 }] })).unwrap();
        let id = d.movies(&json!({ "do": "open" })).unwrap()["films"][0].as_str().unwrap().to_string();
        d.movies(&json!({ "do": "list", "id": id, "on": false })).unwrap();
        if what == "restore" { d.movies(&json!({ "do": "trash", "id": id })).unwrap(); }
        until_whole(&d);
        d.movies(&json!({ "do": "open" })).unwrap();
        if !here { assert!(let_go(tmp.path()) > 0); }
        slow.hold();
        let act = json!({ "do": what, "id": id, "on": true, "stars": 4, "name": "Another" });
        let (tell, told) = std::sync::mpsc::channel();
        let at = d.clone();
        let acts = std::thread::spawn(move || tell.send(at.movies(&act).map(drop)));
        match told.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => wrong.push(format!("{what}, here {here}: refused: {e}")),
            Err(_) => wrong.push(format!("{what}, here {here}: it waits for the box")),
        }
        slow.release();
        let _ = acts.join().unwrap();
        until_whole(&d);
        // what was saved beside a version only on the box is joined with it by the
        // next look at the library, once that can be read
        let began = std::time::Instant::now();
        while d.with_client(|c| Ok(c.list_under("movies/").iter().any(|l| l.conflict))).unwrap() {
            assert!(began.elapsed().as_secs() < 20, "{what}, here {here}: a copy left beside");
            d.movies(&json!({ "do": "refresh" })).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        until_whole(&d);
        let shown = |d: &commonty_app_device::device::Device| {
            let t = d.movies(&json!({ "do": "title", "id": id }));
            let home = d.movies(&json!({ "do": "open" })).unwrap();
            (t.unwrap_or_else(|e| json!(e)), home["films"].as_array().unwrap().iter().any(|f| *f == id.as_str()))
        };
        let before = shown(&d);
        if before.1 == (what == "trash") || what == "rename" && !before.0.to_string().contains("Another") { wrong.push(format!("{what}, here {here}: not shown: {before:?}")); }
        drop(d);
        let d = again(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let after = shown(&d);
        if after != before { wrong.push(format!("{what}, here {here}: after a restart {after:?}, before it {before:?}")); }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// A film is added while a sync holds the storage for as long as it likes: in
// the library and read at once, and in storage once that is free
#[test]
fn a_film_is_added_while_a_sync_holds_the_storage() {
    use commonty_app_device::testing::{again, hold_client, with_slow_box, PIN};
    use commonty_movies_store::Blobs;
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, _slow) = with_slow_box(tmp.path());
    d.movies(&json!({ "do": "open" })).unwrap();
    let file = film(tmp.path());
    let sync = hold_client(&d);
    let (tell, told) = std::sync::mpsc::channel();
    let (to, from) = (d.clone(), file.clone());
    std::thread::spawn(move || {
        to.movies_import_picked(vec![from], false).unwrap();
        tell.send(to.movies_import_run(&json!({ "titles": [{ "at": 0 }] }))).unwrap();
    });
    told.recv_timeout(std::time::Duration::from_secs(20)).expect("it waited for the sync").unwrap();
    let whole = |d: &commonty_app_device::device::Device| {
        let films = d.movies(&json!({ "do": "open" })).unwrap()["films"].as_array().unwrap().len();
        let store = crate::movies::Store(d);
        let names = store.list("movies/o/").unwrap();
        assert_eq!((films, names.len()), (1, 1), "{}", d.movies_import_state());
        store.get(&names[0].0).unwrap()
    };
    assert!(whole(&d).ends_with(&std::fs::read(&file).unwrap()));
    drop(sync);
    // (the copy of one storage has stays until a box has it too)
    let kept = || std::fs::read_dir(d.dir.join("held/movies/files")).unwrap().filter(|f| !f.as_ref().unwrap().file_name().to_string_lossy().contains(".in-")).count();
    let began = std::time::Instant::now();
    while kept() > 0 {
        assert!(began.elapsed().as_secs() < 30, "it did not go into storage");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(d);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    assert!(whole(&d).ends_with(&std::fs::read(&file).unwrap()));
}
