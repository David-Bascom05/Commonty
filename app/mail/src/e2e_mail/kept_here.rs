// All mail kept on this device (docs/design/email.md, Mail kept on this device)
use super::*;
use crate::lists::tests::take;
use crate::mail::{message_file, INDEX};
use commonty_mail::index::Entry;
use std::time::{Duration, Instant};

fn until(what: &str, is: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !is() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn arrive(d: &Device, n: std::ops::RangeInclusive<u32>) -> Vec<Entry> {
    let all = d.with_client_mut(|c| Ok(n.map(|n| take(c, n)).collect())).unwrap();
    d.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
    all
}
fn here(d: &Device, what: &str) -> Value {
    d.here(&json!({ "do": what, "things": [{ "app": "mail", "id": "all", "title": "All mail" }] })).unwrap()
}
// asked again only once it has looked
fn whole(d: &Device, files: u64) -> bool {
    let now = here(d, "list");
    if now["busy"] == true { return false; }
    d.here_soon();
    now["things"][0]["files"] == files && now["things"][0]["have"] == now["things"][0]["bytes"]
}
// what only happens to be here, gone
fn let_go(d: &Device) {
    d.with_client_mut(|c| { for _ in 0..50 { c.reclaim_cache(); } Ok(()) }).unwrap();
}
fn is_here(d: &Device, e: &Entry) -> bool { d.with_client(|c| Ok(c.is_here(&message_file(e)))).unwrap() }
fn reads(d: &Device, e: &Entry, n: u32) -> bool {
    d.mail(&Mail::Open { id: e.id.clone(), quietly: true }).is_ok_and(|m| m["text"].as_str().unwrap().contains(&format!("body {n}")))
}

#[test]
fn all_mail_is_read_with_the_box_away_and_spam_is_not_kept() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = w.member("ann");
    // nothing stays only because it was here lately
    ann.set_setting("cacheMb", &json!(0)).unwrap();
    let mut all = arrive(&ann, 1..=5);
    here(&ann, "keep");
    until("all five", || whole(&ann, 5));
    all.extend(arrive(&ann, 6..=6));
    until("the new one too", || whole(&ann, 6));
    ann.mail(&Mail::Mark { id: all[1].id.clone(), read: None, spam: Some(true) }).unwrap();
    until("no spam", || whole(&ann, 5));
    let trash = |on| ann.mail(&Mail::MarkAll { ids: vec![all[2].id.clone()], read: None, spam: None, archived: None, trashed: Some(on) }).unwrap();
    trash(true);
    until("nothing from the Trash", || whole(&ann, 4));
    trash(false);
    until("and what was put back", || whole(&ann, 5));
    let_go(&ann);
    assert!(!is_here(&ann, &all[1]), "spam is let go of");
    std::fs::rename(&ann_box, ann_box.with_extension("away")).unwrap();
    for i in [0, 2, 3, 4, 5] { assert!(reads(&ann, &all[i], i as u32 + 1), "message {}", i + 1); }
    assert!(!reads(&ann, &all[1], 2), "the box is really away");
    ann.lock(Why::Asked);
    ann.unlock(Some("654321")).unwrap();
    assert!(reads(&ann, &all[0], 1), "after a lock");
}

#[test]
fn a_list_not_read_yet_lets_go_of_no_mail() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = w.member("ann");
    arrive(&ann, 1..=2);
    let files = |id: &str| crate::mail_here::kept_files(&ann, id);
    assert_eq!(files("all").unwrap().unwrap().len(), 2);
    assert_eq!(files("../all").unwrap(), None);
    ann.with_client_mut(|c| { crate::lists::tests::tick(c); c.put(INDEX, b"not here yet").map(drop).map_err(|e| e.to_string()) }).unwrap();
    assert!(files("all").is_err());
}
