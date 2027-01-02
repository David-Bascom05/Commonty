//! A family library in the one search, as two of its members have it: a users
//! service, two boxes, and a device each.
use crate::e2e_look::{add, ask, ids, looking, until, BLUE, GREEN, RED};
use crate::photos_family_find::Pictures;
use crate::photos::PhotosExt;
use crate::photos_find::Photos;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::find::{find, find_with, Asked, Chip, Found, How};
use commonty_app_device::shelf;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::*;
use commonty_app_keystore::FileStore;
use commonty_app_org::prelude::*;
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::Arc;

fn asked(family: &str, words: &str, chips: Vec<Chip>) -> Asked {
    Asked { app: "photos".into(), words: words.into(), chips, space: family.into(), by: "t".into(), turn: 1, ..Asked::default() }
}
fn search(d: &Device, family: &str, words: &str) -> Found { find(d, asked(family, words, vec![])).unwrap() }
fn learned(d: &Device) -> usize { shelf::of::<Pictures>(d).map_or(0, |s| (0..s.parts()).map(|p| s.ids_in(p).count()).sum()) }

#[test]
fn photos_a_familys_library_is_found_on_each_members_own_device_and_nowhere_else() {
    crate::register();
    // (a test that fails does not wait for the boxes' last callers)
    struct Boxes<T>(Option<T>, fn(T));
    impl<T> Drop for Boxes<T> { fn drop(&mut self) { if let Some(rt) = self.0.take() { (self.1)(rt); } } }
    let rt = Boxes(Some(runtime()), |rt| rt.shutdown_background());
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
    let signed_up = |name: &str| {
        let dir = tmp.path().join(name);
        let d = Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Http::new(&url)), owner: Some(owner_key), admins: vec![admin_public.clone()], boxes: vec![],
            mail_url: None, mail_keys: vec![], names_key: Some(names_key), users_url: None, storage_url: None, storage_key: None,
            transport_relays: Vec::new(), domain: "commonty.org".into(),
        }, None, None);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        d
    };
    let (ann, ravi) = (signed_up("ann"), signed_up("ravi"));
    let boxes: Vec<BoxRec> = (1..=2u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(rt.0.as_ref().unwrap(), &tmp.path().join(format!("box{n}")), Kind::Plain, ann.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for d in [&ann, &ravi] {
        d.with_client_mut(|c| {
            for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v.clone()).unwrap()).unwrap_or_else(|e| panic!("{v}: {e}"));
    let family = org(json!({ "do": "found", "name": "oaks", "kind": "family" }))["id"].as_str().unwrap().to_string();
    let of = add(&ann, &[("a", RED), ("b", GREEN), ("c", BLUE)]);
    ann.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
    let people = org(json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN }));
    let who = people["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap()["key"].clone();
    let library = ask(&ann, json!({ "do": "sharedFamilySync", "org": family }))["album"].clone();
    ask(&ann, json!({ "do": "sharedAdd", "album": library, "ids": of[..2] }));

    // ravi's own device looks at it, without anybody opening it there
    ask(&ravi, json!({ "do": "open", "view": "timeline" }));
    looking(&ravi);
    // (its first look asks for the library's keys, and ann's device gives them in its upkeep)
    until("found by what it shows", || { let _ = ann.shared_maintenance(); ids(&search(&ravi, &family, "red")) == [of[0].clone()] });
    let red = search(&ravi, &family, "red");
    assert_eq!((red.hits[0].how, red.hits[0].under.as_str(), &red.hits[0].open.1["shared"]), (How::Looks, "Added by ann", &of[0]));
    until("both", || learned(&ravi) == 2);
    // who added it, and the day, are as names
    let both = search(&ravi, &family, "Ann");
    assert!(both.n == Some(2) && both.hits.iter().all(|h| h.how == How::Named));
    let chip = Chip { kind: "person".into(), value: "nobody".into(), n: None };
    assert_eq!(find(&ravi, asked(&family, "red", vec![chip])).unwrap().n, Some(0));
    // the picture it says is one the window can show
    let token = ask(&ravi, json!({ "do": "session" }))["token"].as_str().unwrap().to_string();
    assert!(!ravi.photo_bytes(&format!("/{token}/a/{}", red.hits[0].picture.as_ref().unwrap())).unwrap().0.is_empty());

    // what was not added is not there; nothing of it is among ravi's own, in storage or for a program
    assert_eq!((search(&ravi, &family, "blue").n, search(&ravi, "", "red").n), (Some(0), Some(0)));
    let index = crate::photos::parts(&ravi).unwrap().of::<crate::photos_by_look::Here>().index();
    assert!(index.is_none_or(|i| i.is_empty()));
    let program = Photos { albums: None, people: true, family: false };
    assert_eq!(find_with(&ravi, asked(&family, "red", vec![]), &program).unwrap().n, None);

    // taken out: found no more, and what was learned of it goes
    ask(&ann, json!({ "do": "sharedRemove", "album": library, "ids": [of[0]] }));
    until("gone", || search(&ravi, &family, "red").n == Some(0) && learned(&ravi) == 1);
    assert_eq!(ids(&search(&ravi, &family, "green")), [of[1].clone()]);

    // the switch takes all of it, and gives it back
    ask(&ravi, json!({ "do": "switch", "key": "looks", "on": false }));
    until("nothing learned is left", || learned(&ravi) == 0);
    assert_eq!((search(&ravi, &family, "green").n, search(&ravi, &family, "ann").n), (Some(0), Some(1)));
    ask(&ravi, json!({ "do": "switch", "key": "looks", "on": true }));
    looking(&ravi);
    until("learned anew", || learned(&ravi) == 1);
    let kept = || std::fs::read_dir(&ravi.dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("photos-family-"));
    assert!(kept());

    // no longer of the family: nothing of its library is found or kept here
    org(json!({ "do": "remove", "id": family, "person": who, "pin": PIN }));
    until("not ravi's any more", || search(&ravi, &family, "ann").n == Some(0) && learned(&ravi) == 0);

    // no longer the account's device: not even an empty file stays
    ravi.lock(commonty_app_core::lock::Why::Asked);
    commonty_app_device::hooks::revoked(&ravi);
    assert!(!kept());
}
