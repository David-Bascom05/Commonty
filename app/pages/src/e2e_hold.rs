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

fn page(d: &Device) -> Value {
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
