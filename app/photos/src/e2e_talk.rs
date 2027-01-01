//! Likes and comments in a shared album (photos-shared-albums.md, Likes and comments) end
//! to end: a users service, a box for each of two people and one more, two people and a second device of one.
use crate::prelude::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::*;
use commonty_app_keystore::FileStore;
use commonty_app_org::prelude::*;
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use zeroize::Zeroizing;

// the users service, out of reach while `away`
struct Line { http: Http, away: Arc<AtomicBool> }
impl Transport for Line {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if self.away.load(SeqCst) { return Err("no connection".into()); }
        self.http.call(method, path, body)
    }
}

#[test]
fn members_like_and_comment_offline_too_and_who_is_taken_out_writes_nothing_more() {
    crate::register();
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
    let away = Arc::new(AtomicBool::new(false));
    let device = |name: &str, boxes: &[BoxRec]| {
        let dir = tmp.path().join(name);
        Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Line { http: Http::new(&url), away: if name == "ann" { away.clone() } else { Default::default() } }),
            owner: Some(owner_key), admins: vec![admin_public.clone()], boxes: boxes.to_vec(), mail_url: None, mail_keys: vec![],
            names_key: Some(names_key), users_url: None, storage_url: None, storage_key: None, transport_relays: Vec::new(), domain: "commonty.org".into(),
        }, None, None)
    };
    let signed_up = |name: &str| {
        let d = device(name, &[]);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        let recovery = d.test_sign_up(pin()).unwrap().recovery.unwrap();
        (d, recovery)
    };
    let (ann, recovery) = signed_up("ann");
    let (ravi, _) = signed_up("ravi");
    let boxes: Vec<BoxRec> = (1..=3u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, if n < 3 { &ann } else { &ravi }.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let meet = |d: &Device| d.with_client_mut(|c| {
        for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
        d.net.connect(c);
        Ok(())
    }).unwrap();
    meet(&ann);
    meet(&ravi);
    let mut photo = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut photo).encode_image(&image::RgbImage::from_pixel(64, 48, image::Rgb([9, 99, 3]))).unwrap();
    let id = ann.photos_add(vec![("lake.jpg".into(), photo, 1_700_000_000)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let family = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    let album = ann.photos(&json!({ "do": "sharedNew", "org": family, "name": "Lake" })).unwrap()["album"].as_str().unwrap().to_string();
    let people = org(json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN }));
    let ravis = people["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap().clone();
    let sync = |d: &Device| d.photos(&json!({ "do": "sharedSync", "album": album })).unwrap();
    // ravi's first look: from it on he can be given the album's keys
    assert!(ravi.photos(&json!({ "do": "sharedSync", "album": album })).is_err());
    ann.photos(&json!({ "do": "sharedAdd", "album": album, "ids": [id] })).unwrap();
    sync(&ravi);

    let ask = |d: &Device, on: &str| d.photos(&json!({ "do": "sharedTalk", "album": album, "on": on })).unwrap();
    let does = |d: &Device, on: &str, more: Value| {
        let mut a = json!({ "do": "sharedTalkDo", "album": album, "on": on });
        for (k, v) in more.as_object().unwrap() { a[k] = v.clone(); }
        d.photos(&a)
    };
    let lines = |v: &Value| v["lines"].as_array().unwrap().iter().map(|l| format!("{}: {}", l["name"].as_str().unwrap(), l["text"].as_str().unwrap())).collect::<Vec<_>>();

    // ravi likes the photo and writes on it and on the album
    does(&ravi, &id, json!({ "act": "like", "yes": true })).unwrap();
    does(&ravi, "", json!({ "act": "say", "text": "a good week" })).unwrap();
    assert_eq!(lines(&does(&ravi, &id, json!({ "act": "say", "text": "lovely" })).unwrap()), ["You: lovely"]);
    ravi.photos_talk_send();
    assert_eq!(ask(&ravi, &id)["lines"][0]["waiting"], false);
    sync(&ann);
    let seen = ask(&ann, &id);
    assert_eq!((lines(&seen), &seen["likes"], &seen["liked"]), (vec!["ravi: lovely".to_string()], &json!(["ravi"]), &json!(false)));
    assert_eq!(lines(&ask(&ann, "")), ["ravi: a good week"]);
    assert_eq!(ann.photos(&json!({ "do": "sharedTalkCounts", "album": album })).unwrap(), json!({ "": [0, 1], id.as_str(): [1, 1] }));
    // ravi does not manage the album: he takes out nobody's
    assert_eq!(ask(&ann, &id)["lines"][0]["remove"], true);

    // ann with no connection: written down, shown, and there after a restart
    away.store(true, SeqCst);
    does(&ann, &id, json!({ "act": "say", "text": "from the train" })).unwrap();
    ann.photos_talk_send();
    drop(ann);
    let ann = device("ann", &boxes);
    ann.unlock(Some(PIN)).unwrap();
    let waiting = ask(&ann, &id);
    assert_eq!((lines(&waiting), &waiting["lines"][1]["waiting"]), (vec!["ravi: lovely".to_string(), "You: from the train".into()], &json!(true)));
    // her tablet says something meanwhile
    let tablet = device("tablet", &boxes);
    tablet.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery.clone()), pin: pin() }).unwrap();
    meet(&tablet);
    away.store(false, SeqCst);
    // (one who reads gives the new device the album's keys)
    let _ = tablet.photos(&json!({ "do": "sharedSync", "album": album }));
    sync(&ann);
    sync(&tablet);
    does(&tablet, &id, json!({ "act": "say", "text": "from the tablet" })).unwrap();
    tablet.photos_talk_send();
    ann.photos_talk_send();
    for d in [&ravi, &tablet, &ann] { sync(d); }
    let texts = |d: &Device| { let mut t: Vec<String> = ask(d, &id)["lines"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap().into()).collect(); t.sort(); t };
    for d in [&ravi, &tablet, &ann] { assert_eq!(texts(d), ["from the tablet", "from the train", "lovely"]); }

    // one's own is changed from the other device and deleted; a manager
    // takes another's out, and nobody else does
    let key = |d: &Device, text: &str| ask(d, &id)["lines"].as_array().unwrap().iter().find(|l| l["text"] == text).unwrap().clone();
    does(&ann, &id, json!({ "act": "change", "id": key(&ann, "from the tablet")["id"], "text": "from home" })).unwrap();
    does(&ann, &id, json!({ "act": "back", "id": key(&ann, "from the train")["id"] })).unwrap();
    let hers = key(&ravi, "from the tablet");
    assert!(does(&ravi, &id, json!({ "act": "back", "id": hers["id"] })).is_err());
    assert!(does(&ravi, &id, json!({ "act": "out", "id": hers["id"], "by": hers["by"] })).is_err());
    let his = key(&ann, "lovely");
    does(&ann, &id, json!({ "act": "out", "id": his["id"], "by": his["by"] })).unwrap();
    ann.photos_talk_send();
    for d in [&ravi, &tablet, &ann] { sync(d); assert_eq!(texts(d), ["from home"]); }

    // written one right after the other, they stay in that order
    let all: Vec<String> = (0..8).map(|i| format!("line {i}")).collect();
    for l in &all { does(&ann, "", json!({ "act": "say", "text": l })).unwrap(); }
    ann.photos_talk_send();
    sync(&ravi);
    assert_eq!(lines(&ask(&ravi, ""))[1..], all.iter().map(|l| format!("ann: {l}")).collect::<Vec<_>>());

    // taken out of the family: what he writes after goes nowhere, and what he
    // said before stays
    org_remove(&ann, &family, ravis["key"].as_str().unwrap());
    let _ = does(&ravi, "", json!({ "act": "say", "text": "after" }));
    ravi.photos_talk_send();
    sync(&ann);
    assert!(!lines(&ask(&ann, "")).iter().any(|l| l.contains("after")) && lines(&ask(&ann, ""))[0] == "ravi: a good week");
}

fn org_remove(ann: &Device, family: &str, key: &str) {
    ann.org(&serde_json::from_value::<Org>(json!({ "do": "remove", "id": family, "person": key, "pin": PIN })).unwrap()).unwrap();
}
