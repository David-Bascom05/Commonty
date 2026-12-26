//! Photos used while a sync waits for a box
use crate::prelude::*;
use commonty_app_device::testing::{again, with_slow_box, PIN};
use serde_json::json;
use std::time::{Duration, Instant};

// what the page would say it shows of Trash
fn trash_drawn(d: &commonty_app_device::device::Device) -> serde_json::Value { d.photos(&json!({ "do": "open", "view": "trash" })).unwrap()["drawn"].clone() }

#[test]
fn an_album_is_made_while_a_sync_waits_for_a_box() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(tmp.path());
    d.photos(&json!({ "do": "albums" })).unwrap();
    slow.hold();
    let syncing = d.clone();
    let sync = std::thread::spawn(move || syncing.sync_now());
    commonty_app_device::testing::until_a_sync_waits(&d, &slow);
    let began = Instant::now();
    d.photos(&json!({ "do": "albumNew", "album": "0123456789abcdef0123456789abcdef", "name": "Summer" })).unwrap();
    assert!(began.elapsed() < Duration::from_secs(4), "waited {:?}", began.elapsed());
    assert!(slow.waiting() > 0, "the box had not answered yet");
    let shown = |d: &commonty_app_device::device::Device| d.photos(&json!({ "do": "albums" })).unwrap().to_string().contains("Summer");
    assert!(shown(&d), "not on the screen at once");
    slow.release();
    sync.join().unwrap();
    // it gave way, and another is due: nothing is refused for that
    d.photos(&json!({ "do": "albumNew", "album": "1123456789abcdef0123456789abcdef", "name": "Autumn" })).unwrap();
    // the app stopped before any box heard of it
    drop(d);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    assert!(shown(&d), "gone with the app");
}

// However little this device knows of how new its view is, what a person
// makes, marks or adds is taken
#[test]
fn a_change_is_taken_however_old_the_view_is() {
    use commonty_app_device::testing::{that_knows, KNOWN};
    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, 60]));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).unwrap();
    let mut refused = Vec::new();
    for how in KNOWN {
        let tmp = tempfile::tempdir().unwrap();
        let d = that_knows(tmp.path(), how);
        let album = "0123456789abcdef0123456789abcdef";
        let mut said = |what: &str, r: Result<(), String>| {
            if let Err(e) = r {
                refused.push(format!("{how:?}, {what}: {e}"));
            }
        };
        said("album", d.photos(&json!({ "do": "albumNew", "album": album, "name": "Summer" })).map(|_| ()));
        let added = d.photos_add(vec![("beach.jpg".into(), jpeg.clone(), 1_700_000_000)]);
        let id = added.as_ref().ok().and_then(|a| a[0]["id"].as_str().map(str::to_string));
        said("import", id.clone().map(|_| ()).ok_or(format!("{added:?}")));
        let Some(id) = id else { continue };
        said("favourite", d.photos(&json!({ "do": "favourite", "id": id, "on": true })).map(|_| ()));
        said("into the album", d.photos(&json!({ "do": "albumAdd", "album": album, "ids": [id] })).map(|_| ()));
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

fn jpeg(seed: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(900, 600, |x, y| image::Rgb([(x * seed) as u8, (y * 3) as u8, (seed * 40) as u8]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}

const MONTH: i64 = 31 * 86_400;
// a photo in each of `n` months, so each tile has a pack of its own
fn months(d: &commonty_app_device::device::Device, n: u32) -> Vec<String> {
    let files = (0..n).map(|k| (format!("{k}.jpg"), jpeg(k + 1), 1_600_000_000 + i64::from(k) * MONTH)).collect();
    d.photos_add(files).unwrap().as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect()
}

// storage whose list of photos is held back: a refresh over it never ends
// until it is let go
struct Held<'a> { store: crate::photos::Store<'a>, asked: std::sync::mpsc::SyncSender<()>, go: std::sync::Mutex<std::sync::mpsc::Receiver<()>> }
impl commonty_photos_store::Blobs for Held<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.store.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.store.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.store.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        if p == "photos/e/" && self.asked.try_send(()).is_ok() { let _ = self.go.lock().unwrap().recv(); }
        self.store.list(p)
    }
    fn age(&self) -> Option<i64> { self.store.age() }
}

// a sync stopped half way through a send, until `halve(false)`; reads go on
fn stopped_sync(d: &commonty_app_device::device::Device, slow: &std::sync::Arc<commonty_app_device::testing::Slow>) -> std::thread::JoinHandle<()> {
    commonty_app_device::testing::until_whole(d);
    let was = slow.stopped();
    let (d, stops) = (d.clone(), slow.clone());
    let sync = std::thread::spawn(move || {
        d.with_client_away(|c| {
            c.put("notes.txt", b"to send").unwrap();
            stops.halve(true);
            let _ = c.sync();
        }).unwrap()
    });
    while slow.stopped() == was {
        assert!(!sync.is_finished(), "nothing was sent");
        std::thread::sleep(Duration::from_millis(1));
    }
    sync
}

// All a person does in Photos goes on while a sync and a refresh wait
// for good
#[test]
fn photos_never_waits_for_a_sync_or_a_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(tmp.path());
    let ids = months(&d, 3);
    let album = "0123456789abcdef0123456789abcdef";
    d.photos(&json!({ "do": "albumNew", "album": album, "name": "Summer" })).unwrap();
    d.photos(&json!({ "do": "albumAdd", "album": album, "ids": [ids[0]] })).unwrap();
    let sync = stopped_sync(&d, &slow);
    let ((asked, was_asked), (go, wait)) = (std::sync::mpsc::sync_channel(1), std::sync::mpsc::channel::<()>());
    let refreshing = d.clone();
    let refresh = std::thread::spawn(move || {
        crate::photos::library_of(&refreshing).unwrap().refresh(&Held { store: crate::photos::Store(&refreshing), asked, go: std::sync::Mutex::new(wait) })
    });
    was_asked.recv().unwrap();
    // each of them done within ten seconds of the one before
    type Did<'a> = &'a dyn Fn(String, Result<(), String>);
    let goes_on = |act: &(dyn Fn(Did) + Sync)| std::thread::scope(|s| {
        let (done, is_done) = std::sync::mpsc::channel();
        s.spawn(move || act(&|what, r| { let _ = done.send((what, r)); }));
        let mut last = String::from("nothing");
        loop {
            match is_done.recv_timeout(Duration::from_secs(10)) {
                Ok((what, r)) => { r.unwrap_or_else(|e| panic!("{what}: {e}")); last = what; }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                // the scope would wait for it
                Err(_) => { eprintln!("waited after {last}"); std::process::abort(); }
            }
        }
    });
    let ask = |did: Did, v: serde_json::Value| did(v.to_string(), d.photos(&v).map(|_| ()));
    goes_on(&|did| {
        ask(did, json!({ "do": "open", "view": "timeline" }));
        ask(did, json!({ "do": "summary" }));
        ask(did, json!({ "do": "month", "month": 202009 }));
        ask(did, json!({ "do": "albums" }));
        ask(did, json!({ "do": "places" }));
        ask(did, json!({ "do": "details", "id": ids[0] }));
        ask(did, json!({ "do": "ahead", "ids": ids, "fit": "800x600" }));
        let token = crate::photos::session_token(&d).unwrap();
        // the grid, the viewer, the editor's picture
        for at in ["g", "g2", "v/800x600", "s"] { did(at.into(), d.photo_bytes(&format!("/{token}/{at}/{}", ids[0])).map(|_| ())); }
        ask(did, json!({ "do": "deep", "id": ids[0] }));
    });
    // a sync gives way to a change by itself, so it is judged before the first
    assert!(!sync.is_finished(), "the sync had ended");
    goes_on(&|did| {
        ask(did, json!({ "do": "edit", "id": ids[0], "recipe": { "turns": 1 } }));
        ask(did, json!({ "do": "edit", "id": ids[0], "recipe": null }));
        ask(did, json!({ "do": "favourite", "id": ids[1], "on": true }));
        ask(did, json!({ "do": "caption", "id": ids[1], "text": "by the sea" }));
        ask(did, json!({ "do": "albumAdd", "album": album, "ids": [ids[1]] }));
        ask(did, json!({ "do": "albumNew", "album": "1123456789abcdef0123456789abcdef", "name": "Autumn" }));
        ask(did, json!({ "do": "trash", "id": ids[2] }));
    });
    assert!(!refresh.is_finished(), "the refresh had ended");
    // for good: it reads again what changed meanwhile
    drop(go);
    refresh.join().unwrap().unwrap();
    slow.halve(false);
    sync.join().unwrap();
    // and the refresh took nothing of it back
    let albums = d.photos(&json!({ "do": "albums" })).unwrap();
    assert_eq!(albums.as_array().unwrap().iter().map(|a| a["count"].as_u64().unwrap()).sum::<u64>(), 2, "{albums}");
    assert_eq!(d.photos(&json!({ "do": "summary", "view": "favourites" })).unwrap().as_array().unwrap().len(), 1);
    assert_eq!(d.photos(&json!({ "do": "summary", "view": "trash" })).unwrap().as_array().unwrap().len(), 1);
}

// Tiles only the boxes have come while a sync is stopped half way through a
// send, as they come without one
#[test]
fn tiles_from_a_slow_box_come_while_a_sync_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(tmp.path());
    let ids = months(&d, 12);
    commonty_app_device::testing::until_whole(&d);
    // as on a device that has the records alone
    let clear = || {
        crate::photos::close_library(&d);
        for f in std::fs::read_dir(d.dir.join("photos/cache")).unwrap().flatten() {
            if f.file_name().to_string_lossy().starts_with("photos_p_") { std::fs::remove_file(f.path()).unwrap(); }
        }
        d.with_client_mut(|c| { for b in c.cached_stored() { assert!(c.drop_cached(&b)); } Ok(()) }).unwrap();
    };
    // how long all twelve take, six at once as the grid asks
    let time = |ms: u64| {
        slow.each(ms);
        let token = crate::photos::session_token(&d).unwrap();
        let (left, began) = (std::sync::Mutex::new(ids.clone()), Instant::now());
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| loop {
                    let Some(id) = left.lock().unwrap().pop() else { break };
                    d.photo_bytes(&format!("/{token}/g/{id}")).unwrap();
                });
            }
        });
        let took = began.elapsed();
        slow.each(0);
        took
    };
    clear();
    let alone = time(100);
    assert!(alone > Duration::from_millis(100), "the tiles never came from the box: {alone:?}");
    commonty_app_device::testing::until_whole(&d);
    clear();
    let sync = stopped_sync(&d, &slow);
    let beside = time(100);
    assert!(!sync.is_finished(), "the sync had ended");
    eprintln!("twelve tiles from a box of 100 ms: {alone:?} alone, {beside:?} while a sync runs");
    slow.halve(false);
    sync.join().unwrap();
    assert!(beside < alone * 3 + Duration::from_secs(2), "{beside:?} while a sync runs, {alone:?} without");
}

// What a person changes of a photo whose entry only the boxes have, while no
// box answers: taken at once, as with the entry here, and there after a restart
#[test]
fn a_photo_is_changed_with_its_entry_on_boxes_that_do_not_answer() {
    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, 60]));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).unwrap();
    let album = "0123456789abcdef0123456789abcdef";
    let ways = [("favourite", json!({ "on": true })), ("caption", json!({ "text": "At sea" })), ("hide", json!({ "on": true })), ("trash", json!({})),
        ("albumAdd", json!({ "album": album })), ("edit", json!({ "recipe": { "turns": 1 } }))];
    let mut wrong = Vec::new();
    for (here, (what, with)) in [true, false].into_iter().flat_map(|here| ways.iter().map(move |w| (here, w))) {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = with_slow_box(tmp.path());
        let id = d.photos_add(vec![("beach.jpg".into(), jpeg.clone(), 1_700_000_000)]).unwrap()[0]["id"].as_str().unwrap().to_string();
        d.photos(&json!({ "do": "albumNew", "album": album, "name": "Summer" })).unwrap();
        commonty_app_device::testing::until_whole(&d);
        d.photos(&json!({ "do": "albums" })).unwrap();
        if !here { assert!(commonty_app_device::testing::let_go(tmp.path()) > 0, "nothing was here to let go"); }
        slow.hold();
        let mut ask = with.clone();
        ask["do"] = json!(*what);
        ask["id"] = json!(id);
        if *what == "albumAdd" { ask["ids"] = json!([id]); }
        let (tell, told) = std::sync::mpsc::channel();
        let (at, began) = (d.clone(), Instant::now());
        let acts = std::thread::spawn(move || { let _ = tell.send(at.photos(&ask).map(|_| ())); });
        match told.recv_timeout(Duration::from_millis(500)) {
            Ok(Ok(())) => eprintln!("{what}, its entry here {here}: {:?}", began.elapsed()),
            Ok(Err(e)) => wrong.push(format!("{what}, its entry here {here}: refused: {e}")),
            Err(_) => wrong.push(format!("{what}, its entry here {here}: still waiting after 500 ms, {} calls at the box", slow.waiting())),
        }
        slow.release();
        acts.join().unwrap();
        drop(d);
        let d = again(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        d.photos_open_hidden(&commonty_app_device::testing::pin()).unwrap();
        let i = d.photos(&json!({ "do": "details", "id": id })).unwrap();
        let there = match *what {
            "favourite" => i["favourite"] == true,
            "caption" => i["caption"] == "At sea",
            "hide" => i["hidden"] == true,
            "trash" => i["trashed"].is_i64(),
            "edit" => i["edits"]["turns"] == 1,
            _ => d.photos(&json!({ "do": "albums" })).unwrap()[0]["items"][0] == id.as_str(),
        };
        if !there { wrong.push(format!("{what}, its entry here {here}: gone after a restart: {i}")); }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// "Empty Trash" with a box that does not answer: done for the person at once.
// The photos themselves go by a sync that comes after it
#[test]
fn trash_is_empty_at_once_and_deleted_by_a_later_sync() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(tmp.path());
    let ids = months(&d, 2);
    d.photos(&json!({ "do": "trash", "id": ids[0] })).unwrap();
    d.sync_now();
    commonty_app_device::testing::until_whole(&d);
    let there = |i: &str| d.photos(&json!({ "do": "details", "id": i })).is_ok();
    let trash = || d.photos(&json!({ "do": "summary", "view": "trash" })).unwrap().as_array().unwrap().len();
    assert_eq!(trash(), 1);
    let drawn = trash_drawn(&d);
    slow.hold();
    let asking = d.clone();
    let (done, is_done) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let _ = done.send(asking.photos(&json!({ "do": "emptyTrash", "drawn": drawn }))); });
    assert_eq!(is_done.recv_timeout(Duration::from_secs(10)).expect("it waited for the box").unwrap()["gone"], 1);
    assert_eq!(trash(), 0);
    assert!(there(&ids[0]), "deleted before the others were heard");
    slow.release();
    let began = Instant::now();
    while there(&ids[0]) {
        assert!(began.elapsed() < Duration::from_secs(60), "never deleted");
        d.sync_now();
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(there(&ids[1]) && trash() == 0);
}

// Trash emptied while no box gives its list: however many syncs end then,
// nothing of it is deleted. Once one is heard again, a photo put back on
// another device meanwhile is there whole, and the others go
#[test]
fn a_sync_that_heard_no_box_deletes_nothing_of_trash() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(tmp.path());
    let ids = months(&d, 3);
    // marks of a strength of their own, kept beside the entry
    let faint = json!({ "kind": "rect", "rect": { "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5 }, "color": "#ff0000", "width": 0.01, "opacity": 0.25 });
    for i in &ids[..2] {
        d.photos(&json!({ "do": "edit", "id": i, "recipe": { "markup": [faint] } })).unwrap();
        d.photos(&json!({ "do": "trash", "id": i })).unwrap();
    }
    commonty_app_device::testing::until_whole(&d);
    let other = tempfile::tempdir().unwrap();
    let mut second = commonty_app_device::testing::second(&d, other.path(), &slow);
    let files = |i: &str| -> Vec<String> { d.with_client(|c| Ok(c.list_under("photos/").into_iter().map(|l| l.name).filter(|n| n.ends_with(i)).collect())).unwrap() };
    let before: Vec<Vec<String>> = ids[..2].iter().map(|i| files(i)).collect();
    for kind in ["photos/e/", "photos/s/", "photos/marks/"] { assert!(before[0].iter().any(|n| n.starts_with(kind)), "nothing tested: {before:?}"); }
    // put back there, and this device has not heard of it
    let name = format!("photos/e/{}", ids[0]);
    let mut entry: serde_json::Value = serde_json::from_slice(&second.get(&name).unwrap()).unwrap();
    assert!(!entry["trashed"].is_null(), "nothing tested");
    entry["trashed"] = serde_json::Value::Null;
    entry["changed"] = (entry["changed"].as_i64().unwrap() + 1).into();
    second.put(&name, &serde_json::to_vec(&entry).unwrap()).unwrap();
    second.sync().unwrap();
    slow.refuse(Some("index/"));
    assert_eq!(d.photos(&json!({ "do": "emptyTrash", "drawn": trash_drawn(&d) })).unwrap()["gone"], 2);
    for n in 0..3 {
        std::thread::sleep(Duration::from_millis(1100));
        assert!(!d.sync_whole().unwrap(), "nothing tested");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(ids[..2].iter().map(|i| files(i)).collect::<Vec<_>>(), before, "after sync {n}");
    }
    slow.refuse(None);
    let began = Instant::now();
    while !files(&ids[1]).is_empty() {
        assert!(began.elapsed() < Duration::from_secs(60), "never deleted: {:?}", files(&ids[1]));
        let _ = d.sync_whole().unwrap();
        std::thread::sleep(Duration::from_millis(200));
    }
    let shown = d.photos(&json!({ "do": "details", "id": ids[0] })).unwrap();
    assert!(shown["trashed"].is_null(), "{shown}");
    assert_eq!(files(&ids[0]), before[0]);
    let marks = d.photos(&json!({ "do": "edits", "id": ids[0] })).unwrap();
    assert_eq!(marks["edits"]["markup"][0]["opacity"], 0.25, "{marks}");
    let token = d.photos(&json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    for size in ["g", "s"] { assert!(d.photo_bytes(&format!("/{token}/{size}/{}", ids[0])).is_ok(), "{size}"); }
}
