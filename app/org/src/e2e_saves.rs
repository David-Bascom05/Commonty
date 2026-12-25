//! A save into an organisation's space through the app's own path (`Reach`
//! and the network), on boxes with a retention service, without one and of
//! 0.46: it never fails for want of protection.
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::{first_invite, serve_box, ssh_key, Kind};
use commonty_app_keystore::FileStore;
use commonty_app_device::testing::{box_gate, place_id, runtime};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::sync::Arc;
use zeroize::Zeroizing;

fn a_shared_save_on(kind: Kind) {
    a_shared_save_on_then(kind, |_, _| {});
}

fn a_shared_save_on_then(kind: Kind, then: impl FnOnce(&Device, &str)) {
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();

    let dir = tmp.path().join("ann");
    let ann = Device::with_parts(
        &dir,
        Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
        Config {
            transport: Arc::new(Http::new(&url)),
            owner: Some(owner_key),
            admins: vec![admin_public.clone()],
            boxes: vec![],
            mail_url: None,
            mail_keys: vec![],
            names_key: Some(names_key),
            users_url: None,
            storage_url: None,
            storage_key: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        },
        None,
        None,
    );
    let secret = new_secret().unwrap();
    users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    ann.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: "ann".into() }).unwrap();
    ann.test_sign_up(Some(Zeroizing::new("654321".into()))).unwrap();

    // three boxes of the fleet, known to the device as the storage Worker
    // would name them, and reached as the app reaches any box
    let owner = ann.test_storage_root();
    let boxes: Vec<(u64, String)> = (1..=3u8)
        .map(|n| {
            let key = SigningKey::from_bytes(&[20 + n; 32]);
            let public = key.verifying_key().to_bytes();
            let gate = box_gate(public, owner_key, names_key, &url);
            (place_id(&public), serve_box(&rt, &tmp.path().join(format!("box{n}")), kind, owner, gate, key))
        })
        .collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ann.with_client_mut(|c| {
        for (place, spec) in &boxes {
            c.know_box(*place, spec, "box").map_err(|e| e.to_string())?;
        }
        ann.net.connect(c);
        c.sync().map_err(|e| e.to_string())?;
        Ok(())
    })
    .unwrap();

    let found: Org = serde_json::from_value(json!({ "do": "found", "name": "acme", "kind": "work" })).unwrap();
    let id = ann.org(&found).unwrap()["id"].as_str().unwrap().to_string();
    ann.shared_save_file(&id, "plan.txt", b"the plan").unwrap();
    // the save went out: not merely queued on this device
    let things = ann.shared_things(&id).unwrap();
    assert_eq!(things.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["plan.txt"]);
    // the key archive was kept; a list of no roots was not, here or on a box
    let kept = files_under(tmp.path());
    assert!(kept.iter().any(|p| p.to_string_lossy().ends_with(".sealed") && p.parent().is_some_and(|d| d.ends_with("shared-keys"))));
    for list in kept.iter().filter(|p| p.to_string_lossy().ends_with(".roots")) {
        let said: serde_json::Value = serde_json::from_slice(&std::fs::read(list).unwrap()).unwrap();
        assert!(said["roots"].as_array().is_some_and(|r| !r.is_empty()), "an empty list kept: {}", list.display());
    }
    then(&ann, &id);
}

// Files still waiting to be sent (saved offline, or refused at the time) go
// with the next save, and that save's own file with them: not one a turn
#[test]
fn a_save_sends_what_waits_and_itself() {
    a_shared_save_on_then(Kind::Plain, |ann, id| {
        for name in ["a.txt", "b.txt", "c.txt"] {
            ann.queue_shared_file(id, name, b"waited").unwrap();
        }
        ann.shared_save_file(id, "now.txt", b"saved now").unwrap();
        let mut names: Vec<_> = ann.shared_things(id).unwrap().into_iter().map(|t| t.name).collect();
        names.sort();
        assert_eq!(names, ["a.txt", "b.txt", "c.txt", "now.txt", "plan.txt"]);
    });
}

fn files_under(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let (mut dirs, mut files) = (vec![dir.to_path_buf()], Vec::new());
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap().map(Result::unwrap) {
            match e.file_type().unwrap().is_dir() {
                true => dirs.push(e.path()),
                false => files.push(e.path()),
            }
        }
    }
    files
}

#[test]
fn a_shared_save_on_boxes_with_a_retention_service() {
    a_shared_save_on(Kind::Retaining);
}

#[test]
fn a_shared_save_on_boxes_without_a_retention_service() {
    a_shared_save_on(Kind::Plain);
}

#[test]
fn a_shared_save_on_boxes_of_0_46() {
    a_shared_save_on(Kind::V046);
}

// what a person gives to a shared space from Files, their own and uploaded:
// all there, whole, nothing written over, and their own files as they were
#[test]
fn files_given_to_a_shared_space_arrive_whole_and_over_nothing() {
    a_shared_save_on_then(Kind::Plain, |ann, id| {
        let ask = |a: serde_json::Value| ann.files(&serde_json::from_value(a).unwrap());
        let big: Vec<u8> = (0..9_000_000u32).map(|i| (i % 251) as u8).collect();
        ann.save_file("lake/swim.mp4", &big).unwrap();
        ann.save_file("lake/deep/a.txt", b"deep").unwrap();
        for i in 0..8 { ann.save_file(&format!("lake/{i}.txt"), i.to_string().as_bytes()).unwrap(); }
        ann.save_file("plan.txt", b"mine").unwrap();
        // asked first: who reads each, by the name it gets there
        assert_eq!(ask(json!({ "do": "readers", "names": ["lake/", "plan.txt"], "space": id })).unwrap(),
            json!({ "to": [{ "name": "lake", "readers": ["ann"] }, { "name": "plan (2).txt", "readers": ["ann"] }] }));
        assert_eq!(ann.uploads().unwrap()["count"], 0, "asking gives nothing");
        ask(json!({ "do": "share", "names": ["lake/", "plan.txt"], "space": id })).unwrap();
        assert!(ask(json!({ "do": "share", "names": ["none.txt"], "space": id })).is_err());
        let settled = || {
            for _ in 0..600 {
                let v = ann.uploads().unwrap();
                if v["active"] == false && v["giving"] == false { return v; }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("still under way: {}", ann.uploads().unwrap());
        };
        assert_eq!(settled()["items"], json!([]));
        let there = || { let mut n: Vec<_> = ann.shared_things(id).unwrap().into_iter().map(|t| (t.name, t.size)).collect(); n.sort(); n };
        let n = |s: &str, l: u64| (s.to_string(), l);
        let mut want = vec![n("lake/deep/a.txt", 4), n("lake/swim.mp4", 9_000_000), n("plan (2).txt", 4), n("plan.txt", 8)];
        want.extend((0..8).map(|i| n(&format!("lake/{i}.txt"), 1)));
        want.sort();
        assert_eq!(there(), want);
        // one folder has one place, however long its first file takes
        let places: std::collections::BTreeSet<_> = ann.shared_things(id).unwrap().into_iter().filter(|t| t.name.starts_with("lake/")).map(|t| t.namespace).collect();
        assert_eq!(places.len(), 1, "{places:?}");
        let film = ann.shared_namespaces(id, commonty_accounts_core::access::Service::Files).unwrap().into_iter().find_map(|ns| ann.with_shared(ns, false, |c| c.get("lake/swim.mp4")).ok()).unwrap();
        assert!(film == big, "the film's bytes");
        assert_eq!(ann.with_client(|c| c.get("plan.txt").map_err(|e| e.to_string())).unwrap(), b"mine");
        // from the computer, while the person looks at the space
        let up = tempfile::tempdir().unwrap();
        std::fs::write(up.path().join("new.txt"), b"new").unwrap();
        ann.set_setting("space", &json!(id)).unwrap();
        ann.upload(vec![up.path().join("new.txt")], "lake", Some(id)).unwrap();
        assert_eq!(settled()["items"], json!([]));
        assert!(there().contains(&n("lake/new.txt", 3)), "{:?}", there());
        // someone who may read one folder, then every file
        let org = |a: serde_json::Value| ann.org(&serde_json::from_value(a).unwrap()).unwrap();
        let readers = || ask(json!({ "do": "readers", "names": ["lake/", "plan.txt"], "space": id })).unwrap()["to"].as_array().unwrap().iter()
            .map(|t| (t["name"].as_str().unwrap().to_string(), t["readers"].clone())).collect::<std::collections::BTreeMap<_, _>>();
        let lake = ann.shared_things(id).unwrap().into_iter().find(|t| t.name.starts_with("lake/")).unwrap().namespace.unwrap();
        org(json!({ "do": "add", "id": id, "username": "david", "rung": "read", "at": { "thing": ["files", lake] }, "pin": "654321" }));
        let r = readers();
        assert_eq!(r["lake"], json!(["ann", "david"]), "{r:?}");
        assert!(r.iter().all(|(n, who)| n == "lake" || *who == json!(["ann"])), "{r:?}");
        let david = hex::encode(ann.fresh_state().unwrap().account_named("david").unwrap());
        org(json!({ "do": "grant", "id": id, "who": { "person": david }, "rung": "read", "at": { "service": "files" }, "pin": "654321" }));
        let r = readers();
        assert!(r.len() == 2 && r.values().all(|who| *who == json!(["ann", "david"])), "{r:?}");
    });
}

// refused for good: its row says why and stays, the others go; tried again it
// says so again, given up nothing of it is left
#[test]
fn a_file_a_shared_space_refuses_keeps_its_row_and_holds_up_no_other() {
    a_shared_save_on_then(Kind::Plain, |ann, id| {
        let ask = |a: serde_json::Value| ann.files(&serde_json::from_value(a).unwrap());
        for n in ["a", "b", "c", "d", "e"] { ann.save_file(&format!("{n}.txt"), n.as_bytes()).unwrap(); }
        let settled = |what: &str| {
            for _ in 0..600 {
                let v = ann.uploads().unwrap();
                if v["active"] == false && v["giving"] == false { return v; }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("{what}: still under way: {}", ann.uploads().unwrap());
        };
        // a space that is not this person's: four refused, more than one round's failures
        let other = "ab".repeat(32);
        assert!(ask(json!({ "do": "readers", "names": ["a.txt"], "space": other })).is_err());
        ask(json!({ "do": "share", "names": ["a.txt", "b.txt", "c.txt", "d.txt"], "space": other })).unwrap();
        ask(json!({ "do": "share", "names": ["e.txt"], "space": id })).unwrap();
        let u = settled("shared");
        let rows: Vec<_> = u["items"].as_array().unwrap().iter().map(|i| (i["name"].as_str().unwrap(), i["state"].as_str().unwrap(), i["why"].as_str().unwrap())).collect();
        let mut names: Vec<_> = rows.iter().map(|r| r.0).collect();
        names.sort();
        assert_eq!(names, ["a.txt", "b.txt", "c.txt", "d.txt"], "{u}");
        assert!(rows.iter().all(|r| r.1 == "failed" && r.2 == "You cannot add files there"), "{u}");
        assert_eq!(u["done"], 1, "{u}");
        assert!(ann.shared_things(id).unwrap().iter().any(|t| t.name == "e.txt"));
        let one = u["items"][0]["id"].clone();
        ask(json!({ "do": "retry", "id": one })).unwrap();
        let u = settled("tried again");
        assert_eq!(u["items"].as_array().unwrap().len(), 4, "{u}");
        let one = u["items"][0]["id"].clone();
        ask(json!({ "do": "stop", "id": one })).unwrap();
        ask(json!({ "do": "stop", "id": null })).unwrap();
        assert_eq!(settled("given up")["items"], json!([]));
        assert_eq!(std::fs::read_dir(ann.dir.join("shared/outbox")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".stream")).count(), 0);
        assert_eq!(ann.with_client(|c| c.get("a.txt").map_err(|e| e.to_string())).unwrap(), b"a", "the person's own stays");
    });
}
