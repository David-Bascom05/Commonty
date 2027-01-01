//! An edited photo in a shared album (photos-shared-albums.md), on the test family: what its
//! members get, what they never can, and a save that stops half way.
use crate::e2e_family::Family;
use crate::photos_albums::{parse, PhotosAlbumsExt};
use crate::photos_copies::save;
use crate::prelude::*;
use commonty_app_device::device::Device;
use serde_json::{json, Value};
use std::sync::Arc;

// white on its left, red on its right: what an edit takes away is the red
fn original(n: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let img = image::RgbImage::from_fn(640, 480, |x, y| if x < 320 { image::Rgb([250, 250, 240]) } else { image::Rgb([220, n, (y / 2) as u8]) });
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}
fn adds(d: &Device, n: u8) -> String { d.photos_add(vec![(format!("secret-{n}.jpg"), original(n), 1_700_000_500)]).unwrap()[0]["id"].as_str().unwrap().to_string() }
fn key(id: &str) -> [u8; 32] { commonty_photos_core::fingerprint::parse(id).unwrap() }
fn entries(d: &Device, album: &str) -> Vec<String> {
    d.photos(&json!({ "do": "sharedSync", "album": album })).unwrap()["entries"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().to_string()).collect()
}
// whether anything red is in the picture
fn red(jpeg: &[u8]) -> bool { image::load_from_memory(jpeg).unwrap().to_rgb8().pixels().any(|p| p[0] > 150 && p[1] < 120) }

#[test]
fn a_member_gets_the_drawn_picture_and_nothing_of_the_original() {
    let (w, ann, ravi) = Family::new();
    let ns = parse(&w.album).unwrap();
    let id = adds(&ann, 10);
    let covers = json!({ "crop": { "x": 0.0, "y": 0.0, "w": 0.75, "h": 1.0 }, "markup": [{ "kind": "blur", "rect": { "x": 0.45, "y": 0.0, "w": 0.55, "h": 1.0 }, "size": 0.2 }] });
    ann.photos(&json!({ "do": "edit", "id": id, "recipe": covers })).unwrap();

    // saved to the library alone, no album hears of it
    let before = entries(&ravi, &w.album);
    ann.sync_now().unwrap().unwrap();
    assert_eq!(entries(&ravi, &w.album), before);

    // its original is refused by the one way into an album, whoever asks
    assert!(ann.shared_change(&ns, true, &[key(&id)]).is_err());
    let said = ann.photos(&json!({ "do": "sharedAdd", "album": w.album, "ids": [id] })).unwrap();
    let entry = said["copies"][0]["id"].as_str().unwrap().to_string();
    assert_eq!((&said["copies"][0]["copy"], &said["copies"][0]["before"]), (&json!(id), &json!([])));
    assert_ne!(entry, id, "the library's own id is not told");

    // what Ravi has: both entries, and the picture as Ann saw it
    let there = entries(&ravi, &w.album);
    assert_eq!(there.len(), 2);
    assert!(there.contains(&w.photo) && there.contains(&entry), "nothing is replaced");
    let (_, got) = ravi.shared_original(&w.album, &entry).unwrap();
    assert_eq!(image::load_from_memory(&got).unwrap().to_rgb8().dimensions(), (480, 480), "whole size, cropped");
    let (_, mine) = ann.photos_original(&json!({ "id": id })).unwrap();
    assert!(red(&mine) && got != mine);
    assert_eq!(commonty_photos_core::exif::read(&got).taken, Some(1_700_000_500), "beside its original");

    // everything of the album that Ravi's device can open names nothing of the
    // original, and with the original's own keys in hand no box gives it
    let content = crate::photos::library_of(&ann).unwrap().read().get(&key(&id), false).unwrap().content.clone();
    let files: Vec<_> = [format!("photos/o/{content}"), format!("photos/s/{id}"), format!("photos/h/{id}")].iter()
        .map(|n| ann.with_client_mut(|c| c.shared_file(n).map_err(|e| e.to_string())).unwrap()).collect();
    let (mut all, boxes) = ravi.with_shared_device(ns.clone(), false, |c, _| {
        let names: Vec<String> = c.entries().into_iter().map(|e| e.name).collect();
        Ok((names.iter().map(|n| [n.as_bytes(), &c.get(n).unwrap_or_default()].concat()).collect::<Vec<_>>().concat(), c.boxes().to_vec()))
    }).unwrap();
    all.extend(ravi.shared_cache_get(&format!("a/{}", w.album)).unwrap().to_string().into_bytes());
    let has = |what: &str| all.windows(what.len()).any(|x| x == what.as_bytes());
    assert!(has(&entry), "the test reads what it says");
    for secret in [id.as_str(), content.as_str(), "secret-10", "markup", "blur"] { assert!(!has(secret), "{secret} is in the album"); }
    let (e, _) = ravi.shared_entry(&ns, &key(&entry)).unwrap();
    let reader = crate::photos_albums::reader_of(&boxes, &ns, &e.storage);
    for f in &files {
        for c in &f.chunks { assert!(!has(&hex::encode(c.key)), "a key of the original is in the album"); }
        assert!(reader.read(f).is_err(), "a box gave a member the original");
    }
    // (the same reader does read what is the album's)
    assert!(commonty_photos_store::album::read(&e, commonty_photos_store::album::Which::Screen, &reader).is_ok());

    // the same picture again is the same entry; drawn with another edit it is
    // one more, and the first is named, for the person to take out or not
    let again = |picture: Vec<u8>| save(&ann, &ns, &[key(&id)], &|_| Ok(picture.clone())).unwrap().remove(0);
    let drawn = ann.photos_download(&json!({ "id": id })).unwrap().1;
    assert_eq!((hex::encode(again(drawn.clone()).entry), entries(&ann, &w.album).len()), (entry.clone(), 2));
    let mut other = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut other).encode_image(&image::RgbImage::from_pixel(300, 200, image::Rgb([1, 200, 30]))).unwrap();
    let second = again(other);
    assert_eq!(second.before, [key(&entry)]);
    assert_eq!(entries(&ravi, &w.album).len(), 3);
    // (the original handed in by mistake is no picture drawn with the edit)
    assert!(save(&ann, &ns, &[key(&id)], &|_| Ok(mine.clone())).is_err());

    // adding anything more leaves each of them readable
    let plain = ann.photos_add(vec![("plain.jpg".into(), original(60), 1_700_000_600)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    assert_eq!(ann.photos(&json!({ "do": "sharedAdd", "album": w.album, "ids": [plain] })).unwrap()["copies"], json!([]));
    entries(&ravi, &w.album);
    for e in [&entry, &hex::encode(second.entry), &plain] { ravi.shared_original(&w.album, e).unwrap(); }

    // taken out: gone for Ravi, what was drawn for it gone too, and the photo
    // is in Ann's library as it was
    let drawn_files = || ann.with_client(|c| Ok(["photos/drawn/", &format!("photos/o/{entry}"), &format!("photos/s/{entry}"), &format!("photos/h/{entry}")].iter().map(|p| c.list_under(p).len()).collect::<Vec<_>>())).unwrap();
    assert_eq!(drawn_files()[0], 2);
    ann.photos(&json!({ "do": "sharedRemove", "album": w.album, "ids": [entry] })).unwrap();
    assert!(!entries(&ravi, &w.album).contains(&entry));
    assert!(ravi.shared_original(&w.album, &entry).is_err());
    assert_eq!(drawn_files(), [1, 0, 0, 0]);
    assert_eq!(ann.photos_original(&json!({ "id": id })).unwrap().1, mine);
}

#[test]
fn a_save_that_stops_leaves_the_album_with_all_of_it_or_none() {
    let (w, ann, ravi) = Family::new();
    let ns = parse(&w.album).unwrap();
    let ids: Vec<[u8; 32]> = [20, 21].iter().map(|n| key(&adds(&ann, *n))).collect();
    let picture = |id: &[u8; 32]| {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_pixel(64, 48, image::Rgb([id[0], 200, 30]))).unwrap();
        Ok(out)
    };
    // one of them cannot be drawn: neither is there
    assert!(save(&ann, &ns, &ids, &|id| if *id == ids[1] { Err("no".into()) } else { picture(id) }).is_err());
    assert_eq!(entries(&ravi, &w.album).len(), 1);
    // the disk gives out at each write in turn
    let full = Arc::new(commonty_storage::boxes::Faults::default());
    let mut failed = 0;
    for n in 0..200 {
        ann.with_client_mut(|c| { c.faults = Some(full.clone()); Ok(()) }).unwrap();
        full.crash_after(n);
        let r = save(&ann, &ns, &ids, &picture);
        full.disarm();
        ann.with_client_mut(|c| { c.faults = None; Ok(()) }).unwrap();
        let there: Vec<String> = entries(&ravi, &w.album).into_iter().filter(|e| *e != w.photo).collect();
        assert!(there.is_empty() || there.len() == 2, "write {n}: {there:?}");
        for e in &there { ravi.shared_original(&w.album, e).unwrap(); }
        for id in &ids { ann.photos_original(&json!({ "id": hex::encode(id) })).unwrap(); }
        if let Ok(done) = r {
            assert_eq!(there.len(), 2);
            assert!(done.iter().all(|s| s.before.is_empty()), "a try that failed left an entry");
            assert!(failed > 0, "no write was made to fail");
            return;
        }
        failed += 1;
    }
    panic!("never saved");
}

// Who may only look at the album puts nothing into it, and no picture is drawn
// or stored for it
#[test]
fn who_may_only_look_at_an_album_saves_no_picture_to_it() {
    use commonty_app_org::prelude::*;
    let (w, ann, ravi) = Family::new();
    let ns = parse(&w.album).unwrap();
    let id = key(&adds(&ravi, 40));
    let asked = std::cell::Cell::new(0);
    let tries = || save(&ravi, &ns, &[id], &|_| { asked.set(asked.get() + 1); Ok(original(41)) });
    let org = |v: Value| ann.org(&serde_json::from_value::<commonty_app_core::org::Org>(v).unwrap()).unwrap();
    org(json!({ "do": "remove", "id": w.family, "person": w.ravis, "pin": commonty_app_device::testing::PIN }));
    org(json!({ "do": "add", "id": w.family, "username": "ravi", "rung": "read", "at": { "thing": ["photos", ns.thing] }, "pin": commonty_app_device::testing::PIN }));
    let why = tries().unwrap_err();
    assert!(why.contains("may not add"), "{why}");
    assert_eq!(asked.get(), 0);
    assert_eq!(ravi.with_client(|c| Ok(c.list_under("photos/drawn/").len())).unwrap(), 0);
    assert_eq!(entries(&ann, &w.album), [w.photo.clone()]);
}

// "Only to my library" holds with photos that go in by themselves: an edited
// one has its original's date, and stays out until the person adds it. Hidden
// later, what was drawn of it goes too
#[test]
fn an_edited_photo_goes_into_the_family_library_by_hand_alone_and_out_when_it_is_hidden() {
    let (w, ann, _ravi) = Family::new();
    let album = ann.photos(&json!({ "do": "sharedFamily", "org": w.family })).unwrap()["album"].as_str().unwrap().to_string();
    let does = |v: Value| { let mut a = v; a["album"] = json!(album); ann.photos(&a).unwrap() };
    ann.sync_now().unwrap().unwrap();
    let (edited, plain) = (adds(&ann, 30), adds(&ann, 31));
    ann.photos(&json!({ "do": "edit", "id": edited, "recipe": { "turns": 1 } })).unwrap();
    assert_eq!(does(json!({ "do": "sharedGivingWould", "since": 1_700_000_400 })), json!({ "count": 1, "edited": 1 }));
    does(json!({ "do": "sharedGivingSet", "on": true, "since": 1_700_000_400 }));
    let start = std::time::Instant::now();
    while entries(&ann, &album) != [plain.clone()] {
        assert!(start.elapsed().as_secs() < 40, "{:?}", entries(&ann, &album));
        crate::photos_giving::round(&ann);
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    does(json!({ "do": "sharedAdd", "ids": [edited] }));
    assert_eq!(entries(&ann, &album).len(), 2);
    ann.photos(&json!({ "do": "hide", "id": edited, "on": true })).unwrap();
    let start = std::time::Instant::now();
    while entries(&ann, &album) != [plain.clone()] {
        assert!(start.elapsed().as_secs() < 40, "a hidden photo's picture stayed");
        crate::photos_giving::round(&ann);
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

// From the editor's Save to what the other member gets: asked where, saved
// there, drawn by the one way there is; and "Only in my library" is that, also
// once the copy's original is gone and it is a file of its own
#[test]
fn from_save_to_what_the_other_member_gets() {
    let (w, ann, ravi) = Family::new();
    let id = adds(&ann, 50);
    let edits = |id: &str| ann.photos(&json!({ "do": "edits", "id": id })).unwrap();
    assert_eq!(edits(&id)["albums"], json!([]), "in no album nothing is asked");
    ann.photos(&json!({ "do": "sharedAdd", "album": w.album, "ids": [id] })).unwrap();
    ann.photos(&json!({ "do": "sharedRefresh" })).unwrap();
    assert_eq!(edits(&id)["albums"], json!([{ "id": w.album, "name": "Lake, with family", "shared": true }]));

    let recipe = json!({ "crop": { "x": 0.0, "y": 0.0, "w": 0.5, "h": 1.0 } });
    let saves = |of: &str, albums: Value| {
        let said = ann.photos(&json!({ "do": "copy", "id": of, "recipe": recipe, "albums": albums })).unwrap();
        assert!(said["unfiled"].is_null(), "{said}");
        said["id"].as_str().unwrap().to_string()
    };
    // in the library alone: nobody hears of it
    let before = entries(&ravi, &w.album);
    let quiet = saves(&id, json!([]));
    assert_eq!(entries(&ravi, &w.album), before);

    // in the album: beside the original, as it was drawn
    let copy = saves(&id, json!([w.album]));
    let there = entries(&ravi, &w.album);
    let new: Vec<&String> = there.iter().filter(|e| !before.contains(e)).collect();
    assert_eq!((there.len(), new.len()), (before.len() + 1, 1), "nothing is replaced");
    let (_, got) = ravi.shared_original(&w.album, new[0]).unwrap();
    assert_eq!(image::load_from_memory(&got).unwrap().to_rgb8().dimensions(), (320, 480));
    assert!(!red(&got), "what the crop took away is there");
    assert!(red(&ravi.shared_original(&w.album, &id).unwrap().1), "the original is as it was");
    assert_eq!(edits(&copy)["albums"][0]["id"], json!(w.album), "a copy's picture there counts as the copy");

    // one that is not theirs to write to: the copy is in the library, and why
    // it is not in the album is said
    let said = ann.photos(&json!({ "do": "copy", "id": id, "recipe": recipe, "albums": ["cd".repeat(64)] })).unwrap();
    assert!(said["id"].is_string() && said["unfiled"].is_string(), "{said}");

    // the quiet one's original goes for good; the copy is a file of its own
    // then, and still goes into no family library by itself
    for i in [&copy, said["id"].as_str().unwrap()] { ann.photos(&json!({ "do": "trash", "id": i })).unwrap(); }
    ann.photos(&json!({ "do": "trash", "id": id })).unwrap();
    ann.photos(&json!({ "do": "emptyTrash" })).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !edits(&quiet)["of"].is_null() {
        assert!(std::time::Instant::now() < until, "it is still a copy of what is gone");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let family = ann.photos(&json!({ "do": "sharedFamily", "org": w.family })).unwrap()["album"].as_str().unwrap().to_string();
    assert_eq!(ann.photos(&json!({ "do": "sharedGivingWould", "album": family, "since": 1_700_000_400 })).unwrap(), json!({ "count": 0, "edited": 1 }));
    // (and the member still has the picture of the copy that is gone)
    assert_eq!(ravi.shared_original(&w.album, new[0]).unwrap().1, got);
}

// another device of the same person that has not heard of a drawn picture
// changes the album: it names what members may open without it
#[test]
fn edited_photos_a_device_that_was_behind_left_out_open_again_by_themselves() {
    use crate::photos_copies::open_again;
    use commonty_photos_store::album;
    let (w, ann, ravi) = Family::new();
    let ns = parse(&w.album).unwrap();
    let (id, plain) = (adds(&ann, 70), adds(&ann, 71));
    ann.photos(&json!({ "do": "edit", "id": id, "recipe": { "crop": { "x": 0.0, "y": 0.0, "w": 0.5, "h": 1.0 } } })).unwrap();
    let said = ann.photos(&json!({ "do": "sharedAdd", "album": w.album, "ids": [id] })).unwrap();
    let entry = said["copies"][0]["id"].as_str().unwrap().to_string();
    ann.sync_now().unwrap().unwrap();
    entries(&ravi, &w.album);
    ravi.shared_original(&w.album, &entry).unwrap();

    let library = |i: &[u8; 32]| crate::photos::library_of(&ann).unwrap().read().library().get(i).filter(|i| !i.hidden).cloned();
    let item = library(&key(&plain)).unwrap();
    for f in album::files(&item) {
        let mut sent = std::collections::HashSet::new();
        while let Some(up) = ann.with_client(|c| c.own_keys(&f, &mut sent).map_err(|e| e.to_string())).unwrap() { crate::photos::send(&ann, up).unwrap(); }
    }
    let adds_it = || crate::photos_albums::in_space(&ann, &ns, |s, of| album::add(s, &library, &[&item], &|_| None, of)).unwrap();
    let takes_it = || crate::photos_albums::in_space(&ann, &ns, |s, of| album::remove(s, &library, &[item.id], of)).unwrap();
    // asked of the users service, as a box asks: a box remembers for ten seconds
    let (e, _) = ravi.shared_entry(&ns, &key(&entry)).unwrap();
    let named = |files: [String; 3]| {
        let bundles: Vec<_> = files.iter().flat_map(|n| ann.with_client_mut(|c| c.shared_file(n).map_err(|e| e.to_string())).unwrap().chunks).map(|c| c.stripe.bundle).collect();
        bundles.iter().filter(|b| ann.users().unwrap().content_granted(&ns, &e.storage, b).unwrap()).count() == bundles.len()
    };
    let drawn = || named(album::files(&commonty_photos_store::drawn::all(&crate::photos::Store(&ann), &w.album).unwrap()[0].item));
    let mine = || {
        let mut all = Vec::new();
        crate::photos_albums::in_space(&ann, &ns, |s, _| { all = album::entries(s); Ok(()) }).unwrap();
        all
    };
    assert!(drawn() && !open_again(&ann, &ns, &mine()).unwrap(), "nothing is missing, and nothing done");

    for (what, change) in [("added", &adds_it as &dyn Fn()), ("taken out", &takes_it)] {
        change();
        assert!(!drawn(), "{what}: the device that is behind names no drawn picture");
        // a member's device can do nothing about it, and does nothing
        entries(&ravi, &w.album);
        assert!(!drawn());
        // the device that knows of it opens the album, and no more
        entries(&ann, &w.album);
        let start = std::time::Instant::now();
        while !drawn() {
            assert!(start.elapsed() < std::time::Duration::from_secs(20), "{what}: members still cannot open it");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(!open_again(&ann, &ns, &mine()).unwrap(), "{what}: once is enough");
        let original = library(&key(&id)).unwrap();
        assert!(!named(album::files(&original)), "{what}: and nothing of the original is named");
    }
    let start = std::time::Instant::now();
    while let Err(e) = ravi.shared_original(&w.album, &entry) {
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "{e}");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    // hidden since: it is not opened to anybody again
    ann.photos(&json!({ "do": "hide", "id": id, "on": true })).unwrap();
    adds_it();
    assert!(!open_again(&ann, &ns, &mine()).unwrap() && !drawn());

    // an album of 5,000: what is asked about is found from what was read
    let one = mine().into_iter().find(|e| e.id == key(&w.photo)).unwrap();
    let many: Vec<_> = (0..5000u32).map(|n| { let mut e = one.clone(); e.id[..4].copy_from_slice(&n.to_be_bytes()); e }).chain(mine()).collect();
    ann.photos_open_hidden(&Some(zeroize::Zeroizing::new(commonty_app_device::testing::PIN.into()))).unwrap();
    ann.photos(&json!({ "do": "hide", "id": id, "on": false })).unwrap();
    let start = std::time::Instant::now();
    assert!(open_again(&ann, &ns, &many).unwrap() && drawn());
    eprintln!("5,000 photos looked at and the album opened again in {:?}", start.elapsed());
}
