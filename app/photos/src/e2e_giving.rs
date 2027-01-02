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

// A copy for the library alone: the app ended before it was marked, nobody
// asked about a family library, and its original is deleted for good. And asking
// what would go in decides nothing about a photo that is no copy
#[test]
fn a_copy_that_was_never_marked_goes_into_no_family_library_and_asking_marks_nothing() {
    use crate::photos::{library_of, Store};
    use commonty_photos_store::{copies, giving};
    let (w, ann, _ravi) = Family::new();
    let key = |id: &str| commonty_photos_core::fingerprint::parse(id).unwrap();
    let album = ann.photos(&json!({ "do": "sharedFamily", "org": w.family })).unwrap()["album"].as_str().unwrap().to_string();
    let would = || ann.photos(&json!({ "do": "sharedGivingWould", "album": album, "since": 1_740_000_000 })).unwrap();
    let marked = || giving::given(&Store(&ann), giving::COPIES).unwrap();
    let id = ann.photos_add(vec![("a.jpg".into(), jpeg(70), 1_750_000_000)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    let turned = json!({ "turns": 1 });

    ann.photos(&json!({ "do": "edit", "id": id, "recipe": turned })).unwrap();
    assert_eq!(would(), json!({ "count": 0, "edited": 1 }));
    ann.photos(&json!({ "do": "edit", "id": id, "recipe": null, "over": turned })).unwrap();
    assert_eq!((would(), marked().len()), (json!({ "count": 1, "edited": 0 }), 0), "its edit taken back, it is a photo as any");

    let (p, b) = (library_of(&ann).unwrap(), Store(&ann));
    let pictures = p.read().copied(&b, &key(&id), true).unwrap();
    let copy = p.write().copy(&b, &key(&id), &serde_json::from_value(turned).unwrap(), pictures, 5).unwrap();
    assert!(marked().is_empty());
    ann.photos(&json!({ "do": "trash", "id": id })).unwrap();
    ann.photos(&json!({ "do": "emptyTrash" })).unwrap();
    let start = Instant::now();
    while !ann.photos(&json!({ "do": "edits", "id": hex::encode(copy) })).unwrap()["of"].is_null() {
        copies::write_out_all(&p, &b, &commonty_photos_pieces::Bare, 9);
        assert!(start.elapsed() < Duration::from_secs(30), "not written out");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(would()["count"], 0, "it was a copy, for the library alone");
    assert!(marked().contains(&giving::marked(&copy)));
}

// what two devices mark or choose before either hears of the other: both read
// all of it once they have synced, with nothing more written by a person
#[test]
fn what_two_devices_mark_and_choose_at_once_is_read_as_both() {
    use crate::photos::Store;
    use commonty_photos_store::{giving, looked};
    let (w, ann, _ravi) = Family::new();
    let tablet = w.tablet();
    for d in [&ann, &tablet] { d.sync_now().unwrap().unwrap(); }
    let first = |id: &[u8; 32]| giving::marked(id).as_bytes()[0];
    let one = [1u8; 32];
    let two = (2..=255u8).map(|n| [n; 32]).find(|x| first(x) == first(&one)).unwrap();
    let seen = |m: &str| std::collections::BTreeSet::from([m.to_string()]);
    for (d, id, on, at, mark) in [(&ann, one, true, 1, "aaaaaaaaaaaa"), (&tablet, two, false, 2, "bbbbbbbbbbbb")] {
        let b = Store(d);
        giving::gave(&b, giving::COPIES, &[id]).unwrap();
        giving::choose(&b, giving::Choice { album: "x".into(), on, since: Some(5), at, ..Default::default() }).unwrap();
        looked::add(&b, "x", &seen(mark), &seen(mark)).unwrap();
    }
    for _ in 0..2 { for d in [&ann, &tablet] { d.sync_now().unwrap().unwrap(); } }
    for d in [&ann, &tablet] {
        let b = Store(d);
        assert_eq!(giving::given(&b, giving::COPIES).unwrap(), [giving::marked(&one), giving::marked(&two)].into());
        assert_eq!(giving::choices(&b).unwrap().iter().map(|c| c.on).collect::<Vec<_>>(), [false], "one choice, the later");
        assert!(!giving::choice(&b, "x").unwrap().unwrap().on);
        assert_eq!(looked::read(&b, "x").unwrap().unwrap().len(), 2);
    }
}
