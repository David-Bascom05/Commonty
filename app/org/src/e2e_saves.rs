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
        Box::new(FileStore::new(dir.join("keys"))),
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
