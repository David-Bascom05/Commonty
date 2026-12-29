//! `--door-test`: what a locked app answers (docs/design/testing/device-core.md,
//! promise 1). The real page, isolation frame, capabilities, commands and
//! device, under Xvfb only (headless.rs), on a device of its own that holds
//! one marked file and reaches no network. Every call in the table is made
//! before any unlock and again after a lock:
//!
//! - a command not in `WHILE_LOCKED` (app/core) is refused with "locked";
//! - no answer to a locked app, and no refusal, carries the marker;
//! - every call is one the app knows (a stale row or a page sending a shape
//!   the app does not take fails);
//! - every call answers within CALL_MOST.
//!
//! Between the two, the device is unlocked with its PIN and the marker is
//! read back, so the two locked rounds cannot pass on an empty device; a
//! backup is made and put back too (backupstest.rs).
#[allow(unused_imports)]
use crate::services::prelude::*;
use commonty_app_core::commands::WHILE_LOCKED;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::Manager;

static ON: AtomicBool = AtomicBool::new(false);
static LOADED: AtomicBool = AtomicBool::new(false);
/// The page's reports: a call's number, whether it was answered, and what with
type Said = (u64, bool, String);
static SAID: (Mutex<Vec<Said>>, Condvar) = (Mutex::new(Vec::new()), Condvar::new());

const PIN: &str = "654321";
/// In a file's name and in its contents
const MARKER: &str = "door-marker-9c41";
const CALL_MOST: Duration = Duration::from_secs(10);

pub fn on() -> bool {
    ON.load(Ordering::SeqCst)
}

pub fn seen_status() {
    LOADED.store(true, Ordering::SeqCst);
}

pub fn start() {
    if !std::env::args().any(|a| a == "--door-test") {
        return;
    }
    ON.store(true, Ordering::SeqCst);
    commonty_app_device::outside::shut();
    commonty_git::local_only();
    // the control calls are to be refused for the lock: there is an address
    // to refuse to ask, where nothing listens
    commonty_app_device::signin::stand_in("controlUrl", "http://127.0.0.1:9");
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(90));
        eprintln!("door test: no verdict within ninety seconds");
        crate::testexit::end(1);
    });
}

fn fail(why: String) -> ! {
    eprintln!("door test: FAILED: {why}");
    crate::testexit::end(1);
}

/// A service that, asked to, does not finish forgetting until it is let:
/// meanwhile a lock is under way, for as long as the calls made in it take
struct Hold;

// whether the next forget is held, and whether one is held now
static HOLD: (Mutex<(bool, bool)>, Condvar) = (Mutex::new((false, false)), Condvar::new());

fn hold() -> std::sync::MutexGuard<'static, (bool, bool)> {
    HOLD.0.lock().unwrap_or_else(|e| e.into_inner())
}

impl Service for Hold {
    fn forget(&self, _: &Device, _: u64) {
        let mut h = hold();
        if !h.0 {
            return;
        }
        h.1 = true;
        HOLD.1.notify_all();
        // never past the lock's own wait, which would end the app
        let h = HOLD.1.wait_timeout_while(h, Duration::from_secs(8), |h| h.0);
        drop(h.unwrap_or_else(|e| e.into_inner()));
    }
}

/// A device set up before per-device keys (as agenttest's), with the marked
/// file in its storage, whose services are a port nothing listens on
pub fn device(dir: &Path) -> Device {
    use commonty_storage::client::Client;
    use commonty_storage::keys::Keys;
    let storage = dir.join(commonty_app_device::device::STORAGE);
    let keys = Keys::generate().unwrap_or_else(|e| fail(format!("keys: {e}")));
    let mut c = Client::create(&storage, "laptop", keys.clone()).unwrap_or_else(|e| fail(format!("storage: {e}")));
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&dir.join(b), &format!("r{i}"), &format!("h{i}"), b).unwrap_or_else(|e| fail(format!("a box: {e}")));
    }
    c.put(&format!("{MARKER}.txt"), MARKER.as_bytes()).unwrap_or_else(|e| fail(format!("the marked file: {e}")));
    c.save().unwrap_or_else(|e| fail(format!("storage: {e}")));
    drop(c);
    for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] {
        let _ = std::fs::remove_file(storage.join(f));
    }
    std::fs::write(storage.join("key"), keys.master()).unwrap_or_else(|e| fail(e.to_string()));
    let bound = commonty_app_device::signin::Bound { username: "ann".into(), account: "5a".repeat(32), joining: false, guest: false };
    commonty_app_device::signin::write_bound(dir, &bound).unwrap_or_else(|e| fail(e));
    let nowhere = "http://127.0.0.1:9";
    let cfg = || commonty_app_device::signin::Config {
        transport: std::sync::Arc::new(commonty_accounts::transport::Http::new(nowhere)),
        owner: Some([7; 32]),
        admins: Vec::new(),
        boxes: Vec::new(),
        mail_url: None,
        mail_keys: Vec::new(),
        names_key: None,
        users_url: None,
        storage_url: None,
        storage_key: None,
        transport_relays: Vec::new(),
        domain: "commonty.org".into(),
    };
    hooks::register("door-test", &Hold);
    let open = || Device::with_parts(dir, Box::new(commonty_app_keystore::FileStore::new(dir.join("keys"))), cfg(), None, None);
    // the first unlock of such a device makes its key under the PIN given
    let first = open();
    first.unlock_now(Some(PIN), &|_| Ok(())).unwrap_or_else(|e| fail(format!("the first unlock: {e}")));
    first.lock(commonty_app_core::lock::Why::Asked);
    drop(first);
    open()
}

/// The page's report of a call, through `set_setting`
pub fn said(name: &str, value: &Value) -> bool {
    if !on() || name != "door-test" {
        return false;
    }
    let answer = (value["n"].as_u64().unwrap_or(0), value["ok"] == true, value["text"].as_str().unwrap_or_default().to_string());
    SAID.0.lock().unwrap_or_else(|e| e.into_inner()).push(answer);
    SAID.1.notify_all();
    true
}

/// The page's report itself, which passes the locked app's gate
pub fn report(command: &str, payload: &tauri::ipc::InvokeBody) -> bool {
    let tauri::ipc::InvokeBody::Json(args) = payload else { return false };
    on() && command == "set_setting" && args["name"] == "door-test"
}

fn parsed(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| fail(format!("a row: {text}: {e}")))
}

/// Each call the window can make, as the page makes it: the command and its
/// arguments. A new command, or a new action of one, needs a row (the tests
/// below)
pub fn calls() -> Vec<(&'static str, Value)> {
    let key = "ab".repeat(32);
    let id = "cd".repeat(16);
    let pin = "000000";
    let mut all = vec![
        ("status", json!({})),
        ("explain", json!({ "text": "x" })),
        ("emoji", json!({ "action": { "do": "list" } })),
        ("emoji", json!({ "action": { "do": "pictures", "ids": [id] } })),
        ("emoji", json!({ "action": { "do": "add", "name": "party", "base64": "" } })),
        ("emoji", json!({ "action": { "do": "rename", "id": id, "name": "party" } })),
        ("emoji", json!({ "action": { "do": "remove", "id": id } })),
        ("buckets", json!({ "action": { "do": "list" } })),
        ("buckets", json!({ "action": { "do": "make", "name": "my-backups" } })),
        ("buckets", json!({ "action": { "do": "forget", "name": "my-backups" } })),
        ("buckets", json!({ "action": { "do": "waiting" } })),
        ("buckets", json!({ "action": { "do": "answer", "id": 1, "yes": true } })),
        ("buckets", json!({ "action": { "do": "publish", "name": "my-backups", "host": "files.example", "listing": false } })),
        ("buckets", json!({ "action": { "do": "unpublish", "name": "my-backups" } })),
        ("api_keys", json!({ "action": { "do": "list" } })),
        ("api_keys", json!({ "action": { "do": "key", "name": "x", "buckets": { "names": ["my-backups"], "under": "", "may": "read" } } })),
        ("api_keys", json!({ "action": { "do": "key", "name": "x", "repos": { "names": ["x"] } } })),
        ("api_keys", json!({ "action": { "do": "replace", "id": id } })),
        ("api_keys", json!({ "action": { "do": "stop", "id": id } })),
        ("git_save", json!({ "action": { "do": "publicSave", "owner": "bo", "repo": "x", "oid": "ab".repeat(32), "name": "a.pdf" } })),
        ("git_add", json!({ "action": { "do": "releaseAdd", "repo": "x", "tag": "v1" } })),
        ("git_save", json!({ "action": { "do": "bytes", "repo": "x", "ref": "main", "path": "a.pdf" } })),
        ("files", json!({ "action": { "do": "list" } })),
        ("files", json!({ "action": { "do": "trash" } })),
        ("files", json!({ "action": { "do": "newFolder", "name": "x" } })),
        ("files", json!({ "action": { "do": "newSheet", "name": "x.xlsx" } })),
        ("files", json!({ "action": { "do": "rename", "name": format!("{MARKER}.txt"), "to": "x" } })),
        ("files", json!({ "action": { "do": "move", "names": [format!("{MARKER}.txt")], "to": "x" } })),
        ("files", json!({ "action": { "do": "moveBack", "names": [[format!("{MARKER}.txt"), "x"]] } })),
        ("files", json!({ "action": { "do": "delete", "names": [format!("{MARKER}.txt")] } })),
        ("files", json!({ "action": { "do": "putBack", "items": [{ "name": "x", "version": "1.1" }], "folders": [] } })),
        ("files", json!({ "action": { "do": "star", "names": ["notes.txt"], "on": true } })),
        ("files", json!({ "action": { "do": "download", "names": ["notes.txt"] } })),
        ("files", json!({ "action": { "do": "downloadRetry" } })),
        ("files", json!({ "action": { "do": "downloadStop" } })),
        ("files", json!({ "action": { "do": "copy", "names": ["notes.txt"], "to": "" } })),
        ("files", json!({ "action": { "do": "versions", "name": "notes.txt" } })),
        ("files", json!({ "action": { "do": "search", "query": "rent" } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "open", "name": "Budget.xlsx", "sum": 1 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "look", "session": 1, "sheet": "Budget", "row": 0, "column": 0, "order": "mdy", "now": 46382.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "set", "session": 1, "sheet": "Budget", "cells": [[0, 0, "1"]], "order": "mdy", "now": 46382.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "copy", "session": 1, "sheet": "Budget", "area": [0, 0, 0, 0], "cut": false } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "paste", "session": 1, "sheet": "Budget", "area": [0, 0, 0, 0], "now": 46382.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "fill", "session": 1, "sheet": "Budget", "area": [0, 0, 1, 0], "across": false, "now": 46382.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "series", "session": 1, "sheet": "Budget", "area": [0, 0, 1, 0], "to": [0, 0, 5, 0], "other": false, "now": 46382.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "find", "session": 1, "sheet": "Budget", "what": "rent", "case": false, "whole": false, "order": "mdy", "now": 46382.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "replace", "session": 1, "sheet": "Budget", "cells": [[1, 0]], "what": "rent", "with": "Home", "case": false, "whole": false, "order": "mdy", "now": 46382.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "dress", "session": 1, "sheet": "Budget", "area": [0, 0, 0, 0], "look": { "bold": true } } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "lines", "session": 1, "sheet": "Budget", "columns": false, "at": 0, "count": 1, "gone": false, "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "sort", "session": 1, "sheet": "Budget", "area": [0, 0, 0, 0], "column": 0, "down": false, "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "filtering", "session": 1, "sheet": "Budget", "area": [0, 0, 0, 0], "column": 0 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "filter", "session": 1, "sheet": "Budget", "area": [0, 0, 5, 1], "column": 0, "keep": { "texts": ["a"], "blank": false, "days": [] }, "hidden": [[1, 2]], "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "size", "session": 1, "sheet": "Budget", "columns": true, "sizes": [[0, 1, 90.5]], "hidden": null, "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "add", "session": 1, "sheet": "Budget", "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "rename", "session": 1, "sheet": "Budget", "name": "Plan", "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "move", "session": 1, "sheet": "Budget", "before": null, "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "merge", "session": 1, "sheet": "Budget", "area": [0, 0, 1, 1], "how": "center", "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "freeze", "session": 1, "sheet": "Budget", "rows": 1, "columns": 0, "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "chart", "session": 1, "sheet": "Budget", "area": [0, 0, 4, 1], "kind": "columns", "place": [8, 0.0, 1, 0.0, 15, 0.0, 16, 0.0], "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "chartPut", "session": 1, "sheet": "Budget", "chart": "rId1", "place": [8, 0.0, 1, 0.0, 15, 0.0, 16, 0.0], "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "chartDelete", "session": 1, "sheet": "Budget", "chart": "rId1", "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "note", "session": 1, "sheet": "Budget", "row": 1, "column": 2, "text": "So?", "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "chartTitle", "session": 1, "sheet": "Budget", "chart": "rId1", "text": "Rent", "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "chartKind", "session": 1, "sheet": "Budget", "chart": "rId1", "kind": "pie", "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "delete", "session": 1, "sheet": "Budget", "now": 46000.5 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "undo", "session": 1 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "redo", "session": 1 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "save", "session": 1 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "kept", "name": "Budget.xlsx" } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "typing", "session": 1, "sheet": "Budget", "row": 1, "column": 0, "text": "Ho" } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "discard", "session": 1 } } })),
        ("files", json!({ "action": { "do": "sheet", "ask": { "do": "close", "session": 1 } } })),
        ("files", json!({ "action": { "do": "restore", "name": "notes.txt", "version": "1.1" } })),
        ("files", json!({ "action": { "do": "uploads" } })),
        ("files", json!({ "action": { "do": "pick", "to": "", "folders": false } })),
        ("files", json!({ "action": { "do": "dropped", "to": "" } })),
        ("files", json!({ "action": { "do": "readers", "names": ["notes.txt"], "space": "00" } })),
        ("files", json!({ "action": { "do": "share", "names": ["notes.txt"], "space": "00" } })),
        ("files", json!({ "action": { "do": "who", "items": [{ "thing": "00", "name": "notes.txt" }], "space": "00" } })),
        ("files", json!({ "action": { "do": "answer", "id": 1, "how": "both" } })),
        ("files", json!({ "action": { "do": "retry", "id": 1 } })),
        ("files", json!({ "action": { "do": "pause", "on": true } })),
        ("files", json!({ "action": { "do": "stop", "id": null } })),
        ("tv", json!({ "action": { "do": "shows" } })),
        ("tv", json!({ "action": { "do": "step" } })),
        ("tv", json!({ "action": { "do": "films" } })),
        ("tv", json!({ "action": { "do": "subtitles", "item": id } })),
        ("tv", json!({ "action": { "do": "albums" } })),
        ("tv", json!({ "action": { "do": "stopVideo" } })),
        ("tv", json!({ "action": { "do": "stop" } })),
        ("tv", json!({ "action": { "do": "lock" } })),
        ("tv", json!({ "action": { "do": "unlock", "pin": pin } })),
        ("files", json!({ "action": { "do": "place", "id": "x", "to": "again" } })),
        ("files", json!({ "action": { "do": "name", "space": "00", "names": [{ "thing": "00", "from": "notes.txt", "to": "x" }] } })),
        ("files", json!({ "action": { "do": "bin", "space": "00", "items": [{ "thing": "00", "name": "notes.txt" }] } })),
        ("files", json!({ "action": { "do": "acrossReaders", "space": "00", "items": [{ "thing": "00", "name": "notes.txt" }], "to": "00" } })),
        ("files", json!({ "action": { "do": "across", "space": "00", "items": [{ "thing": "00", "name": "notes.txt" }], "to": "00" } })),
        ("files", json!({ "action": { "do": "acrossBack", "ids": ["00"] } })),
        ("files", json!({ "action": { "do": "unbin", "space": "00", "items": [{ "thing": "00", "name": "notes.txt" }] } })),
        ("here", json!({ "action": { "do": "list" } })),
        ("here", json!({ "action": { "do": "size", "things": [{ "app": "files", "id": format!("{MARKER}.txt"), "title": "x" }] } })),
        ("here", json!({ "action": { "do": "keep", "things": [{ "app": "files", "id": format!("{MARKER}.txt"), "title": "x" }] } })),
        ("here", json!({ "action": { "do": "letGo", "things": [{ "app": "files", "id": format!("{MARKER}.txt"), "title": "x" }] } })),
        ("files", json!({ "action": { "do": "seen" } })),
        ("list_things", json!({})),
        ("list_things", json!({ "space": "" })),
        ("open_thing", json!({ "name": format!("{MARKER}.txt"), "namespace": null })),
        ("open_pdf", json!({ "name": format!("{MARKER}.pdf"), "room": [900, 1] })),
        ("open_mail_pdf", json!({ "id": key, "index": 0 })),
        ("open_git_pdf", json!({ "repo": "x", "at": "main", "path": "a.pdf", "room": null })),
        ("file_token", json!({})),
        ("unlock", json!({ "pin": pin })),
        ("lock", json!({})),
        ("leave", json!({ "holds": false, "go": null })),
        ("network_off", json!({})),
        ("activity", json!({})),
        ("notices", json!({ "action": { "do": "pressed" } })),
        ("notices", json!({ "action": { "do": "screen", "app": "mail" } })),
        ("set_setting", json!({ "name": "idleMinutes", "value": 30 })),
        ("my_boxes", json!({})),
        ("rename_box", json!({ "id": key, "name": "x" })),
        ("remove_box", json!({ "id": key })),
        ("add_box", json!({ "id": "home" })),
        ("storage_usage", json!({})),
        ("try_now", json!({})),
        ("change_pin", json!({ "pin": pin, "newPin": "111111" })),
        ("scan_code", json!({})),
        ("opened_code", json!({})),
        ("opened_note", json!({})),
    ];
    let ways = [
        json!({ "way": "hold", "invite": "AB-CD", "name": "ann" }),
        json!({ "way": "prepare" }),
        json!({ "way": "create", "pin": pin, "check": "a b" }),
        json!({ "way": "guest", "display": "ann", "pin": pin }),
        json!({ "way": "join", "name": "ann", "pin": pin }),
        json!({ "way": "poll", "pin": pin }),
        json!({ "way": "recovery", "name": "ann", "key": "x", "pin": pin }),
        json!({ "way": "securityKey", "name": "ann", "pin": pin, "keyPin": null }),
        json!({ "way": "nativePasskey", "name": "ann", "pin": pin }),
        json!({ "way": "password", "name": "ann", "password": "x", "pin": pin }),
        json!({ "way": "add", "code": null, "pin": pin }),
        json!({ "way": "screenLock" }),
        json!({ "way": "stop" }),
    ];
    all.extend(ways.into_iter().map(|way| ("sign_in", json!({ "way": way }))));
    let manage = [
        json!({ "do": "approve", "code": "x" }),
        json!({ "do": "offer" }),
        json!({ "do": "read", "code": "x" }),
        json!({ "do": "watch" }),
        json!({ "do": "allow" }),
        json!({ "do": "deny" }),
        json!({ "do": "revoke", "key": key, "pin": pin }),
        json!({ "do": "tvs" }),
        json!({ "do": "removeTv", "key": key }),
        json!({ "do": "tvPin", "key": key, "pin": pin }),
        json!({ "do": "tvPhotos", "key": key, "albums": ["a".repeat(32)] }),
        json!({ "do": "addSecurityKey", "pin": pin, "keyPin": null }),
        json!({ "do": "addPasskey", "pin": pin }),
        json!({ "do": "setPassword", "password": "long enough a password", "pin": pin }),
        json!({ "do": "newRecovery", "key": "x", "pin": pin }),
        json!({ "do": "replaceRecovery", "check": "x" }),
        json!({ "do": "checkRecovery", "key": "x" }),
        json!({ "do": "testRecovery", "key": "x" }),
        json!({ "do": "askRecovery", "pin": pin }),
        json!({ "do": "confirmAskRecovery", "check": "x" }),
        json!({ "do": "cancelAskRecovery", "pin": pin }),
        json!({ "do": "finishAskRecovery", "key": "x", "pin": pin }),
        json!({ "do": "finishRecovery", "old": "x", "new": "y", "pin": pin }),
        json!({ "do": "decideRemoval", "key": key, "recovery": "x", "remove": true, "pin": pin }),
        json!({ "do": "renewWithRecovery", "recovery": "x", "pin": pin }),
        json!({ "do": "disputeRemoval", "key": key, "pin": pin }),
        json!({ "do": "closeAccount", "recovery": "x", "pin": pin }),
        json!({ "do": "restoreAccount", "pin": pin }),
        json!({ "do": "exportAll", "pin": pin }),
    ];
    all.extend(manage.into_iter().map(|a| ("manage", json!({ "action": a }))));
    let mail = [
        json!({ "do": "list", "filter": { "unread": true } }),
        json!({ "do": "takeIn" }),
        json!({ "do": "open", "id": id }),
        json!({ "do": "mark", "id": id, "read": true, "spam": null }),
        json!({ "do": "markAll", "ids": [id], "archived": true }),
        json!({ "do": "label", "ids": [id], "label": "x", "on": true }),
        json!({ "do": "star", "ids": [id], "on": true }),
        json!({ "do": "send", "to": "bo", "subject": "x", "body": "x" }),
        json!({ "do": "people" }),
        json!({ "do": "attach" }),
        json!({ "do": "attachDropped" }),
        json!({ "do": "attachPasted", "pasted": [{ "name": "a.png", "base64": "YQ==" }] }),
        json!({ "do": "drafts" }),
        json!({ "do": "draftOpen", "id": id }),
        json!({ "do": "draftSave", "id": id, "text": {}, "on": null, "now": true }),
        json!({ "do": "draftRemove", "draft": { "id": id, "stamp": "1" } }),
        json!({ "do": "draftKeepOpen", "open": null }),
        json!({ "do": "checkSend", "to": "bob", "subject": "x", "body": "y" }),
        json!({ "do": "draftLastOpen" }),
        json!({ "do": "save", "id": id, "index": 0 }),
        json!({ "do": "saveAll", "id": id }),
        json!({ "do": "look", "id": id, "index": 0 }),
        json!({ "do": "openLink", "id": id, "index": 0 }),
        json!({ "do": "pictures", "id": id }),
        json!({ "do": "print", "id": id, "when": "x", "pictures": true }),
        json!({ "do": "aliases" }),
        json!({ "do": "makeAlias", "name": "shop.k7d2" }),
        json!({ "do": "switchAlias", "name": "shop.k7d2", "on": false }),
        json!({ "do": "forward", "id": id }),
        json!({ "do": "draftHold", "id": id, "held": true }),
        json!({ "do": "sendWaiting", "but": [] }),
        json!({ "do": "outside" }),
        json!({ "do": "openedSize" }),
        json!({ "do": "clearOpened" }),
        json!({ "do": "move", "moves": [{ "ids": [id], "to": "x" }] }),
        json!({ "do": "folderMake", "name": "x", "within": null }),
        json!({ "do": "folderRename", "folder": "x", "name": "y" }),
        json!({ "do": "folderRemove", "folder": "x" }),
        json!({ "do": "rules" }),
        json!({ "do": "ruleSave", "id": null, "rule": { "from": "bo", "archive": true } }),
        json!({ "do": "ruleRemove", "id": "x" }),
        json!({ "do": "ruleLook", "rule": { "from": "bo", "archive": true } }),
        json!({ "do": "ruleRun", "rule": { "from": "bo", "archive": true } }),
        json!({ "do": "ruleUndo", "run": 1 }),
        json!({ "do": "bringOld" }),
        json!({ "do": "bringFrom", "address": "a@example.invalid", "password": "x", "server": null }),
        json!({ "do": "oldState" }),
        json!({ "do": "stopOld" }),
        json!({ "do": "labelColour", "label": "x", "colour": null }),
        json!({ "do": "labelPut", "label": "x", "before": null }),
        json!({ "do": "signature" }),
        json!({ "do": "signatureSave", "text": "x" }),
        json!({ "do": "signatureDrop", "text": "x" }),
        json!({ "do": "groups" }),
        json!({ "do": "groupSave", "id": null, "name": "x", "people": ["bob"] }),
        json!({ "do": "groupDelete", "id": id }),
        json!({ "do": "snooze", "emails": [{ "ids": [id], "until": 1 }] }),
        json!({ "do": "sendLater", "id": id, "when": 1 }),
        json!({ "do": "sendSoon", "id": id, "confirm": {} }),
    ];
    all.extend(mail.into_iter().map(|a| ("mail", json!({ "action": a }))));
    let admin = [
        json!({ "do": "members" }),
        json!({ "do": "invites" }),
        json!({ "do": "invite", "email": "a@example.com" }),
        json!({ "do": "cancelInvite", "key": key }),
        json!({ "do": "makeAdmin", "key": key }),
        json!({ "do": "makeMember", "key": key }),
        json!({ "do": "remove", "key": key }),
        json!({ "do": "extendExport", "key": key, "deadline": 1 }),
        json!({ "do": "removeDeclared", "key": key }),
    ];
    all.extend(admin.into_iter().map(|a| ("admin", json!({ "action": a }))));
    let agent = [
        json!({ "do": "state" }),
        json!({ "do": "turnOn" }),
        json!({ "do": "turnOff" }),
        json!({ "do": "answer", "id": 1, "allow": true }),
        json!({ "do": "service", "name": "git", "on": true }),
        json!({ "do": "level", "key": "ab".repeat(16), "service": "git", "level": "all" }),
        json!({ "do": "stop", "key": "ab".repeat(16) }),
    ];
    all.extend(agent.into_iter().map(|a| ("agent", json!({ "action": a }))));
    // these take their arguments by name and pass over the rest: each row
    // gets every one, well formed, so a refusal is for the lock, not the row
    let fields = concat!(
        r#"{"server":"s","invited":[],"managers":[],"name":"shop.internal","port":80,"local":40000,"on":true,"#,
        r#""code":"K7D2P","change":"x","repo":"me/x","branch":"main","workflow":"ci","job":"x","app":"games","ids":[],"keys":["mail"],"#,
        r#""game":"x","settings":{},"placement":"mine","text":"x","q":"x","after":0,"line":"x","image":"nixos","cores":2,"memory":4,"disk":32,"#,
        r#""where":"mine","what":"folders","view":"timeline","month":202512,"dpr":1,"fit":"800x600","px":16,"x":0,"y":0,"at":0,"#,
        r#""rung":"view","days":30,"source":"takeout","show":false,"folder":false,"to":"y","answer":"x","url":"https://example.invalid/","#,
        r#""pin":"654321","token":"x","file":"","session":"x","grantee":"bo","waitDays":7,"item":{"type":1,"name":"x"},"data":"","#,
        r#""section":"private","page":"x","block":"x","row":"x","column":"x","value":"x","title":"x","icon":"x","type":"text","prop":"x"}"#,
    );
    let mut fields: Value = serde_json::from_str(fields).unwrap_or_else(|e| fail(format!("the rows' fields: {e}")));
    for (name, value) in [("id", &id), ("key", &key), ("who", &key), ("album", &id), ("person", &key), ("org", &id)] {
        fields[name] = json!(value);
    }
    let by_do: &[(&str, &[&str])] = &[
        ("pages", &[
            "open", "read", "behind", "people", "writers", "edited", "share", "share_ready", "unshare", "add_page", "edit", "undo", "redo", "export", "export_signs", "export_place", "export_open", "export_show", "open_link", "import", "history", "history_view", "history_put_back", "history_restore", "import_plan", "import_page", "import_enex",
            "duplicate", "comment_add", "comment_reply", "line_name", "comment_resolve", "comment_edit", "comment_delete", "comment_react", "comment_list", "db_read", "db_edit", "search", "move_page", "move_lines", "put_template",
            "delete_page", "deleted", "put_back", "prefs_read", "prefs", "html", "markdown", "set_title", "set_icon", "set_text", "mark", "set_type", "set_prop",
            "add_block", "split", "merge", "delete_block", "move_block", "add_row", "delete_row", "put_back_row", "set_cell", "add_column", "set_column", "remove_column", "put_back_column", "set_view", "db_deleted",
            "add_table", "add_col", "open_row", "form_add", "form_set", "own_form", "unsync", "from_form", "copy_blocks", "keep_lines", "fill", "move_row", "move_col",
            "links_to", "reminders", "link", "files", "file_put", "file_show", "file_add", "file_dropped", "file_save", "take_own", "star", "set_look", "emoji_use", "web_preview", "live",
        ]),
        ("pdf", &["info", "unlock", "lock", "unlocked", "lighter", "text", "links", "contents", "comments", "openLink", "search", "marks", "words", "lay", "fields", "totals", "typed", "retype", "shiftable", "shift", "arrange", "delete", "save", "redact", "redacted", "extract", "addable", "past", "add", "parts", "runs", "details", "layers", "layer", "blanks", "edges", "bared", "mended", "flat", "sheets", "album", "each", "numberable", "numbered", "asPicture", "attached", "attach", "detach", "attachment", "places", "compare", "compareLook", "pictures", "picture", "pickPicture", "copy", "close"]),
        ("passwords", &[
            "earlier", "compare", "settle", "status", "turn", "setUp", "fingerprint", "trust", "unlock", "approve", "refuse", "signOut", "close", "authorityFile", "remove",
            "openSite", "items", "save", "trash", "purge", "importPreview", "importRun", "export", "exportZip", "sharedSave", "sharedTrash", "sharedDelete",
            "sharedMove", "sharedPlaces", "sharedRefresh", "sharedNew", "sharedPeople", "sharedInvite", "sharedUninvite",
            "attachmentAdd", "attachmentGet", "attachmentDelete", "sends", "sendSave", "sendDelete", "emergency", "emergencyGrant",
            "emergencyRefuse", "emergencyEnd", "folder", "deleteFolder", "draftKeep", "draftRead", "draftDrop", "madeKeep", "madeUsed", "madeRead", "madeClear", "copy", "checks", "leaks",
        ]),
        ("control", &["claim", "joined", "change", "publishKey", "adminBoxes", "adminBoxesKept", "removeBox", "runJob", "stopJob", "collectJobs", "claimTicket", "completeClaims"]),
        ("projects", &[
            "addCost", "addField", "addLabel", "alarms", "aside", "comment", "create", "csv", "cycles", "delete", "deleteComment", "deleteCost",
            "deleteView", "draft", "editComment", "editField", "editTime", "exportTeam", "gantt", "gitFollow", "gitIssues", "gitPulls", "guests", "gitRepos",
            "home", "importApi", "importApply", "importRead", "inbox", "issue", "issueLinks", "label", "library", "link", "linkFromGit", "linkedFromGit", "list", "logTime",
            "milestone", "money", "move", "moveIssue", "moveTeam", "mute", "newProject", "newTeam", "note", "notifySettings", "openSite", "pickIssues", "picture", "pictureShow", "postUpdate", "editUpdate", "deleteUpdate", "answerUpdate", "project",
            "projectLinks", "putBack", "react", "remind", "readAll", "redo", "relate", "report", "resolve", "resource", "restore", "roadmap", "save", "saveView", "schedule", "search", "set", "setBudget",
            "setCalendar", "setCapacity", "setCloses", "setCustom", "setExtras", "setGitFollow", "setProject", "setRate", "setReach", "shape",
            "issueTemplate", "projectTemplate", "favourite", "initiative", "setTeam", "subscribe", "subscribeProject", "team", "template", "time", "timer", "timerStart", "timerStop", "triage", "undo", "unlink",
            "unrelate", "workload",
        ]),
        ("control", &["claim", "joined", "change", "publishKey", "adminBoxes", "adminBoxesKept", "removeBox", "runJob", "collectJobs", "claimTicket", "completeClaims"]),
        ("ai", &[
            "state", "set", "models", "get", "stop", "pause", "removeModel", "addKey", "removeKey", "addApp", "revokeApp", "endpoint", "voice", "warm", "read", "readStop", "voices", "say", "hush",
            "chatgptSignIn", "chatgptCancel", "chatgptAccept", "chatgptSignOut", "chatgptSeen", "openSource", "readFile", "dropped", "keep", "shareSee", "share",
            "chats", "open", "send", "rename", "pin", "delete", "draft", "drafted",
            "memoryAdd", "memoryEdit", "memoryDelete", "memoryClear", "memoryTo",
            "project", "projectSet", "projectFile", "projectFileOff", "projectDelete",
            "boxOn", "boxOff", "boxGet", "boxStop", "boxRemove",
        ]),
        ("apps", &["read", "set", "order", "stop"]),
        ("crash", &["next", "send", "discard", "always"]),
        ("backups", &[
            "view", "estimate", "start", "pause", "resume", "cancel", "dismiss", "browse", "search", "versions", "restore",
            "delete", "undelete", "settings", "suggest", "chooseFolders", "addFolders",
        ]),
        ("network", &["status", "forward", "unforward", "system", "stays", "staysTold", "invites", "home", "homeScan", "homeSwitch", "wayOuts", "wayOutAllow", "wayOut", "wayOutSignIn"]),
        ("nas", &["all", "begin", "waiting", "allow", "set", "remove", "list", "save"]),
        ("computers", &["list", "known", "create", "now", "access", "allowance", "terminal", "terminalHere", "terminalTake", "terminalType", "terminalSize", "terminalClose", "start", "stop", "restart", "rebuild", "restore", "delete", "purge"]),
        ("games", &["servers", "server", "create", "configure", "schedule", "console", "command", "say", "modSearch", "modInstall", "modAdd", "modCode", "backupNow", "rollBack", "download", "start", "stop", "delete", "purge", "revoke", "ban", "kick", "modRemove", "modSwitch", "modPage", "modPick", "modDropped", "modOrder", "rebuild", "invite", "manager", "resize", "upload", "dont-wait", "keep", "agree"]),
        ("guests", &["list", "create", "revoke", "chipIn", "takeBack", "join", "leave"]),
        ("photos", &[
            "session", "open", "month", "named", "ahead", "deep", "deepDone", "shot", "pixels", "edits", "draft", "colours", "colourUsed", "colourSave", "colourForget", "summary", "details", "places", "textLayer", "mapStatus", "mapCopyright", "add", "download",
            "openHidden", "closeHidden", "favourite", "hide", "trash", "restore", "caption", "edit", "trashKept", "trashDays", "emptyTrash", "albums",
            "albumNew", "albumAdd", "albumRemove", "albumDelete", "backupView", "backupRemove", "backupAdd", "backupNow", "importState",
            "importClear", "importPick", "importStart", "sharedList", "sharedOpen", "sharedRefresh", "sharedSync", "sharedNew",
            "sharedAdd", "sharedRemove", "sharedMembers", "sharedInvite", "sharedUninvite",
        ]),
        ("music", &[
            "open", "named", "refresh", "status", "play", "enqueue", "control", "outputs", "castStart", "castStatus", "castDo", "castStop", "lyrics", "lookup", "lookupState",
            "prefs", "listening", "timesPlayed", "forgetListening", "sound", "radio", "remove", "restore", "trash", "emptyTrash", "notSentSeen", "importPick", "importState", "foldersView", "foldersAdd", "foldersRemove", "foldersNow", "playlistPick", "playlistRead", "playlistSave", "playlist",
            "podcasts", "podcastSearch", "podcastShow", "podcastFollow", "podcastList", "podcastPlay", "podcastWarm", "podcastPlace",
            "archiveSearch", "archiveItem", "archiveWarm", "archiveCover", "podcastCover", "podcastEpisode", "podcastChapters", "serverCover", "archivePlay", "queued", "catalogueHome", "catalogueSave", "catalogueRow", "catalogueSearch", "catalogueSuggest", "catalogueRecent", "catalogueAlbum", "catalogueArtist", "catalogueWarm", "cataloguePlay",
            "servers", "serverAdd", "serverRemove", "serverBrowse", "serverAlbum", "serverPlay", "serverWarm", "subsonic",
        ]),
        ("movies", &[
            "open", "refresh", "warm", "lookup", "download", "importPick", "importDropped", "importRun", "importSaid", "goneSaid", "convert", "convertStop",
            "castFind", "castStart", "castState", "castStop", "castAbort", "castControl", "castForget", "subtitle", "words", "setUp", "title", "downloads", "downloadRemove", "prefs", "place", "rate",
            "list", "trash", "trashed", "restore", "rename", "together", "still", "named",
        ]),
        ("dictation", &[
            "models", "pause", "download", "start", "stop", "talk", "talked", "transcribe", "cancel", "dropKept", "taken", "leaveTaken", "armTaken", "writeTaken", "writeBack", "note", "retry", "status", "level", "setShortcut", "dropShortcut",
            "state", "setAccount", "setDevice", "setVocabulary", "history", "deleteHistory", "correct", "learnFrom", "learn", "dontLearn", "unlearn", "clearHistory", "library", "keepNotes", "put", "remove",
        ]),
        ("translate", &["state", "set", "warm", "start", "stop", "again", "phrase", "clear", "leave", "voiceSettings", "micSettings", "download", "add", "cancel", "delete", "save", "write", "open", "tell"]),
    ];
    for (command, dos) in by_do {
        for d in *dos {
            let mut action = fields.clone();
            action["do"] = json!(d);
            all.push((command, json!({ "action": action })));
        }
    }
    // Monty's are typed: each with its own fields
    let face = r#"{"do":"face","visible":true,"idle_s":0,"panel_open":false,"point_running":false,"modal":false,"form_focus":false,"other_app_front":false,"reduced_motion":false,"minute":0,"month":1,"dom":1,"day":0}"#;
    let monty = [
        r#"{"do":"send","text":"x"}"#, r#"{"do":"press","id":1}"#, r#"{"do":"answer","ask_id":1,"choice":"x"}"#, r#"{"do":"close"}"#,
        r#"{"do":"memory_list"}"#, r#"{"do":"memory_edit","id":"1","text":"x"}"#, r#"{"do":"memory_delete","id":"1"}"#,
        r#"{"do":"memory_delete_all"}"#, r#"{"do":"memory_switch","on":true}"#, r#"{"do":"shown"}"#, r#"{"do":"tuck"}"#, r#"{"do":"untuck"}"#, r#"{"do":"open"}"#, r#"{"do":"stop"}"#, r#"{"do":"who"}"#, r#"{"do":"did","ask_id":1,"ok":true}"#, face,
    ];
    all.extend(monty.iter().map(|a| ("monty", json!({ "action": parsed(a) }))));
    let rewrite = [r#"{"do":"who"}"#, r#"{"do":"change","text":"it are late","say":"grammar","by":"own"}"#, r#"{"do":"stop"}"#];
    all.extend(rewrite.iter().map(|a| ("rewrite", json!({ "action": parsed(a) }))));
    // Git's and organisations' actions are typed: exactly their fields,
    // grouped by shape, every value one the window's edge takes
    let repo = |d: &str, more: &str| format!(r#"{{"do":"{d}","repo":"x"{more}}}"#);
    let mut git: Vec<String> = ["repos", "library", "libraryPicker"].iter().map(|d| format!(r#"{{"do":"{d}"}}"#)).collect();
    git.extend(
        ["repo", "refresh", "branches", "tags", "tree", "readme", "commits", "last", "paths", "describe", "create", "delete", "runs", "releases", "releaseNew", "packages", "images", "caches", "cacheDelete", "actions", "actionUpdates", "issues"]
            .iter()
            .map(|d| repo(d, if *d == "releaseNew" { r#","tag":"v1""# } else { "" })),
    );
    let commit = "1".repeat(40);
    git.extend([
        repo("blob", r#","path":"a""#),
        repo("archive", r#","format":"zip""#),
        repo("bytes", r#","path":"a""#),
        repo("bytes", r#","path":"a.step","shapes":true"#),
        repo("commit", &format!(r#","id":"{commit}""#)),
        repo("visibility", r#","public":true"#),
        repo("rename", r#","to":"y""#),
        repo("newBranch", r#","name":"b","from":"main""#),
        repo("deleteBranch", r#","name":"b""#),
        repo("runDelete", r#","run":"a1""#),
        repo("workflows", ""),
        repo("runWorkflow", r#","workflow":"ci.yml""#),
        repo("runSave", r#","run":"a1","name":"a""#),
        repo("releaseDelete", r#","tag":"v1""#),
        repo("releaseAdd", r#","tag":"v1""#),
        repo("releaseRemove", r#","tag":"v1","name":"a""#),
        repo("releaseSave", r#","tag":"v1","name":"a""#),
        repo("libraryAdd", r#","path":"a","ref":"main","visibility":"me""#),
        repo("packageDelete", r#","kind":"npm","name":"a","version":"1""#),
        repo("packageSave", r#","kind":"npm","name":"a","version":"1","file":"a.tgz""#),
        repo("actionUpdate", &format!(r#","uses":"a/b@v1","to":"{commit}""#)),
        repo("actionAdd", r#","uses":"a/b@v1""#),
        repo("issue", r#","number":1"#),
        repo("newIssue", r#","title":"t""#),
        repo("newPull", r#","title":"t","base":"main","head":"b""#),
        repo("newForkPull", r#","title":"t","base":"main","head":"b""#),
        repo("comment", r#","number":1,"text":"t""#),
        repo("setIssue", r#","number":1,"field":"state","value":"closed""#),
        repo("review", r#","number":1,"verdict":"approve""#),
        repo("merge", r#","number":1,"method":"merge""#),
        repo("revise", r#","number":1"#),
        repo("watch", ""),
        repo("rulesets", ""),
        repo("about", ""),
        repo("rulesetSave", r#","set":{"name":"main","tags":false,"enforcement":"active","include":[],"exclude":[],"rules":[],"bypass":[]}"#),
        repo("rulesetDelete", r#","name":"main""#),
        repo("star", r#","on":true"#),
        repo("fork", r#","owner":"bo""#),
    ]);
    git.extend([
        repo("runSummary", r#","run":"a1""#),
        repo("secrets", ""),
        repo("secretSet", r#","name":"A","value":"v""#),
        repo("secretDelete", r#","name":"A""#),
        repo("environments", ""),
        repo("environmentSet", r#","name":"release""#),
        repo("environmentDelete", r#","name":"release""#),
        repo("environmentWaiting", ""),
        repo("environmentApprove", r#","run":"a1","environment":"release""#),
        repo("onFailure", ""),
        repo("queue", r#","number":1,"on":true"#),
        repo("queuePass", ""),
        repo("queueSetting", r#","on":true"#),
        repo("lineComment", r#","number":1,"path":"a","line":1,"text":"t""#),
        repo("pullDiff", r#","number":1"#),
    ]);
    git.extend(
        [
            r#"{"do":"search","q":"x"}"#,
            r#"{"do":"searchCode","q":"x"}"#,
            r#"{"do":"notifications"}"#,
            r#"{"do":"activity"}"#,
            r#"{"do":"left"}"#,
            r#"{"do":"left","keep":true}"#,
            r#"{"do":"delete","repo":"a","both":true}"#,
            r#"{"do":"deleteEarlier","repo":"a"}"#,
            r#"{"do":"notificationsRead","upto":1}"#,
            r#"{"do":"stars","show":true}"#,
            r#"{"do":"libraryUpdate","name":"a"}"#,
            r#"{"do":"librarySave","definition":"x"}"#,
            r#"{"do":"libraryChange","name":"a","change":{}}"#,
            r#"{"do":"libraryDefinition","id":"bo/a","version":1}"#,
            r#"{"do":"public","path":"search/repos"}"#,
            r#"{"do":"publicSave","owner":"bo","repo":"x","oid":"abababababababababababababababababababababababababababababababab","name":"a.pdf"}"#,
        ]
        .map(String::from),
    );
    all.extend(git.iter().map(|a| ("git", json!({ "action": parsed(a), "space": "" }))));
    let org = |d: &str, more: &str| format!(r#"{{"do":"{d}","id":"{id}"{more}}}"#);
    let person = format!(r#","person":"{key}""#);
    let grant = format!(r#","who":{{"person":"{key}"}},"at":"everything""#);
    let orgs = [
        r#"{"do":"list"}"#.to_string(),
        r#"{"do":"spaces"}"#.to_string(),
        r#"{"do":"found","name":"bo","kind":"family"}"#.to_string(),
        org("read", ""),
        org("add", r#","username":"bo""#),
        org("setRole", &format!(r#"{person},"role":"member""#)),
        org("grant", &format!(r#"{grant},"rung":"read""#)),
        org("ungrant", &grant),
        org("remove", &person),
        org("leave", ""),
        org("answer", r#","shown":"y","yes":true"#),
        org("withdraw", &person),
        org("addTeam", r#","name":"t""#),
        org("dropTeam", r#","team":1"#),
        org("join", r#","team":1,"usernames":["bo"]"#),
        org("part", &format!(r#"{person},"team":1"#)),
        org("editTeam", r#","team":1"#),
        org("configure", r#","storage":"own","leaving":"keep""#),
        org("hide", r#","apps":[]"#),
        org("open", r#","service":"files""#),
    ];
    let one = |d: &str| format!(r#"{{"do":"{d}","person":"{key}"}}"#);
    let mut people: Vec<String> = ["list", "count", "link", "scan"].iter().map(|d| format!(r#"{{"do":"{d}"}}"#)).collect();
    people.extend(["ask", "accept", "decline", "withdraw", "remove", "block", "unblock"].iter().map(|d| one(d)));
    people.extend(
        [
            r#"{"do":"find","name":"bo"}"#,
            r#"{"do":"who","who":"nobody"}"#,
            r#"{"do":"servers"}"#,
            r#"{"do":"showServer","server":"x","game":"y","on":true}"#,
            r#"{"do":"joinServer","id":"00"}"#,
            r#"{"do":"unlink","address":"https://commonty.org/friend#x"}"#,
            r#"{"do":"look","link":"https://commonty.org/friend#x"}"#,
            r#"{"do":"listAgain"}"#,
            r#"{"do":"acceptOrg","org":"00"}"#,
            r#"{"do":"setName","name":"Bo"}"#,
            r#"{"do":"setPicture","pictures":[]}"#,
            r#"{"do":"open","link":"https://commonty.org/friend#x"}"#,
        ]
        .map(String::from),
    );
    all.extend(people.iter().map(|a| ("people", json!({ "action": parsed(a) }))));
    all.extend(orgs.iter().map(|a| ("org", json!({ "action": parsed(a) }))));
    all
}

/// Open calls whose whole answer while locked is fixed
const ANSWERS: &[(&str, &str, &str)] = &[("opened_code", "", "null"), ("network_off", "", "null")];

/// A command in `WHILE_LOCKED` runs while locked, and may refuse for a
/// reason of its own. A new reason is read and added by hand, so no row
/// passes for one nobody saw. Every other command is refused with "locked"
const OTHER_REFUSALS: &[&str] = &[
    // the public users log is asked before the device key (which the lock
    // holds); as a person reads it (account.rs, NO_ANSWER)
    "Commonty's servers cannot be reached",
    "this device is already signed in",
    "this device is not joining",
    "refused: wrong PIN",
    "pick a username first",
    "open the invite link again",
    "that is not a valid recovery key",
    "no security key here",
    "this system runs no passkeys",
    "no camera to read the code with",
];

// a call's action: the action's `do`, or sign-in's way
fn action(args: &Value) -> &str {
    args["action"]["do"].as_str().or(args["way"]["way"].as_str()).unwrap_or("")
}

/// Whether a locked app may answer it: a command of `WHILE_LOCKED`, and of
/// sign-in's ways only the screen lock's, which opens the phone's own settings
/// (the others run while locked and here end in a refusal)
fn open(command: &str, args: &Value) -> bool {
    WHILE_LOCKED.contains(&command) && (command != "sign_in" || action(args) == "screenLock")
}

// an open call's whole answer while locked, where it is fixed
fn answer(command: &str, what: &str) -> Option<String> {
    if (command, what) == ("sign_in", "screenLock") {
        return Some(serde_json::to_string(&commonty_app_core::commands::Step::default()).unwrap());
    }
    ANSWERS.iter().find(|a| a.0 == command && a.1 == what).map(|a| a.2.to_string())
}

/// A refusal that says the call itself was not understood, not that the app
/// is locked
fn not_understood(refusal: &str) -> bool {
    ["invalid args", "unknown variant", "unknown field", "missing field", "not allowed by", "Plugin not found", "not a command of this app", "computers action", "nas action", "control action", "network action", "git action", "apps action"]
        .iter()
        .any(|m| refusal.contains(m))
}

fn ask(window: &tauri::WebviewWindow, n: u64, command: &str, args: &Value) -> Option<(bool, String)> {
    let script = format!(
        "(async () => {{ const say = (ok, v) => window.__TAURI__.core.invoke('set_setting', {{ name: 'door-test', value: {{ n: {n}, ok, text: String(v).slice(0, 4000) }} }});\
           try {{ say(true, JSON.stringify(await window.__TAURI__.core.invoke({command}, {args})) ?? ''); }} catch (e) {{ say(false, e && e.message || e); }} }})();",
        command = json!(command),
    );
    window.eval(script).ok()?;
    wait(n)
}

fn wait(n: u64) -> Option<(bool, String)> {
    let end = Instant::now() + CALL_MOST;
    let mut said = SAID.0.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some((_, ok, text)) = said.iter().find(|a| a.0 == n) {
            return Some((*ok, text.clone()));
        }
        let left = end.checked_duration_since(Instant::now())?;
        said = SAID.1.wait_timeout(said, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

fn locked_round(window: &tauri::WebviewWindow, when: &str, n: &mut u64, bad: &mut Vec<String>, refused: &mut Vec<String>) {
    for (command, args) in calls() {
        *n += 1;
        let before = bad.len();
        let what = action(&args);
        let row = format!("{when}: {command} {what}");
        let Some((ok, text)) = ask(window, *n, command, &args) else {
            bad.push(format!("{row}: no answer within {} s", CALL_MOST.as_secs()));
            eprintln!("door test: {}", bad[bad.len() - 1]);
            continue;
        };
        if !ok {
            refused.push(text.clone());
        }
        if text.contains(MARKER) {
            bad.push(format!("{row}: the answer carries the marked file: {text}"));
        }
        let may_run = WHILE_LOCKED.contains(&command);
        if !may_run && (ok || text != "locked") {
            bad.push(format!("{row}: not refused as locked: {text}"));
        }
        if ok && may_run && !open(command, &args) {
            bad.push(format!("{row}: answered while locked: {text}"));
        }
        if !ok && not_understood(&text) {
            bad.push(format!("{row}: not a call the app takes: {text}"));
        } else if !ok && may_run && !text.contains("locked") && !OTHER_REFUSALS.iter().any(|r| text.contains(r)) {
            bad.push(format!("{row}: refused, but not for the lock: {text}"));
        }
        if ok && answer(command, what).is_some_and(|a| a != text) {
            bad.push(format!("{row}: answered {text} while locked"));
        }
        for b in &bad[before..] {
            eprintln!("door test: {b}");
        }
    }
}

/// While a lock is under way (it waits for a service to forget) every
/// command a locked window may not call is refused, and none waits for the
/// lock: one call of each, since the gate goes by the command
fn during_a_lock(window: &tauri::WebviewWindow, app: &tauri::AppHandle, n: &mut u64, bad: &mut Vec<String>) {
    let mut say = |why: String| {
        eprintln!("door test: during a lock: {why}");
        bad.push(format!("during a lock: {why}"));
    };
    *n += 1;
    if !matches!(ask(window, *n, "unlock", &json!({ "pin": PIN })), Some((true, _))) {
        return say("the PIN no longer unlocks".into());
    }
    hold().0 = true;
    *n += 1;
    let locking = *n;
    let script = format!("window.__TAURI__.core.invoke('lock').then(() => window.__TAURI__.core.invoke('set_setting', {{ name: 'door-test', value: {{ n: {locking}, ok: true, text: '' }} }}));");
    if window.eval(script).is_err() {
        return say("the page took no call".into());
    }
    let held = HOLD.1.wait_timeout_while(hold(), CALL_MOST, |h| !h.1).unwrap_or_else(|e| e.into_inner());
    if !held.0 .1 {
        return say("the lock never asked the services to forget".into());
    }
    drop(held);
    let mut seen = std::collections::BTreeSet::new();
    for (command, args) in calls() {
        if WHILE_LOCKED.contains(&command) || !seen.insert(command) {
            continue;
        }
        *n += 1;
        match ask(window, *n, command, &args) {
            Some((false, text)) if text == "locked" => {}
            other => say(format!("{command}: not refused as locked: {other:?}")),
        }
    }
    // nothing above waited the lock out: it is still under way
    if SAID.0.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|a| a.0 == locking) {
        say("the lock did not wait for the service that was forgetting".into());
    }
    hold().0 = false;
    HOLD.1.notify_all();
    if !matches!(wait(locking), Some((true, _))) {
        say("lock did not come back".into());
    }
    if app.state::<Device>().status().unlocked {
        say("still unlocked".into());
    }
}

pub fn run(app: tauri::AppHandle) {
    if !on() {
        return;
    }
    std::thread::spawn(move || {
        let began = Instant::now();
        while !LOADED.load(Ordering::SeqCst) {
            if began.elapsed() > Duration::from_secs(60) {
                fail("the page never called status".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let Some(window) = app.get_webview_window("main") else { fail("no window".into()) };
        let (mut n, mut bad, mut refused) = (0, Vec::new(), Vec::new());
        locked_round(&window, "before an unlock", &mut n, &mut bad, &mut refused);
        // a PIN change on a locked device must not have gone through
        n += 1;
        match ask(&window, n, "unlock", &json!({ "pin": PIN })) {
            Some((true, _)) => {}
            other => bad.push(format!("the PIN no longer unlocks: {other:?}")),
        }
        n += 1;
        match ask(&window, n, "list_things", &json!({})) {
            Some((true, t)) if t.contains(MARKER) => {}
            other => bad.push(format!("unlocked, the marked file is not listed: {other:?}")),
        }
        // the one place with a real device in a real window: a backup through it
        #[cfg(desktop)]
        if let Err(e) = crate::backupstest::whole(&app) {
            eprintln!("door test: {e}");
            bad.push(e);
        }
        n += 1;
        match ask(&window, n, "lock", &json!({})) {
            Some((true, _)) => {}
            other => bad.push(format!("lock: {other:?}")),
        }
        if app.state::<Device>().status().unlocked {
            bad.push("still unlocked after lock".into());
        }
        locked_round(&window, "after a lock", &mut n, &mut bad, &mut refused);
        during_a_lock(&window, &app, &mut n, &mut bad);
        for r in OTHER_REFUSALS.iter().filter(|r| !refused.iter().any(|t| t.contains(*r))) {
            bad.push(format!("no call is refused with {r:?} any more: take it out of OTHER_REFUSALS"));
            eprintln!("door test: {}", bad[bad.len() - 1]);
        }
        if bad.is_empty() {
            println!("door test: {n} calls, a locked app gave nothing away ({} ms)", began.elapsed().as_millis());
            crate::testexit::end(0);
        }
        fail(format!("{} of {n} calls", bad.len()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_app_core::commands::{Admin, Mail, Manage, SignIn, COMMANDS};
    use commonty_app_core::git::Git;
    use commonty_app_core::org::Org;
    use std::collections::BTreeSet;

    fn rows(command: &str, key: &str) -> BTreeSet<String> {
        calls()
            .iter()
            .filter(|c| c.0 == command)
            .filter_map(|c| c.1["action"][key].as_str().or_else(|| c.1["way"][key].as_str()).map(String::from))
            .collect()
    }

    // the names serde says it takes, from the type itself
    fn variants<T: serde::de::DeserializeOwned>(tag: &str) -> BTreeSet<String> {
        let mut v = serde_json::Map::new();
        v.insert(tag.into(), json!("\u{1}"));
        let Err(e) = serde_json::from_value::<T>(Value::Object(v)) else { panic!("took anything") };
        let said = e.to_string();
        let (_, names) = said.split_once("expected").expect("serde names the variants");
        names.split('`').skip(1).step_by(2).map(String::from).collect()
    }

    #[test]
    fn every_command_has_a_call() {
        let called: BTreeSet<&str> = calls().iter().map(|c| c.0).collect();
        let commands: BTreeSet<&str> = COMMANDS.iter().copied().collect();
        let missing: Vec<&&str> = commands.difference(&called).collect();
        assert!(missing.is_empty(), "no door-test row for the command(s) {missing:?}: add how the page calls each to `calls()` in doortest.rs, and have it refuse a locked app (`Device::unlocked_here`)");
        let gone: Vec<&&str> = called.difference(&commands).collect();
        assert!(gone.is_empty(), "door-test rows for {gone:?}, which app/core's COMMANDS does not have");
    }

    // of sign-in's ways only the screen lock's opens while locked
    #[test]
    fn only_the_screen_lock_way_of_sign_in_is_open() {
        for way in variants::<SignIn>("way") {
            assert_eq!(open("sign_in", &json!({ "way": { "way": way } })), way == "screenLock", "{way}");
        }
        assert!(!open("sign_in", &json!({})));
    }

    #[test]
    fn every_typed_action_has_a_call() {
        assert_eq!(rows("sign_in", "way"), variants::<SignIn>("way"));
        assert_eq!(rows("manage", "do"), variants::<Manage>("do"));
        assert_eq!(rows("mail", "do"), variants::<Mail>("do"));
        assert_eq!(rows("admin", "do"), variants::<Admin>("do"));
        assert_eq!(rows("files", "do"), variants::<commonty_app_device::files::Action>("do"));
        let asks: BTreeSet<String> = calls().iter().filter_map(|c| c.1["action"]["ask"]["do"].as_str().map(String::from)).collect();
        assert_eq!(asks, variants::<commonty_app_device::files::Sheet>("do"));
        assert_eq!(rows("git", "do"), variants::<Git>("do"));
        assert_eq!(rows("org", "do"), variants::<Org>("do"));
        for (command, args) in calls() {
            match command {
                "sign_in" => drop(serde_json::from_value::<SignIn>(args["way"].clone()).unwrap()),
                "manage" => drop(serde_json::from_value::<Manage>(args["action"].clone()).unwrap()),
                "mail" => drop(serde_json::from_value::<Mail>(args["action"].clone()).unwrap()),
                "admin" => drop(serde_json::from_value::<Admin>(args["action"].clone()).unwrap()),
                "files" => drop(serde_json::from_value::<commonty_app_device::files::Action>(args["action"].clone()).unwrap_or_else(|e| panic!("{args}: {e}"))),
                "git" => drop(commonty_app_git::git::action(args["action"].clone()).unwrap_or_else(|e| panic!("{args}: {e}"))),
                "org" => drop(serde_json::from_value::<Org>(args["action"].clone()).unwrap_or_else(|e| panic!("{args}: {e}"))),
                _ => {}
            }
        }
    }

    // every action the pages name outright is in the table
    #[test]
    fn every_action_the_pages_send_has_a_call() {
        let named: BTreeSet<String> = calls().iter().flat_map(|c| [&c.1["action"]["do"], &c.1["action"]["ask"]["do"]].map(|d| d.as_str().map(String::from))).flatten().collect();
        let mut missing = BTreeSet::new();
        for (file, text) in crate::smoke::web::SCRIPTS {
            if file.starts_with("vendor/") {
                continue;
            }
            for after in text.split("do: \"").skip(1) {
                let name = after.split('"').next().unwrap_or_default();
                if !named.contains(name) {
                    missing.insert(format!("{file}: {name}"));
                }
            }
        }
        assert_eq!(missing, BTreeSet::new());
    }
}
