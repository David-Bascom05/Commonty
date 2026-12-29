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
// what is kept on the device is under the PIN before
static EARLIER: AtomicBool = AtomicBool::new(false);
static BREAK_ITEMS: AtomicBool = AtomicBool::new(false);
static SAVES: AtomicUsize = AtomicUsize::new(0);
static LAST_ID: Mutex<String> = Mutex::new(String::new());
static MADE: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LAST_NAME: Mutex<String> = Mutex::new(String::new());
static FAIL_SAVE: AtomicBool = AtomicBool::new(false);
// whether a login was saved: a device's first use holds nothing
static HAS: AtomicBool = AtomicBool::new(false);
// a second login (Cafe), for the walk's arrow keys: the walk asks for it
static MORE: AtomicBool = AtomicBool::new(false);

// a 1Password export with every kind of entry (made up): read by the app's own import, waiting, and added
static WAITING: Mutex<Vec<Value>> = Mutex::new(Vec::new());
static BROUGHT: Mutex<Vec<Value>> = Mutex::new(Vec::new());
const THEIRS: &str = include_str!("../../../core/passwords/tests/1password/export.data.json");

fn import(action: &Value) -> Result<Value, String> {
    use base64::Engine;
    use commonty_app_passwords::import;
    let b64 = base64::engine::general_purpose::STANDARD;
    match action["do"].as_str() {
        Some("walk_1pux") => Ok(json!({ "file": b64.encode(import::zip::write(&[("export.data", THEIRS.as_bytes()), ("files/docreceipt__receipt.txt", b"receipt"),
            ("files/doccontract__contract.txt", b"the first"), ("files/docsecond__contract.txt", b"the other")])) })),
        Some("importPreview") => {
            let file = b64.decode(action["file"].as_str().unwrap_or_default()).map_err(|e| e.to_string())?;
            let had = BROUGHT.lock().unwrap().clone();
            let (parsed, dups) = import::without_duplicates(import::parse_any(&file, action["password"].as_str(), None, None)?, &had);
            let mut shown = parsed.summary(dups);
            shown["token"] = "walk".into();
            *WAITING.lock().unwrap() = parsed.items.into_iter().enumerate().map(|(n, e)| {
                let mut r = e.record;
                r["id"] = format!("55555555-5555-4555-8555-{n:012}").into();
                r["editable"] = true.into();
                r["revisionDate"] = "2026-12-22T10:00:00.000Z".into();
                r["folderId"] = e.folder.into();
                r["commontyAttachments"] = e.files.iter().enumerate().map(|(i, (name, b))| json!({ "id": format!("a{i}"), "fileName": name, "size": b.len() })).collect::<Vec<_>>().into();
                r
            }).collect();
            Ok(shown)
        }
        _ => {
            let new = std::mem::take(&mut *WAITING.lock().unwrap());
            let files: usize = new.iter().map(|r| r["commontyAttachments"].as_array().map_or(0, Vec::len)).sum();
            let added = new.len();
            BROUGHT.lock().unwrap().extend(new);
            Ok(json!({ "added": added, "files": files, "failed": [], "failedCount": 0 }))
        }
    }
}

// a vault of fifty entries and a shared link, as a person has after a while: the walk asks for it
// two devices changed Bank
static TWO: AtomicBool = AtomicBool::new(false);
static FIFTY: AtomicBool = AtomicBool::new(false);
// the shared folders of that vault, as the walk makes and fills one
static SHARED: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// Fifty entries (38 logins, 5 cards, 5 notes, 2 identities) in two folders, and one in Trash
fn bank() -> Value {
    json!({ "id": "11111111-1111-4111-8111-111111111111", "type": 1, "name": "Bank", "editable": true, "favorite": false, "folderId": null,
        "notes": null, "revisionDate": "2026-12-22T10:00:00.000Z", "deletedDate": null, "commontyAttachments": [{ "id": "a1", "fileName": "key.txt", "size": 13 }],
        "login": { "username": "ana", "password": "correct horse battery", "totp": "JBSWY3DPEHPK3PXP", "uris": [{ "uri": "https://bank.example", "match": null }] } })
}

// what the phone made of it meanwhile
fn phones_bank() -> Value {
    json!({ "id": "66666666-6666-4666-8666-666666666666", "type": 1, "name": "Bank (conflict, phone, 2026-12-20)", "editable": false, "favorite": false, "folderId": null,
        "notes": null, "revisionDate": "2026-12-20T10:00:00.000Z", "deletedDate": null,
        "login": { "username": "ana@new.example", "password": "made up on the phone", "totp": "JBSWY3DPEHPK3PXP", "uris": [{ "uri": "https://bank.example", "match": null }],
            "fido2Credentials": [{ "credentialId": "k1", "rpId": "bank.example", "userName": "ana" }] } })
}

fn fifty() -> Value {
    const LOGINS: &str = "Airline,Bakery,Bank,Bike shop,Bookshop,Broadband,Cafe,Car hire,Cinema,City library,Cloud disk,Council,Dentist,Electricity,Films,Florist,Forum,Games shop,Gas,Gym,Holiday flat,Insurance,Job board,Mobile phone,Museum,News,Online shop,Parking,Pharmacy,Photo prints,Radio,School,Swimming pool,Tax office,Train tickets,Water,Weather,Work mail";
    let mut items = Vec::new();
    let mut add = |kind: u8, name: &str, folder: Option<&str>, deleted: bool, more: Value| {
        let mut item = json!({ "id": format!("50000000-0000-4000-8000-{:012}", items.len()), "type": kind, "name": name, "editable": true, "favorite": false, "folderId": folder,
            "notes": null, "revisionDate": "2026-12-22T10:00:00.000Z", "deletedDate": deleted.then_some("2026-12-22T10:00:00.000Z") });
        if let (Some(item), Value::Object(more)) = (item.as_object_mut(), more) {
            item.extend(more);
        }
        items.push(item);
    };
    for (i, name) in LOGINS.split(',').enumerate() {
        // one easy to guess, and one on two sites
        let password = match i {
            1 => "made-up-1".into(),
            2 | 3 => "made-up-violet-tractor-unwinds".into(),
            _ => format!("made-up-{}-quartz-lantern", 7919 * (i + 11)),
        };
        let folder = if i % 5 == 0 { Some("f1") } else if i % 7 == 0 { Some("f2") } else { None };
        add(1, name, folder, false, json!({ "login": { "username": format!("ana{i}@mail.example"), "password": password, "totp": null,
            "uris": [{ "uri": format!("https://{}.example", name.to_lowercase().replace(' ', "-")), "match": null }] } }));
    }
    for name in ["Everyday card", "Travel card", "Work card", "Old card", "Gift card"] {
        add(3, name, None, false, json!({ "card": { "cardholderName": "Ana Example", "brand": "Visa", "number": "4111111111111111", "expMonth": "4", "expYear": "2031", "code": "123" } }));
    }
    for name in ["Alarm code", "Bike lock", "Locker", "Recovery words", "Wifi at home"] {
        add(2, name, None, false, json!({ "notes": "made up", "secureNote": { "type": 0 } }));
    }
    for name in ["Me", "Work address"] {
        add(4, name, None, false, json!({ "identity": { "firstName": "Ana", "lastName": "Example", "city": "Town" } }));
    }
    add(1, "Old forum", None, true, json!({ "login": { "username": "old", "password": "made-up", "totp": null, "uris": [] } }));
    // what was moved into a shared folder is no longer the person's own
    let shared = SHARED.lock().map(|s| s.clone()).unwrap_or_default();
    items.retain(|i| !shared.iter().any(|f| f["items"].as_array().is_some_and(|l| l.iter().any(|x| x["id"] == i["id"]))));
    json!({ "items": items, "folders": [{ "id": "f1", "name": "Family" }, { "id": "f2", "name": "House" }], "shared": shared, "revision": 1 })
}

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
                HAS.store(false, Ordering::SeqCst);
                BROUGHT.lock().unwrap().clear();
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
            if EARLIER.load(Ordering::SeqCst) && action["earlier"].is_null() {
                let mut v = view();
                v["asks"] = json!({ "unfinished": 2, "made": true, "earlier": true });
                return Ok(v);
            }
            EARLIER.store(false, Ordering::SeqCst);
            OPEN.store(true, Ordering::SeqCst);
            Ok(view())
        }
        "earlierPin" => {
            EARLIER.store(true, Ordering::SeqCst);
            Ok(json!({}))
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
        "walk_1pux" => import(action),
        "importPreview" | "importRun" if OPEN.load(Ordering::SeqCst) => import(action),
        "emergency" => Ok(json!({ "available": false })),
        "items" if OPEN.load(Ordering::SeqCst) && FIFTY.load(Ordering::SeqCst) => Ok(fifty()),
        "sends" if OPEN.load(Ordering::SeqCst) && FIFTY.load(Ordering::SeqCst) => Ok(json!({ "available": true, "sends": [{ "id": "22222222-2222-4222-8222-222222222222", "type": 0, "name": "Wifi for guests",
            "text": "made up", "link": "l1", "address": "https://links.example/#made-up", "until": 1_798_884_000, "hidden": false, "maxAccessCount": 3 }] })),
        // the first use holds nothing; a login saved is the walk's one item, Bank
        "items" if OPEN.load(Ordering::SeqCst) && !HAS.load(Ordering::SeqCst) => Ok(json!({ "items": [], "folders": [], "shared": [], "revision": 1 })),
        // one of them in a leak, where the walk turned that on: nobody is asked
        "leaks" => Ok(json!({ "leaked": ["50000000-0000-4000-8000-000000000000"], "more": false, "failed": null })),
        "checks" => Ok(commonty_app_passwords::checks::of(&passwords(&json!({ "do": "items" }))?)),
        // one can be made in the family; two people see it, and a third can be added
        "sharedPlaces" => Ok(if FIFTY.load(Ordering::SeqCst) { json!([{ "id": "k1", "title": "Example family" }]) } else { json!([]) }),
        "sharedNew" => {
            SHARED.lock().map_err(|e| e.to_string())?.push(json!({ "id": "s1", "name": action["name"], "account": "k1", "accountName": "Example family", "write": true, "items": [] }));
            Ok(json!({ "id": "s1", "name": action["name"] }))
        }
        "sharedMove" => {
            let item = fifty()["items"].as_array().and_then(|l| l.iter().find(|i| i["id"] == action["id"]).cloned()).ok_or("no such item")?;
            SHARED.lock().map_err(|e| e.to_string())?.iter_mut().for_each(|f| if let Some(l) = f["items"].as_array_mut() { l.push(item.clone()) });
            Ok(item)
        }
        "sharedTrash" | "sharedDelete" => {
            for f in SHARED.lock().map_err(|e| e.to_string())?.iter_mut() {
                let Some(l) = f["items"].as_array_mut() else { continue };
                if action["do"] == "sharedDelete" {
                    l.retain(|i| i["id"] != action["id"]);
                } else if let Some(i) = l.iter_mut().find(|i| i["id"] == action["id"]) {
                    i["deletedDate"] = if action["on"] == true { json!("2026-12-24T10:00:00.000Z") } else { json!(null) };
                }
            }
            Ok(json!({}))
        }
        "sharedUninvite" => Ok(json!({ "me": "ana", "canManage": true, "members": [{ "key": "a", "username": "ana", "me": true, "rung": "write", "invited": false }], "others": [{ "key": "b", "username": "ben" }, { "key": "c", "username": "cleo" }] })),
        "sharedPeople" => Ok(json!({ "me": "ana", "canManage": true, "members": [{ "key": "a", "username": "ana", "me": true, "rung": "write", "invited": false }, { "key": "b", "username": "ben", "rung": "read", "invited": true, "canRemove": true }], "others": [{ "key": "c", "username": "cleo" }] })),
        "fifty" => {
            FIFTY.store(action["on"].as_bool().unwrap_or(false), Ordering::SeqCst);
            SHARED.lock().map_err(|e| e.to_string())?.clear();
            Ok(json!({}))
        }
        "two" => {
            TWO.store(true, Ordering::SeqCst);
            Ok(json!({}))
        }
        "compare" if TWO.load(Ordering::SeqCst) => {
            let (now, other) = (bank(), phones_bank());
            Ok(json!({ "id": now["id"], "version": "v2", "device": "phone", "at": "2026-12-20T10:00:00.000Z", "differs": ["login.password", "login.username"],
                "passkeys": other["login"]["fido2Credentials"], "attachments": now["commontyAttachments"], "now": now, "other": other }))
        }
        "settle" if action["take"] == json!(["login.username"]) && action["passkeys"] == json!(["k1"]) && action["attachments"] == json!(["a1"]) => {
            TWO.store(false, Ordering::SeqCst);
            Ok(bank())
        }
        "more" => {
            MORE.store(true, Ordering::SeqCst);
            Ok(json!({}))
        }
        "items" if OPEN.load(Ordering::SeqCst) => {
            let mut items = vec![bank()];
            if TWO.load(Ordering::SeqCst) {
                items.push(phones_bank());
            }
            if MORE.load(Ordering::SeqCst) {
                items.push(json!({ "id": "33333333-3333-4333-8333-333333333333", "type": 1, "name": "Cafe", "reprompt": 1, "editable": true, "favorite": false, "folderId": null,
                    "notes": null, "revisionDate": "2026-12-22T10:00:00.000Z", "deletedDate": null,
                    "login": { "username": "ben", "password": "oat milk latte", "totp": null, "uris": [] } }));
            }
            let brought = BROUGHT.lock().unwrap().clone();
            let mut folders = vec![json!({ "id": "f1", "name": "Family" })];
            for f in ["Personal", "Bakery"].into_iter().filter(|_| !brought.is_empty()) {
                folders.push(json!({ "id": f, "name": f }));
            }
            items.extend(brought);
            Ok(json!({ "items": items, "folders": folders, "shared": [], "revision": 1 }))
        }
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
            // the first login saved is the walk's Bank; an entry that had an id keeps it; another new one gets one
            let first = !HAS.swap(true, Ordering::SeqCst) && sent.is_empty();
            let id = if first { "11111111-1111-4111-8111-111111111111".to_string() } else if sent.is_empty() { "44444444-4444-4444-8444-444444444444".to_string() } else { sent };
            Ok(json!({ "id": id, "revisionDate": "2026-12-25T10:00:00.000Z" }))
        }
        "sendSave" if OPEN.load(Ordering::SeqCst) => Ok(json!({ "id": "22222222-2222-4222-8222-222222222222" })),
        "sends" if OPEN.load(Ordering::SeqCst) => Ok(json!({ "available": true, "sends": [] })),
        // what is saved as a file: an export says whether it was given a password
        "export" => Ok(json!({ "text": json!({ "protected": action["password"].is_string() }).to_string() })),
        "exportZip" => Ok(json!({ "zip": "UEsgemlw" })),
        "attachmentGet" => Ok(json!({ "name": "key.txt", "data": "dGhlIHNwYXJlIGtleQ==" })),
        "items" => Err("Passwords is closed".into()),
        "draftKeep" if OPEN.load(Ordering::SeqCst) => {
            let name = action["name"].as_str().unwrap_or("new").to_string();
            let mut all = DRAFTS.lock().unwrap();
            all.retain(|(n, _)| *n != name);
            all.push((name, action["item"].clone()));
            Ok(Value::Null)
        }
        "madeKeep" if OPEN.load(Ordering::SeqCst) => {
            MADE.lock().unwrap().insert(0, action["password"].as_str().unwrap_or("").to_string());
            Ok(Value::Null)
        }
        "madeRead" if OPEN.load(Ordering::SeqCst) => Ok(json!({ "made": MADE.lock().unwrap().iter().map(|p| json!({ "password": p, "at": 1_797_000_000_000_i64 })).collect::<Vec<_>>() })),
        "madeClear" if OPEN.load(Ordering::SeqCst) => {
            MADE.lock().unwrap().clear();
            Ok(Value::Null)
        }
        // a draft that was there before (the walk's older one): not typed in this window
        "seedDraft" => {
            DRAFTS.lock().unwrap().push((action["name"].as_str().unwrap_or("seed").to_string(), action["item"].clone()));
            Ok(Value::Null)
        }
        "draftRead" if OPEN.load(Ordering::SeqCst) => Ok(json!({ "drafts": DRAFTS.lock().unwrap().iter().rev().map(|(n, v)| json!({ "name": n, "item": v })).collect::<Vec<_>>() })),
        // slow, as on a busy device: what closes Passwords must wait for it
        "draftDrop" => {
            std::thread::sleep(std::time::Duration::from_millis(400));
            if !OPEN.load(Ordering::SeqCst) {
                return Err("Passwords is closed".into());
            }
            let name = action["name"].as_str().unwrap_or("");
            DRAFTS.lock().unwrap().retain(|(n, _)| n != name);
            Ok(Value::Null)
        }
        _ => Err("no such Passwords action".into()),
    }
}
