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

// One of this device's own objects is damaged and nothing here has what was
// in it. The wait for it ends, not by many tries nor by time alone; what is
// typed meanwhile is on the disk, and goes in once, in order, whether the
// window still has it or ended
#[test]
fn a_wait_for_a_damaged_object_ends_and_what_was_typed_goes_in() {
    use commonty_pages_core::update::{self, DocKind};
    crate::register();
    for (crash, full) in [(false, false), (false, true), (true, false), (true, true)] {
        let at = format!("the window ended {crash}, a full disk {full}");
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        let (id, block) = a_page(&d);
        let edit = |d: &commonty_app_device::device::Device, edits: Value| d.pages(&json!({ "do": "edit", "page": id, "each": true, "edits": edits })).unwrap();
        edit(&d, json!([{ "do": "set_text", "block": block, "text": "before" }]));
        d.lock(Why::Asked);
        d.unlock(Some(PIN)).unwrap();
        {
            let c = d.read_copy().unwrap();
            let (doc, key) = (crate::pages::unhex(id.as_str().unwrap()).unwrap(), c.device_key());
            let me: String = key.public().iter().map(|x| format!("{x:02x}")).collect();
            let dir = format!(".commonty/pages/{}/u/{me}/", id.as_str().unwrap());
            let saves = folder(&d.storage_dir());
            let newest = saves.names(&c, "pages", &dir).unwrap().into_iter().next_back().unwrap();
            let body = update::unpack(&saves.read(&c, "pages", &newest).unwrap().unwrap().bytes).unwrap().1.to_vec();
            let signed = update::seal_with(doc, DocKind::Page, 900, 1, &body, key.public(), &|m| key.sign(m));
            let mut bytes = update::pack(&signed, &body);
            *bytes.last_mut().unwrap() ^= 1;
            saves.save("pages", &format!("{dir}{:016}", 900), &bytes, None).unwrap();
        }
        d.lock(Why::Asked);
        d.unlock(Some(PIN)).unwrap();
        // a turn: a split and the text of its new block, as the window has them
        let typed = |k: u32| json!([{ "do": "split", "block": block, "at": 6, "type": "text", "new": format!("n{k}") }, { "do": "set_text", "block": format!("n{k}"), "text": format!("line {k}") }]);
        let hold = |d: &commonty_app_device::device::Device, edits: &Value| {
            let r = edit(d, edits.clone());
            assert!(r["wait"].is_string() && r["hold"] == true, "{at}: {r}");
            let all: Vec<Value> = edits.as_array().unwrap().iter().map(|e| json!({ "page": id, "edit": e })).collect();
            d.pages(&json!({ "do": "hold", "edits": all }))
        };
        let sync = |d: &commonty_app_device::device::Device, now: u64| {
            let s = d.this_sitting().unwrap();
            crate::wait_on(&|f| { s.memory(|x: &mut crate::Docs| f(&mut x.0)); }, &d.read_copy().unwrap(), &folder(&d.storage_dir()), now)
        };
        assert_eq!(hold(&d, &typed(1)).unwrap()["kept"], true, "{at}");
        // as the window asks again
        assert_eq!(hold(&d, &typed(1)).unwrap()["kept"], true, "{at}");
        if full {
            let no = NoSaves::at(&d.storage_dir());
            let mut more = typed(1);
            more.as_array_mut().unwrap().push(json!({ "do": "set_title", "title": "not on the disk" }));
            assert!(hold(&d, &more).is_err(), "{at}: told as kept");
            drop(no);
        }
        let mut d = d;
        let end = |d: commonty_app_device::device::Device| { std::mem::forget(d); let d = again(tmp.path()); d.unlock(Some(PIN)).unwrap(); d };
        if crash {
            d = end(d);
            assert_eq!(hold(&d, &typed(2)).unwrap()["kept"], true, "{at}");
            d = end(d);
        }
        let day = 24 * 3600;
        for i in 0..30 { assert!(!sync(&d, 1_000_000 + i), "{at}: ended by many tries"); }
        assert!(page(&d).to_string().contains("before") && !page(&d).to_string().contains("line"), "{at}");
        assert!(sync(&d, 1_000_000 + day), "{at}");
        assert!(d.pages(&json!({ "do": "open" })).unwrap()["said"].as_str().is_some_and(|s| s.contains("goes on without it")), "{at}");
        // the window's own go in as it sends them
        if !crash {
            let no = full.then(|| NoSaves::at(&d.storage_dir()));
            let r = edit(&d, typed(1));
            assert!(r["done"] == 2 && r["unwritten"].is_string() == full, "{at}: {r}");
            drop(no);
            // ended before what was kept could be let go
            if full { d = end(d); }
        }
        let want: &[&str] = if crash { &["before", "line 2", "line 1"] } else { &["before", "line 1"] };
        for _ in 0..3 {
            let texts: Vec<String> = page(&d)["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap().to_string()).collect();
            assert_eq!(texts, want, "{at}");
            d = end(d);
            let r = edit(&d, json!([]));
            assert!(r["wait"].is_null() && r["unwritten"].is_null(), "{at}: {r}");
        }
        assert!(folder(&d.storage_dir()).names(&d.read_copy().unwrap(), "pages", ".commonty/pages-typed/").unwrap().is_empty(), "{at}");
    }
}

// Two syncs a day apart are not enough either: a box may be away in both
#[test]
fn a_wait_does_not_end_by_time_alone() {
    let mut t = crate::pages_typed::waited(None, 0, 100);
    for i in 1..9 { t = crate::pages_typed::waited(t.0, t.1, 100 + i * 24 * 3600); assert!(!t.2); }
    assert!(crate::pages_typed::waited(t.0, t.1, 100 + 10 * 24 * 3600).2);
    // a clock set back begins anew
    assert!(!crate::pages_typed::waited(t.0, t.1, 50).2);
}
