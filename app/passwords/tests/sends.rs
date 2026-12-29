//! A Send given to someone without Commonty, with the door's own program and two
//! boxes (commonty_app_device::testing::links). A program of its own: a process
//! has one Passwords, on one device.
#![cfg(unix)]
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::links::Action;
use commonty_app_device::testing::links::*;
use commonty_app_device::testing::PIN;
use commonty_app_passwords::passwords::{start, PasswordsExt, Shell};
use commonty_passwords::crypto::SymKey;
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
fn a_send_opens_for_a_stranger_as_it_is_now_and_no_longer_than_chosen() {
    commonty_app_passwords::register();
    let w = world();
    let d = &w.ann;
    start(d, Arc::new(One(d.clone())));
    let pw = |a: Value| d.passwords(&a).unwrap();
    let open = || until("Passwords is open", || d.passwords(&json!({ "do": "start", "pin": PIN })).ok());
    open();
    let act = |a: Value| d.links(&serde_json::from_value::<Action>(a).unwrap());
    let send = |id: &str| pw(json!({ "do": "sends" }))["sends"].as_array().unwrap().iter().find(|s| s["id"] == id).cloned().unwrap();
    let save = |more: Value| {
        let mut a = json!({ "do": "sendSave", "name": "Wifi", "text": "made-up-1", "notes": "only for me", "deleteInDays": 7, "hidden": true });
        a.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
        pw(a)["id"].as_str().unwrap().to_string()
    };

    // it stays open for anyone, and says nothing of its owner's own notes
    let id = save(json!({}));
    let s = send(&id);
    let (link_id, at) = (s["link"].as_str().unwrap().to_string(), s["address"].as_str().unwrap().to_string());
    ready(d, &link_id);
    for _ in 0..2 {
        let (list, got) = opened(w.site, &at, None).unwrap();
        assert_eq!((list.kind.as_str(), list.title.as_str(), list.opens), ("passwords", "Wifi", 0));
        assert_eq!(serde_json::from_slice::<Value>(&got["Wifi.txt#rows"]).unwrap(), json!([{ "label": "Text", "value": "made-up-1", "secret": true }]));
        assert_eq!(got["Wifi.txt"], b"made-up-1");
        assert!(!got.values().any(|b| String::from_utf8_lossy(b).contains("only for me")));
    }
    // nobody adds files to it, and there is no second link to it
    assert!(act(json!({ "do": "set", "id": link_id, "until": 0, "password": null, "adds": true })).is_err());
    assert!(act(json!({ "do": "make", "app": "passwords", "from": [format!("send/{id}")], "opens": 1 })).is_err());

    // changed, under another name and with a password: the same address, and nothing of what it was
    assert_eq!(save(json!({ "id": id, "name": "Guests", "text": "made-up-2", "password": "open sesame" })), id);
    assert_eq!(send(&id)["address"], at.as_str());
    ready(d, &link_id);
    // (a door takes it up a moment after it is ordered)
    until("it asks for the password", || opened(w.site, &at, None).err().filter(|e| *e == 401));
    let got = opened(w.site, &at, Some("open sesame")).unwrap().1;
    assert_eq!(got.keys().map(String::as_str).collect::<Vec<_>>(), ["Guests.txt", "Guests.txt#rows"]);
    assert_eq!(got["Guests.txt"], b"made-up-2");
    // an edit without one leaves the password
    save(json!({ "id": id, "name": "Guests", "text": "made-up-3" }));
    ready(d, &link_id);
    until("the new text", || opened(w.site, &at, Some("open sesame")).unwrap().1.get("Guests.txt").filter(|b| *b == b"made-up-3").cloned());
    assert_eq!(opened(w.site, &at, None).err(), Some(401));

    // made for one opening, by an edit: one browser gets it, and then nobody
    save(json!({ "id": id, "name": "Guests", "text": "made-up-3", "maxAccessCount": 1 }));
    ready(d, &link_id);
    until("one opening", || (opened(w.site, &at, Some("open sesame")).unwrap().0.opens == 1).then_some(()));
    assert_eq!(opened(w.site, &at, Some("open sesame")).err(), Some(404));

    // a file, as a Bitwarden app sealed it: given open, under its own name
    let (secret, file) = ([7u8; 16], "22222222-2222-4222-8222-222222222222");
    let record = json!({ "id": file, "type": 1, "name": "Map", "fileName": "map.pdf", "fileId": "f", "size": 60, "secret": "BwcHBwcHBwcHBwcHBwcHBw",
        "deletionDate": "2099-01-01T00:00:00.000Z", "expirationDate": null, "disabled": false, "revisionDate": "2026-12-01T00:00:00.000Z" });
    let sealed = SymKey::send(&secret).encrypt(b"%PDF made up").to_buffer().unwrap();
    d.with_client_mut(|c| {
        for (name, bytes) in [(format!("files/sends/{file}"), sealed), (format!("sends/{file}.json"), record.to_string().into_bytes())] {
            c.put(&format!("{}{name}", commonty_app_passwords::passwords::FOLDER), &bytes).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .unwrap();
    pw(json!({ "do": "close" }));
    // with Passwords closed what was sent stays as it was, and what was not waits for it
    d.link_keep("passwords", &format!("send/{file}"), 4_000_000_000, 0, None).unwrap();
    let kept = d.links_kept("passwords").unwrap().into_iter().find(|k| k.from.ends_with(file)).unwrap();
    until("it waits for Passwords", || link(d, &kept.id).filter(|l| l["state"] == "sending" && l["failed"].is_string()));
    open();
    ready(d, &kept.id);
    let (list, got) = opened(w.site, &kept.address, None).unwrap();
    assert_eq!((list.title.as_str(), got["map.pdf"].as_slice()), ("Map", b"%PDF made up".as_slice()));
    pw(json!({ "do": "close" }));
    d.links_now();
    assert_eq!(link(d, &kept.id).unwrap()["state"], "ready");
    open();

    // deleted, it opens for nobody
    pw(json!({ "do": "sendDelete", "id": file }));
    until("it has ended", || {
        d.links_now();
        opened(w.site, &kept.address, None).err().filter(|e| *e == 404)
    });
    d.lock(Why::Asked);
    w.rt.shutdown_background();
}
