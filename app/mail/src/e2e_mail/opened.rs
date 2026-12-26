//! A message the person opened opens again with no box in reach, from a copy
//! that is only a cache (opened.rs)
use super::away::{ann, REFUSES};
use super::several::{go, keep, receive, text};
use super::*;
use crate::lists::tests::{raw, take};
use crate::mail::message_file;
use crate::opened;
use commonty_mail::index::Entry;
use std::time::{Duration, Instant};

fn until(what: &str, is: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn open(d: &Device, e: &Entry) -> Result<Value, String> {
    d.mail(&Mail::Open { id: e.id.clone(), quietly: true })
}

fn some(d: &Device, n: u32) -> Vec<Entry> {
    d.with_client_mut(|c| Ok((1..=n).map(|n| take(c, n)).collect())).unwrap()
}

// how many are kept on this device
fn kept(d: &Device) -> usize {
    let at = folder(d);
    // (made when the first is kept)
    if !at.exists() {
        return 0;
    }
    std::fs::read_dir(at).unwrap().filter(|e| e.as_ref().unwrap().file_name().len() == 64).count()
}

fn folder(d: &Device) -> PathBuf {
    opened::folder(d, &d.account_key().unwrap())
}

// what the boxes have leaves this device's own storage
fn left(d: &Device, all: &[Entry]) {
    d.with_client_mut(|c| {
        c.sync().map_err(|e| e.to_string())?;
        for _ in 0..50 {
            c.reclaim_cache();
        }
        assert!(all.iter().all(|e| !c.is_here(&message_file(e))), "still here");
        Ok(())
    }).unwrap();
}

#[test]
fn opened_once_it_opens_with_no_box_and_clearing_loses_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (ann, away) = &ann(&mut w);
    let bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    let all = some(ann, 3);
    open(ann, &all[0]).unwrap();
    until("it was not kept", || kept(ann) == 1);
    left(ann, &all);
    // one that waits to be sent
    away.go(REFUSES);
    let t = text("bob", "", "", "at ten");
    let draft = keep(ann, &t);
    assert_eq!(go(ann, &t, draft).unwrap(), json!({ "ok": true, "waits": true }));
    let began = Instant::now();
    assert!(open(ann, &all[0]).unwrap()["text"].as_str().unwrap().contains("body 1"));
    assert!(began.elapsed() < Duration::from_secs(2));
    assert_eq!(open(ann, &all[1]).unwrap_err(), "This email is not on this device and cannot be fetched now.");
    // locked, nothing of it is read or told
    ann.lock(Why::Asked);
    assert!(open(ann, &all[0]).is_err() && opened::get(ann, &all[0]).is_none());
    let account = std::fs::read_dir(&ann.dir).unwrap().map(Result::unwrap).find(|e| e.file_name().to_string_lossy().starts_with("mail-opened-")).unwrap().path();
    for f in std::fs::read_dir(&account).unwrap().map(Result::unwrap).filter(|f| f.path().is_file()) {
        assert!(!f.file_name().to_string_lossy().contains(&all[0].id));
        assert!(!std::fs::read(f.path()).unwrap().windows(4).any(|w| w == b"body"));
    }
    ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
    assert!(open(ann, &all[0]).is_ok());
    // cleared
    let size = |d: &Device| d.mail(&Mail::OpenedSize).unwrap()["size"].as_u64().unwrap();
    assert!(size(ann) > raw(1).len() as u64);
    until("cleared, and written again by the opening before", || {
        ann.mail(&Mail::ClearOpened).unwrap();
        size(ann) == 0
    });
    assert!(open(ann, &all[0]).is_err());
    away.back();
    assert_eq!(ann.mail(&Mail::SendWaiting { but: vec![] }).unwrap(), json!({ "sent": 1, "waiting": 0, "problems": [] }));
    receive(bob);
    assert_eq!(list(&bob.0, MailFilter::default())["entries"].as_array().unwrap().len(), 1);
    w.sync(ann);
    assert!(open(ann, &all[0]).is_ok(), "read from the box again");
}

#[test]
fn spam_and_deleted_messages_go() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let all = some(ann, 4);
    for (n, e) in all.iter().enumerate() {
        open(ann, e).unwrap();
        until("it was not kept", || kept(ann) == n + 1);
    }
    left(ann, &all);
    ann.mail(&Mail::Mark { id: all[0].id.clone(), read: None, spam: Some(true) }).unwrap();
    until("spam stayed", || kept(ann) == 3);
    open(ann, &all[0]).unwrap();
    ann.with_client_mut(|c| c.delete(&message_file(&all[1])).map(drop).map_err(|e| e.to_string())).unwrap();
    // not opened though it is still there, and gone after the next sync
    assert!(open(ann, &all[1]).is_err());
    w.sync(ann);
    until("the deleted one stayed", || {
        opened::look(ann);
        kept(ann) == 2
    });
    assert!(opened::get(ann, &all[2]).is_some() && opened::get(ann, &all[3]).is_some());
}

#[test]
fn a_disk_that_takes_nothing_and_a_damaged_copy_stand_in_no_ones_way() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, bob) = (&w.member("ann").0, &w.member("bob"));
    pump(&w.svc, &w.mail, now());
    let all = some(ann, 2);
    open(ann, &all[0]).unwrap();
    until("it was not kept", || kept(ann) == 1);
    left(ann, &all);
    let copy = std::fs::read_dir(folder(ann)).unwrap().map(Result::unwrap).find(|e| e.file_name().len() == 64).unwrap().path();
    std::fs::write(&copy, b"damaged").unwrap();
    assert!(open(ann, &all[0]).unwrap()["text"].as_str().unwrap().contains("body 1"));
    until("not kept again", || opened::get(ann, &all[0]).is_some());
    // every write there fails
    std::fs::remove_dir_all(folder(ann)).unwrap();
    std::fs::write(folder(ann), b"").unwrap();
    for e in &all {
        open(ann, e).unwrap();
    }
    let t = text("bob", "", "", "at ten");
    let draft = keep(ann, &t);
    go(ann, &t, draft).unwrap();
    receive(bob);
    assert_eq!(list(&bob.0, MailFilter::default())["entries"].as_array().unwrap().len(), 1);
    assert!(ann.mail(&Mail::OpenedSize).is_err(), "what cannot be read is not said to be none");
}

#[test]
fn a_removed_device_keeps_none() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let all = some(ann, 1);
    open(ann, &all[0]).unwrap();
    until("it was not kept", || kept(ann) == 1);
    let at = folder(ann);
    let key = ann.with_client(|c| Ok(c.device_key())).unwrap();
    w.u.remove_member(&w.david, &w.laptop, &ann.account_key().unwrap()).unwrap();
    assert!(ann.check_standing(key.as_ref()).unwrap_err().contains("removed"));
    assert!(!at.exists(), "they are still there");
    // and nothing brings them back
    opened::keep(ann, &all[0], raw(1));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!at.exists());
}
