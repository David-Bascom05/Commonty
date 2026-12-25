//! The example app of docs/design/layers.md, run. The page shows what is
//! between the two marks as it is here (.github/tests/test_layers.py)
// page: begin
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::saves::Stamp;
use commonty_app_device::sitting::{Kept, OfSitting, Sitting};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const APP: &str = "notes";
const NOTE: &str = "notes/today";
const DRAFT: &str = "mail/drafts/1";

/// What Notes holds of a sitting: the device drops it at the lock
#[derive(Default)]
struct Shown {
    words: Kept<usize>,
    draft: Kept<Option<String>>,
}
impl OfSitting for Shown {
    const APP: &'static str = APP;
}

struct Notes;
impl Service for Notes {
    // nothing is held outside the device's memory
    fn forget(&self, _: &Device, _ended: u64) {}
    // Files of these apps changed, here by another app or on another device:
    // read again when next asked, and the screen told to ask
    fn synced(&self, device: &Device, services: &BTreeSet<&'static str>) {
        let Some(sitting) = device.this_sitting() else { return };
        if services.contains("mail") {
            sitting.memory(|s: &mut Shown| s.draft.clear());
            device.tell_page(APP);
        }
        if services.contains(APP) {
            count(&sitting);
        }
    }
}

/// Called by app/tauri/src/services.rs before the window starts
fn register() {
    hooks::register(APP, &Notes);
}

/// The note's words counted anew behind the window, and the screen told
fn count(sitting: &Sitting) {
    // None: locked meanwhile, and nothing is put back
    sitting.memory(|s: &mut Shown| s.words.clear());
    sitting.device().behind(APP, |sitting| {
        // the newest text, whichever of two counts is done last
        let words = || Ok(sitting.device().saves(APP).read(NOTE)?.map_or(0, |t| String::from_utf8_lossy(&t.bytes).split_whitespace().count()));
        match sitting.kept(|s: &mut Shown| &mut s.words, words) {
            Ok(_) => sitting.device().tell_page(APP),
            Err(e) => eprintln!("Notes: not counted: {e}"),
        }
    });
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
            let text = action["text"].as_str().ok_or("no text")?;
            let on = action["stamp"].as_str().map(str::parse::<Stamp>).transpose()?;
            let stamp = saves.save(NOTE, text.as_bytes(), on).map_err(|e| e.to_string())?;
            if let Some(sitting) = device.this_sitting() {
                count(&sitting);
            }
            Ok(json!({ "stamp": stamp.to_string() }))
        }
        Some("words") => {
            let sitting = device.this_sitting().ok_or("locked")?;
            Ok(json!(sitting.memory(|s: &mut Shown| s.words.get().copied()).ok_or("locked")?))
        }
        // another app's thing, asked for in that app's name, and where it opens
        Some("draft") => {
            let sitting = device.this_sitting().ok_or("locked")?;
            let read = || Ok(device.saves("mail").read(DRAFT)?.map(|t| String::from_utf8_lossy(&t.bytes).into_owned()));
            let text = sitting.kept(|s: &mut Shown| &mut s.draft, read)?;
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

// shown in docs/guide/developers/build-an-app/shared-spaces.md (core/git/testing/
// tests/docs.rs): compiled, and not run, as it needs a space and its boxes
#[allow(dead_code)]
// page: a shared thing
fn plan(device: &Device, record: &str, now: u64) -> Result<(), String> {
    let thing = device.create_shared_namespace(record, "files")?;
    device.with_shared(thing, true, |content| {
        content.put("plan.txt", b"Beans in the north bed", now)?;
        content.commit()?;
        Ok(())
    })
}
// page: end of it

// Connecting apps: Notes shows a draft of Mail's, and reads it again once told
#[test]
fn a_draft_of_mails_is_shown_and_read_again() {
    struct Mail;
    impl Service for Mail {
        fn forget(&self, _: &Device, _: u64) {}
    }
    let dir = tempfile::tempdir().unwrap();
    let device = commonty_app_device::testing::alone(dir.path());
    register();
    hooks::register("mail", &Mail);
    device.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    let shown = || notes(&device, &json!({ "do": "draft" })).unwrap();
    let (page, told) = std::sync::mpsc::channel();
    assert!(device.page.set(Box::new(move |apps| page.send(apps.to_vec()).unwrap())).is_ok());
    assert_eq!(shown()["text"], Value::Null);
    let mail = device.saves("mail");
    let mut on = None;
    for text in ["Dear Ann", "Dear Ann, yes"] {
        on = Some(mail.save_now(DRAFT, text.as_bytes(), on).unwrap());
        // Notes is told by the device, behind Mail's save, and tells its page:
        // what the page then asks for is the new text
        assert_eq!(told.recv_timeout(std::time::Duration::from_secs(30)).unwrap(), [APP]);
        assert_eq!(shown()["text"], text);
        assert_eq!(shown()["link"]["screen"], "mail");
    }
    device.lock(Why::Asked);
    assert!(notes(&device, &json!({ "do": "draft" })).is_err());
}

// Another device typed too: both texts are there
#[test]
fn a_note_typed_on_two_devices_is_kept_twice() {
    let dir = tempfile::tempdir().unwrap();
    let device = commonty_app_device::testing::alone(dir.path());
    register();
    device.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    notes(&device, &json!({ "do": "type", "text": "from here" })).unwrap();
    commonty_app_device::testing::typed_elsewhere(&device, NOTE, b"from there");
    let note = device.saves(APP).read(NOTE).unwrap().unwrap();
    assert_eq!(note.others.len(), 1);
    let other = device.saves(APP).read_other(NOTE, note.others[0].stamp).unwrap();
    let mut both = [note.bytes, other];
    both.sort();
    assert_eq!(both, [b"from here".to_vec(), b"from there".to_vec()]);
    device.lock(Why::Asked);
}
