//! An album made while a sync waits for a box that says nothing
use crate::prelude::*;
use commonty_app_device::testing::{again, with_slow_box, PIN};
use serde_json::json;
use std::time::{Duration, Instant};

#[test]
fn an_album_is_made_while_a_sync_waits_for_a_box() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(tmp.path());
    d.photos(&json!({ "do": "albums" })).unwrap();
    slow.hold();
    let syncing = d.clone();
    let sync = std::thread::spawn(move || syncing.sync_now());
    while slow.waiting() == 0 {
        std::thread::yield_now();
    }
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
