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

/// The laptop's storage; something else happens as this name is read
struct Between<'a> {
    c: &'a mut commonty_storage::client::Client,
    name: String,
    then: std::cell::RefCell<Option<Box<dyn FnOnce() + 'a>>>,
}

impl Between<'_> {
    fn read(&self, name: &str) {
        if name.contains(&self.name) {
            if let Some(f) = self.then.borrow_mut().take() {
                f();
            }
        }
    }
}

type Listed = commonty_storage::client::Listed;
impl commonty_git::storage::Storage for Between<'_> {
    fn owner(&self) -> [u8; 32] { self.c.owner() }
    fn signers(&self) -> commonty_storage::keys::Signers { self.c.signers() }
    fn device_key(&self) -> Arc<dyn commonty_storage::keys::DeviceKey> { self.c.device_key() }
    fn dir(&self) -> &std::path::Path { self.c.dir() }
    fn boxes(&self) -> &[commonty_storage::catalog::BoxRec] { &self.c.cat.boxes }
    fn store(&self, place: u64) -> Option<&Arc<dyn commonty_storage::boxes::PieceStore>> { self.c.store(place) }
    fn list(&self) -> Vec<Listed> { self.c.list() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        self.read(name);
        self.c.get(name).map_err(|e| e.to_string())
    }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> { commonty_git::storage::Storage::put(self.c, name, data) }
    fn delete(&mut self, name: &str) -> Result<(), String> { commonty_git::storage::Storage::delete(self.c, name) }
    fn sync(&mut self) -> Result<(), String> { commonty_git::storage::Storage::sync(self.c) }
    fn put_reader(&mut self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> { commonty_git::storage::Storage::put_reader(self.c, name, r) }
    fn reader(&self, name: &str) -> Result<Box<dyn std::io::Read + '_>, String> {
        self.read(name);
        commonty_git::storage::Storage::reader(self.c, name)
    }
}

// maria's repository "tool" with two large files, pushed on `d`: each
// file's name (its SHA-256), where its bytes are and their size
fn with_large_files(d: &Device, top: &std::path::Path) -> std::collections::BTreeMap<String, (std::path::PathBuf, u64)> {
    use commonty_git::repo::area;
    ask(d, json!({ "do": "create", "repo": "tool" })).unwrap();
    let src = top.join("src");
    let git = |args: &[&str]| {
        let o = std::process::Command::new("git").arg("-C").arg(&src).args(["-c", "user.name=Maria", "-c", "user.email=maria@example.org"]).args(args).output().unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    };
    std::fs::create_dir(&src).unwrap();
    git(&["init", "-q", "-b", "main"]);
    let mut large = std::collections::BTreeMap::new();
    for text in ["one large file", "another large file"] {
        let oid = commonty_git::area::sha256_hex(text.as_bytes());
        let at = top.join(&oid);
        std::fs::write(&at, text).unwrap();
        let pointer = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n", text.len());
        std::fs::write(src.join(format!("{}.bin", text.len())), pointer).unwrap();
        large.insert(oid, (at, text.len() as u64));
    }
    git(&["add", "."]);
    git(&["-c", "filter.lfs.required=false", "commit", "-q", "-m", "one"]);
    let commit = git(&["rev-parse", "HEAD"]);
    let (pack, _) = commonty_git::gitcli::Git::at(&src.join(".git")).pack(std::slice::from_ref(&commit), &[]).unwrap();
    let file = top.join("pack");
    std::fs::write(&file, &pack).unwrap();
    d.with_client_mut(|c| {
        for (oid, (at, _)) in &large {
            area(c, "tool", false).lfs_put(oid, at)?;
        }
        Ok(())
    })
    .unwrap();
    let local = crate::git::local(d, &d.dir.join("git"), "maria");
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
    until_whole(d);
    large
}

/// Looked at on the phone while the laptop makes it public
#[test]
fn large_files_outlive_a_look_while_the_repository_goes_public() {
    use commonty_git::repo::{area, locate, move_to, Fresh};
    for looked in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = device(&tmp.path().join("phone"));
        let large = with_large_files(&d, tmp.path());
        let local = crate::git::local(&d, &d.dir.join("git"), "maria");
        let mut laptop = second(&d, &tmp.path().join("laptop"), &slow);
        let fresh = Fresh::sync(&mut laptop, 0);
        let mut ran = false;
        {
            let look: Box<dyn FnOnce()> = Box::new(|| {
                ran = true;
                if looked { d.with_client_mut(|c| local.tidy(c, "tool")).unwrap(); }
            });
            let mut c = Between { c: &mut laptop, name: large.keys().last().unwrap().clone(), then: std::cell::RefCell::new(Some(look)) };
            move_to(&mut c, "tool", true, &fresh).unwrap();
        }
        assert!(ran, "nothing was read between the two");
        laptop.sync().unwrap();
        until_whole(&d);
        d.with_client_mut(|c| {
            assert!(locate(c, "tool").1, "public now");
            let gone: Vec<_> = large.iter().filter(|(oid, (_, size))| area(c, "tool", true).lfs_get(oid, *size, &tmp.path().join("back")).is_err()).map(|(o, _)| o).collect();
            assert!(gone.is_empty(), "looked at: {looked}, no box has {gone:?}");
            Ok(())
        })
        .unwrap();
    }
}

/// Made private on the phone: the laptop reads a large file at every moment,
/// and the public files go once the private copy is on the boxes, the app
/// closed in between or not
#[test]
fn a_repository_gone_private_is_read_everywhere_meanwhile() {
    for closed in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("phone");
        let (d, slow) = device(&dir);
        let large = with_large_files(&d, tmp.path());
        ask(&d, json!({ "do": "visibility", "repo": "tool", "public": true })).unwrap();
        until_whole(&d);
        let mut laptop = second(&d, &tmp.path().join("laptop"), &slow);
        let local = commonty_git::app::Local::new(&tmp.path().join("laptop-git"), "maria");
        let mut reads = |when: &str| {
            for (oid, (at, size)) in &large {
                let back = tmp.path().join("back");
                commonty_git::lfs::fetch(&mut laptop, "tool", oid, *size, &back).unwrap_or_else(|e| panic!("{when}: {e}"));
                assert_eq!(std::fs::read(&back).unwrap(), std::fs::read(at).unwrap(), "{when}");
            }
            // one that never opened it before gets its files too
            let new = commonty_git::app::Local::new(&tmp.path().join(format!("new-{when}")), "maria");
            for l in [&local, &new] {
                let tree = l.run(&mut laptop, crate::git::action(json!({ "do": "tree", "repo": "tool" })).unwrap()).unwrap();
                assert_eq!(tree["entries"].as_array().unwrap().len(), 2, "{when}");
            }
        };
        let left = |d: &Device| d.with_client(|c| Ok(c.store(commonty_app_device::testing::PLACE).unwrap().list("git/pub/tool/").unwrap().into_iter().filter(|n| !n.contains("/meta/")).count())).unwrap();
        reads("public");
        ask(&d, json!({ "do": "visibility", "repo": "tool", "public": false })).unwrap();
        assert!(!d.with_client_mut(|c| Ok(commonty_git::repo::locate(c, "tool").1)).unwrap());
        reads("not sent yet");
        assert!(left(&d) > 0, "cleared before the private copy left the device");
        let d = if closed {
            drop(d);
            let d = again(&dir);
            d.unlock(Some(PIN)).unwrap();
            d.with_client_mut(|c| {
                c.attach(commonty_app_device::testing::PLACE, "r", "h", "box", slow.clone());
                Ok(())
            })
            .unwrap();
            d
        } else {
            d
        };
        until_whole(&d);
        reads("sent");
        crate::git::go_on(&d);
        until_whole(&d);
        assert_eq!(left(&d), 0, "closed: {closed}");
        reads("cleared");
    }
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

/// The walk's own Git reads as the app's does: from the copy, while a change or
/// a sync has the client
#[test]
fn the_walks_reads_never_wait_for_who_has_the_client() {
    let tmp = tempfile::tempdir().unwrap();
    let w = crate::gitworld::World::at(tmp.path(), "david").unwrap();
    let act = |v: Value| crate::git::action(v).unwrap();
    w.run(act(json!({ "do": "create", "repo": "garden" }))).unwrap();
    let lent = w.lend().unwrap();
    let repos = std::thread::scope(|s| {
        let (tell, told) = channel();
        let w = &w;
        s.spawn(move || tell.send(w.run(act(json!({ "do": "repos" })))));
        let repos = told.recv_timeout(Duration::from_secs(30));
        drop(lent);
        repos
    });
    assert_eq!(repos.expect("the read waited for the client").unwrap()[0]["name"], "garden");
}
