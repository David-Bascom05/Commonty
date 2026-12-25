//! The walk's Passwords (docs/design/passwords.md), made up: the setting, the
//! unlock with the device's own check, one login with a one-time code key. The
//! Bitwarden apps' server is not here: the walk is the window's own screens
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
// whether a login was saved: a device's first use holds nothing
static HAS: AtomicBool = AtomicBool::new(false);
// a second login (Cafe), for the walk's arrow keys: the walk asks for it
static MORE: AtomicBool = AtomicBool::new(false);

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
                OPEN.store(false, Ordering::SeqCst);
                HAS.store(false, Ordering::SeqCst);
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
        "unlock" if on() => {
            // the device's own check: a PIN, as the walk's other unlocks take
            if action["pin"].as_str().is_some_and(|p| p.is_empty()) {
                return Err("enter your PIN".into());
            }
            OPEN.store(true, Ordering::SeqCst);
            Ok(view())
        }
        // a login saved: Bank, with a one-time code key, as the walk's one item
        "save" if OPEN.load(Ordering::SeqCst) => {
            HAS.store(true, Ordering::SeqCst);
            Ok(json!({ "id": "11111111-1111-4111-8111-111111111111" }))
        }
        "emergency" => Ok(json!({ "available": false })),
        "sends" => Ok(json!({ "available": false, "sends": [] })),
        "items" if OPEN.load(Ordering::SeqCst) && !HAS.load(Ordering::SeqCst) => Ok(json!({ "items": [], "folders": [], "shared": [], "revision": 1 })),
        "more" => {
            MORE.store(true, Ordering::SeqCst);
            Ok(json!({}))
        }
        "items" if OPEN.load(Ordering::SeqCst) => {
            let mut items = vec![json!({ "id": "11111111-1111-4111-8111-111111111111", "type": 1, "name": "Bank", "editable": true, "favorite": false, "folderId": null,
                "notes": null, "revisionDate": "2026-12-22T10:00:00.000Z", "deletedDate": null,
                "login": { "username": "ana", "password": "correct horse battery", "totp": "JBSWY3DPEHPK3PXP", "uris": [{ "uri": "https://bank.example", "match": null }] } })];
            if MORE.load(Ordering::SeqCst) {
                items.push(json!({ "id": "33333333-3333-4333-8333-333333333333", "type": 1, "name": "Cafe", "editable": true, "favorite": false, "folderId": null,
                    "notes": null, "revisionDate": "2026-12-22T10:00:00.000Z", "deletedDate": null,
                    "login": { "username": "ben", "password": "oat milk latte", "totp": null, "uris": [] } }));
            }
            Ok(json!({ "items": items, "folders": [], "shared": [], "revision": 1 }))
        }
        "items" => Err("Passwords is closed".into()),
        _ => Err("no such Passwords action".into()),
    }
}
