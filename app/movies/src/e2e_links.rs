//! A film as a stranger gets it through a link, with the door's own program and
//! two boxes (commonty_app_device::testing::links).
use crate::movies::{library_now, MoviesExt};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::links::*;
use commonty_movies_store::Blobs;
use serde_json::{json, Value};

fn movies(d: &Device, action: Value) -> Value {
    d.movies(&action).unwrap()
}

/// A film of that many bytes, under a name as films come, with subtitles.
fn put_film(d: &Device, at: &std::path::Path, file: &str, long: usize, said: Option<&str>) -> (String, Vec<u8>) {
    let path = at.join(file);
    let mut bytes = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
    bytes.extend((0..long).map(|i| (i % 251) as u8));
    bytes.extend(file.as_bytes());
    std::fs::write(&path, &bytes).unwrap();
    if let Some(said) = said {
        std::fs::write(path.with_extension("de.srt"), format!("1\n00:00:01,000 --> 00:00:02,000\n{said}\n")).unwrap();
    }
    let before: Vec<Value> = movies(d, json!({ "do": "open" }))["films"].as_array().unwrap().clone();
    d.movies_import_picked(vec![path], false).unwrap();
    d.movies_import_run(&json!({ "titles": [{ "at": 0 }] })).unwrap();
    let id = movies(d, json!({ "do": "open" }))["films"].as_array().unwrap().iter().find(|f| !before.contains(f)).unwrap().as_str().unwrap().to_string();
    (id, bytes)
}

#[test]
fn a_film_opens_as_it_was_added_and_tells_nothing_of_who_watched_it() {
    crate::register();
    let w = world();
    let d = &w.ann;
    // longer than one read of the library, and than one piece of a link
    let (id, film) = put_film(d, w.tmp.path(), "Quiet.Test.2024.1080p.WEB-DL.x264-GRP.mp4", 9 << 20, Some("Guten Tag"));
    let (other, _) = put_film(d, w.tmp.path(), "Not in it (2020).mp4", 4096, None);
    // what the person did with it, a picture of its own, and one of TMDB's
    movies(d, json!({ "do": "rate", "id": id, "stars": 5 }));
    movies(d, json!({ "do": "list", "id": id, "on": true }));
    {
        let lib = library_now(d).unwrap();
        let store = d.movies_reader("me");
        let store: &dyn Blobs = store.as_ref();
        let mut m = lib.write().unwrap();
        let own = m.put_art(store, "still", b"its own picture").unwrap();
        m.change_title(store, &id, |t| t.still = Some(own.clone())).unwrap();
        let poster = m.put_art(store, "poster", b"a poster of TMDB").unwrap();
        let found = serde_json::from_value(json!({ "looked": commonty_app_device::device::now(), "found": { "tmdb": 1, "title": "Quiet Test", "year": 2024, "overview": "What TMDB says", "poster": poster } })).unwrap();
        m.set_details(store, &id, found).unwrap();
    }
    sync(d);

    let link_id = ask(d, json!({ "do": "make", "app": "movies", "from": [format!("film/{id}")] }))["made"].as_str().unwrap().to_string();
    let address = ready(d, &link_id)["address"].as_str().unwrap().to_string();
    let (shown, got) = opened(w.site, &address, None).unwrap();
    assert_eq!((shown.kind.as_str(), shown.title.as_str()), ("movies", "Quiet Test (2024)"));
    assert!(got["Quiet Test (2024).mp4"] == film, "not the film that was added");
    assert_eq!(got["Quiet Test (2024).mp4#tile"], b"its own picture");
    assert!(String::from_utf8_lossy(&got["Quiet Test (2024).de.vtt"]).contains("Guten Tag"));
    assert_eq!(got.len(), 3, "{:?}", got.keys());
    let told = serde_json::to_string(&shown.items.iter().map(|i| (&i.name, &i.about)).collect::<Vec<_>>()).unwrap();
    assert!(![id.as_str(), other.as_str(), "GRP", "Not in it", "TMDB", "stars"].iter().any(|s| told.contains(s)), "{told}");
    assert_eq!(shown.items[0].about.as_object().unwrap().keys().collect::<Vec<_>>(), ["length", "sound"]);

    // what is no film has none
    assert!(d.links(&serde_json::from_value(json!({ "do": "make", "app": "movies", "from": ["film/none"] })).unwrap()).is_err());
    assert!(d.links(&serde_json::from_value(json!({ "do": "make", "app": "movies", "from": [format!("show/{id}/1")] })).unwrap()).is_err(), "a film is no season");

    // another device that never showed Movies knows as well what it is, and
    // what is done there reaches the link
    known_to_both(&w, &link_id);
    let there = link(&w.phone, &link_id).unwrap();
    assert_eq!((there["state"].as_str(), there["title"].as_str()), (Some("ready"), Some("Quiet Test (2024)")));
    movies(&w.phone, json!({ "do": "rename", "id": id, "name": "Loud Test", "year": 2024 }));
    until("the link has the new name", || {
        w.phone.links_now();
        let (now, got) = opened(w.site, &address, None).ok()?;
        (now.title == "Loud Test (2024)" && got.contains_key("Loud Test (2024).mp4")).then_some(())
    });
    movies(&w.phone, json!({ "do": "trash", "id": id }));
    until("a film in Trash is shown to nobody", || {
        w.phone.links_now();
        opened(w.site, &address, None).map_or(Some(()), |(now, _)| now.items.is_empty().then_some(()))
    });
    d.lock(Why::Asked);
    w.rt.shutdown_background();
}

#[test]
fn a_season_opens_in_order_and_gives_no_other_season_and_nothing_of_tmdb() {
    crate::register();
    let w = world();
    let d = &w.ann;
    let folder = w.tmp.path().join("Harbour Lights");
    std::fs::create_dir_all(&folder).unwrap();
    let mut files = Vec::new();
    for (name, said) in [("S01E01 First.mp4", None), ("S02E10 Last.mp4", None), ("S02E02 Low Tide.mp4", Some("Ebbe")), ("S02E01.mp4", None)] {
        let mut bytes = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
        bytes.extend(name.bytes().cycle().take(5000));
        let file = folder.join(format!("Harbour Lights {name}"));
        std::fs::write(&file, &bytes).unwrap();
        if let Some(said) = said {
            std::fs::write(file.with_extension("de.srt"), format!("1\n00:00:01,000 --> 00:00:02,000\n{said}\n")).unwrap();
        }
        files.push((name, bytes));
    }
    d.movies_import_picked(vec![folder], true).unwrap();
    d.movies_import_run(&json!({ "titles": [{ "at": 0 }] })).unwrap();
    let id = movies(d, json!({ "do": "open" }))["shows"][0].as_str().unwrap().to_string();
    {
        let lib = library_now(d).unwrap();
        let store = d.movies_reader("me");
        let store: &dyn Blobs = store.as_ref();
        let found = serde_json::from_value(json!({ "looked": commonty_app_device::device::now(), "found": { "tmdb": 1, "title": "Harbour Lights", "year": 2024, "overview": "What TMDB says" } })).unwrap();
        lib.write().unwrap().set_details(store, &id, found).unwrap();
    }
    sync(d);

    let link_id = ask(d, json!({ "do": "make", "app": "movies", "from": [format!("show/{id}/2")] }))["made"].as_str().unwrap().to_string();
    let address = ready(d, &link_id)["address"].as_str().unwrap().to_string();
    let (shown, got) = opened(w.site, &address, None).unwrap();
    assert_eq!((shown.kind.as_str(), shown.title.as_str()), ("movies", "Harbour Lights, season 2"));
    assert_eq!(shown.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["S02E01.mp4", "S02E02 Low Tide.mp4", "S02E02 Low Tide.de.vtt", "S02E10 Last.mp4"]);
    for (name, bytes) in &files[1..] {
        assert!(&got[*name] == bytes, "{name} is not what was added");
    }
    assert!(String::from_utf8_lossy(&got["S02E02 Low Tide.de.vtt"]).contains("Ebbe"));
    assert_eq!(got.len(), 4, "{:?}", got.keys());
    let told = serde_json::to_string(&shown.items.iter().map(|i| (&i.name, &i.about)).collect::<Vec<_>>()).unwrap();
    assert!(![id.as_str(), "First", "TMDB"].iter().any(|s| told.contains(s)), "{told}");
    for from in [format!("film/{id}"), format!("show/{id}"), format!("show/{id}/x")] {
        assert!(d.links(&serde_json::from_value(json!({ "do": "make", "app": "movies", "from": [from] })).unwrap()).is_err());
    }

    movies(d, json!({ "do": "trash", "id": id }));
    until("a show in Trash is shown to nobody", || {
        d.links_now();
        opened(w.site, &address, None).map_or(Some(()), |(now, _)| now.items.is_empty().then_some(()))
    });
    d.lock(Why::Asked);
    w.rt.shutdown_background();
}
