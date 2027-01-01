//! An album as a stranger gets it through a link, with the door's own program
//! and two boxes (commonty_app_device::testing::links).
use crate::prelude::*;
use commonty_app_core::lock::Why;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::testing::PIN;
use commonty_app_org::prelude::*;
use commonty_app_device::testing::links::*;
use commonty_photos_core::exif;
use serde_json::{json, Value};

/// Where a photo's original is kept.
fn with_name(d: &Device, id: &str) -> String {
    let p = crate::photos::library_of(d).unwrap();
    let id = commonty_photos_core::fingerprint::parse(id).unwrap();
    let content = p.read().get(&id, false).unwrap().content.clone();
    format!("photos/o/{content}")
}

fn jpeg(shade: u8, place: bool) -> Vec<u8> {
    let img = image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([x as u8, y as u8, shade]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    if place {
        let tiff = tiff();
        let len = (tiff.len() as u16 + 8).to_be_bytes();
        out.splice(2..2, [&[0xff, 0xe1][..], &len, b"Exif\0\0", &tiff].concat());
    }
    out
}

// taken in 2026 at 46.5 N 9.25 E
fn tiff() -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    let entry = |b: &mut Vec<u8>, (tag, kind, count, value): (u16, u16, u32, u32)| {
        b.extend([&tag.to_le_bytes()[..], &kind.to_le_bytes(), &count.to_le_bytes(), &value.to_le_bytes()].concat());
    };
    b.extend(2u16.to_le_bytes());
    [(0x0132, 2, 20, 100), (0x8825, 4, 1, 130)].into_iter().for_each(|e| entry(&mut b, e));
    b.resize(100, 0);
    b.extend(b"2026:07:12 10:00:00\0");
    b.resize(130, 0);
    b.extend(4u16.to_le_bytes());
    let word = |w: &[u8; 4]| u32::from_le_bytes(*w);
    [(1, 2, 2, word(b"N\0\0\0")), (2, 5, 3, 200), (3, 2, 2, word(b"E\0\0\0")), (4, 5, 3, 224)].into_iter().for_each(|e| entry(&mut b, e));
    b.resize(200, 0);
    [46u32, 1, 30, 1, 0, 1, 9, 1, 15, 1, 0, 1].into_iter().for_each(|n| b.extend(n.to_le_bytes()));
    b
}

// A film of one chunk, as a camera writes it: the place in its index, and a
// track of places beside the pictures.
fn film() -> Vec<u8> {
    let boxed = |kind: &[u8; 4], body: &[u8]| [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat();
    let words = |n: &[u32]| n.iter().flat_map(|n| n.to_be_bytes()).collect::<Vec<u8>>();
    let place = b"+46.5000+009.2500/";
    let trak = |id: u32, kind: &[u8; 4], codec: &[u8; 4], at: u32, len: u32| {
        let stsd = boxed(b"stsd", &[&words(&[0, 1, 64])[..], codec, &[0; 56]].concat());
        let lies = [stsd, boxed(b"stsc", &words(&[0, 1, 1, 1, 1])), boxed(b"stsz", &words(&[0, 0, 1, len])), boxed(b"stco", &words(&[0, 1, at]))].concat();
        let hdlr = boxed(b"hdlr", &[&[0; 8][..], kind, &[0; 12]].concat());
        boxed(b"trak", &[boxed(b"tkhd", &words(&[0, 0, 0, id])), boxed(b"mdia", &[hdlr, boxed(b"minf", &boxed(b"stbl", &lies))].concat())].concat())
    };
    let head = |at: u32| {
        let udta = boxed(b"udta", &boxed(b"\xa9xyz", &[b"\0\x12\x15\xc7", &place[..]].concat()));
        let n = place.len() as u32;
        [boxed(b"ftyp", b"isom\0\0\0\0isom"), boxed(b"moov", &[trak(1, b"vide", b"avc1", at + n, 5 << 20), trak(2, b"meta", b"gpmd", at, n), udta].concat())].concat()
    };
    let at = head(0).len() as u32 + 8;
    [head(at), boxed(b"mdat", &[&place[..], &vec![7; 5 << 20]].concat())].concat()
}

#[test]
fn an_album_opens_for_a_stranger_as_its_owner_sees_it_and_never_says_where() {
    crate::register();
    let w = world();
    let d = &w.ann;
    let photos = |v: Value| d.photos(&v).unwrap();
    let (plain, film) = (jpeg(60, true), film());
    assert!(exif::read(&plain).lat.is_some());
    let added = d.photos_add(vec![
        ("beach.jpg".into(), plain.clone(), 1_700_000_000),
        ("beach.jpg".into(), jpeg(90, true), 1_700_000_100),
        ("house.jpg".into(), jpeg(120, true), 1_700_000_200),
        ("secret.jpg".into(), jpeg(200, true), 1_700_000_300),
        ("deleted.jpg".into(), jpeg(220, true), 1_700_000_400),
        ("beside.jpg".into(), jpeg(240, true), 1_700_000_500),
        ("dive.mp4".into(), film.clone(), 1_700_000_600),
    ]).unwrap();
    let id = |n: usize| added[n]["id"].as_str().unwrap_or_else(|| panic!("{added}")).to_string();
    // a blur over the house's number
    let blur = json!({ "markup": [{ "kind": "blur", "rect": { "x": 0.2, "y": 0.2, "w": 0.5, "h": 0.5 }, "size": 0.1 }] });
    photos(json!({ "do": "edit", "id": id(2), "recipe": blur.clone() }));
    let album = "a".repeat(32);
    photos(json!({ "do": "albumNew", "album": album, "name": "Lake" }));
    photos(json!({ "do": "albumAdd", "album": album, "ids": [id(0), id(1), id(2), id(3), id(4), id(6)] }));
    photos(json!({ "do": "hide", "id": id(3) }));
    photos(json!({ "do": "trash", "id": id(4) }));
    sync(d);

    let link_id = ask(d, json!({ "do": "make", "app": "photos", "from": [format!("album/{album}")] }))["made"].as_str().unwrap().to_string();
    let address = ready(d, &link_id)["address"].as_str().unwrap().to_string();
    let (list, got) = opened(w.site, &address, None).unwrap();
    assert_eq!((list.kind.as_str(), list.title.as_str()), ("photos", "Lake"));
    let mut names: Vec<&str> = list.items.iter().map(|i| i.name.as_str()).collect();
    names.sort_unstable();
    // not the hidden one, the deleted one, nor the one beside the album
    assert_eq!(names, ["beach (2).jpg", "beach.jpg", "dive.mp4", "house-edited.jpg"]);
    // whole, with its date, and not where
    // (both are of the same second: either may be the first)
    let beach = [&got["beach.jpg"], &got["beach (2).jpg"]].into_iter().find(|b| b.len() == plain.len()).unwrap();
    let said = exif::read(beach);
    assert!((said.lat, said.lon) == (None, None) && said.taken.is_some());
    assert!(got.contains_key("beach.jpg#tile") && got.contains_key("beach.jpg#screen"));
    // the video too, and else as it was
    let dive = &got["dive.mp4"];
    assert!(dive.len() == film.len() && dive.ends_with(&film[film.len() - (5 << 20)..]));
    assert!(film.windows(8).filter(|w| w == b"+46.5000").count() == 2 && !dive.windows(8).any(|w| w == b"+46.5000"));
    // the blur is in every picture of it: across it, no line of the photo is left
    for what in ["house-edited.jpg", "house-edited.jpg#tile", "house-edited.jpg#screen"] {
        let img = image::load_from_memory(&got[what]).unwrap().to_rgb8();
        let at = |x: f32| img.get_pixel((img.width() as f32 * x) as u32, (img.height() as f32 * 0.45) as u32).0[0] as i32;
        let (inside, outside) = ((at(0.44) - at(0.45)).abs(), (at(0.90) - at(0.95)).abs());
        assert!(inside <= 4 && outside > 8, "{what}: {inside} {outside}");
    }

    // another device that never showed Photos knows as well what is in it, and
    // sends no emptier album over this one
    sync(d);
    sync(&w.phone);
    let there = link(&w.phone, &link_id).unwrap();
    assert_eq!((there["state"].as_str(), there["files"].as_u64()), (Some("ready"), Some(4)));

    // the edit is undone and a photo leaves the album: the same link shows it so
    assert_eq!(photos(json!({ "do": "edit", "id": id(2), "recipe": null, "over": blur }))["ok"], true);
    photos(json!({ "do": "albumRemove", "album": album, "ids": [id(0)] }));
    let names = || opened(w.site, &address, None).map(|(l, _)| l.items.into_iter().map(|i| i.name).collect::<Vec<_>>()).unwrap();
    until("the link follows the album", || {
        d.links_now();
        let n = names();
        (n.contains(&"house.jpg".to_string()) && n.contains(&"beach.jpg".to_string()) && n.len() == 3).then_some(())
    });

    // some photos of the library, and one alone
    let two = ask(d, json!({ "do": "make", "app": "photos", "from": [format!("photo/{}", id(0)), format!("photo/{}", id(5))] }))["made"].as_str().unwrap().to_string();
    assert_eq!((ready(d, &two)["title"].as_str(), ready(d, &two)["files"].as_u64()), (Some("2 photos"), Some(2)));
    // others add to an album alone; the switch is not there for photos
    let of_photos = link(d, &two).unwrap();
    assert_eq!((&of_photos["takes"], &link(d, &link_id).unwrap()["takes"]), (&json!(false), &json!(true)));
    assert!(d.links(&serde_json::from_value(json!({ "do": "set", "id": two, "until": 0, "password": null, "adds": true })).unwrap()).is_err());
    let hidden = d.links(&serde_json::from_value(json!({ "do": "make", "app": "photos", "from": [format!("photo/{}", id(3))] })).unwrap());
    assert!(hidden.is_err(), "a hidden photo is in no link");
    d.lock(Why::Asked);
    w.rt.shutdown_background();
}

// An album of a family's: whoever manages it gives the link, and only while
// they do. Someone else's photo in it says no more of where they were than
// one's own, and one's own is shown as in one's library.
#[test]
fn a_shared_album_is_opened_by_who_manages_it_and_says_of_nobody_where_they_were() {
    crate::register();
    let w = world_with(Some("ravi"));
    let (ann, ravi) = (&w.ann, w.other.as_ref().unwrap());
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let id = |v: &Value, n: usize| v[n]["id"].as_str().unwrap_or_else(|| panic!("{v}")).to_string();
    let family = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    let album = ann.photos(&json!({ "do": "sharedNew", "org": family, "name": "Lake" })).unwrap()["album"].as_str().unwrap().to_string();
    org(json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN }));
    // he says yes to it, and her app takes him in
    commonty_app_org::testing::agree(ravi, family.as_str());
    let _ = ann.shared_maintenance(); // no box here: only the rest of it fails
    let people = org(json!({ "do": "read", "id": family }));
    let him = people["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap()["key"].as_str().unwrap().to_string();
    let sync_album = |d: &Device| d.photos(&json!({ "do": "sharedSync", "album": album }));
    let _ = sync_album(ravi); // his first look: from it on he can be given the keys

    let mine = ann.photos_add(vec![
        ("house.jpg".into(), jpeg(120, true), 1_700_000_200),
        ("secret.jpg".into(), jpeg(200, true), 1_700_000_300),
    ]).unwrap();
    let blur = json!({ "markup": [{ "kind": "blur", "rect": { "x": 0.2, "y": 0.2, "w": 0.5, "h": 0.5 }, "size": 0.1 }] });
    ann.photos(&json!({ "do": "edit", "id": id(&mine, 0), "recipe": blur })).unwrap();
    ann.photos(&json!({ "do": "sharedAdd", "album": album, "ids": [id(&mine, 0), id(&mine, 1)], "whole": true })).unwrap();
    ann.photos(&json!({ "do": "hide", "id": id(&mine, 1) })).unwrap();
    until("ravi reads the album", || sync_album(ravi).ok());
    let (his, film) = (jpeg(60, true), film());
    let added = ravi.photos_add(vec![("me at home.jpg".into(), his.clone(), 1_700_000_000), ("beside.jpg".into(), jpeg(240, true), 1_700_000_100), ("dive.mp4".into(), film.clone(), 1_700_000_600)]).unwrap();
    // (this film is none that a picture can be made of: one stands in)
    put(ravi, &format!("photos/s/{}", id(&added, 2)), &jpeg(30, false));
    sync(ravi);
    ravi.photos(&json!({ "do": "sharedAdd", "album": album, "ids": [id(&added, 0), id(&added, 2)] })).unwrap();
    sync_album(ann).unwrap();
    sync(ann);

    // he may add to it, and not show it to strangers
    let make = |d: &Device| d.links(&serde_json::from_value(json!({ "do": "make", "app": "photos", "from": [format!("shared/{album}")] })).unwrap());
    assert!(make(ravi).is_err());
    let link_id = make(ann).unwrap()["made"].as_str().unwrap().to_string();
    let address = ready(ann, &link_id)["address"].as_str().unwrap().to_string();
    let (list, got) = opened(w.site, &address, None).unwrap();
    assert_eq!((list.kind.as_str(), list.title.as_str()), ("photos", "Lake"));
    let names: Vec<&str> = list.items.iter().map(|i| i.name.as_str()).collect();
    assert!(names.len() == 3 && names.contains(&"house-edited.jpg"), "{names:?}");
    // his are called by when they were taken, which is all there is
    let of_his = |end: &str| names.iter().find(|n| n.starts_with("20") && n.ends_with(end)).unwrap_or_else(|| panic!("{names:?}")).to_string();
    let (photo, dive) = (of_his(".jpg"), of_his(".mp4"));
    let told = serde_json::to_string(&list.items.iter().map(|i| (&i.name, &i.about)).collect::<Vec<_>>()).unwrap();
    assert!(!["home", "ravi", him.as_str(), "secret"].iter().any(|s| told.contains(s)), "{told}");
    assert!(got[&photo].len() == his.len());
    for part in [photo.clone(), format!("{photo}#tile"), format!("{photo}#screen")] {
        assert!(exif::read(&got[&part]).lat.is_none() && image::load_from_memory(&got[&part]).is_ok(), "{part}");
    }
    let dive = &got[&dive];
    assert!(dive.len() == film.len() && dive.ends_with(&film[film.len() - (5 << 20)..]) && !dive.windows(8).any(|w| w == b"+46.5000"));
    // hers has her blur, though the album holds it whole
    let img = image::load_from_memory(&got["house-edited.jpg"]).unwrap().to_rgb8();
    let at = |x: f32| img.get_pixel((img.width() as f32 * x) as u32, (img.height() as f32 * 0.45) as u32).0[0] as i32;
    assert!((at(0.44) - at(0.45)).abs() <= 4 && (at(0.90) - at(0.95)).abs() > 8);

    // he adds a photo and a film that nobody can read, and one that all can, and
    // takes one of his out: it leaves the link, with nobody opening Photos
    let more = ravi.photos_add(vec![("torn.jpg".into(), jpeg(20, false), 1_700_000_700), ("torn.mp4".into(), [&film[..], b"torn"].concat(), 1_700_000_800), ("late.jpg".into(), jpeg(10, false), 1_700_000_900)]).unwrap();
    put(ravi, &format!("photos/s/{}", id(&more, 1)), &jpeg(30, false));
    for n in [0, 1] {
        let name = with_name(ravi, &id(&more, n));
        put(ravi, &name, b"torn");
    }
    sync(ravi);
    ravi.photos(&json!({ "do": "sharedAdd", "album": album, "ids": [id(&more, 0), id(&more, 1), id(&more, 2)] })).unwrap();
    ravi.photos(&json!({ "do": "sharedRemove", "album": album, "ids": [id(&added, 0)] })).unwrap();
    until("what is taken out of the album leaves the link", || {
        ann.links_now();
        let list = opened(w.site, &address, None).ok()?.0;
        (list.items.len() == 3 && list.items.iter().all(|i| i.name != photo) && list.coming == 2).then_some(())
    });
    let said = until("the two are named", || link(ann, &link_id).filter(|l| l["failed"].is_string()));
    let said = said["failed"].as_str().unwrap().to_string();
    assert!(said.starts_with("“2023-11-1") && said.contains(" and 1 more could not be read"), "{said}");
    ravi.photos(&json!({ "do": "sharedRemove", "album": album, "ids": [id(&more, 0), id(&more, 1)] })).unwrap();
    assert!(ready(ann, &link_id)["failed"].is_null());

    // he manages it for a while, and makes a link of his own
    org(json!({ "do": "setRole", "id": family, "person": him, "role": "admin", "pin": PIN }));
    until("he manages it", || sync_album(ravi).ok().filter(|v| v["canManage"] == true));
    let theirs = make(ravi).unwrap()["made"].as_str().unwrap().to_string();
    let address = ready(ravi, &theirs)["address"].as_str().unwrap().to_string();
    assert!(!opened(w.site, &address, None).unwrap().0.items.is_empty());
    org(json!({ "do": "remove", "id": family, "person": him, "pin": PIN }));
    until("a link of someone who is no longer in it shows nothing", || {
        ravi.links_now();
        opened(w.site, &address, None).map_or(Some(()), |(l, _)| l.items.is_empty().then_some(()))
    });
    ann.lock(Why::Asked);
    ravi.lock(Why::Asked);
    w.rt.shutdown_background();
}

// What others add to an album by its link is nowhere until the person says so:
// not in the library, not in the album, not behind the link.
#[test]
fn what_others_add_to_an_album_waits_for_its_owner() {
    crate::register();
    let w = world();
    let d = &w.ann;
    let photos = |v: Value| d.photos(&v).unwrap();
    let mine = d.photos_add(vec![("mine.jpg".into(), jpeg(60, false), 1_700_000_000)]).unwrap();
    let album = "b".repeat(32);
    let from = format!("album/{album}");
    photos(json!({ "do": "albumNew", "album": album, "name": "Lake" }));
    photos(json!({ "do": "albumAdd", "album": album, "ids": [mine[0]["id"]] }));
    // a folder of this name was there: what is in it came through no link
    put(d, "Added by link/Lake/old.jpg", &jpeg(1, false));
    sync(d);
    let id = ask(d, json!({ "do": "make", "app": "photos", "from": [from] }))["made"].as_str().unwrap().to_string();
    let address = ready(d, &id)["address"].as_str().unwrap().to_string();
    assert_eq!(add_to(&w, &address, "a.jpg", b"x"), 0, "nobody said that others may add");
    ask(d, json!({ "do": "set", "id": id, "until": 0, "password": null, "adds": true }));
    let look = || { sync(d); d.links_now(); };
    until("the page may add", || { look(); opened(w.site, &address, None).unwrap().0.adds });

    let (good, bad) = (jpeg(90, true), jpeg(200, false));
    for (name, bytes) in [("good.jpg", &good[..]), ("bad.jpg", &bad), ("song.mp3", b"no photo"), ("torn.jpg", b"torn")] {
        assert_eq!(add_to(&w, &address, name, bytes), 200);
    }
    let waits = || photos(json!({ "do": "guests", "from": from }));
    until("they came", || { look(); (waits()["count"] == 3).then_some(()) });
    assert_eq!(photos(json!({ "do": "guests" }))[&from], 3);
    let of_album = || photos(json!({ "do": "album", "album": album }))["entries"].as_array().unwrap().len();
    let library = || crate::photos::library_of(d).unwrap().read().library().items.len();
    let linked = || opened(w.site, &address, None).unwrap().0.items.len();
    assert_eq!((of_album(), library(), linked()), (1, 1, 1), "nobody was asked yet");

    let file = |name: &str| waits()["files"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap()["file"].clone();
    let picture = photos(json!({ "do": "guestPicture", "from": from, "files": [file("good.jpg")] }));
    assert!(picture["picture"].as_str().unwrap().starts_with("data:image/jpeg;base64,"));
    // only what waits for this album can be named
    for (from, name) in [(from.as_str(), "Added by link/Lake/old.jpg"), ("album/other", file("bad.jpg").as_str().unwrap())] {
        for what in ["guestPicture", "guestTake", "guestDrop"] {
            assert!(d.photos(&json!({ "do": what, "from": from, "files": [name] })).is_err(), "{what} {name}");
        }
    }
    let drop = photos(json!({ "do": "guestDrop", "from": from, "files": [file("bad.jpg")] }));
    assert_eq!((drop["done"].as_u64(), of_album(), library()), (Some(1), 1, 1));
    let took = photos(json!({ "do": "guestTake", "from": from, "files": [file("good.jpg")] }));
    assert_eq!((took["done"].as_u64(), of_album(), library()), (Some(1), 2, 2), "{took}");
    let left: Vec<Value> = waits()["files"].as_array().unwrap().iter().map(|f| f["name"].clone()).collect();
    assert_eq!(left, ["torn.jpg"]);
    assert!(d.get_file("Added by link/Lake/old.jpg").is_ok());
    // and now others see it, without the place it came with
    until("the link shows it", || { look(); (linked() == 2).then_some(()) });
    let got = opened(w.site, &address, None).unwrap().1;
    assert!(exif::read(&good).lat.is_some() && exif::read(&got["good.jpg"]).lat.is_none());

    // a folder of the same name, sent from Files: what comes through that link
    // is none of the album's
    put(d, "Lake/plan.txt", b"row");
    sync(d);
    let files = ask(d, json!({ "do": "make", "app": "files", "from": ["Lake/"] }))["made"].as_str().unwrap().to_string();
    let other = ready(d, &files)["address"].as_str().unwrap().to_string();
    ask(d, json!({ "do": "set", "id": files, "until": 0, "password": null, "adds": true }));
    until("that page may add", || { look(); opened(w.site, &other, None).unwrap().0.adds });
    assert_eq!(add_to(&w, &other, "not for the album.jpg", &bad), 200);
    until("it came", || { look(); (link(d, &files).unwrap()["added"]["count"] == 1).then_some(()) });
    assert_eq!(waits()["count"], 1);

    // ended, the link leaves what nobody answered yet
    ask(d, json!({ "do": "end", "id": id }));
    until("it ended", || { look(); link(d, &id).is_none().then_some(()) });
    std::thread::sleep(std::time::Duration::from_secs(3));
    for _ in 0..4 { look(); std::thread::sleep(std::time::Duration::from_millis(300)); }
    assert_eq!(waits()["count"], 1);
    d.lock(Why::Asked);
    w.rt.shutdown_background();
}
