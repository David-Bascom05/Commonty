//! Git beside a sync that has the client and does not end: what a person
//! reads answers from the device as it did before, and nothing waits.
//! A device alone, with one box in memory and no users service
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::signin::{write_bound, Bound};
use commonty_app_device::testing::{alone, Slow, PIN};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};

fn device(dir: &std::path::Path) -> Device {
    write_bound(dir, &Bound { username: "maria".into(), account: hex::encode([7; 32]), joining: false, guest: false }).unwrap();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    // the account is made with the first box
    d.with_client_mut(|c| {
        c.attach(9, "r", "h", "box", std::sync::Arc::new(Slow::default()));
        Ok(())
    })
    .unwrap();
    d.sync_whole().unwrap();
    let owner = d.with_client(|c| Ok(c.owner())).unwrap();
    commonty_git::order::set(&owner, Some(std::sync::Arc::new(crate::gitworld::MemoryOrder::default())));
    d
}

fn ask(d: &Device, v: Value) -> Result<Value, String> {
    d.git_in(None, crate::git::action(v).unwrap())
}

/// The client out on the network until the sender goes
fn held(d: &Device) -> (Sender<()>, std::thread::JoinHandle<()>) {
    let (go, wait) = channel::<()>();
    let (out, is_out) = channel();
    let d = d.clone();
    let t = std::thread::spawn(move || {
        d.with_client_away(|_| {
            out.send(()).unwrap();
            let _ = wait.recv();
        });
    });
    is_out.recv().unwrap();
    (go, t)
}

fn reads() -> Vec<Value> {
    vec![
        json!({ "do": "refresh", "repo": "garden" }),
        json!({ "do": "refresh" }),
        json!({ "do": "repos" }),
        json!({ "do": "repo", "repo": "garden" }),
        json!({ "do": "branches", "repo": "garden" }),
        json!({ "do": "tags", "repo": "garden" }),
        json!({ "do": "tree", "repo": "garden" }),
        json!({ "do": "commits", "repo": "garden" }),
        json!({ "do": "readme", "repo": "garden" }),
        json!({ "do": "last", "repo": "garden" }),
        json!({ "do": "paths", "repo": "garden" }),
        json!({ "do": "issues", "repo": "garden" }),
        json!({ "do": "watch", "repo": "garden" }),
        json!({ "do": "notifications" }),
        json!({ "do": "runs", "repo": "garden" }),
        json!({ "do": "releases", "repo": "garden" }),
        json!({ "do": "packages", "repo": "garden" }),
        json!({ "do": "caches", "repo": "garden" }),
        json!({ "do": "actions", "repo": "garden" }),
        json!({ "do": "secrets", "repo": "garden" }),
        json!({ "do": "onFailure", "repo": "garden" }),
        json!({ "do": "images", "repo": "garden" }),
        json!({ "do": "library" }),
        json!({ "do": "search", "q": "garden" }),
    ]
}

#[test]
fn every_page_answers_while_a_sync_has_the_client() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    ask(&d, json!({ "do": "create", "repo": "garden", "description": "Beans" })).unwrap();
    let before: Vec<_> = reads().into_iter().map(|r| ask(&d, r)).collect();
    let (go, t) = held(&d);
    for (r, was) in reads().into_iter().zip(before) {
        let began = Instant::now();
        assert_eq!(ask(&d, r.clone()), was, "{r}");
        assert!(began.elapsed() < Duration::from_secs(4), "{r} waited {:?}", began.elapsed());
    }
    assert!(!t.is_finished(), "the sync still has the client");
    drop(go);
    t.join().unwrap();
}

#[test]
fn a_fresh_look_asks_for_a_sync_and_waits_for_none() {
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    ask(&d, json!({ "do": "create", "repo": "garden" })).unwrap();
    let now = commonty_app_device::device::now();
    // one that ended just now covers it
    d.inner().synced = now;
    ask(&d, json!({ "do": "refresh", "repo": "garden" })).unwrap();
    assert!(d.inner().synced >= now);
    // an older one does not: the sync loop's next look syncs
    d.inner().synced = now - 300;
    let (go, t) = held(&d);
    ask(&d, json!({ "do": "refresh", "repo": "garden" })).unwrap();
    assert_eq!(d.inner().synced, 0);
    drop(go);
    t.join().unwrap();
}
