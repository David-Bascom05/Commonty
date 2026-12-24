//! The example app of docs/design/layers.md, run. The page shows what is
//! between the two marks as it is here (.github/tests/test_layers.py)
// page: begin
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::saves::Stamp;
use commonty_app_device::sitting::OfSitting;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const APP: &str = "notes";
const NOTE: &str = "notes/today";
const DRAFT: &str = "mail/drafts/1";

/// What Notes holds of a sitting: the device drops it at the lock
#[derive(Default)]
struct Shown {
    words: Option<usize>,
    draft: Option<String>,
}
impl OfSitting for Shown {
    const APP: &'static str = APP;
}

struct Notes;
impl Service for Notes {
    // nothing is held outside the device's memory
    fn forget(&self, _: &Device, _ended: u64) {}
    // Mail's things came from another device: read again when next asked
    fn synced(&self, device: &Device, services: &BTreeSet<&'static str>) {
        if let Some(sitting) = device.this_sitting().filter(|_| services.contains("mail")) {
            let _ = sitting.memory(|s: &mut Shown| s.draft = None);
        }
    }
}

/// Called by app/tauri/src/services.rs before the window starts
fn register() {
    hooks::register(APP, &Notes);
}

/// The page's `notes` command
fn notes(device: &Device, action: &Value) -> Result<Value, String> {
    let saves = device.saves(APP);
    match action["do"].as_str() {
        // the page keeps the stamp of the text it shows, and types on it
        Some("open") => Ok(match saves.read(NOTE)? {
            Some(t) => json!({ "text": String::from_utf8_lossy(&t.bytes), "stamp": t.stamp.to_string(), "others": t.others.len() }),
            None => json!({ "text": "", "stamp": null, "others": 0 }),
        }),
        // no question whether it is unlocked: what was typed as the lock came
        // is saved too. "Saved" is shown once this returns, an error as it is
        Some("type") => {
            let text = action["text"].as_str().ok_or("no text")?.to_string();
            let on = action["stamp"].as_str().map(str::parse::<Stamp>).transpose()?;
            let stamp = saves.save(NOTE, text.as_bytes(), on).map_err(|e| e.to_string())?;
            device.behind(APP, move |sitting| {
                let words = text.split_whitespace().count();
                // None: locked meanwhile, and nothing is put back
                let _ = sitting.memory(|s: &mut Shown| s.words = Some(words));
            });
            Ok(json!({ "stamp": stamp.to_string() }))
        }
        Some("words") => {
            let sitting = device.this_sitting().ok_or("locked")?;
            Ok(json!(sitting.memory(|s: &mut Shown| s.words).ok_or("locked")?))
        }
        // another app's thing, asked for in that app's name, and where it opens
        Some("draft") => {
            let sitting = device.this_sitting().ok_or("locked")?;
            let mut text = sitting.memory(|s: &mut Shown| s.draft.clone()).ok_or("locked")?;
            if text.is_none() {
                // read with no memory held, then kept for this sitting
                text = device.saves("mail").read(DRAFT)?.map(|t| String::from_utf8_lossy(&t.bytes).into_owned());
                sitting.memory(|s: &mut Shown| s.draft = text.clone()).ok_or("locked")?;
            }
            Ok(json!({ "text": text, "link": { "screen": "mail", "params": { "draft": DRAFT } } }))
        }
        // locked too, without the names then
        Some("waiting") => Ok(json!(saves.waiting().iter().map(|w| json!({ "name": w.name, "bytes": w.bytes })).collect::<Vec<_>>())),
        _ => Err("not one of Notes'".into()),
    }
}

#[test]
fn a_note_is_typed_locked_and_still_there() {
    let dir = tempfile::tempdir().unwrap();
    let device = commonty_app_device::testing::alone(dir.path());
    register();
    device.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    let ask = |action: Value| notes(&device, &action);

    let first = ask(json!({ "do": "type", "text": "buy milk" })).unwrap();
    while ask(json!({ "do": "words" })).unwrap() != 2 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    device.lock(Why::Asked);
    assert!(ask(json!({ "do": "open" })).is_err() && ask(json!({ "do": "words" })).is_err());
    // the last keys, pressed as it locked
    ask(json!({ "do": "type", "text": "buy milk and bread", "stamp": first["stamp"] })).unwrap();
    // this device has no boxes: it waits, and the person can be told so
    assert_eq!(ask(json!({ "do": "waiting" })).unwrap(), json!([{ "name": null, "bytes": 18 }]));

    device.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    assert_eq!(ask(json!({ "do": "words" })).unwrap(), Value::Null, "the last sitting's count is gone");
    assert_eq!(ask(json!({ "do": "open" })).unwrap()["text"], "buy milk and bread");
    assert_eq!(ask(json!({ "do": "waiting" })).unwrap()[0]["name"], NOTE);
    // typed on the older text: refused, and nothing is overwritten
    assert!(ask(json!({ "do": "type", "text": "buy tea", "stamp": first["stamp"] })).is_err());
    device.lock(Why::Asked);
}
// page: end

// a stand-in for the Mail app, for this crate's tests
pub(crate) fn register_mail() {
    struct Mail;
    impl Service for Mail {
        fn forget(&self, _: &Device, _: u64) {}
    }
    hooks::register("mail", &Mail);
}

// Connecting apps: Notes shows a draft of Mail's, and reads it again once told
#[test]
fn a_draft_of_mails_is_shown_and_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let device = commonty_app_device::testing::alone(dir.path());
    register();
    register_mail();
    device.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    let shown = || notes(&device, &json!({ "do": "draft" })).unwrap();
    assert_eq!(shown()["text"], Value::Null);
    let mail = device.saves("mail");
    let first = mail.save(DRAFT, b"Dear Ann", None).unwrap();
    assert_eq!(shown()["text"], "Dear Ann");
    assert_eq!(shown()["link"]["screen"], "mail");
    mail.save(DRAFT, b"Dear Ann, yes", Some(first)).unwrap();
    // as the device tells every service after a sync that brought Mail's
    Notes.synced(&device, &BTreeSet::from(["files"]));
    assert_eq!(shown()["text"], "Dear Ann");
    Notes.synced(&device, &BTreeSet::from(["mail"]));
    assert_eq!(shown()["text"], "Dear Ann, yes");
    device.lock(Why::Asked);
    assert!(notes(&device, &json!({ "do": "draft" })).is_err());
}
