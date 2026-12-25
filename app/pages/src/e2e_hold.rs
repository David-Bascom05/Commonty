//! Typing while a call has the client and does not come back: every edit is
//! on this device's disk at once, whatever ends the sitting
use crate::PagesExt;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{again, alone, PIN};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const CHILD: &str = "COMMONTY_PAGES_HOLD_CHILD";

fn ask(d: &Device, action: Value) -> Receiver<Result<Value, String>> {
    let (tell, told) = channel();
    let d = d.clone();
    std::thread::spawn(move || tell.send(d.pages(&action)));
    told
}

pub(crate) fn page(d: &Device) -> Value {
    let open = d.pages(&json!({ "do": "open" })).unwrap();
    d.pages(&json!({ "do": "read", "page": open["tree"][0]["id"] })).unwrap()
}

// a page, a client lent out for good, and two edits: whether each was answered
fn two_edits_under_a_hold(d: &Device) -> [bool; 2] {
    d.unlock(Some(PIN)).unwrap();
    let id = d.pages(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].clone();
    let block = page(d)["blocks"][0]["id"].clone();
    let (tell, out) = channel();
    let lender = d.clone();
    std::thread::spawn(move || lender.with_client_lent(|_| -> Result<(), String> {
        tell.send(()).unwrap();
        loop { std::thread::park(); }
    }));
    out.recv().unwrap();
    let title = ask(d, json!({ "do": "edit", "page": id, "edits": [{ "do": "set_title", "title": "The first" }] }));
    let first = title.recv_timeout(Duration::from_secs(3));
    let text = ask(d, json!({ "do": "edit", "page": id, "edits": [{ "do": "set_text", "block": block, "text": "the second" }] }));
    let second = text.recv_timeout(Duration::from_secs(3));
    [matches!(first, Ok(Ok(_))), matches!(second, Ok(Ok(_)))]
}

fn both_there(d: &Device) {
    d.unlock(Some(PIN)).unwrap();
    let r = page(d);
    assert!(r.to_string().contains("The first"), "the first edit is gone: {r}");
    assert_eq!(r["blocks"][0]["text"], "the second", "the second edit is gone: {r}");
}

fn ended_by(why: Why) {
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    let answered = two_edits_under_a_hold(&d);
    d.lock(why);
    both_there(&d);
    assert_eq!(answered, [true, true], "an edit waited for the client");
}

#[test]
fn two_edits_under_a_hold_are_there_after_a_lock() {
    ended_by(Why::Asked);
}

#[test]
fn two_edits_under_a_hold_are_there_after_the_window_closed() {
    ended_by(Why::WindowClosed);
}

#[test]
fn two_edits_under_a_hold_are_there_after_the_process_was_killed() {
    if let Some(dir) = std::env::var_os(CHILD) {
        two_edits_under_a_hold(&alone(Path::new(&dir)));
        std::process::abort();
    }
    let tmp = tempfile::tempdir().unwrap();
    let test = "e2e_hold::two_edits_under_a_hold_are_there_after_the_process_was_killed";
    let ended = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", test]).env(CHILD, tmp.path()).output().unwrap();
    assert!(!ended.status.success(), "it was to be killed");
    both_there(&again(tmp.path()));
}

// whether the account's storage has this device's `nth` write of the page
fn stored(d: &Device, page: &Value, nth: u64) -> bool {
    let (doc, seq) = (format!(".commonty/pages/{}/u/", page.as_str().unwrap()), format!("/{nth:016}"));
    d.read_copy().unwrap().list().iter().any(|l| l.path.starts_with(&doc) && l.path.ends_with(&seq))
}

#[test]
fn an_edit_kept_under_a_hold_is_stored_by_the_next_sync() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let id = d.pages(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].clone();
    let block = page(&d)["blocks"][0]["id"].clone();
    let synced = |nth: u64| {
        // the app's uploader does this part
        d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        d.sync_now();
        let began = std::time::Instant::now();
        while !stored(&d, &id, nth) {
            assert!(began.elapsed() < Duration::from_secs(20), "the sync did not store the page");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    synced(1);
    let (tell, out) = channel();
    let (back, end) = channel::<()>();
    let lender = d.clone();
    let lent = std::thread::spawn(move || lender.with_client_lent(|_| {
        tell.send(()).unwrap();
        end.recv().map_err(|e| e.to_string())
    }));
    out.recv().unwrap();
    ask(&d, json!({ "do": "edit", "page": id, "edits": [{ "do": "set_text", "block": block, "text": "under the hold" }] })).recv_timeout(Duration::from_secs(3)).expect("the edit waited for the client").unwrap();
    back.send(()).unwrap();
    lent.join().unwrap().unwrap();
    assert!(!stored(&d, &id, 2), "stored already: the hold was none");
    synced(2);
}

// The disk takes nothing: the documents have the edit all the same. Once there
// is room, leaving the page and a lock keep it
#[test]
fn an_edit_a_full_disk_refused_is_there_after_a_lock_with_room_again() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    let (id, block) = a_page(&d);
    let full = Full::disk(tmp.path());
    let why = d.pages(&json!({ "do": "edit", "page": id, "edits": [{ "do": "set_text", "block": block, "text": "on a full disk" }] })).unwrap_err();
    assert!(why.contains("only in this window"), "{why}");
    drop(full);
    page(&d);
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(page(&d)["blocks"][0]["text"], "on a full disk");
}

// The window's own way (`each`): it hears that only writing is left, asks for
// that alone, and a process that ends right after has it
#[test]
fn the_window_hears_that_only_writing_is_left_and_asks_for_that() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    let (id, block) = a_page(&d);
    let send = |edits: Value| d.pages(&json!({ "do": "edit", "page": id, "each": true, "edits": edits })).unwrap();
    let full = Full::disk(tmp.path());
    let r = send(json!([{ "do": "set_text", "block": block, "was": "", "text": "typed" }]));
    assert!(r["done"] == 1 && r["unwritten"].is_string(), "{r}");
    assert!(send(json!([]))["unwritten"].is_string());
    drop(full);
    let r = send(json!([]));
    assert!(r["done"] == 0 && r["unwritten"].is_null(), "{r}");
    // the first is in, the second can never be, the third is not looked at
    let r = send(json!([{ "do": "set_title", "title": "In" }, { "do": "set_type", "block": "nope", "type": "bullet" }, { "do": "set_title", "title": "Later" }]));
    assert_eq!((&r["done"], &r["why"]), (&json!(1), &json!("NoSuchBlock")));
    std::mem::forget(d);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let r = page(&d);
    assert_eq!((&r["title"], &r["blocks"][0]["text"]), (&json!("In"), &json!("typed")));
}

// Text is never such an edit: for a block the app does not know it is taken,
// stands in the page, and a process that ends right after has it
#[test]
fn text_for_an_unknown_block_is_taken_and_stands_in_the_page() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    let (id, block) = a_page(&d);
    let r = d.pages(&json!({ "do": "edit", "page": id, "each": true, "edits": [{ "do": "set_text", "block": block, "was": "", "text": "typed" }, { "do": "set_text", "block": "nope", "text": "typ" }, { "do": "set_title", "title": "Later" }] })).unwrap();
    assert_eq!((&r["done"], &r["why"], &r["put"]), (&json!(3), &Value::Null, &json!(true)));
    std::mem::forget(d);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let r = page(&d);
    assert_eq!((&r["title"], &r["blocks"][0]["text"], &r["blocks"][1]["text"]), (&json!("Later"), &json!("typed"), &json!("typ")));
}

pub(crate) fn a_page(d: &Device) -> (Value, Value) {
    d.unlock(Some(PIN)).unwrap();
    let id = d.pages(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].clone();
    (id, page(d)["blocks"][0]["id"].clone())
}

// neither of Pages' files can be written while this is held
pub(crate) struct Full(Vec<std::path::PathBuf>);

impl Full {
    pub(crate) fn disk(dir: &Path) -> Full {
        let mut dirs = vec![dir.to_path_buf()];
        let mut at = None;
        while let Some(d) = dirs.pop() {
            if d.join("journal").is_file() { at = Some(d); break; }
            dirs.extend(std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()));
        }
        let at = at.expect("Pages' files");
        Full(["journal.tmp", "state.tmp"].map(|n| { std::fs::create_dir(at.join(n)).unwrap(); at.join(n) }).to_vec())
    }
}

impl Drop for Full {
    fn drop(&mut self) { for d in &self.0 { std::fs::remove_dir(d).unwrap(); } }
}
