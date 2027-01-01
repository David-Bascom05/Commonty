//! Likes and comments in a shared album (photos-shared-albums.md, Likes and comments) end
//! to end: a users service, a box for each of two people and one more, two people and a second device of one.
use crate::e2e_family::Family;
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::testing::PIN;
use serde_json::{json, Value};
use std::sync::atomic::Ordering::SeqCst;

#[test]
fn members_like_and_comment_offline_too_and_who_is_taken_out_writes_nothing_more() {
    let (w, ann, ravi) = Family::new();
    let (id, album) = (w.photo.clone(), w.album.clone());
    let sync = |d: &Device| w.sync(d);

    let ask = |d: &Device, on: &str| d.photos(&json!({ "do": "sharedTalk", "album": album, "on": on })).unwrap();
    let does = |d: &Device, on: &str, more: Value| {
        let mut a = json!({ "do": "sharedTalkDo", "album": album, "on": on });
        for (k, v) in more.as_object().unwrap() { a[k] = v.clone(); }
        d.photos(&a)
    };
    let lines = |v: &Value| v["lines"].as_array().unwrap().iter().map(|l| format!("{}: {}", l["name"].as_str().unwrap(), l["text"].as_str().unwrap())).collect::<Vec<_>>();

    // ravi likes the photo and writes on it and on the album
    does(&ravi, &id, json!({ "act": "like", "yes": true })).unwrap();
    does(&ravi, "", json!({ "act": "say", "text": "a good week" })).unwrap();
    assert_eq!(lines(&does(&ravi, &id, json!({ "act": "say", "text": "lovely" })).unwrap()), ["You: lovely"]);
    ravi.photos_talk_send();
    assert_eq!(ask(&ravi, &id)["lines"][0]["waiting"], false);
    sync(&ann);
    let seen = ask(&ann, &id);
    assert_eq!((lines(&seen), &seen["likes"], &seen["liked"]), (vec!["ravi: lovely".to_string()], &json!(["ravi"]), &json!(false)));
    assert_eq!(lines(&ask(&ann, "")), ["ravi: a good week"]);
    assert_eq!(ann.photos(&json!({ "do": "sharedTalkCounts", "album": album })).unwrap(), json!({ "": [0, 1], id.as_str(): [1, 1] }));
    // ravi does not manage the album: he takes out nobody's
    assert_eq!(ask(&ann, &id)["lines"][0]["remove"], true);

    // ann with no connection: written down, shown, and there after a restart
    w.away.store(true, SeqCst);
    does(&ann, &id, json!({ "act": "say", "text": "from the train" })).unwrap();
    ann.photos_talk_send();
    // (here the program goes on, and what it does behind the window with it)
    ann.lock(commonty_app_core::lock::Why::Asked);
    drop(ann);
    let ann = w.device("ann");
    ann.unlock(Some(PIN)).unwrap();
    let waiting = ask(&ann, &id);
    assert_eq!((lines(&waiting), &waiting["lines"][1]["waiting"]), (vec!["ravi: lovely".to_string(), "You: from the train".into()], &json!(true)));
    // her tablet says something meanwhile
    let tablet = w.tablet();
    w.away.store(false, SeqCst);
    // (one who reads gives the new device the album's keys)
    let _ = tablet.photos(&json!({ "do": "sharedSync", "album": album }));
    sync(&ann);
    sync(&tablet);
    does(&tablet, &id, json!({ "act": "say", "text": "from the tablet" })).unwrap();
    tablet.photos_talk_send();
    ann.photos_talk_send();
    for d in [&ravi, &tablet, &ann] { sync(d); }
    let texts = |d: &Device| { let mut t: Vec<String> = ask(d, &id)["lines"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap().into()).collect(); t.sort(); t };
    for d in [&ravi, &tablet, &ann] { assert_eq!(texts(d), ["from the tablet", "from the train", "lovely"]); }

    // one's own is changed from the other device and deleted; a manager
    // takes another's out, and nobody else does
    let key = |d: &Device, text: &str| ask(d, &id)["lines"].as_array().unwrap().iter().find(|l| l["text"] == text).unwrap().clone();
    does(&ann, &id, json!({ "act": "change", "id": key(&ann, "from the tablet")["id"], "text": "from home" })).unwrap();
    does(&ann, &id, json!({ "act": "back", "id": key(&ann, "from the train")["id"] })).unwrap();
    let hers = key(&ravi, "from the tablet");
    assert!(does(&ravi, &id, json!({ "act": "back", "id": hers["id"] })).is_err());
    assert!(does(&ravi, &id, json!({ "act": "out", "id": hers["id"], "by": hers["by"] })).is_err());
    let his = key(&ann, "lovely");
    does(&ann, &id, json!({ "act": "out", "id": his["id"], "by": his["by"] })).unwrap();
    ann.photos_talk_send();
    for d in [&ravi, &tablet, &ann] { sync(d); assert_eq!(texts(d), ["from home"]); }

    // written one right after the other, they stay in that order
    let all: Vec<String> = (0..8).map(|i| format!("line {i}")).collect();
    for l in &all { does(&ann, "", json!({ "act": "say", "text": l })).unwrap(); }
    ann.photos_talk_send();
    sync(&ravi);
    assert_eq!(lines(&ask(&ravi, ""))[1..], all.iter().map(|l| format!("ann: {l}")).collect::<Vec<_>>());

    // taken out of the family: what he writes after goes nowhere, and what he
    // said before stays
    w.take_out(&ann);
    let _ = does(&ravi, "", json!({ "act": "say", "text": "after" }));
    ravi.photos_talk_send();
    sync(&ann);
    assert!(!lines(&ask(&ann, "")).iter().any(|l| l.contains("after")) && lines(&ask(&ann, ""))[0] == "ravi: a good week");
}
