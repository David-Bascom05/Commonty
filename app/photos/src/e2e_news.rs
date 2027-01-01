//! News of a shared album (photos.md, News) end to end, on the test family.
use crate::e2e_family::{jpeg, Family};
use crate::photos_news;
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::testing::PIN;
use commonty_shared_notify::{Board, Shown, System};
use serde_json::json;
use std::sync::mpsc;
use std::time::Duration;

struct Screen(mpsc::Sender<Shown>);
impl System for Screen {
    fn show(&mut self, n: &Shown) { let _ = self.0.send(n.clone()); }
    fn take(&mut self, _: &[String]) {}
}
// what `d` shows outside the app, by title and text
fn screen(d: &Device) -> mpsc::Receiver<Shown> {
    let (tx, rx) = mpsc::channel();
    assert!(d.notes.set(Board::new(move || Some(Box::new(Screen(tx))))).is_ok());
    d.locks_with_computer.store(true, std::sync::atomic::Ordering::SeqCst);
    rx
}

#[test]
fn what_others_did_is_one_notice_unless_it_was_looked_at_or_turned_off() {
    let (w, ann, ravi) = Family::new();
    let shown = screen(&ann);
    photos_news::hold(&ann);
    photos_news::hold(&ravi);
    let now = || commonty_app_device::device::now() as i64;
    let next = || shown.recv_timeout(Duration::from_secs(10)).map(|s| (s.title, s.text));
    let none = || shown.recv_timeout(Duration::from_millis(300)).is_err();
    let does = |d: &Device, v: serde_json::Value| { let mut a = v; a["album"] = json!(w.album); d.photos(&a).unwrap() };
    let adds = |from: u8, n: u8| {
        let files = (from..from + n).map(|i| (format!("{i}.jpg"), jpeg(i), 1_700_000_000 + i64::from(i))).collect();
        let ids: Vec<String> = ravi.photos_add(files).unwrap().as_array().unwrap().as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_string()).collect();
        does(&ravi, json!({ "do": "sharedAdd", "ids": ids }));
    };
    w.sync(&ann);

    // two at once and one more: nothing yet, then one notice
    adds(20, 2);
    w.sync(&ann);
    adds(30, 1);
    w.sync(&ann);
    photos_news::round(&ann, now());
    assert!(none(), "said while more may come");
    photos_news::round(&ann, now() + 3600);
    assert_eq!(next(), Ok(("ravi added 3 photos".into(), "Lake".into())));
    // nobody hears of their own
    assert_eq!(photos_news::round(&ravi, now() + 3600), None);

    // a comment, and its words, on a screen of one's own
    does(&ravi, json!({ "do": "sharedTalkDo", "on": w.photo, "act": "say", "text": "lovely" }));
    ravi.photos_talk_send();
    w.sync(&ann);
    photos_news::round(&ann, now() + 2 * 3600 + 60);
    assert_eq!(next(), Ok(("ravi commented".into(), "Lake: lovely".into())));

    // looked at: no word of it; the same after a restart
    adds(40, 1);
    w.sync(&ann);
    does(&ann, json!({ "do": "sharedLooked" }));
    photos_news::round(&ann, now() + 5 * 3600);
    assert!(none(), "said though it was looked at");

    // turned off for this album, and kept so
    assert_eq!(does(&ann, json!({ "do": "sharedNewsSet", "on": false })), json!({ "on": false }));
    adds(50, 1);
    w.sync(&ann);
    photos_news::round(&ann, now() + 7 * 3600);
    assert!(none(), "said though it is turned off");
    drop(shown);
    drop(ann);
    let ann = w.device("ann");
    ann.unlock(Some(PIN)).unwrap();
    assert_eq!(does(&ann, json!({ "do": "sharedNews" })), json!({ "on": false }));
}

#[test]
fn what_is_new_is_new_until_it_was_looked_at_on_any_device() {
    let (w, ann, ravi) = Family::new();
    let does = |d: &Device, v: serde_json::Value| { let mut a = v; a["album"] = json!(w.album); d.photos(&a).unwrap() };
    let card = |d: &Device| {
        let l = d.photos(&json!({ "do": "sharedList" })).unwrap();
        l.as_array().unwrap().iter().find(|a| a["album"] == w.album.as_str()).unwrap()["new"].clone()
    };
    let looks = |d: &Device| { let n = does(d, json!({ "do": "sharedNew" })); does(d, json!({ "do": "sharedLooked", "marks": n["marks"] })); n };
    let tablet = w.tablet();
    let _ = tablet.photos(&json!({ "do": "sharedSync", "album": w.album }));
    w.sync(&ann);

    // ravi never looked: the album is new to him, and no photo in it by itself
    for d in [&ravi, &ann, &tablet] { d.photos(&json!({ "do": "sharedRefresh" })).unwrap(); }
    assert_eq!(card(&ravi), json!({ "first": true, "photos": 1, "comments": 0 }));
    assert_eq!(looks(&ravi)["first"], true);
    assert_eq!(card(&ravi), json!({ "first": false, "photos": 0, "comments": 0 }));
    // ann's own photo is not new to her
    assert_eq!(card(&ann), json!({ "first": false, "photos": 0, "comments": 0 }));

    // two photos and a comment of ravi's
    let files = (20..22u8).map(|i| (format!("{i}.jpg"), jpeg(i), 1_700_000_000 + i64::from(i))).collect();
    let mut ids: Vec<String> = ravi.photos_add(files).unwrap().as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_string()).collect();
    does(&ravi, json!({ "do": "sharedAdd", "ids": ids }));
    does(&ravi, json!({ "do": "sharedTalkDo", "on": w.photo, "act": "say", "text": "lovely" }));
    ravi.photos_talk_send();
    for d in [&ann, &tablet] { w.sync(d); }
    // (the first look on ann's side: a whole album new)
    assert_eq!(card(&ann), json!({ "first": true, "photos": 2, "comments": 1 }));
    let n = looks(&ann);
    let mut new: Vec<String> = n["photos"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().into()).collect();
    ids.sort(); new.sort();
    assert_eq!((new, &n["comments"]), (ids, &json!([w.photo])));
    assert_eq!(card(&ann), json!({ "first": false, "photos": 0, "comments": 0 }));
    assert_eq!(does(&ann, json!({ "do": "sharedNew" }))["marks"], json!([]));

    // and her tablet hears that it was looked at
    assert_eq!(card(&tablet)["photos"], 2);
    for d in [&ann, &tablet] { d.sync_now().unwrap().unwrap(); }
    crate::photos_looked::again(&tablet);
    assert_eq!(card(&tablet), json!({ "first": false, "photos": 0, "comments": 0 }));

    // a mark the album does not have is not remembered
    does(&ann, json!({ "do": "sharedLooked", "marks": ["ffffffffffff", "../x"] }));
    let one = ravi.photos_add(vec![("x.jpg".into(), jpeg(77), 1_700_000_099)]).unwrap()[0]["id"].clone();
    does(&ravi, json!({ "do": "sharedAdd", "ids": [one] }));
    w.sync(&ann);
    assert_eq!(card(&ann), json!({ "first": false, "photos": 1, "comments": 0 }));
}
