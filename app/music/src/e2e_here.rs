//! Songs kept on this device (docs/design/music.md, Downloads and the smart
//! cache), on a device whose box goes away
use crate::music::{change_playlists, forget, opened, Store};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{again, until_whole, with_slow_box, Slow, PIN};
use commonty_music_core::tags::Tags;
use commonty_music_store::{Mine, Music, Quality};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SECONDS: u32 = 40;

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wav(pitch: f64) -> Vec<u8> { crate::music::tests::wav(44_100, SECONDS, pitch) }

fn with<T>(d: &Device, f: impl FnOnce(&mut Music, &Store) -> T) -> T {
    let o = opened(d).unwrap();
    let mut m = o.lib.write().unwrap();
    f(&mut m, &Store(d))
}

fn add(d: &Device, title: &str, album: &str, pitch: f64) -> String {
    let file = wav(pitch);
    let read = commonty_music_core::tags::read(file.as_slice()).unwrap();
    let tags = Tags { title: Some(title.into()), album: Some(album.into()), artists: vec!["Ann".into()], ..Default::default() };
    with(d, |m, b| m.add_file(b, &|| -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(file.clone()))) }, &read, tags, None, 100).unwrap())
}

fn album(d: &Device, title: &str) -> String {
    with(d, |m, _| m.grouped().albums.values().find(|a| a.title == title).unwrap().key.id())
}

fn here(d: &Device, what: &str, id: &str) -> Value {
    d.here(&json!({ "do": what, "things": [{ "app": "music", "id": id, "title": "Kept" }] })).unwrap()
}
fn whole(d: &Device, id: &str, songs: u64) -> bool {
    // asked again only once it has looked: asked at every look, it would begin anew each time
    let now = here(d, "list", "");
    if now["busy"] == true { return false; }
    d.here_soon();
    let t = now["things"].as_array().unwrap().iter().find(|t| t["id"] == id).cloned().unwrap_or_default();
    t["files"] == songs && t["have"] == t["bytes"] && t["bytes"].as_u64() > Some(0)
}

// read as the player reads it: all of the song, through storage
fn plays(d: &Device, song: &str, pitch: f64) -> bool {
    let (want, mut got) = (wav(pitch), Vec::new());
    while got.len() < want.len() {
        match with(d, |m, b| m.track_range(b, song, Quality::Original, got.len() as u64, 1 << 20)) { Ok((p, _)) if !p.is_empty() => got.extend_from_slice(&p), _ => return false }
    }
    got == want
}

// the box gone, and what storage and Music held only because it was read or just added
fn away(d: &Device, slow: &Slow) {
    slow.off(true);
    let cache = d.read_copy().unwrap().dir().join("cache");
    for f in std::fs::read_dir(cache).into_iter().flatten().flatten() { std::fs::remove_file(f.path()).unwrap(); }
    forget(d);
}

fn home() -> (tempfile::TempDir, Device, Arc<Slow>) {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("d"));
    // nothing stays only because it was opened
    d.set_setting("cacheMb", &json!(0)).unwrap();
    (tmp, d, slow)
}

#[test]
fn a_kept_album_plays_with_no_box_and_takes_in_a_song_added_later() {
    let _one = crate::music::tests::one_at_a_time();
    let (tmp, d, slow) = home();
    let a = add(&d, "Harbour", "Ferry", 0.031);
    let other = add(&d, "Else", "Another", 0.047);
    let id = format!("a/{}", album(&d, "Ferry"));
    here(&d, "keep", &id);
    let b = add(&d, "Lights", "Ferry", 0.053);
    until_whole(&d);
    until("both here", || whole(&d, &id, 2));
    away(&d, &slow);
    assert!(plays(&d, &a, 0.031) && plays(&d, &b, 0.053));
    assert!(!plays(&d, &other, 0.047), "one not kept: the box is really away");
    d.lock(Why::Asked);
    drop(d);
    let d = again(&tmp.path().join("d"));
    d.unlock(Some(PIN)).unwrap();
    assert!(plays(&d, &a, 0.031), "after a restart");
}

#[test]
fn a_kept_playlist_is_its_songs_and_one_in_trash_is_let_go_of() {
    let _one = crate::music::tests::one_at_a_time();
    let (_tmp, d, _slow) = home();
    let a = add(&d, "Harbour", "Ferry", 0.031);
    let b = add(&d, "Lights", "Ferry", 0.053);
    let made = with(&d, |m, s| change_playlists(m, &Mine(s), &json!({ "op": "new", "name": "Late", "tracks": [a] }), 100)).unwrap();
    let list = made["id"].as_str().unwrap().to_string();
    let id = format!("p/{list}");
    here(&d, "keep", &id);
    until_whole(&d);
    until("one here", || whole(&d, &id, 1));
    with(&d, |m, s| change_playlists(m, &Mine(s), &json!({ "op": "add", "id": list, "tracks": [b] }), 200)).unwrap();
    until("the one added too", || whole(&d, &id, 2));
    with(&d, |m, s| m.remove(s, &a, 300)).unwrap();
    until("one in Trash is not kept", || whole(&d, &id, 1));
    // the song itself, and one kept alone
    assert!(crate::music_here::kept_files(&d, &format!("t/{a}")).unwrap().is_none());
    assert_eq!(crate::music_here::kept_files(&d, &format!("t/{b}")).unwrap().unwrap().len(), 1);
    assert_eq!(crate::music_here::kept_files(&d, "all").unwrap().unwrap().len(), 1);
    for bad in ["", "a/", "a/../b", "x/1", "p/nothing"] { assert!(crate::music_here::kept_files(&d, bad).unwrap().is_none(), "{bad}"); }
}

#[test]
fn a_library_not_read_yet_lets_go_of_nothing() {
    let _one = crate::music::tests::one_at_a_time();
    let (_tmp, d, _slow) = home();
    // on the boxes, and not read here
    commonty_music_store::Blobs::put(&Store(&d), &format!("music/t/{}", "0a".repeat(16)), b"{}").unwrap();
    assert!(crate::music_here::kept_files(&d, "all").is_err());
}
