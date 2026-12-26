//! An edit is told as kept only when it is on this device's disk: with the
//! disk full, a lock in the middle of the typing, and the app ended between
//! core's save and the journal, whichever was first
use crate::e2e_hold::{a_page, page, Full};
use crate::tests::{attach, boxes, kept, open_with, sync_open, two_devices_on};
use crate::PagesExt;
use commonty_app_core::lock::Why;
use commonty_app_device::saves::folder;
use commonty_app_device::testing::{again, alone, PIN};
use commonty_storage::Client;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for f in std::fs::read_dir(from).unwrap() {
        let f = f.unwrap();
        if f.path().is_dir() { copy(&f.path(), &to.join(f.file_name())) } else { std::fs::copy(f.path(), to.join(f.file_name())).unwrap(); }
    }
}

// "one" is kept, then "two"; the app ends and the disk has of the second only
// what `saves` and `journal` say. `sent`: the boxes had the first, and it is
// no longer on this device
fn ended_between(saves: bool, journal: bool, sent: bool) {
    let at = format!("core's save {saves}, journal {journal}, the first sent {sent}");
    let tmp = tempfile::TempDir::new().unwrap();
    let bs = boxes();
    let (mut a, mut b) = two_devices_on(tmp.path(), &bs);
    let (dir, app_a, app_b) = (tmp.path().join("laptop"), tmp.path().join("laptop-app"), tmp.path().join("phone-app"));
    let mut o = open_with(app_a.join("pages"), &mut a);
    let id = o.pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].clone();
    let block = o.pages.handle(&json!({ "do": "read", "page": id })).unwrap()["blocks"][0]["id"].clone();
    let write = |o: &mut crate::Open, c: &Client, text: &str| {
        o.pages.handle(&json!({ "do": "edit", "page": id, "edits": [{ "do": "set_text", "block": block, "text": text }] })).unwrap();
        kept(o, c).unwrap_or_else(|e| panic!("{at}: {text}: {e}"));
    };
    let text = |o: &mut crate::Open| o.pages.handle(&json!({ "do": "read", "page": id })).unwrap()["blocks"][0]["text"].as_str().unwrap().to_string();
    write(&mut o, &a, "one");
    if sent {
        folder(a.dir()).give(&mut a, true);
        a.sync().unwrap();
        assert!(a.reclaim_cache() > 0);
        folder(a.dir()).give(&mut a, true);
    }
    // the disk before the second edit
    let was = tmp.path().join("was");
    copy(&dir.join("saves"), &was.join("saves"));
    copy(&app_a.join("pages"), &was.join("pages"));
    write(&mut o, &a, "two");
    // ended: no lock, so nothing more is written here
    std::mem::forget(o);
    drop(a);
    for (new, now, old) in [(saves, dir.join("saves"), "saves"), (journal, app_a.join("pages"), "pages")] {
        if !new {
            std::fs::remove_dir_all(&now).unwrap();
            std::fs::rename(was.join(old), &now).unwrap();
        }
    }
    // another folder: nothing of this process's memory comes along
    let moved = tmp.path().join("laptop-again");
    std::fs::rename(&dir, &moved).unwrap();
    let mut a = Client::open(&moved).unwrap();
    a.clock = Some(1_000_000);
    attach(&mut a, &bs);
    for s in &bs { s.offline.store(true, SeqCst); }
    let mut o = open_with(app_a.join("pages"), &mut a);
    assert!(!o.pages.behind(), "{at}");
    // either write alone has it
    assert_eq!(text(&mut o), if saves || journal { "two" } else { "one" }, "{at}");
    // and it is written on, with no box, under no number used before
    write(&mut o, &a, "three");
    for s in &bs { s.offline.store(false, SeqCst); }
    let (mut oa, mut ob) = (Some(o), Some(open_with(app_b.join("pages"), &mut b)));
    for _ in 0..3 {
        sync_open(&mut oa, &app_a, &mut a);
        a.sync().unwrap();
        b.sync().unwrap();
        sync_open(&mut ob, &app_b, &mut b);
        b.sync().unwrap();
        a.sync().unwrap();
    }
    for o in [oa.as_mut().unwrap(), ob.as_mut().unwrap()] {
        assert_eq!(text(o), "three", "{at}");
        assert!(o.pages.problems().is_empty(), "{at}: {:?}", o.pages.problems());
    }
}

#[test]
fn an_edit_is_there_whichever_of_its_two_writes_the_end_left() {
    for sent in [false, true] {
        for (saves, journal) in [(true, false), (false, true), (true, true), (false, false)] { ended_between(saves, journal, sent); }
    }
}

// core's saves can write nothing while this is held
struct NoSaves(PathBuf);
impl NoSaves {
    fn at(storage: &Path) -> NoSaves {
        std::fs::rename(storage.join("saves"), storage.join("saves-away")).unwrap();
        std::fs::write(storage.join("saves"), b"").unwrap();
        NoSaves(storage.to_path_buf())
    }
}
impl Drop for NoSaves {
    fn drop(&mut self) {
        std::fs::remove_file(self.0.join("saves")).unwrap();
        std::fs::rename(self.0.join("saves-away"), self.0.join("saves")).unwrap();
    }
}

// One of the two writes has no room, or neither: no edit is told as kept,
// both ways the window asks. What was told before is there after a lock on
// the full disk, or after the app ended; with room the next is kept
#[test]
fn a_full_disk_never_says_kept() {
    crate::register();
    for (journal, saves) in [(true, false), (false, true), (true, true)] {
        for locked in [true, false] {
            let at = format!("no room for the journal {journal}, for core's save {saves}; locked {locked}");
            let tmp = tempfile::tempdir().unwrap();
            let d = alone(tmp.path());
            let (id, block) = a_page(&d);
            let text = |each: bool, t: &str| json!({ "do": "edit", "page": id, "each": each, "edits": [{ "do": "set_text", "block": block, "text": t }] });
            d.pages(&text(false, "told")).unwrap();
            let full = (journal.then(|| Full::disk(tmp.path())), saves.then(|| NoSaves::at(&d.storage_dir())));
            let why = d.pages(&text(false, "refused")).expect_err(&at);
            assert!(why.contains("only in this window"), "{at}: {why}");
            for a in [text(true, "refused too"), json!({ "do": "edit", "page": id, "each": true, "edits": [] })] {
                let r = d.pages(&a).unwrap();
                assert!(r["unwritten"].is_string(), "{at}: {r}");
            }
            if locked { d.lock(Why::Asked); }
            std::mem::forget(d);
            drop(full);
            let d = again(tmp.path());
            d.unlock(Some(PIN)).unwrap();
            let now = page(&d)["blocks"][0]["text"].clone();
            assert!(["told", "refused", "refused too"].iter().any(|t| now == *t), "{at}: {now}");
            let r = d.pages(&text(true, "with room")).unwrap();
            assert!(r["unwritten"].is_null(), "{at}: {r}");
            std::mem::forget(d);
            let d = again(tmp.path());
            d.unlock(Some(PIN)).unwrap();
            assert_eq!(page(&d)["blocks"][0]["text"], "with room", "{at}");
        }
    }
}

// Locked while the person types: the last edit told as kept is there, or one
// after it, also when Pages' own folder is gone and core's saves have it alone
#[test]
fn a_lock_in_the_middle_of_typing_loses_nothing_told_as_kept() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    let (id, block) = a_page(&d);
    let (said, sent) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let mut cut = 0;
    for round in 0..16 {
        let before = said.load(SeqCst);
        std::thread::scope(|s| {
            let typing = s.spawn(|| loop {
                let n = sent.fetch_add(1, SeqCst) + 1;
                match d.pages(&json!({ "do": "edit", "page": id, "edits": [{ "do": "set_text", "block": block, "text": n.to_string() }] })) {
                    Ok(_) => said.store(n, SeqCst),
                    Err(e) => return e,
                }
            });
            while said.load(SeqCst) < before + 3 && !typing.is_finished() { std::thread::yield_now(); }
            std::thread::sleep(std::time::Duration::from_micros(170 * round));
            d.lock(Why::Asked);
            let why = typing.join().unwrap();
            assert!(why.contains("locked"), "{why}");
        });
        if round % 2 == 1 { std::fs::remove_dir_all(d.dir.join("pages")).unwrap(); }
        d.unlock(Some(PIN)).unwrap();
        let said_wrong = d.pages(&json!({ "do": "open" })).unwrap()["problems"].clone();
        assert!(said_wrong.as_array().is_none_or(Vec::is_empty), "round {round}: {said_wrong}");
        let shown: Value = page(&d)["blocks"][0]["text"].clone();
        let shown: usize = shown.as_str().unwrap().parse().unwrap();
        let (said, sent) = (said.load(SeqCst), sent.load(SeqCst));
        assert!(said >= before + 3 && (said..=sent).contains(&shown), "round {round}: told {said}, sent {sent}, there {shown}");
        cut += usize::from(shown > said);
    }
    eprintln!("== {cut} of 16 locks came between an edit's save and its answer");
}

// An edit by an app that ends at every step, of the journal, of core's save,
// of storage and of the box; also while a sync has the storage
#[test]
fn an_edit_is_there_whichever_step_the_app_ends_at() {
    use commonty_app_device::device::Device;
    use commonty_app_device::testing::{ended_at_every_step, hold_client};
    crate::register();
    let types = |d: &Device, text: &str| {
        let list = d.pages(&json!({ "do": "open" }))?;
        let id = list["tree"][0]["id"].clone();
        let block = d.pages(&json!({ "do": "read", "page": id }))?["blocks"][0]["id"].clone();
        d.pages(&json!({ "do": "edit", "page": id, "edits": [{ "do": "set_text", "block": block, "text": text }] })).map(drop)
    };
    let before = |d: &Device| {
        a_page(d);
        types(d, "one").unwrap();
    };
    let shows = |d: &Device| {
        let list = d.pages(&json!({ "do": "open" })).unwrap();
        let id = list["tree"][0]["id"].clone();
        d.pages(&json!({ "do": "read", "page": id })).unwrap()["blocks"].as_array().unwrap().iter().map(|b| b["text"].to_string()).collect::<Vec<_>>().join(" ")
    };
    ended_at_every_step(&before, &|d| types(d, "one two"), &shows);
    ended_at_every_step(
        &before,
        &|d| {
            let _sync = hold_client(d);
            types(d, "one two")
        },
        &shows,
    );
}

// the icons chosen last go to the account with the other choices, also while
// a sync has the storage: there when this device's own copy of Pages is gone
#[test]
fn the_icons_chosen_last_are_kept_with_the_choices() {
    crate::register();
    let tmp = tempfile::TempDir::new().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    d.pages(&json!({ "do": "prefs", "shortcuts": false })).unwrap();
    {
        let _sync = commonty_app_device::testing::hold_client(&d);
        for i in ["🏠", "🚀"] { d.pages(&json!({ "do": "prefs", "icon": i })).unwrap(); }
    }
    d.lock(Why::Asked);
    std::fs::remove_dir_all(d.dir.join("pages")).unwrap();
    d.unlock(Some(PIN)).unwrap();
    let prefs = d.pages(&json!({ "do": "open" })).unwrap()["prefs"].clone();
    assert_eq!((&prefs["icons"], &prefs["shortcuts"]), (&json!(["🚀", "🏠"]), &json!(false)));
}
