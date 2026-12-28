//! A family's pages, two people's devices, the users service and their boxes: what one
//! writes the other reads, both write at once and keep their words, one who may only
//! read changes nothing, and what is typed out of reach goes out later
use crate::prelude::*;
use crate::shared;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::lock::Why;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::*;
use commonty_app_keystore::FileStore;
use commonty_app_org::prelude::*;
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::Arc;

fn lines(d: &Device, page: &str) -> Vec<String> {
    let r = d.pages(&json!({ "do": "read", "page": page })).unwrap();
    r["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap_or_default().to_string()).collect()
}
fn write(d: &Device, page: &str, text: &str) -> Result<Value, String> {
    let id = format!("l{}", text.replace(' ', ""));
    d.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "add_block", "after": null, "new": id, "type": "text" }, { "do": "set_text", "block": id, "text": text }] }))
}
fn tree(d: &Device) -> Vec<Value> { d.pages(&json!({ "do": "open" })).unwrap()["tree"].as_array().unwrap().clone() }

// two people's devices, unlocked, in one family; `reach` lets a device know the boxes
struct Two<'a> {
    ann: &'a Device,
    ravi: &'a Device,
    reach: &'a dyn Fn(&Device),
    org: &'a dyn Fn(Value) -> Value,
    family: String,
    ravis: String,
}

fn two(then: impl FnOnce(Two)) {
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
    let device = |name: &str| {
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
    let (ann, ravi) = (device("ann"), device("ravi"));
    // two of ann's and one of ravi's
    let boxes: Vec<BoxRec> = (1..=3u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, if n < 3 { &ann } else { &ravi }.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let reach = |d: &Device| d.with_client_mut(|c| {
        for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
        d.net.connect(c);
        Ok(())
    }).unwrap();
    reach(&ann);
    reach(&ravi);
    ann.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let family = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    let people = org(json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN }));
    let ravis = people["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap()["key"].as_str().unwrap().to_string();

    // as at every sync of the app: from it on his device can be given the keys
    ravi.shared_maintenance().unwrap();

    then(Two { ann: &ann, ravi: &ravi, reach: &reach, org: &org, family, ravis });
}

#[test]
fn a_familys_pages_are_read_and_written_by_its_people() { two(|Two { ann, ravi, reach, org, family, ravis }| {
    // ann makes a page; it is in the family's section, on her device at once
    let page = ann.pages(&json!({ "do": "add_page", "section": family })).unwrap()["id"].as_str().unwrap().to_string();
    ann.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": "Holiday" }] })).unwrap();
    write(ann, &page, "Tickets").unwrap();
    let mine = tree(ann);
    assert!(mine.iter().any(|n| n["id"] == *page && n["section"] == *family && n["title"] == "Holiday"), "{mine:?}");
    shared::all(ann).unwrap();

    // ravi finds it, reads it and writes in it
    shared::all(ravi).unwrap();
    let his = tree(ravi);
    assert!(his.iter().any(|n| n["id"] == *page && n["section"] == *family && n["title"] == "Holiday"), "{his:?}");
    assert!(lines(ravi, &page).contains(&"Tickets".to_string()));

    // both write before either hears of the other: every word stays, on both
    write(ann, &page, "from ann").unwrap();
    write(ravi, &page, "from ravi").unwrap();
    std::thread::scope(|s| { s.spawn(|| shared::all(ann).unwrap()); s.spawn(|| shared::all(ravi).unwrap()); });
    shared::all(ann).unwrap();
    shared::all(ravi).unwrap();
    for d in [ann, ravi] {
        let l = lines(d, &page);
        for word in ["Tickets", "from ann", "from ravi"] { assert!(l.contains(&word.to_string()), "{word}: {l:?}"); }
    }
    assert_eq!(lines(ann, &page), lines(ravi, &page));

    // typed and locked before it was sent: it goes out after the unlock
    write(ravi, &page, "typed late").unwrap();
    ravi.lock(Why::Asked);
    ravi.unlock(Some(PIN)).unwrap();
    reach(ravi);
    assert!(lines(ravi, &page).contains(&"typed late".to_string()));
    shared::all(ravi).unwrap();
    shared::all(ann).unwrap();
    assert!(lines(ann, &page).contains(&"typed late".to_string()));

    // something of ravi's under the name of ann's next object: her words go out all the same
    let of_family = |n: &commonty_accounts_worker::content::Namespace| n.record == family;
    let ns = ann.shared_namespaces(&family, commonty_accounts_core::access::Service::Files).unwrap().into_iter().find(of_family).unwrap();
    write(ann, &page, "still hers").unwrap();
    let next = shared::next_out(ann, &ns.thing);
    ravi.with_shared(ns.clone(), true, |c| { c.put(&next, b"not a page", 1)?; c.commit().map(|_| ()) }).unwrap();
    shared::all(ann).unwrap();
    shared::all(ravi).unwrap();
    assert!(lines(ravi, &page).contains(&"still hers".to_string()));

    // each sees their own comment as theirs, and the other's as another's
    ann.pages(&serde_json::json!({ "do": "comment_add", "page": page, "text": "from ann" })).unwrap();
    shared::all(ann).unwrap();
    shared::all(ravi).unwrap();
    for (d, mine) in [(ann, true), (ravi, false)] {
        let l = d.pages(&serde_json::json!({ "do": "comment_list", "page": page })).unwrap();
        assert_eq!((l["threads"][0]["replies"][0]["text"].as_str(), l["threads"][0]["replies"][0]["mine"].as_bool()), (Some("from ann"), Some(mine)));
    }

    // many small turns of hers while he is away: her own objects go once they are in a snapshot
    // that was read back, and he still has every word
    let list = || ann.with_shared(ns.clone(), false, |c| Ok(c.entries().len())).unwrap();
    let mut most = 0;
    for i in 0..24 {
        write(ann, &page, &format!("turn {i}")).unwrap();
        shared::one(ann, &ns.thing).unwrap();
        most = list().max(most);
    }
    shared::one(ann, &ns.thing).unwrap();
    assert!(most > 24 && list() < 20, "{most}, then {}", list());
    shared::all(ravi).unwrap();
    let l = lines(ravi, &page);
    for i in 0..24 { assert!(l.contains(&format!("turn {i}")), "{i}: {l:?}"); }
    assert_eq!(l, lines(ann, &page));

    // the person's own pages are not the family's
    let own = ann.pages(&json!({ "do": "add_page" })).unwrap()["id"].as_str().unwrap().to_string();
    shared::all(ann).unwrap();
    shared::all(ravi).unwrap();
    assert!(!tree(ravi).iter().any(|n| n["id"] == *own));

    // one who may only read is told so, and changes nothing
    org(json!({ "do": "setRole", "id": family, "person": ravis, "role": "guest", "pin": PIN }));
    org(json!({ "do": "grant", "id": family, "who": { "person": ravis }, "rung": "read", "at": { "service": "files" }, "pin": PIN }));
    let _ = shared::all(ravi);
    assert_eq!(write(ravi, &page, "not mine to write"), Err("You can read this page, not change it".into()));

    // and one who is taken out no longer has them in the list
    org(json!({ "do": "remove", "id": family, "person": ravis, "pin": PIN }));
    let _ = shared::all(ravi);
    assert!(!tree(ravi).iter().any(|n| n["section"] == *family));

    // what she writes cannot go out: it is said in that page, and kept. Once it went, no more
    let here = |d: &Device| tree(d).into_iter().filter(|n| n["here"]["since"].is_u64()).map(|n| n["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    write(ann, &page, "on her own").unwrap();
    shared::reach(ann, false);
    assert!(shared::one(ann, &ns.thing).is_err());
    assert_eq!(here(ann), [page.as_str()]);
    shared::reach(ann, true);
    shared::one(ann, &ns.thing).unwrap();
    assert!(here(ann).is_empty() && lines(ann, &page).contains(&"on her own".to_string()));
}) }

#[test]
fn a_page_of_ones_own_is_shared_with_a_person_and_taken_back() { two(|Two { ann, ravi, reach, ravis, .. }| {
    let id = |v: Value| v["id"].as_str().unwrap().to_string();
    let page = id(ann.pages(&json!({ "do": "add_page" })).unwrap());
    let inside = id(ann.pages(&json!({ "do": "add_page", "parent": page })).unwrap());
    let other = id(ann.pages(&json!({ "do": "add_page" })).unwrap());
    ann.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": "Recipe" }] })).unwrap();
    write(ann, &page, "Flour").unwrap();
    write(ann, &inside, "Yeast").unwrap();
    write(ann, &other, "Not yours").unwrap();
    ann.pages(&json!({ "do": "comment_add", "page": page, "text": "More salt?" })).unwrap();
    let was = lines(ann, &page);

    // nobody of that name, and nobody twice: the page is where it was
    assert!(ann.pages(&json!({ "do": "share", "page": page, "name": "nobody", "pin": PIN })).is_err());
    assert_eq!(tree(ann).iter().find(|n| n["id"] == *page).unwrap()["section"], "private");

    let has = ann.pages(&json!({ "do": "share", "page": page, "name": "ravi", "rung": "write", "pin": PIN })).unwrap();
    assert_eq!(has["people"].as_array().unwrap().iter().map(|p| (p["name"].as_str().unwrap(), p["rung"].as_str().unwrap())).collect::<Vec<_>>(), [("ann", "owner"), ("ravi", "write")]);
    // still hers, whole, once, under Shared, and nothing of it among the deleted ones
    let hers = tree(ann);
    assert_eq!(hers.iter().filter(|n| n["id"] == *page).map(|n| n["section"].as_str().unwrap()).collect::<Vec<_>>(), ["shared"]);
    assert_eq!(hers.iter().find(|n| n["id"] == *inside).unwrap()["parent"], json!(page));
    assert_eq!(hers.iter().find(|n| n["id"] == *other).unwrap()["section"], "private");
    assert_eq!(lines(ann, &page), was);
    assert_eq!(ann.pages(&json!({ "do": "deleted", "section": "private" })).unwrap()["pages"], json!([]));

    // he has it, with what stands in it and what was said on it, and nothing else of hers
    ravi.shared_maintenance().unwrap();
    ann.shared_maintenance().unwrap();
    shared::all(ann).unwrap();
    ravi.shared_maintenance().unwrap();
    shared::all(ravi).unwrap();
    let his = tree(ravi);
    assert!(his.iter().any(|n| n["id"] == *page && n["section"] == "shared" && n["by"] == "ann" && n["title"] == "Recipe"), "{his:?}");
    assert_eq!(lines(ravi, &page), was);
    assert!(lines(ravi, &inside).contains(&"Yeast".to_string()));
    assert!(ravi.pages(&json!({ "do": "comment_list", "page": page })).unwrap().to_string().contains("More salt?"));
    assert!(!his.iter().any(|n| n["id"] == *other));
    assert!(ravi.pages(&json!({ "do": "share", "page": page, "name": "david", "pin": PIN })).is_err());

    // both write at once
    write(ann, &page, "from ann").unwrap();
    write(ravi, &page, "from ravi").unwrap();
    std::thread::scope(|s| { s.spawn(|| shared::all(ann).unwrap()); s.spawn(|| shared::all(ravi).unwrap()); });
    shared::all(ann).unwrap();
    shared::all(ravi).unwrap();
    for d in [ann, ravi] { for w in ["Flour", "from ann", "from ravi"] { assert!(lines(d, &page).contains(&w.to_string()), "{w}"); } }

    // locked and opened again it is the same
    ann.lock(Why::Asked);
    ann.unlock(Some(PIN)).unwrap();
    reach(ann);
    assert_eq!(lines(ann, &page), lines(ravi, &page));
    assert_eq!(tree(ann).iter().filter(|n| n["id"] == *page).count(), 1);

    // only to read, then not at all
    ann.pages(&json!({ "do": "share", "page": page, "person": ravis, "rung": "read", "pin": PIN })).unwrap();
    let _ = shared::all(ravi);
    assert_eq!(write(ravi, &page, "no more"), Err("You can read this page, not change it".into()));
    let left = ann.pages(&json!({ "do": "unshare", "page": page, "person": ravis, "pin": PIN })).unwrap();
    assert_eq!(left["people"].as_array().unwrap().len(), 1);
    let _ = shared::all(ravi);
    assert!(!tree(ravi).iter().any(|n| n["id"] == *page));
    assert_eq!(tree(ann).iter().find(|n| n["id"] == *page).unwrap()["section"], "private");
}) }
