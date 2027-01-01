//! A large shared album from what the device holds (photos.md, A large shared
//! album): 5,000 photos, 20 members, 2,000 comments.
use crate::e2e_family::Family;
use crate::photos_albums::PhotosAlbumsExt;
use crate::prelude::*;
use serde_json::{json, Value};
use std::time::Instant;

// what the device may take of the 100 ms; the window has the rest
const MOST_MS: f64 = 40.0;

#[test]
fn an_album_of_5000_photos_and_2000_comments_is_answered_at_once_from_this_device() {
    let (w, ann, _ravi) = Family::new();
    let ids: Vec<String> = (0..5000).map(|i| format!("{i:064x}")).collect();
    let entries: Vec<Value> = ids.iter().enumerate().map(|(i, id)| json!({ "id": id, "tile": "0123456789abcdef", "taken": 1_764_000_000 - i * 7200, "media": 0, "duration": 0,
        "width": 4000, "height": 3000, "by": format!("Member {}", i % 20) })).collect();
    ann.shared_cache_put(&format!("a/{}", w.album), &json!({ "album": w.album, "name": "Lake", "org": w.family, "orgName": "family", "family": false, "canAdd": true, "canManage": true, "entries": entries })).unwrap();
    crate::photos_talk::fill(&ann, &w.album, &ids, 20, 2000);
    // with no box and no service in reach
    w.away.store(true, std::sync::atomic::Ordering::SeqCst);

    // as the window gets it: the answer's text with it. The best of a few, as
    // other tests run meanwhile
    let took = |what: &str, on: &str| -> (f64, Value) {
        (0..7).map(|_| {
            let t = Instant::now();
            let v = ann.photos(&json!({ "do": what, "album": w.album, "on": on })).unwrap();
            let text = v.to_string();
            (t.elapsed().as_secs_f64() * 1000.0, if text.is_empty() { Value::Null } else { v })
        }).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
    };
    let (open, album) = took("sharedOpen", "");
    let (counts, said) = took("sharedTalkCounts", "");
    let (fresh, new) = took("sharedFresh", "");
    let (one, talk) = took("sharedTalk", &ids[7]);
    eprintln!("open {open:.1} ms, counts {counts:.1}, new {fresh:.1}, one photo's {one:.1}");
    assert_eq!(album["entries"].as_array().unwrap().len(), 5000);
    assert_eq!(said.as_object().unwrap().values().map(|n| n[1].as_u64().unwrap()).sum::<u64>(), 2000);
    assert_eq!((new["photos"].as_array().unwrap().len(), new["comments"].as_array().unwrap().len()), (5000, 2000));
    assert_eq!(talk["lines"].as_array().unwrap().len(), 1);
    assert!(open < MOST_MS, "the album took {open:.1} ms");
    assert!(counts < MOST_MS, "its likes and comments took {counts:.1} ms");
    assert!(fresh < MOST_MS, "what is new took {fresh:.1} ms");
    assert!(one < MOST_MS, "one photo's took {one:.1} ms");
}
