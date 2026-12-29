//! Git beside a sync that has the client and does not end: what a person
//! reads answers from the device as it did before, and nothing waits.
//! A device alone, with one box in memory and no users service
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::signin::{write_bound, Bound};
use commonty_app_device::testing::{again, second, until_whole, with_slow_box, Slow, PIN};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn device(dir: &std::path::Path) -> (Device, Arc<Slow>) {
    write_bound(dir, &Bound { username: "maria".into(), account: hex::encode([7; 32]), joining: false, guest: false }).unwrap();
    let (d, slow) = with_slow_box(dir);
    let owner = d.with_client(|c| Ok(c.owner())).unwrap();
    commonty_git::order::set(&owner, Some(std::sync::Arc::new(crate::gitworld::MemoryOrder::default())));
    (d, slow)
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
        // none while the sync behind Home has it
        while d.with_client_away(|_| {
            out.send(()).unwrap();
            let _ = wait.recv();
        }).is_none() {
            std::thread::yield_now();
        }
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
        // empty: refused before a file is made
        json!({ "do": "archive", "repo": "garden", "format": "zip" }),
        json!({ "do": "issues", "repo": "garden" }),
        json!({ "do": "watch", "repo": "garden" }),
        json!({ "do": "notifications" }),
        json!({ "do": "activity" }),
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
    let (d, _) = device(tmp.path());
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
    let (d, _) = device(tmp.path());
    ask(&d, json!({ "do": "create", "repo": "garden" })).unwrap();
    let now = commonty_app_device::device::now();
    // no look's tidying behind its answer syncs of its own meanwhile
    let (go, t) = held(&d);
    // one that ended just now covers it
    d.inner().synced = now;
    ask(&d, json!({ "do": "refresh", "repo": "garden" })).unwrap();
    assert!(d.inner().synced >= now);
    // an older one does not: the sync loop's next look syncs
    d.inner().synced = now - 300;
    ask(&d, json!({ "do": "refresh", "repo": "garden" })).unwrap();
    assert_eq!(d.inner().synced, 0);
    drop(go);
    t.join().unwrap();
}

/// A box that took the connection and says nothing, and a sync asking it
#[test]
fn a_repository_is_made_while_a_sync_waits_for_a_box() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = device(tmp.path());
    slow.hold();
    let syncing = d.clone();
    let sync = std::thread::spawn(move || syncing.sync_now());
    commonty_app_device::testing::until_a_sync_waits(&d, &slow);
    let began = Instant::now();
    ask(&d, json!({ "do": "create", "repo": "garden", "description": "Beans" })).unwrap();
    assert!(began.elapsed() < Duration::from_secs(4), "asked more than once: waited {:?}", began.elapsed());
    assert!(slow.waiting() > 0, "the box had not answered yet");
    let named = |d: &Device| ask(d, json!({ "do": "repos" })).unwrap().to_string().contains("\"garden\"");
    assert!(named(&d), "not on the screen at once");
    slow.release();
    sync.join().unwrap();
    // the app stopped before any box heard of it
    drop(d);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    assert!(named(&d), "gone with the app");
}

/// Queued while public, made private on another device just before it goes
#[test]
fn a_job_goes_out_only_by_what_the_boxes_hold_now() {
    use commonty_git::repo::{move_to, Fresh};
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = device(&tmp.path().join("phone"));
    let mut laptop = second(&d, &tmp.path().join("laptop"), &slow);
    ask(&d, json!({ "do": "create", "repo": "tool", "public": true })).unwrap();
    let src = tmp.path().join("src");
    let git = |args: &[&str]| {
        let o = std::process::Command::new("git").arg("-C").arg(&src).args(["-c", "user.name=Maria", "-c", "user.email=maria@example.org"]).args(args).output().unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    };
    std::fs::create_dir(&src).unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "one"]);
    let commit = git(&["rev-parse", "HEAD"]);
    let (pack, _) = commonty_git::gitcli::Git::at(&src.join(".git")).pack(std::slice::from_ref(&commit), &[]).unwrap();
    let file = tmp.path().join("pack");
    std::fs::write(&file, &pack).unwrap();
    let local = crate::git::local(&d, &d.dir.join("git"), "maria");
    let with = |f: &mut dyn FnMut(&mut dyn commonty_git::storage::Storage)| {
        d.with_client_mut(|c| {
            f(c);
            Ok(())
        })
    };
    let push = serde_json::from_value(json!({
        "do": "git.push", "repo": "tool", "size": pack.len(), "listed": {},
        "updates": [{ "src": commit, "dst": "refs/heads/main", "force": false }],
    }))
    .unwrap();
    commonty_git::serve::handle(&with, &local, push, Some(&file), &mut |_| Ok(true)).unwrap();
    until_whole(&d);
    let may = || d.may_send(&local, "tool", &commit, None);
    assert_eq!(may(), Ok(true));

    laptop.sync().unwrap();
    let fresh = Fresh::sync(&mut laptop, 0);
    move_to(&mut laptop, "tool", false, &fresh).unwrap();
    laptop.sync().unwrap();
    // a box not heard: nothing is known, and nothing goes
    slow.refuse(Some("index/"));
    assert!(may().is_err());
    slow.refuse(None);
    assert_eq!(may(), Ok(false));
}

/// A sync that ended a moment ago says nothing of now
#[test]
fn only_a_sync_of_its_own_is_a_whole_view() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = device(tmp.path());
    until_whole(&d);
    assert_eq!(d.git_change(|c| Ok(c.current())), Ok(false));
    assert_eq!(d.git_beside(|c| Ok(c.current())), Ok(false));
    assert_eq!(d.git_now(|c| Ok(c.current())), Ok(true));
    slow.refuse(Some("index/"));
    assert!(d.git_now(|_| Ok(())).is_err());
}

/// Each page asks a box that says nothing once, and shows what the device has
#[test]
fn a_page_opens_beside_a_box_that_says_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = device(tmp.path());
    ask(&d, json!({ "do": "create", "repo": "garden", "description": "Beans" })).unwrap();
    until_whole(&d);
    let pages = || [json!({ "do": "repo", "repo": "garden" }), json!({ "do": "issues", "repo": "garden" }), json!({ "do": "repos" })];
    let before = pages().map(|p| ask(&d, p));
    slow.hold();
    for (p, was) in pages().into_iter().zip(before) {
        let began = Instant::now();
        assert_eq!(ask(&d, p.clone()), was, "{p}");
        assert!(began.elapsed() < Duration::from_secs(4), "{p}: waited {:?}", began.elapsed());
    }
    slow.release();
}

/// A public repository only a box that says nothing holds is not made again
#[test]
fn a_name_a_silent_box_may_hold_is_not_taken_twice() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = device(&tmp.path().join("phone"));
    let mut laptop = second(&d, &tmp.path().join("laptop"), &slow);
    let fresh = commonty_git::repo::Fresh::sync(&mut laptop, 0);
    commonty_git::repo::create(&mut laptop, "tool", "maria", "The first", true, &fresh).unwrap();
    slow.hold();
    let e = ask(&d, json!({ "do": "create", "repo": "tool", "description": "Another", "public": true })).unwrap_err();
    slow.release();
    assert!(e.contains("on a box that does not answer now"), "{e}");
    let shown = ask(&d, json!({ "do": "repo", "repo": "tool" })).unwrap().to_string();
    assert!(shown.contains("The first") && !shown.contains("Another"), "{shown}");
}

// The list of what the member starred, hidden: said at once, and the stars
// given before say it too soon after, with nobody asking again
#[test]
fn the_stars_given_before_follow_a_hidden_list() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, _slow) = device(tmp.path());
    ask(&d, json!({ "do": "create", "repo": "starred-garden" })).unwrap();
    ask(&d, json!({ "do": "star", "repo": "starred-garden", "on": true })).unwrap();
    assert_eq!(ask(&d, json!({ "do": "stars", "show": false })).unwrap()["shown"], false);
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let said = ask(&d, json!({ "do": "stars" })).unwrap();
        if said["left"] == 0 {
            assert_eq!((&said["shown"], said["repos"].as_array().unwrap().len()), (&json!(false), 1), "{said}");
            break;
        }
        assert!(Instant::now() < until, "never followed: {said}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(ask(&d, json!({ "do": "star", "repo": "starred-garden" })).unwrap()["starred"], true);
}

/// A laptop made a repository and was taken off the account here: behind the
/// sync its records are looked at, and it is there as before
#[test]
fn a_repository_stays_when_the_device_that_made_it_leaves() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = device(&tmp.path().join("phone"));
    let mut laptop = second(&d, &tmp.path().join("laptop"), &slow);
    let fresh = commonty_git::repo::Fresh::sync(&mut laptop, 0);
    commonty_git::repo::create(&mut laptop, "orchard", "maria", "Pears", false, &fresh).unwrap();
    laptop.sync().unwrap();
    until_whole(&d);
    let there = || ask(&d, json!({ "do": "repos" })).unwrap().to_string().contains("\"orchard\"");
    assert!(there(), "not there to begin with");
    d.with_client_mut(|c| {
        let id = c.account().devices().iter().find(|m| m.sign == laptop.device_key().public()).map(|m| format!("{:x}", m.id)).unwrap();
        c.revoke(&id).map(|_| ()).map_err(|e| e.to_string())
    })
    .unwrap();
    crate::left::look(&d);
    assert!(there(), "gone with the laptop");
    let waiting = d.with_client(|c| Ok(c.left_waiting("git").map_err(|e| e.to_string())?.len())).unwrap();
    assert_eq!(waiting, 0, "looked at again and again");
}
