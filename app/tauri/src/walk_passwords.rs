//! The walk's Passwords (docs/design/passwords.md), made up: the setting, the
//! unlock with the device's own check, one login with a one-time code key. The
//! Bitwarden apps' server is not here: the walk is the window's own screens
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

static ON: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
/// the unfinished entries (draft.rs), one for each entry and one for a new entry, kept across the walk's locks
static DRAFTS: std::sync::Mutex<Vec<(String, Value)>> = std::sync::Mutex::new(Vec::new());
// for the walk's saves: a slow one, the list failing once to be read, how many saves came, the id the last one carried
static SLOW: AtomicBool = AtomicBool::new(false);
static BREAK_ITEMS: AtomicBool = AtomicBool::new(false);
static SAVES: AtomicUsize = AtomicUsize::new(0);
static LAST_ID: Mutex<String> = Mutex::new(String::new());
static LAST_NAME: Mutex<String> = Mutex::new(String::new());
static FAIL_SAVE: AtomicBool = AtomicBool::new(false);

/// Whether Passwords is turned on in the walk's world (the setting Home's tile follows)
pub fn on() -> bool {
    ON.load(Ordering::SeqCst)
}

fn view() -> Value {
    // `setUp` is false throughout: the first use needs no Bitwarden apps
    json!({ "supported": true, "setUp": false, "running": false, "address": null, "problem": null, "stores": [], "ownerChecked": true,
        "open": OPEN.load(Ordering::SeqCst), "waiting": [], "signedIn": [], "connected": 0,
        "on": on(), "minutes": 60, "icons": true, "fingerprintAvailable": false, "fingerprint": false })
}

pub fn passwords(action: &Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or_default() {
        "status" => Ok(view()),
        "turn" => {
            let on = action["on"].as_bool().ok_or("on or off")?;
            ON.store(on, Ordering::SeqCst);
            if !on {
                DRAFTS.lock().unwrap().clear();
                OPEN.store(false, Ordering::SeqCst);
            }
            Ok(view())
        }
        // the first use, in the app itself: the PIN, then it is on and open
        "start" => {
            if action["pin"].as_str().is_some_and(|p| p.is_empty()) {
                return Err("enter your PIN".into());
            }
            ON.store(true, Ordering::SeqCst);
            OPEN.store(true, Ordering::SeqCst);
            Ok(view())
        }
        "close" => {
            OPEN.store(false, Ordering::SeqCst);
            Ok(view())
        }
        "unlock" if on() => {
            // the device's own check: a PIN, as the walk's other unlocks take
            if action["pin"].as_str().is_some_and(|p| p.is_empty()) {
                return Err("enter your PIN".into());
            }
            OPEN.store(true, Ordering::SeqCst);
            Ok(view())
        }
        "slow" => {
            SLOW.store(action["on"].as_bool().unwrap_or(false), Ordering::SeqCst);
            Ok(json!({}))
        }
        "failSave" => {
            FAIL_SAVE.store(action["on"].as_bool().unwrap_or(false), Ordering::SeqCst);
            Ok(json!({}))
        }
        "breakItems" => {
            BREAK_ITEMS.store(true, Ordering::SeqCst);
            Ok(json!({}))
        }
        "counts" => Ok(json!({ "saves": SAVES.load(Ordering::SeqCst), "lastId": LAST_ID.lock().map(|g| g.clone()).unwrap_or_default(), "lastName": LAST_NAME.lock().map(|g| g.clone()).unwrap_or_default() })),
        "items" if OPEN.load(Ordering::SeqCst) && BREAK_ITEMS.swap(false, Ordering::SeqCst) => Err("the list could not be read".into()),
        "items" if OPEN.load(Ordering::SeqCst) => Ok(json!({
            "items": [{ "id": "11111111-1111-4111-8111-111111111111", "type": 1, "name": "Bank", "editable": true, "favorite": false, "folderId": null,
                "notes": null, "revisionDate": "2026-12-22T10:00:00.000Z", "deletedDate": null,
                "login": { "username": "ana", "password": "correct horse battery", "totp": "JBSWY3DPEHPK3PXP", "uris": [{ "uri": "https://bank.example", "match": null }] } }],
            "folders": [], "shared": [], "revision": 1 })),
        // a login saved (the walk keeps nothing: the list is the same Bank after it) and no Sends yet
        "save" if OPEN.load(Ordering::SeqCst) && FAIL_SAVE.load(Ordering::SeqCst) => Err("the save could not be made".into()),
        "save" if OPEN.load(Ordering::SeqCst) => {
            if let Ok(mut name) = LAST_NAME.lock() {
                *name = action["item"]["name"].as_str().unwrap_or("").to_string();
            }
            let sent = action["item"]["id"].as_str().unwrap_or("").to_string();
            SAVES.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut last) = LAST_ID.lock() {
                last.clone_from(&sent);
            }
            if SLOW.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(700));
            }
            // an entry that had an id keeps it; a new one gets one
            Ok(json!({ "id": if sent.is_empty() { "44444444-4444-4444-8444-444444444444".to_string() } else { sent }, "revisionDate": "2026-12-25T10:00:00.000Z" }))
        }
        "sendSave" if OPEN.load(Ordering::SeqCst) => Ok(json!({ "id": "22222222-2222-4222-8222-222222222222" })),
        "sends" if OPEN.load(Ordering::SeqCst) => Ok(json!({ "available": true, "sends": [] })),
        "items" => Err("Passwords is closed".into()),
        "draftKeep" if OPEN.load(Ordering::SeqCst) => {
            let name = action["name"].as_str().unwrap_or("new").to_string();
            let mut all = DRAFTS.lock().unwrap();
            all.retain(|(n, _)| *n != name);
            all.push((name, action["item"].clone()));
            Ok(Value::Null)
        }
        // a draft that was there before (the walk's older one): not typed in this window
        "seedDraft" => {
            DRAFTS.lock().unwrap().push((action["name"].as_str().unwrap_or("seed").to_string(), action["item"].clone()));
            Ok(Value::Null)
        }
        "draftRead" if OPEN.load(Ordering::SeqCst) => Ok(json!({ "drafts": DRAFTS.lock().unwrap().iter().rev().map(|(n, v)| json!({ "name": n, "item": v })).collect::<Vec<_>>() })),
        "draftDrop" if OPEN.load(Ordering::SeqCst) => {
            let name = action["name"].as_str().unwrap_or("");
            DRAFTS.lock().unwrap().retain(|(n, _)| n != name);
            Ok(Value::Null)
        }
        _ => Err("no such Passwords action".into()),
    }
}
