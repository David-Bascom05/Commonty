//! A password sent to someone without Commonty, with the door's own program
//! and two boxes (commonty_app_device::testing::links). A program of its own:
//! a process has one Passwords, on one device.
#![cfg(unix)]
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::links::Action;
use commonty_app_device::testing::links::*;
use commonty_app_device::testing::PIN;
use commonty_app_passwords::passwords::{start, PasswordsExt, Shell};
use serde_json::{json, Value};
use std::sync::Arc;

struct One(Device);

impl Shell for One {
    fn device(&self, f: &mut dyn FnMut(&Device)) {
        f(&self.0)
    }
    fn tell(&self, _: &str) {}
    fn show(&self) {}
}

#[test]
fn a_password_opens_once_and_is_gone() {
    commonty_app_passwords::register();
    let w = world();
    let d = &w.ann;
    start(d, Arc::new(One(d.clone())));
    let pw = |a: Value| d.passwords(&a).unwrap();
    until("Passwords starts", || d.passwords(&json!({ "do": "start", "pin": PIN })).ok());
    let bank = pw(json!({ "do": "save", "item": { "type": 1, "name": "Bank", "notes": "the vault is behind the painting",
        "fields": [{ "name": "Pet", "value": "Rex", "type": 1 }],
        "login": { "username": "ana", "password": "made-up-1", "totp": "JBSWY3DPEHPK3PXP", "uris": [{ "uri": "https://bank.example" }] } } }));
    let from = format!("item/{}", bank["id"].as_str().unwrap());
    let act = |a: Value| d.links(&serde_json::from_value::<Action>(a).unwrap());
    let make = || act(json!({ "do": "make", "app": "passwords", "from": [from], "opens": 1 })).unwrap()["made"].as_str().unwrap().to_string();
    // never one that stays open, nor one others add to
    assert!(act(json!({ "do": "make", "app": "passwords", "from": [from] })).is_err());
    let one = make();
    let at = ready(d, &one)["address"].as_str().unwrap().to_string();
    assert!(act(json!({ "do": "set", "id": one, "until": 0, "password": null, "adds": true })).is_err());
    // each person gets one of their own
    let two = make();
    assert_ne!(one, two);
    let at_two = ready(d, &two)["address"].as_str().unwrap().to_string();

    // it is what it was as it was made, also when Passwords is closed again
    let mut newer = bank.clone();
    newer["login"]["password"] = "made-up-2".into();
    pw(json!({ "do": "save", "item": newer, "revisionDate": bank["revisionDate"] }));
    pw(json!({ "do": "close" }));
    d.links_now();
    assert_eq!(link(d, &one).unwrap()["state"], "ready");

    let (list, got) = opened(w.site, &at, None).unwrap();
    assert_eq!((list.kind.as_str(), list.title.as_str(), list.opens), ("passwords", "Bank", 1));
    let rows: Value = serde_json::from_slice(&got["Bank.txt#rows"]).unwrap();
    assert_eq!(rows, json!([
        { "label": "Username", "value": "ana", "secret": false },
        { "label": "Password", "value": "made-up-1", "secret": true },
        { "label": "Website", "value": "https://bank.example", "secret": false }]));
    assert_eq!(got["Bank.txt"], b"Username: ana\nPassword: made-up-1\nWebsite: https://bank.example\n");
    for not in ["JBSWY3DPEHPK3PXP", "Rex", "painting"] {
        assert!(!got.values().any(|b| String::from_utf8_lossy(b).contains(not)), "{not}");
    }

    // nobody else, and its owner is told when it was
    assert_eq!(opened(w.site, &at, None).err(), Some(404));
    let told = until("that it was opened is said", || {
        d.links_now();
        link(d, &one).filter(|l| l["state"] == "opened")
    });
    assert_eq!((told["title"].as_str(), told["address"].as_str()), (Some("Bank"), Some("")));
    assert!(told["openedAt"].as_u64().unwrap() > 0);
    // the other one still opens, once
    assert!(opened(w.site, &at_two, None).is_ok());
    assert_eq!(opened(w.site, &at_two, None).err(), Some(404));

    // one that asks for the PIN each time asks for it here too, and with less
    // there is no link
    until("Passwords is open again", || d.passwords(&json!({ "do": "start", "pin": PIN })).ok());
    let safe = pw(json!({ "do": "save", "item": { "type": 1, "name": "Safe", "reprompt": 1, "login": { "username": "ana", "password": "made-up-3" } } }));
    let give = |pin: Value| act(json!({ "do": "make", "app": "passwords", "from": [format!("item/{}", safe["id"].as_str().unwrap())], "opens": 1, "pin": pin }));
    let there = || act(json!({ "do": "list" })).unwrap()["links"].as_array().unwrap().len();
    let before = there();
    for pin in [Value::Null, json!(""), json!("000000")] {
        assert!(give(pin.clone()).is_err(), "{pin}");
    }
    assert_eq!(there(), before);
    assert!(give(json!(PIN)).unwrap()["made"].is_string());
    assert_eq!(there(), before + 1);
    d.lock(Why::Asked);
    w.rt.shutdown_background();
}
