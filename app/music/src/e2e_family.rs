//! A family's library between two people: a users service, two boxes, their
//! devices, and songs that are real files.
use crate::music::{opened_in, tests::wav};
use crate::music_family::{add, change, family, refresh, rights, start, Lazy};
use crate::turn_test::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::{now, Device};
use commonty_app_device::signin::Config;
use commonty_app_keystore::FileStore;
use commonty_app_org::prelude::*;
use commonty_music_store::{Music, Quality};
use commonty_shared_take::picked::Picked;
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::{Arc, RwLock};
use zeroize::Zeroizing;

#[test]
fn a_family_adds_plays_and_trashes_songs_and_only_an_owner_empties_trash() {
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
    let device = |name: &str, boxes: &[BoxRec]| {
        let dir = tmp.path().join(name);
        with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Http::new(&url)), owner: Some(owner_key), admins: vec![admin_public.clone()], boxes: boxes.to_vec(),
            mail_url: None, mail_keys: vec![], names_key: Some(names_key), users_url: None, storage_url: None, storage_key: None,
            transport_relays: Vec::new(), domain: "commonty.org".into(),
        })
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
    // the first two are ann's, the third ravi's own: a device keeps its keys there before it writes
    let all: Vec<BoxRec> = (1..=3u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, if n < 3 { &ann } else { &ravi }.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    let boxes = all[..2].to_vec();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for (d, knows) in [(&ann, &boxes), (&ravi, &all)] {
        d.with_client_mut(|c| {
            for b in knows { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let home = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    org(json!({ "do": "add", "id": home, "username": "ravi", "role": "member", "pin": PIN }));
    // he says yes to it, and her app takes him in
    ravi.org(&serde_json::from_value::<Org>(json!({ "do": "answer", "id": home, "yes": true })).unwrap()).unwrap();
    let _ = ann.shared_maintenance(); // no box here: only the rest of it fails
    assert_eq!(org(json!({ "do": "read", "id": home }))["people"].as_array().unwrap().len(), 2);

    // it is offered once everybody's app knows of it, and started once
    assert_eq!(rights(&ann, &home).unwrap()["ready"], false);
    let _ = rights(&ravi, &home);
    assert_eq!(rights(&ann, &home).unwrap()["canSetUp"], true, "{}", rights(&ann, &home).unwrap());
    start(&ann, &home).unwrap();
    let of = |d: &Device| { let r = rights(d, &home).unwrap(); [&r["ready"], &r["write"], &r["empties"]].map(|v| v == true) };
    assert_eq!((of(&ann), of(&ravi)), ([true, true, true], [true, true, false]));

    let lib = |d: &Device| opened_in(d, &home).unwrap().lib;
    let titles = |l: &RwLock<Music>| { let mut t: Vec<String> = l.read().unwrap().tracks().map(|t| t.tags().title.unwrap_or_default()).collect(); t.sort(); t };
    let at = |name: &str, pitch: f64| {
        let p = tmp.path().join(name);
        std::fs::write(&p, wav(8_000, 1, pitch)).unwrap();
        Picked::at(p)
    };
    let (a, r) = (lib(&ann), lib(&ravi));
    let t = now() as i64;
    add(&ann, &home, &a, &at("Harbour Lights.wav", 0.1), t).unwrap();
    // ravi's first look: from it on he can be given the keys, by the next who has them
    assert!(refresh(&ravi, &home, &r).is_err());
    refresh(&ann, &home, &a).unwrap();
    refresh(&ravi, &home, &r).unwrap();
    assert_eq!(titles(&r), ["Harbour Lights"]);
    let rope = add(&ravi, &home, &r, &at("Rope.wav", 0.2), t).unwrap();
    refresh(&ann, &home, &a).unwrap();
    assert_eq!(titles(&a), ["Harbour Lights", "Rope"]);
    // the other's song read from the boxes, whole
    let (got, size) = a.read().unwrap().track_range(&Lazy { d: &ann, space: &home }, &rope, Quality::Original, 0, 1 << 20).unwrap();
    assert!(got == wav(8_000, 1, 0.2) && size == got.len() as u64);

    // ravi moves ann's song to Trash and cannot empty it; ann can
    let lights = r.read().unwrap().tracks().find(|x| x.id != rope).unwrap().id.clone();
    change(&ravi, &home, &r, |m, b| m.remove(b, &lights, t)).unwrap();
    let ids = [lights.clone()];
    assert!(change(&ravi, &home, &r, |m, b| m.empty_trash(b, &ids, t)).is_err());
    refresh(&ann, &home, &a).unwrap();
    let trash = |l: &RwLock<Music>| l.read().unwrap().trash().len();
    assert_eq!((titles(&a), trash(&a), trash(&r)), (vec!["Rope".to_string()], 1, 1));
    // a mark ravi's device writes past its own rules empties nothing
    let raw = |d: &Device, name: &str, bytes: &[u8]| d.with_shared(family(&home).unwrap(), true, |c| { c.put(name, bytes, 1)?; c.commit().map(|_| ()) }).unwrap();
    raw(&ravi, &format!("music/gone/{lights}"), format!("{t} {t} emptied").as_bytes());
    refresh(&ann, &home, &a).unwrap();
    assert_eq!(trash(&a), 1);
    // nor is an entry taken that says ann wrote it
    let mut forged: Value = serde_json::from_slice(&ravi.with_shared(family(&home).unwrap(), false, |c| c.get(&format!("music/t/{rope}"))).unwrap()).unwrap();
    forged["writer"] = json!(hex::encode(ann.account_key().unwrap()));
    forged["trashed"] = json!(t);
    raw(&ravi, &format!("music/t/{rope}"), &serde_json::to_vec(&forged).unwrap());
    refresh(&ann, &home, &a).unwrap();
    assert_eq!(titles(&a), ["Rope"]);
    // his next real change mends it
    change(&ravi, &home, &r, |m, b| m.edit(b, &rope, |x| x.edited.title = Some("Rope, again".into()))).unwrap();
    refresh(&ann, &home, &a).unwrap();
    assert_eq!(titles(&a), ["Rope, again"]);
    assert_eq!(change(&ann, &home, &a, |m, b| m.empty_trash(b, &ids, t)).unwrap(), 1);
    refresh(&ravi, &home, &r).unwrap();
    assert_eq!((trash(&a), trash(&r)), (0, 0));

    // his own playlist with a song of it: a link to that says nothing of the song to
    // others, and tells him that it is left out
    {
        let own = crate::music::library_now(&ravi).unwrap();
        let store = crate::music::Store(&ravi);
        let mine = commonty_music_store::Mine(&store);
        let shared = [(rope.clone(), home.clone())].into();
        let made = crate::music::change_playlists(&mut own.write().unwrap(), &mine, &json!({ "op": "new", "name": "Evening", "tracks": [rope, rope] }), &shared, t).unwrap();
        let from = [format!("playlist/{}", made["id"].as_str().unwrap())];
        assert_eq!(crate::music_links::linked(&ravi, &from).map(|(name, wants)| (name, wants.len())), Ok(("Evening".into(), 0)));
        assert_eq!(crate::music_links::leaves(&ravi, &from).as_deref(), Some("2 songs are from a shared library, so the link leaves them out"));
        let refused = ravi.links(&serde_json::from_value(json!({ "do": "make", "app": "music", "from": from })).unwrap()).unwrap_err();
        assert_eq!(refused, "There is nothing in it to share. 2 songs are from a shared library, so the link leaves them out");
    }

    // a change that does not arrive is not shown as made
    let out: Result<(), String> = change(&ann, &home, &a, |m, b| { m.remove(b, &rope, t)?; Err("the boxes went away".into()) });
    assert!(out.is_err());
    assert_eq!(titles(&a), ["Rope, again"]);

    // who only reads adds nothing; who left takes nothing along, also for a device that never saw it
    let person = hex::encode(ravi.account_key().unwrap());
    org(json!({ "do": "remove", "id": home, "person": person, "pin": PIN }));
    assert!(add(&ravi, &home, &r, &at("Late.wav", 0.3), t).is_err());
    assert_eq!(titles(&r), ["Rope, again"]);
    let tablet = device("tablet", &boxes);
    tablet.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    let l = lib(&tablet);
    assert!(refresh(&tablet, &home, &l).is_err(), "it has not been given the keys");
    refresh(&ann, &home, &a).unwrap();
    refresh(&tablet, &home, &l).unwrap();
    assert_eq!(titles(&l), ["Rope, again"]);

    // nothing of a family's library is in the person's own storage
    for d in [&ann, &ravi] { assert!(!d.with_client(|c| Ok(c.list())).unwrap().iter().any(|f| f.path.starts_with("music/t/"))); }
}
