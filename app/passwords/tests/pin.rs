#![cfg(unix)]
// Passwords' own keys and the device's PIN (docs/design/passwords.md, Keys and
// unlock): what a person meets after the PIN is another one. One test here:
// Passwords' server is one for a process
use commonty_app_passwords::passwords::{start, PasswordsExt, Shell, FOLDER};
use commonty_app_device::device::{Device, STORAGE};
use commonty_app_keystore::{Error, FileStore, KeyStore, Result, Secret};
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

// a store that locks itself after wrong PINs, as a TPM does: each is counted
struct Counting(FileStore, Arc<AtomicUsize>);

impl KeyStore for Counting {
    fn id(&self) -> &'static str {
        self.0.id()
    }
    fn kind(&self) -> &'static str {
        self.0.kind()
    }
    fn needs_pin(&self) -> bool {
        true
    }
    fn put(&self, name: &str, secret: &[u8], pin: Option<&str>) -> Result<()> {
        self.0.put(name, secret, pin)
    }
    fn get(&self, name: &str, pin: Option<&str>) -> Result<Option<Secret>> {
        let r = self.0.get(name, pin);
        if matches!(r, Err(Error::Refused)) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
        r
    }
}

struct Window(Device);

impl Shell for Window {
    fn device(&self, f: &mut dyn FnMut(&Device)) {
        f(&self.0)
    }
    fn tell(&self, _: &str) {}
    fn show(&self) {}
}

// an unlocked device with one made-up login, and its count of wrong PINs
fn device(tmp: &std::path::Path, pin: &str) -> (Device, Arc<AtomicUsize>) {
    let storage = tmp.join(STORAGE);
    let keys = commonty_storage::keys::Keys::generate().unwrap();
    let mut c = Client::create(&storage, "laptop", keys.clone()).unwrap();
    let id = "8a9b0c1d-0000-4000-8000-000000000001";
    c.put(&format!("{FOLDER}items/{id}.json"), json!({ "id": id, "type": 1, "name": "Bank", "login": { "username": "ana", "password": "made-up" }, "creationDate": "2026-01-01T00:00:00.000Z", "revisionDate": "2026-01-01T00:00:00.000Z", "deletedDate": null }).to_string().as_bytes()).unwrap();
    c.save().unwrap();
    drop(c);
    for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] {
        let _ = std::fs::remove_file(storage.join(f));
    }
    std::fs::write(storage.join("key"), keys.master()).unwrap();
    let mut cfg = commonty_app_device::signin::Config::from_fleet();
    (cfg.storage_url, cfg.storage_key) = (None, None);
    let wrong = Arc::new(AtomicUsize::new(0));
    let d = Device::with_parts(tmp, Box::new(Counting(FileStore::with_cost(tmp.join("keys"), 8 * 1024, 1), wrong.clone())), cfg, None, None);
    commonty_app_passwords::register();
    start(&d, Arc::new(Window(d.clone())));
    d.unlock(Some(pin)).unwrap();
    d.change_settings(|s| s.passwords = true).unwrap();
    (d, wrong)
}

fn act(d: &Device, v: Value) -> std::result::Result<Value, String> {
    d.passwords(&v)
}

#[test]
fn keys_that_cannot_be_opened_are_made_anew_once_and_said() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, wrong) = device(tmp.path(), "123456");
    // the key store as it is before Passwords has any keys
    std::fs::create_dir(tmp.path().join("before")).unwrap();
    for f in std::fs::read_dir(tmp.path().join("keys")).unwrap() {
        let f = f.unwrap();
        std::fs::copy(f.path(), tmp.path().join("before").join(f.file_name())).unwrap();
    }
    assert!(act(&d, json!({ "do": "unlock", "pin": "123456" })).unwrap()["renewed"].is_null());
    act(&d, json!({ "do": "draftKeep", "name": "new-1", "item": { "name": "half" } })).unwrap();
    act(&d, json!({ "do": "close" })).unwrap();
    // its keys left under another PIN while it is open: kept again from what it is open with, nothing lost
    let store = FileStore::with_cost(tmp.path().join("keys"), 8 * 1024, 1);
    act(&d, json!({ "do": "unlock", "pin": "123456" })).unwrap();
    let kept = store.get(commonty_passwords::KEY_NAME, Some("123456")).unwrap().unwrap();
    store.put(commonty_passwords::KEY_NAME, &kept, Some("000000")).unwrap();
    assert!(act(&d, json!({ "do": "unlock", "pin": "123456" })).unwrap()["renewed"].is_null());
    assert_eq!(store.get(commonty_passwords::KEY_NAME, Some("123456")).unwrap().unwrap().as_slice(), kept.as_slice());
    assert_eq!(act(&d, json!({ "do": "draftRead" })).unwrap()["drafts"].as_array().unwrap().len(), 1);
    act(&d, json!({ "do": "close" })).unwrap();
    // its keys left under another PIN than the device's
    store.put(commonty_passwords::KEY_NAME, &kept, Some("000000")).unwrap();
    // a wrong PIN stays one, and touches nothing
    assert!(act(&d, json!({ "do": "unlock", "pin": "999999" })).is_err());
    assert_eq!(store.get(commonty_passwords::KEY_NAME, Some("000000")).unwrap().unwrap().as_slice(), kept.as_slice());
    let before = wrong.load(Ordering::SeqCst);
    assert_eq!(act(&d, json!({ "do": "unlock", "pin": "123456" })).expect("opened with the device's PIN")["renewed"], json!({ "unfinished": 1 }));
    assert!(act(&d, json!({ "do": "items" })).unwrap().to_string().contains("Bank"), "every entry is there");
    assert_eq!(wrong.load(Ordering::SeqCst), before + 1, "the store hears a wrong PIN once");
    act(&d, json!({ "do": "close" })).unwrap();
    assert!(act(&d, json!({ "do": "unlock", "pin": "123456" })).unwrap()["renewed"].is_null(), "said once");
    assert_eq!(wrong.load(Ordering::SeqCst), before + 1, "and never again");
    // no keys kept any more, and an unfinished entry left from them: said as well, once
    act(&d, json!({ "do": "draftKeep", "name": "new-2", "item": { "name": "half" } })).unwrap();
    act(&d, json!({ "do": "close" })).unwrap();
    std::fs::remove_dir_all(tmp.path().join("keys")).unwrap();
    std::fs::rename(tmp.path().join("before"), tmp.path().join("keys")).unwrap();
    assert_eq!(act(&d, json!({ "do": "unlock", "pin": "123456" })).unwrap()["renewed"], json!({ "unfinished": 1 }));
    act(&d, json!({ "do": "close" })).unwrap();
    assert!(act(&d, json!({ "do": "unlock", "pin": "123456" })).unwrap()["renewed"].is_null());
    // the device's PIN changed: its keys follow in the same step, and what is unfinished with them
    act(&d, json!({ "do": "draftKeep", "name": "new-3", "item": { "name": "half" } })).unwrap();
    act(&d, json!({ "do": "madeKeep", "password": "made-up" })).unwrap();
    act(&d, json!({ "do": "close" })).unwrap();
    let before = wrong.load(Ordering::SeqCst);
    d.change_pin("123456", "654321").unwrap();
    assert!(act(&d, json!({ "do": "unlock", "pin": "654321" })).unwrap()["renewed"].is_null(), "the same keys");
    assert_eq!(act(&d, json!({ "do": "draftRead" })).unwrap()["drafts"].as_array().unwrap().len(), 1);
    assert_eq!(act(&d, json!({ "do": "madeRead" })).unwrap()["made"].as_array().unwrap().len(), 1);
    assert_eq!(wrong.load(Ordering::SeqCst), before, "no wrong PIN on the way");
}
