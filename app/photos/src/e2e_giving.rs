//! Photos that go into the family library by themselves (photos.md), on the
//! test family.
use crate::e2e_family::{jpeg, Family};
use crate::photos_giving::round;
use crate::prelude::*;
use commonty_app_device::device::Device;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[test]
fn only_what_a_person_chose_goes_into_the_family_library_and_what_comes_out_stays_out() {
    let (w, ann, ravi) = Family::new();
    let album = ann.photos(&json!({ "do": "sharedFamily", "org": w.family })).unwrap()["album"].as_str().unwrap().to_string();
    let does = |d: &Device, v: Value| { let mut a = v; a["album"] = json!(album); d.photos(&a).unwrap() };
    let adds = |d: &Device, n: u8, taken: i64| d.photos_add(vec![(format!("{n}.jpg"), jpeg(n), taken)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    // what is in the library now, oldest first
    let there = |d: &Device| -> Vec<String> {
        let v = d.photos(&json!({ "do": "sharedFamilySync", "org": w.family })).unwrap();
        v["entries"].as_array().unwrap().iter().rev().map(|e| e["id"].as_str().unwrap().into()).collect()
    };
    // a round may be under way behind: what it is to come to is waited for
    let comes_to = |d: &Device, what: &[&String]| {
        let start = Instant::now();
        loop {
            round(d);
            let now = there(d);
            if now.iter().eq(what.iter().copied()) { return; }
            assert!(start.elapsed() < Duration::from_secs(40), "{now:?} and not {what:?}");
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    for d in [&ann, &ravi] { d.sync_now().unwrap().unwrap(); }

    let (old, new, secret) = (adds(&ann, 21, 1_700_000_000), adds(&ann, 22, 1_750_000_000), adds(&ann, 23, 1_750_000_100));
    ann.photos(&json!({ "do": "hide", "id": secret, "on": true })).unwrap();
    let ravis = adds(&ravi, 31, 1_750_000_200);

    // nobody chose: nothing goes
    for d in [&ann, &ravi] { round(d); }
    assert!(there(&ann).is_empty());
    assert_eq!(does(&ann, json!({ "do": "sharedGiving" }))["on"], false);
    // neither all nor none of it is a choice
    for bad in [json!({ "on": true }), json!({ "on": true, "albums": ["gone"] })] {
        let mut a = bad; a["do"] = json!("sharedGivingSet"); a["album"] = json!(album);
        assert!(ann.photos(&a).is_err());
    }

    // ann's, from a date: not the older, not the hidden, and none of ravi's
    assert_eq!(does(&ann, json!({ "do": "sharedGivingWould", "since": 1_740_000_000 })), json!({ "count": 1, "edited": 0 }));
    does(&ann, json!({ "do": "sharedGivingSet", "on": true, "since": 1_740_000_000 }));
    comes_to(&ann, &[&new]);
    round(&ravi);
    assert_eq!(there(&ravi), std::slice::from_ref(&new));
    assert!(ravi.photos(&json!({ "do": "sharedGiving", "album": album })).unwrap()["on"] == false, "one's choice is not another's");

    // a later photo goes too; taken out, it stays out
    let later = adds(&ann, 24, 1_750_000_300);
    comes_to(&ann, &[&new, &later]);
    does(&ann, json!({ "do": "sharedRemove", "ids": [new] }));
    round(&ann);
    comes_to(&ann, &[&later]);

    // hidden after it went in, it goes out, and shown again it stays out
    ann.photos(&json!({ "do": "hide", "id": later, "on": true })).unwrap();
    comes_to(&ann, &[]);
    ann.photos_open_hidden(&Some(zeroize::Zeroizing::new(commonty_app_device::testing::PIN.into()))).unwrap();
    ann.photos(&json!({ "do": "hide", "id": later, "on": false })).unwrap();
    round(&ann);
    assert!(there(&ann).is_empty());

    // from an album instead: what is in it, the old one too
    let mine = "ab".repeat(16);
    ann.photos(&json!({ "do": "albumNew", "album": mine, "name": "Kids" })).unwrap();
    ann.photos(&json!({ "do": "albumAdd", "album": mine, "ids": [old] })).unwrap();
    does(&ann, json!({ "do": "sharedGivingSet", "on": true, "albums": [mine] }));
    comes_to(&ann, &[&old]);

    // off: nothing more goes, and what is there stays
    does(&ann, json!({ "do": "sharedGivingSet", "on": false }));
    let last = adds(&ann, 25, 1_750_000_400);
    ann.photos(&json!({ "do": "albumAdd", "album": mine, "ids": [last] })).unwrap();
    round(&ann);
    assert_eq!(there(&ann), [old]);
    assert_ne!(ravis, last);
}

// However a photo is hidden, one or twenty, here or elsewhere, by the person or
// a program: the family library lets go of it by itself, and nothing this
// device keeps of that library names it
#[test]
fn a_photo_hidden_in_any_way_leaves_the_family_library() {
    use crate::photos_after::tests::{ids, nowhere, HIDES};
    let (w, ann, _ravi) = Family::new();
    let album = ann.photos(&json!({ "do": "sharedFamily", "org": w.family })).unwrap()["album"].as_str().unwrap().to_string();
    let there = || -> Vec<Value> {
        let v = ann.photos(&json!({ "do": "sharedFamilySync", "org": w.family })).unwrap();
        v["entries"].as_array().unwrap().iter().map(|e| e["id"].clone()).collect()
    };
    ann.sync_now().unwrap().unwrap();
    for (n, (way, hide)) in HIDES.iter().enumerate() {
        let of: Vec<Value> = (0..3).map(|i| {
            let n = (n * 3 + i) as u8;
            ann.photos_add(vec![(format!("{n}.jpg"), jpeg(40 + n), 1_750_000_000 + i64::from(n))]).unwrap()[0]["id"].clone()
        }).collect();
        ann.photos(&json!({ "do": "sharedAdd", "album": album, "ids": of })).unwrap();
        assert!(of.iter().all(|i| there().contains(i)), "{way}");
        hide(&ann, &of[..2]);
        let start = Instant::now();
        while there().iter().any(|i| of[..2].contains(i)) {
            assert!(start.elapsed() < Duration::from_secs(30), "hidden by {way}, and in the family library");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(there().contains(&of[2]), "{way}: the others stay");
        nowhere(&ann, &ids(&of[..2]), way);
    }
}
