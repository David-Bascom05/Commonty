//! Memories (photos_memories.rs) on made-up devices of one account: what is
//! put away, hidden or deleted is in none, on any of them.
use crate::e2e_filing::{two, Two};
use crate::prelude::*;
use crate::{photos_memories as memories, photos_switches as switches};
use commonty_app_device::device::Device;
use commonty_photos_core::exif::days_from_civil;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

// a picture of its own, sharp: blocks of colours from this seed
fn picture(seed: u32) -> Vec<u8> {
    let of = |x: u32, y: u32, c: u32| blake3::hash(&[x / 40, y / 30, c, seed].map(u32::to_le_bytes).concat()).as_bytes()[0];
    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([of(x, y, 0), of(x, y, 1), of(x, y, 2)]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}
fn ask(d: &Device, v: Value) -> Value { d.photos(&v).unwrap_or_else(|e| panic!("{v}: {e}")) }
// five photos on 20 June of each of these years
fn add(t: &Two, years: &[i64]) {
    let files = years.iter().flat_map(|y| (0..5).map(move |n| {
        let at = days_from_civil(*y, 6, 20) * 86_400 + 43_200 + n * 1200;
        (format!("{y}-{n}.jpg"), picture((*y * 10 + n) as u32), at)
    })).collect();
    t.laptop.photos_add(files).unwrap();
}
fn hear(d: &Device) { d.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {}); }
fn until(d: &Device, what: &str, so: impl Fn() -> bool) {
    let began = Instant::now();
    while !so() {
        assert!(began.elapsed() < Duration::from_secs(40), "{what}");
        hear(d);
        std::thread::sleep(Duration::from_millis(100));
    }
}
const TODAY: &str = "2026-06-20";
fn row(d: &Device) -> Vec<Value> { ask(d, json!({ "do": "memories", "day": TODAY })).as_array().unwrap().clone() }
fn titles(d: &Device) -> Vec<String> { row(d).iter().map(|m| m["title"].as_str().unwrap().to_string()).collect() }

#[test]
fn photos_a_day_put_away_is_in_no_memory_on_any_device_until_it_is_taken_back() {
    let t = two();
    add(&t, &[2022, 2024]);
    assert_eq!(titles(&t.laptop), ["2 years ago", "4 years ago"]);
    until(&t.other, "the photos never came", || titles(&t.other).len() == 2);
    // seen on one is seen on the other, and shown after the one that is not
    ask(&t.laptop, json!({ "do": "memorySeen", "key": row(&t.laptop)[0]["key"], "day": TODAY }));
    until(&t.other, "seen here only", || titles(&t.other) == ["4 years ago", "2 years ago"] && row(&t.other)[1]["seen"] == true);
    // never again
    ask(&t.laptop, json!({ "do": "memoryAway", "from": "2024-06-20", "to": "2024-06-20" }));
    until(&t.other, "it came back on the other device", || titles(&t.other) == ["4 years ago"]);
    assert_eq!(titles(&t.laptop), ["4 years ago"]);
    let day = memories::day("2024-06-20").unwrap();
    assert!(memories::between(&t.other, day, day, |_| true).unwrap().is_empty(), "nor for one who asks by its dates");
    let away = ask(&t.other, json!({ "do": "memoriesAway" }));
    assert_eq!((away.as_array().unwrap().len(), &away[0]["name"]), (1, &json!("20 June 2024")));
    assert_eq!(ask(&t.other, json!({ "do": "memoryBack", "key": away[0]["key"] })), json!([]));
    assert_eq!(titles(&t.other).len(), 2);
    for bad in [json!({ "do": "memoryAway" }), json!({ "do": "memoryAway", "place": {} }), json!({ "do": "memories", "day": "today" })] { assert!(t.laptop.photos(&bad).is_err(), "{bad}"); }
}

// a program sees the memories of what it was given, and none of what was put
// away or hidden
#[test]
fn photos_a_programs_memories_are_of_the_albums_it_was_given_alone() {
    use commonty_agent::{proto::{Grant, Request}, server::Reply};
    let t = two();
    add(&t, &[2022, 2024]);
    let ids = |v: &Value| v["ids"].as_array().unwrap().iter().map(|i| i.as_str().unwrap().to_string()).collect::<Vec<_>>();
    let (new, old) = (ids(&row(&t.laptop)[0]), ids(&row(&t.laptop)[1]));
    let album = "a".repeat(32);
    ask(&t.laptop, json!({ "do": "albumNew", "album": album, "name": "Ours" }));
    ask(&t.laptop, json!({ "do": "albumAdd", "album": album, "ids": old }));
    let all = Grant { write: false, edit: false, albums: None, people: false };
    let one = Grant { write: false, edit: false, albums: Some(vec![album]), people: false };
    let program = |g: &Grant, more: Value| {
        let mut v = more; v["do"] = json!("photos.memories");
        let r: Request = serde_json::from_value(v).unwrap();
        r.check().unwrap();
        use crate::photos_agent::PhotosAgentExt;
        t.laptop.photos_agent(r, "a program", g, None, &mut |_| panic!("nothing to ask")).map(|r| match r { Reply::Json(v) => v, _ => panic!("no bytes") })
    };
    let of_day = |g: &Grant| program(g, json!({ "day": TODAY })).unwrap()["memories"].as_array().unwrap().clone();
    let days = json!({ "from": "2020-01-01", "to": "2026-01-01" });
    assert_eq!(of_day(&all).len(), 2);
    let told = of_day(&one);
    assert!(told.len() == 1 && ids(&told[0]).iter().all(|i| old.contains(i)) && told[0]["title"] == "4 years ago", "{told:?}");
    let best = ids(&program(&one, days.clone()).unwrap());
    assert!(!best.is_empty() && best.iter().all(|i| old.contains(i)));
    assert!(ids(&program(&all, days.clone()).unwrap()).iter().any(|i| new.contains(i)));
    ask(&t.laptop, json!({ "do": "memoryAway", "from": "2024-06-20", "to": "2024-06-20" }));
    ask(&t.laptop, json!({ "do": "hide", "id": old[0] }));
    let left = ids(&program(&all, days.clone()).unwrap());
    assert!(!left.is_empty() && left.iter().all(|i| old[1..].contains(i)));
    ask(&t.laptop, json!({ "do": "switch", "key": "memories", "on": false }));
    assert!(program(&all, days).is_err() && program(&all, json!({})).is_err(), "off, there are none for a program either");
}

// Hidden and deleted in the library itself, as many at once, a program or an
// import may do it, with nothing that tidies after it: the library is asked
// each time a memory is shown
#[test]
fn photos_a_memory_never_shows_a_hidden_deleted_or_archived_photo_that_nothing_tidied() {
    let t = two();
    add(&t, &[2022, 2024]);
    let lib = crate::photos::library_of(&t.laptop).unwrap();
    memories::look(&lib, || true).unwrap();
    let ids = || row(&t.laptop).iter().map(|m| m["ids"].as_array().unwrap().iter().map(|i| i.as_str().unwrap().to_string()).collect::<Vec<_>>()).collect::<Vec<_>>();
    let [all, old] = <[Vec<String>; 2]>::try_from(ids()).unwrap();
    assert!(all.len() == 5 && old.len() == 5);
    let b = crate::photos::Store(&t.laptop);
    let key = |id: &str| commonty_photos_core::fingerprint::parse(id).unwrap();
    lib.write().change(&b, &key(&all[0]), 1, |l| l.hide(&key(&all[0]), true)).unwrap();
    lib.write().change(&b, &key(&all[1]), 1, |l| l.trash(&key(&all[1]), 1)).unwrap();
    lib.write().change(&b, &key(&old[0]), 1, |l| { l.items.get_mut(&old[0]).ok_or("gone")?.other.insert("archived".into(), json!(true)); Ok(()) }).unwrap();
    assert!(lib.read().local("memories-seen").unwrap().is_some_and(|b| String::from_utf8(b).unwrap().contains(&all[0])), "something tidied after it, so this tries nothing");
    assert_eq!(ids(), [all[2..].to_vec(), old[1..].to_vec()]);
}

#[test]
fn photos_a_photo_hidden_or_deleted_leaves_its_memory_at_once_and_off_leaves_nothing() {
    let t = two();
    add(&t, &[2024]);
    let lib = crate::photos::library_of(&t.laptop).unwrap();
    memories::look(&lib, || true).unwrap();
    let seen = |id: &str| lib.read().local("memories-seen").unwrap().is_some_and(|b| String::from_utf8(b).unwrap().contains(id));
    let ids = || row(&t.laptop).first().map_or(vec![], |m| m["ids"].as_array().unwrap().iter().map(|i| i.as_str().unwrap().to_string()).collect::<Vec<_>>());
    let all = ids();
    assert!(all.len() == 5 && all.iter().all(|i| seen(i)));
    ask(&t.laptop, json!({ "do": "hide", "id": all[0] }));
    assert!(ids() == all[1..] && !seen(&all[0]), "nothing of a hidden one is kept");
    // Hidden open, it is in none either
    t.laptop.photos_open_hidden(&commonty_app_device::testing::pin()).unwrap();
    assert!(t.laptop.hidden_open() && ids() == all[1..]);
    memories::look(&lib, || true).unwrap();
    assert!(!seen(&all[0]), "nor looked at again");
    ask(&t.laptop, json!({ "do": "trash", "id": all[1] }));
    assert_eq!(ids(), all[2..]);
    // off: no memory, no work, and nothing of what was worked out
    ask(&t.laptop, json!({ "do": "memorySeen", "key": row(&t.laptop)[0]["key"], "day": TODAY }));
    ask(&t.laptop, json!({ "do": "switch", "key": "memories", "on": false }));
    assert!(row(&t.laptop).is_empty() && !seen(&all[3]));
    memories::pass(&t.laptop, &lib, &Default::default());
    assert!(!seen(&all[3]), "it looked at them though it is off");
    // on again, all of it is made anew
    ask(&t.laptop, json!({ "do": "switch", "key": "memories", "on": true }));
    memories::pass(&t.laptop, &lib, &Default::default());
    assert!(ids() == all[2..] && seen(&all[3]) && row(&t.laptop)[0]["seen"] == false);
    // one kind off
    ask(&t.laptop, json!({ "do": "switch", "key": "onThisDay", "on": false }));
    assert!(row(&t.laptop).is_empty() && switches::on(&t.laptop, "trips"));
}

// the photo is hidden when the video is done, in the last moment before it is
// put into the library: it is made again without it
#[test]
fn photos_a_video_is_not_made_with_a_photo_hidden_or_put_away_meanwhile() {
    use crate::photos_film::{make, program, Asked};
    if !commonty_storage_ffmpeg::still::available() { eprintln!("no contained ffmpeg here: not tried"); return; }
    let t = two();
    add(&t, &[2022, 2024]);
    let lib = crate::photos::library_of(&t.laptop).unwrap();
    let (new, old) = (row(&t.laptop)[0]["ids"].clone(), row(&t.laptop)[1]["ids"].clone());
    let ids: Vec<[u8; 32]> = new.as_array().unwrap()[..3].iter().chain(&old.as_array().unwrap()[..1]).map(|i| commonty_photos_core::fingerprint::parse(i.as_str().unwrap()).unwrap()).collect();
    let asked = |ids: &[[u8; 32]]| Asked { ids: ids.to_vec(), title: "Ours: a/b".into(), music: None, size: (160, 90) };
    let long = |id: &[u8; 32]| { let l = lib.read(); let i = l.get(id, false).unwrap().clone(); (i.name, i.media, i.duration_ms) };
    let all = make(&t.laptop, asked(&ids), |_| true).unwrap();
    assert_eq!(long(&all), ("Ours  a b.mp4".into(), 1, 4 * 3200));
    let times = std::cell::Cell::new(0);
    let made = make(&t.laptop, asked(&ids), |n| {
        if n == 4 && times.replace(times.get() + 1) == 0 { ask(&t.laptop, json!({ "do": "hide", "id": new[1] })); }
        true
    }).unwrap();
    assert_eq!(long(&made).2, 3 * 3200, "it was made with the hidden one");
    ask(&t.laptop, json!({ "do": "memoryAway", "from": "2022-06-20", "to": "2022-06-20" }));
    assert_eq!(long(&make(&t.laptop, asked(&ids), |_| true).unwrap()).2, 2 * 3200, "nor of a day put away");
    assert!(program(&t.laptop, "2022-06-20", "2022-06-20", None, None, || true).is_err());
    // stopped, there is none
    let had = lib.read().library().items.len();
    assert!(make(&t.laptop, asked(&ids), |n| n < 1).is_err());
    assert_eq!(lib.read().library().items.len(), had);
}

// a face may be blurred in its edits: a video shows it so, or not at all
#[test]
fn photos_a_video_shows_a_photo_with_its_edits_or_not_at_all() {
    use crate::photos_film::{drawn, make, Asked};
    use commonty_photos_store::Blobs as _;
    let t = two();
    add(&t, &[2024]);
    let ids: Vec<String> = row(&t.laptop)[0]["ids"].as_array().unwrap().iter().map(|i| i.as_str().unwrap().into()).collect();
    let keys: Vec<[u8; 32]> = ids.iter().map(|i| commonty_photos_core::fingerprint::parse(i).unwrap()).collect();
    let grey = || {
        let s = drawn(&t.laptop, &keys[0], (160, 90)).unwrap();
        commonty_photos_render::show::frame(&s, 0.0, None, 160, 90).chunks(3).all(|p| p.iter().max().unwrap() - p.iter().min().unwrap() < 10)
    };
    assert!(!grey());
    let look = ask(&t.laptop, json!({ "do": "filters", "look": "Mono" }))["tool"].clone();
    ask(&t.laptop, json!({ "do": "edit", "id": ids[0], "recipe": { "tools": { "look": look } } }));
    assert!(grey(), "shown as it was taken");
    crate::photos::Store(&t.laptop).put(&format!("photos/marks/{}", ids[0]), b"not a record").unwrap();
    assert!(drawn(&t.laptop, &keys[0], (160, 90)).is_err(), "its original in place of its edits");
    if !commonty_storage_ffmpeg::still::available() { eprintln!("no contained ffmpeg here: no video tried"); return; }
    let made = make(&t.laptop, Asked { ids: keys[..3].to_vec(), title: String::new(), music: None, size: (160, 90) }, |_| true).unwrap();
    assert_eq!(crate::photos::library_of(&t.laptop).unwrap().read().get(&made, false).unwrap().duration_ms, 2 * 3200, "the rest is made without it");
}

// the person's date counts, and not the file's: corrected, a photo leaves the
// memory of the one and is in that of the other, on both devices
#[test]
fn photos_a_corrected_date_moves_a_photo_from_one_memory_to_another() {
    let t = two();
    add(&t, &[2022, 2024]);
    let ids = |d: &Device| row(d).iter().map(|m| m["ids"].as_array().unwrap().iter().map(|i| i.as_str().unwrap().to_string()).collect::<Vec<_>>()).collect::<Vec<_>>();
    let was = ids(&t.laptop);
    assert!(was.len() == 2 && was.iter().all(|m| m.len() == 5));
    let moved = was[1][2].clone();
    let corrected = |to: &str| ask(&t.laptop, json!({ "do": "datesSet", "ids": [moved], "change": { "date": to } }));
    corrected("20 June 2024");
    let of = |d: &Device, to: [usize; 2]| { let now = ids(d); now.len() == 2 && [now[0].len(), now[1].len()] == to };
    assert!(of(&t.laptop, [6, 4]) && ids(&t.laptop)[0].contains(&moved));
    until(&t.other, "the other device goes by the file", || of(&t.other, [6, 4]) && ids(&t.other)[0].contains(&moved));
    // no day, so on none, and found by days only where all of its year is
    corrected("about 1974");
    assert!(of(&t.laptop, [5, 4]) && !ids(&t.laptop).concat().contains(&moved));
    let n = |from, to| memories::between(&t.laptop, memories::day(from).unwrap(), memories::day(to).unwrap(), |_| true).unwrap().len();
    assert_eq!((n("1974-01-01", "1974-01-01"), n("1974-01-01", "1974-06-30"), n("1974-01-01", "1974-12-31")), (0, 0, 1));
    assert_eq!(n("2022-06-20", "2022-06-20"), 4);
}

// a collage may have photos of a day that was put away: none is in a memory,
// whatever its date
#[test]
fn photos_a_collage_is_in_no_memory() {
    let t = two();
    add(&t, &[2024]);
    let ids = || row(&t.laptop)[0]["ids"].as_array().unwrap().clone();
    let all = ids();
    let new = ask(&t.laptop, json!({ "do": "collageNew", "ids": all, "title": "Summer" }));
    ask(&t.laptop, json!({ "do": "collageSave", "id": new["id"], "was": null, "collage": new["collage"] }));
    let entry = ask(&t.laptop, json!({ "do": "collageShow", "id": new["id"] }))["entry"].clone();
    ask(&t.laptop, json!({ "do": "datesSet", "ids": [entry], "change": { "date": "20 June 2024" } }));
    assert_eq!(ask(&t.laptop, json!({ "do": "details", "id": entry }))["sure"], 1);
    assert_eq!(ids(), all);
}
