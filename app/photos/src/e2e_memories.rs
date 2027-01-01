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
    assert!(memories::between(&t.other, day, day, 50).unwrap().is_empty(), "nor for one who asks by its dates");
    let away = ask(&t.other, json!({ "do": "memoriesAway" }));
    assert_eq!((away.as_array().unwrap().len(), &away[0]["name"]), (1, &json!("20 June 2024")));
    assert_eq!(ask(&t.other, json!({ "do": "memoryBack", "key": away[0]["key"] })), json!([]));
    assert_eq!(titles(&t.other).len(), 2);
    for bad in [json!({ "do": "memoryAway" }), json!({ "do": "memoryAway", "place": {} }), json!({ "do": "memories", "day": "today" })] { assert!(t.laptop.photos(&bad).is_err(), "{bad}"); }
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
