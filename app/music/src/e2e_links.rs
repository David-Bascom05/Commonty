//! A playlist as a stranger gets it through a link, with the door's own
//! program and two boxes (testing/links.rs of the device).
use crate::turn_test::{links::*, world_of_links};
use crate::music::{change_playlists, library_now, Families, Store};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_music_core::tags::{Codec, Container, Read, Tags};
use commonty_music_store::Mine;
use serde_json::{json, Value};

/// A song of a second in the library, by its id.
fn put_song(d: &Device, title: &str, artist: &str, album: &str) -> String {
    let word = |s: &str| (!s.is_empty()).then(|| s.to_string());
    let read = Read {
        container: Container::Flac, codec: Codec::Flac, rate: 44100, channels: 2, depth: Some(16), length_ms: Some(1000), bitrate: None, delay: 0, padding: 0,
        pictures: vec![], lyrics: Default::default(), tags: Tags { title: word(title), artists: word(artist).into_iter().collect(), album: word(album), ..Default::default() },
    };
    let sound = title.as_bytes().repeat(400);
    let open = || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(sound.clone()))) };
    let lib = library_now(d).unwrap();
    let mut m = lib.write().unwrap();
    m.add_file(&Store(d), &open, &read, Tags::default(), None, 100).unwrap()
}

fn list(d: &Device, op: Value) -> Value {
    let lib = library_now(d).unwrap();
    let store = Store(d);
    let mut m = lib.write().unwrap();
    change_playlists(&mut m, &Mine(&store), &op, &Families::new(), commonty_app_device::device::now() as i64).unwrap()
}

#[test]
fn a_playlist_opens_as_words_and_holds_nothing_of_the_music() {
    crate::register();
    let w = world_of_links();
    let d = &w.ann;
    let (low, high, beside) = (put_song(d, "Low Tide", "The Choir", "Harbour"), put_song(d, "High\nTide", "", ""), put_song(d, "Not in it", "Nobody", "Other"));
    let made = list(d, json!({ "op": "new", "name": "Sunday", "tracks": [low, high, low] }));
    let from = format!("playlist/{}", made["id"].as_str().unwrap());
    sync(d);

    let id = ask(d, json!({ "do": "make", "app": "music", "from": [from] }))["made"].as_str().unwrap().to_string();
    let address = ready(d, &id)["address"].as_str().unwrap().to_string();
    let (shown, got) = opened(w.site, &address, None).unwrap();
    assert_eq!((shown.kind.as_str(), shown.title.as_str(), shown.items.len()), ("music", "Sunday", 1));
    // titles, artists, albums and lengths, and no more (music.md, T13)
    let songs: Value = serde_json::from_slice(&got["Sunday.txt#songs"]).unwrap();
    let first = json!({ "title": "Low Tide", "artist": "The Choir", "album": "Harbour", "ms": 1000 });
    assert_eq!(songs, json!([first, { "title": "High\nTide", "artist": "", "album": "", "ms": 1000 }, first]));
    assert_eq!(got["Sunday.txt"], b"The Choir - Low Tide\nHigh Tide\nThe Choir - Low Tide\n");
    assert_eq!(got.len(), 2, "no sound and no cover");
    let all = format!("{}{}", serde_json::to_string(&shown.items[0].about).unwrap(), songs);
    assert!([&low, &high, &beside].iter().all(|i| !all.contains(i.as_str())) && !all.contains("Not in it"));

    assert_eq!(link(d, &id).unwrap()["leaves"], Value::Null, "all of it is one's own");

    // another device that never showed Music knows as well what is in it
    known_to_both(&w, &id);
    let there = link(&w.phone, &id).unwrap();
    assert_eq!((there["state"].as_str(), there["title"].as_str()), (Some("ready"), Some("Sunday")));

    // the list changes there: the link does
    list(&w.phone, json!({ "op": "add", "id": made["id"], "tracks": [beside] }));
    until("the link follows the list", || {
        w.phone.links_now();
        let now = opened(w.site, &address, None).ok()?.1;
        now["Sunday.txt"].ends_with(b"Nobody - Not in it\n").then_some(())
    });
    d.lock(Why::Asked);
    w.end(|w| w.rt.shutdown_background());
}
