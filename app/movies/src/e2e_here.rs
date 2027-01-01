//! Films kept on this device (docs/design/movies.md, Downloads), on a device
//! whose box goes away
use crate::movies::{opened, Store, ME};
use crate::prelude::*;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{again, hold_client, second, until_whole, with_slow_box, Slow, PIN};
use commonty_movies_store::{Adding, Movies};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LONG: usize = 6 << 20;

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// bytes no two alike, and longer than one part of an old download
fn film(seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..LONG / 8).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).collect()
}

fn with<T>(d: &Device, f: impl FnOnce(&mut Movies, &Store) -> T) -> T {
    let o = opened(d, ME).unwrap();
    let mut m = o.lib.write().unwrap();
    f(&mut m, &Store(d))
}

// (title, video)
fn add(d: &Device, name: &str, seed: u64) -> (String, String) {
    let parsed = commonty_movies_core::name::parse(name);
    let kind = if parsed.is_episode() { commonty_movies_core::library::Kind::Show } else { commonty_movies_core::library::Kind::Film };
    let a = Adding { name: name.into(), size: LONG as u64, kind, title: parsed.title.clone(), year: parsed.year, parsed, container: "mp4".into(), tracks: vec![], duration_ms: 60_000, subtitles: vec![], unread: vec![] };
    with(d, |m, b| {
        let t = m.title_for(b, a.kind, &a.title, a.year, 100).unwrap();
        let v = m.add_file(b, &|| -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(film(seed)))) }, a, &t, 100).unwrap();
        (t, v)
    })
}

fn here(d: &Device, what: &str, id: &str) -> Value {
    d.here(&json!({ "do": what, "things": [{ "app": "movies", "id": id, "title": "Kept" }] })).unwrap()
}
fn thing(d: &Device, id: &str) -> Value {
    here(d, "list", "")["things"].as_array().unwrap().iter().find(|t| t["id"] == id).cloned().unwrap_or_default()
}
fn whole(d: &Device, id: &str, videos: u64) -> bool {
    let t = thing(d, id);
    t["files"] == videos && t["have"] == t["bytes"] && t["bytes"].as_u64() >= Some(videos * LONG as u64)
}

// read as the player reads: all of it, in the pieces the window asks for
fn plays(d: &Device, video: &str, seed: u64) -> bool {
    let token = d.movies(&json!({ "do": "open" })).unwrap()["token"].as_str().unwrap().to_string();
    let (path, want, mut got) = (format!("/{token}/mv/{video}"), film(seed), Vec::new());
    while got.len() < want.len() {
        match d.movie_bytes(&path, got.len() as u64, 1 << 20) { Ok(p) if !p.bytes.is_empty() => got.extend_from_slice(&p.bytes), _ => return false }
    }
    got == want
}

// the box gone, and with it whatever storage held only because it was read or just added
fn away(d: &Device, slow: &Slow) {
    slow.off(true);
    let cache = d.read_copy().unwrap().dir().join("cache");
    for f in std::fs::read_dir(cache).into_iter().flatten().flatten() { std::fs::remove_file(f.path()).unwrap(); }
}

fn home() -> (tempfile::TempDir, Device, Arc<Slow>) {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("d"));
    // nothing stays only because it was opened
    d.set_setting("cacheMb", &json!(0)).unwrap();
    (tmp, d, slow)
}

// the device started again
fn restarted(tmp: &tempfile::TempDir, d: Device) -> Device {
    d.lock(Why::Asked);
    drop(d);
    let d = again(&tmp.path().join("d"));
    d.unlock(Some(PIN)).unwrap();
    d
}

#[test]
fn a_kept_film_plays_with_no_box_and_after_a_restart() {
    let (tmp, d, slow) = home();
    let (title, video) = add(&d, "Alien (1979).mp4", 1);
    let (_, other) = add(&d, "Heat (1995).mp4", 2);
    until_whole(&d);
    let id = format!("f/{title}");
    here(&d, "keep", &id);
    until("all of it here", || whole(&d, &id, 1));
    away(&d, &slow);
    assert!(plays(&d, &video, 1));
    assert!(!plays(&d, &other, 2), "one not kept: the box is really away");
    let d = restarted(&tmp, d);
    assert!(plays(&d, &video, 1), "after a restart");
}

// what the player waits out (video.js) and what it does not: a part no box
// answered for, and a film that is not there
#[test]
fn a_part_no_box_answered_for_is_told_from_one_that_is_not_there() {
    let (_tmp, d, slow) = home();
    let (_, video) = add(&d, "Heat (1995).mp4", 2);
    until_whole(&d);
    let token = d.movies(&json!({ "do": "open" })).unwrap()["token"].as_str().unwrap().to_string();
    let part = |v: &str| d.movie_bytes(&format!("/{token}/mv/{v}"), 0, 1 << 20).map(|_| ());
    assert_eq!(part(&video), Ok(()));
    let is = |e: Result<(), String>| commonty_app_device::away::is(&e.unwrap_err());
    assert!(!is(part("0123456789abcdef0123456789abcdef")));
    away(&d, &slow);
    // when the call fails, and when the device then leaves the box alone
    for _ in 0..3 { let e = part(&video); assert!(is(e.clone()), "{e:?}"); }
}

#[test]
fn a_kept_season_takes_in_an_episode_added_later() {
    let (_tmp, d, slow) = home();
    let (show, e1) = add(&d, "Dark S01E01.mp4", 1);
    let id = format!("s/{show}/1");
    here(&d, "keep", &id);
    let (_, e2) = add(&d, "Dark S01E02.mp4", 2);
    until_whole(&d);
    d.here_soon();
    until("both here", || whole(&d, &id, 2));
    away(&d, &slow);
    assert!(plays(&d, &e1, 1) && plays(&d, &e2, 2));
}

#[test]
fn a_download_of_before_is_taken_over_and_plays_all_the_while() {
    let (_tmp, d, slow) = home();
    let (title, video) = add(&d, "Alien (1979).mp4", 1);
    until_whole(&d);
    // as Movies kept it by itself
    with(&d, |m, b| {
        m.download_start(&video, false, 5).unwrap();
        let mut i = 0;
        while !m.download_part(b, &video, i).unwrap() { i += 1; }
        m.download_done(&video).unwrap();
    });
    let old = |d: &Device| with(d, |m, _| m.downloads().contains_key(&video));
    // no box: it is taken over, nothing of it can come, and it plays from its old parts
    away(&d, &slow);
    crate::movies_here::take_over(&d).unwrap();
    let id = format!("f/{title}");
    assert_eq!(thing(&d, &id)["title"], "Alien");
    crate::movies_here::take_over(&d).unwrap();
    assert!(old(&d) && plays(&d, &video, 1), "its old parts stay until all of it is kept");
    // the box is back
    slow.back();
    d.here_soon();
    until("all of it here", || { d.here_soon(); whole(&d, &id, 1) });
    crate::movies_here::take_over(&d).unwrap();
    assert!(!old(&d), "the old parts go");
    away(&d, &slow);
    assert!(plays(&d, &video, 1), "from what is kept now");
}

#[test]
fn a_download_of_before_let_go_of_does_not_come_back() {
    let (_tmp, d, slow) = home();
    let (title, video) = add(&d, "Alien (1979).mp4", 1);
    until_whole(&d);
    with(&d, |m, _| m.download_start(&video, false, 5).unwrap());
    slow.off(true);
    crate::movies_here::take_over(&d).unwrap();
    let id = format!("f/{title}");
    here(&d, "letGo", &id);
    for _ in 0..2 { crate::movies_here::take_over(&d).unwrap(); }
    assert!(thing(&d, &id).is_null() && with(&d, |m, _| m.downloads().is_empty()));
}

#[test]
fn a_film_watched_to_the_end_is_let_go_of_only_where_that_was_chosen() {
    let (_tmp, d, _slow) = home();
    let (title, video) = add(&d, "Alien (1979).mp4", 1);
    let id = format!("f/{title}");
    here(&d, "keep", &id);
    let end = json!({ "do": "place", "video": video, "at": 5990, "of": 6000, "store": true });
    d.movies(&end).unwrap();
    assert!(!thing(&d, &id).is_null());
    d.movies(&json!({ "do": "prefs", "autoRemove": true })).unwrap();
    d.movies(&end).unwrap();
    assert!(thing(&d, &id).is_null());
}

#[test]
fn a_library_not_read_yet_lets_go_of_nothing() {
    let (_tmp, d, _slow) = home();
    // on the boxes, and not read here
    commonty_movies_store::Blobs::put(&Store(&d), "movies/v/0123456789abcdef0123456789abcdef", b"{}").unwrap();
    assert!(crate::movies_here::kept_files(&d, "f/0123456789abcdef0123456789abcdef").is_err());
    assert_eq!(crate::movies_here::kept_files(&d, "nothing").unwrap(), None);
}

// what waits here is in storage, and storage is what the box has; a box that was
// away is asked again only after a moment
fn synced(d: &Device) {
    until("a whole sync with nothing waiting", || d.send_now(Duration::from_secs(1)).is_ok() && d.saves_waiting().is_empty() && d.sync_whole() == Ok(true));
}

// Deleted for good on another device while a person renames it here: the change
// still waits on this device or is in its storage, and the film comes back on
// both; what the app writes itself brings nothing back; with the file gone the
// entry goes, and that is said until the page showed it
#[test]
fn a_film_deleted_elsewhere_and_changed_here() {
    // each waits for its own box now and then: side by side
    std::thread::scope(|s| {
        for waits in [true, false] {
            for (person, file) in [(true, true), (true, false), (false, true)] { s.spawn(move || deleted_elsewhere(waits, person, file)); }
        }
    });
}

fn deleted_elsewhere(waits: bool, person: bool, file: bool) {
    let case = format!("still waiting {waits}, a person's {person}, its file there {file}");
    let (tmp, d, slow) = home();
    let (title, video) = add(&d, "Alien (1979).mp4", 1);
    until_whole(&d);
    let (t, v) = (format!("movies/t/{title}"), format!("movies/v/{video}"));
    let mut other = second(&d, &tmp.path().join("other"), &slow);
    other.sync().unwrap();
    let change = || with(&d, |m, b| if person { m.change_title(b, &title, |t| t.name = "Another".into()).unwrap() } else { m.set_still(b, &title, "still").unwrap() });
    slow.off(true);
    let held = waits.then(|| hold_client(&d));
    change();
    assert_eq!(!d.saves_waiting().is_empty(), waits, "{case}");
    slow.back();
    // Trash emptied there, as Movies does it
    for name in [&v, &t] {
        let mut r: Value = serde_json::from_slice(&other.get(name).unwrap()).unwrap();
        r["trashed"] = json!(200);
        other.put(name, &serde_json::to_vec(&r).unwrap()).unwrap();
        other.delete(name).unwrap();
    }
    if !file { for l in other.list().into_iter().filter(|l| l.path.starts_with("movies/o/")) { other.delete(&l.path).unwrap(); } }
    other.sync().unwrap();
    drop(held);
    // the deletion comes first, and only then is what waits given to storage
    until("the deletion is here", || d.sync_whole() == Ok(true) && !d.with_client(|c| Ok(c.list().iter().any(|l| l.path == v))).unwrap());
    assert_eq!(!d.saves_waiting().is_empty(), waits, "{case}");
    let sends = std::thread::spawn({ let d = d.clone(); move || d.upload_loop() });
    synced(&d);
    let mut said = 0;
    let mut shown = Value::Null;
    for _ in 0..3 {
        shown = d.movies(&json!({ "do": "refresh" })).unwrap();
        if shown["gone"] == json!(["Another"]) {
            said += 1;
            d.movies(&json!({ "do": "goneSaid" })).unwrap();
        }
        synced(&d);
        other.sync().unwrap();
    }
    let back = person && file;
    assert_eq!(shown["titles"][&title]["name"].as_str(), back.then_some("Another"), "{case}");
    assert_eq!(said, usize::from(person && !file), "{case}: said once");
    for name in [&t, &v] {
        assert_eq!(other.list().iter().any(|l| l.path == *name), back, "{case}: {name} on the other device");
    }
    if back { assert!(plays(&d, &video, 1), "{case}"); }
    d.lock(Why::Asked);
    sends.join().unwrap();
}
