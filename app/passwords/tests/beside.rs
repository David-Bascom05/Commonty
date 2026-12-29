#![cfg(unix)]
// A form opened before a sync and saved after it (docs/design/passwords.md,
// Conflicts): the other device's change is kept, whatever its clock says. One
// test here: Passwords' server is one for a process
use commonty_app_device::device::{Device, STORAGE};
use commonty_app_keystore::FileStore;
use commonty_app_passwords::passwords::{start, PasswordsExt, Shell, FOLDER};
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::sync::Arc;

struct Window(Device);

impl Shell for Window {
    fn device(&self, f: &mut dyn FnMut(&Device)) {
        f(&self.0)
    }
    fn tell(&self, _: &str) {}
    fn show(&self) {}
}

const ID: &str = "8a9b0c1d-0000-4000-8000-000000000001";
const PIN: Option<&str> = Some("123456");

fn bank(password: &str, notes: &str, revised: &str) -> Vec<u8> {
    json!({ "id": ID, "type": 1, "name": "Bank", "notes": notes, "login": { "username": "ana", "password": password }, "creationDate": "2026-01-01T00:00:00.000Z", "revisionDate": revised, "deletedDate": null }).to_string().into_bytes()
}

#[test]
fn a_save_from_a_form_opened_before_a_sync_keeps_the_other_change() {
    let tmp = tempfile::tempdir().unwrap();
    let storage = tmp.path().join(STORAGE);
    let keys = commonty_storage::keys::Keys::generate().unwrap();
    let path = format!("{FOLDER}items/{ID}.json");
    let mut c = Client::create(&storage, "laptop", keys.clone()).unwrap();
    c.put(&path, &bank("first", "", "2026-06-01T00:00:00.000Z")).unwrap();
    c.save().unwrap();
    drop(c);
    for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] {
        let _ = std::fs::remove_file(storage.join(f));
    }
    std::fs::write(storage.join("key"), keys.master()).unwrap();
    let mut cfg = commonty_app_device::signin::Config::from_fleet();
    (cfg.storage_url, cfg.storage_key) = (None, None);
    let d = Device::with_parts(tmp.path(), Box::new(FileStore::with_cost(tmp.path().join("keys"), 8 * 1024, 1)), cfg, None, None);
    commonty_app_passwords::register();
    start(&d, Arc::new(Window(d.clone())));
    d.unlock(PIN).unwrap();
    d.change_settings(|s| s.passwords = true).unwrap();
    let ask = |v: Value| d.passwords(&v).unwrap();
    ask(json!({ "do": "unlock", "pin": PIN }));
    let items = || ask(json!({ "do": "items" }))["items"].as_array().unwrap().clone();
    let mut form = items()[0].clone();
    // the phone's change comes with a sync, by a clock five months behind
    d.by("passwords").with_client_lent(|c| {
        c.put(&path, &bank("the phone's", "from the phone", "2026-01-02T00:00:00.000Z")).map_err(|e| e.to_string())?;
        c.save().map_err(|e| e.to_string())
    })
    .unwrap();
    commonty_app_device::hooks::records_changed(&d); // what a sync does
    assert_eq!(items()[0]["login"]["password"], "the phone's");
    form["login"]["password"] = "typed here".into();
    let saved = ask(json!({ "do": "save", "item": form, "revisionDate": form["revisionDate"] }));
    let all = items();
    let mut both: Vec<&str> = all.iter().map(|r| r["login"]["password"].as_str().unwrap()).collect();
    both.sort_unstable();
    assert_eq!(both, ["the phone's", "typed here"], "neither is lost");
    assert!(all.iter().any(|r| r["id"] == saved["beside"] && r["editable"] == false), "the two are shown to choose from");
    let typed = all.iter().find(|r| r["login"]["password"] == "typed here").unwrap();
    assert_eq!(typed["passwordHistory"][0]["password"], "first", "the one the form began with");
    // one of both, and the next saves go on from it
    let one = ask(json!({ "do": "settle", "id": saved["beside"], "take": [] }));
    assert_eq!((items().len(), &one["id"]), (1, &json!(ID)));
    let mut form = items()[0].clone();
    for n in ["one", "two"] {
        form["notes"] = n.into();
        let saved = ask(json!({ "do": "save", "item": form, "revisionDate": form["revisionDate"] }));
        assert!(saved["beside"].is_null());
        form["version"] = saved["version"].clone();
        form["revisionDate"] = saved["revisionDate"].clone();
    }
    assert_eq!((items().len(), &items()[0]["notes"]), (1, &json!("two")));
    // nothing of the screen's is stored
    let stored: Value = d.with_client(|c| c.get(&path).map_err(|e| e.to_string())).map(|b| serde_json::from_slice(&b).unwrap()).unwrap();
    assert!(stored.get("version").is_none() && stored.get("editable").is_none());
}
