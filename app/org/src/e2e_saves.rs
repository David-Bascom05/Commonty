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

// Two devices of one member and one shared space, doing only what the app does: a
// save by one is what the other reads, also over it, and one made while locked
// arrives after the unlock
#[test]
fn a_shared_file_saved_on_one_device_is_read_on_the_other() {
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
    let made = |name: &str| {
        let dir = tmp.path().join(name);
        Device::with_parts(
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
        )
    };
    let pin = || Some(Zeroizing::new("654321".to_string()));
    let ann = made("laptop");
    let secret = new_secret().unwrap();
    users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    ann.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: "ann".into() }).unwrap();
    ann.test_sign_up(pin()).unwrap();
    let boxes: Vec<(u64, SigningKey, [u8; 32])> = (1..=3u8)
        .map(|n| {
            let key = SigningKey::from_bytes(&[20 + n; 32]);
            let public = key.verifying_key().to_bytes();
            (place_id(&public), key, public)
        })
        .collect();
    let specs: Vec<(u64, String)> = boxes
        .iter()
        .enumerate()
        .map(|(n, (place, key, public))| {
            let gate = box_gate(*public, owner_key, names_key, &url);
            (*place, serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, ann.test_storage_root(), gate, key.clone()))
        })
        .collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ann.with_client_mut(|c| {
        for (place, spec) in &specs {
            c.know_box(*place, spec, "box").map_err(|e| e.to_string())?;
        }
        ann.net.connect(c);
        c.sync().map(|_| ()).map_err(|e| e.to_string())
    })
    .unwrap();
    let phone = made("phone");
    let joining = phone.sign_in(&SignIn::Join { name: "ann".into(), pin: pin() }).unwrap().joining.unwrap();
    ann.manage(&commonty_app_core::commands::Manage::Approve { code: joining.code }).unwrap();
    assert!(phone.sign_in(&SignIn::Poll { pin: pin() }).unwrap().done);

    let org = |v: serde_json::Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let id = org(json!({ "do": "found", "name": "acme", "kind": "work" }))["id"].as_str().unwrap().to_string();
    phone.set_setting("space", &json!(id)).unwrap();
    ann.set_setting("space", &json!(id)).unwrap();
    let reads = |d: &Device| d.view("plan.txt").map(|v| v.text.unwrap_or_default());
    // what each app does by itself behind an unlock: the shared keys, and what
    // waits to be sent
    let turns = || {
        for d in [&ann, &phone, &ann] {
            d.after_unlock();
        }
    };
    turns();

    ann.save_locked("plan.txt", b"the plan").unwrap();
    turns();
    assert_eq!(reads(&phone).as_deref(), Ok("the plan"));

    phone.save_locked("plan.txt", b"the phone's plan").unwrap();
    turns();
    assert_eq!(reads(&ann).as_deref(), Ok("the phone's plan"));

    ann.lock(commonty_app_core::lock::Why::Asked);
    ann.save_locked("plan.txt", b"saved while locked").unwrap();
    ann.unlock(Some("654321")).unwrap();
    turns();
    // it cannot know what it replaces, so it is kept beside the file, and both
    // devices have it
    for (who, d) in [("the device that saved it", &ann), ("the other", &phone)] {
        let names: Vec<String> = d.shared_things(&id).unwrap().into_iter().map(|t| t.name).collect();
        let beside = names.iter().find(|n| n.starts_with("plan.txt.conflict-")).unwrap_or_else(|| panic!("{who} lists {names:?}"));
        assert_eq!(d.view(beside).map(|v| v.text).ok().flatten().as_deref(), Some("saved while locked"), "{who}");
        assert_eq!(reads(d).as_deref(), Ok("the phone's plan"), "{who}");
    }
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
