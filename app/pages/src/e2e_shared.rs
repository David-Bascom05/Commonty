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

// a file put into a page, with the line that names it
fn put(d: &Device, page: &str, file: &str, bytes: &[u8]) -> Result<String, String> {
    let name = d.page_file_add(page, file, &mut &*bytes)?["name"].as_str().unwrap().to_string();
    names(d, page, &name);
    Ok(name)
}
fn names(d: &Device, page: &str, name: &str) {
    let id = format!("f{}", crate::pages::file_parts(name).unwrap().1);
    d.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "add_block", "after": null, "new": id, "type": "file" }, { "do": "set_prop", "block": id, "key": "name", "value": name }] })).unwrap();
}
fn state(d: &Device, page: &str, name: &str) -> String {
    let r = d.pages(&json!({ "do": "files", "page": page })).unwrap();
    r["files"].as_array().unwrap().iter().find(|f| f["name"] == *name).unwrap()["state"].as_str().unwrap().to_string()
}
fn saved(d: &Device, name: &str) -> Result<Vec<u8>, String> { let mut to = vec![]; d.page_file_to(name, &mut to).map(|()| to) }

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
    org(json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN }));
    ravi.org(&serde_json::from_value::<Org>(json!({ "do": "answer", "id": family, "yes": true })).unwrap()).unwrap();
    let people = org(json!({ "do": "read", "id": family }));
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
    // whose a device is, by its number in a comment and in the page's history; nobody else's is said
    let hers = ann.pages(&json!({ "do": "comment_list", "page": page })).unwrap()["threads"][0]["replies"][0]["device"].clone();
    let peer = ann.pages(&json!({ "do": "history", "page": page })).unwrap()["versions"][0]["peer"].clone();
    let who = ravi.pages(&json!({ "do": "writers", "page": page, "devices": [hers, "00aa00aa00aa00aa"], "peers": [peer, 7] })).unwrap();
    let she = json!({ "name": "ann", "me": false });
    assert_eq!(who, json!({ "devices": { hers.as_str().unwrap(): she }, "peers": { peer.to_string(): she } }));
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

#[test]
fn a_page_shared_on_two_devices_at_once_ends_as_one() { two(|Two { ann, ravi, ravis, .. }| {
    let id = |v: Value| v["id"].as_str().unwrap().to_string();
    let both = || { for _ in 0..3 { shared::all(ann).unwrap(); ravi.shared_maintenance().unwrap(); shared::all(ravi).unwrap(); } };
    let page = id(ann.pages(&json!({ "do": "add_page" })).unwrap());
    write(ann, &page, "Flour").unwrap();
    // the page is in two shared contents before anybody is asked in: one is chosen
    shared::again(ann, &page).unwrap();
    shared::again(ann, &page).unwrap();
    let once = |d: &Device| assert_eq!(tree(d).iter().filter(|n| n["id"] == *page).count(), 1);
    once(ann);
    let has = ann.pages(&json!({ "do": "share", "page": page, "name": "ravi", "rung": "read", "pin": PIN })).unwrap();
    assert_eq!(has["people"].as_array().unwrap().len(), 2);
    both();
    once(ann);
    once(ravi);
    // what he may do changes where he is, and he is not asked in to the other one
    ann.pages(&json!({ "do": "share", "page": page, "name": "ravi", "rung": "write", "pin": PIN })).unwrap();
    both();
    write(ravi, &page, "from ravi").unwrap();
    both();
    assert!(lines(ann, &page).contains(&"from ravi".to_string()));

    // he was asked in to both, on two devices: one page, every word, and out of it he is out of both
    shared::ask_in_everywhere(ann, &page, &ravis);
    both();
    once(ravi);
    let has = ann.pages(&json!({ "do": "people", "page": page })).unwrap();
    assert_eq!(has["people"].as_array().unwrap().len(), 2);
    let there = shared::words_everywhere(ann, &page);
    assert_eq!(there.len(), 2);
    for l in there { for w in ["Flour", "from ravi"] { assert!(l.contains(&w.to_string()), "{w}: {l:?}"); } }
    ann.pages(&json!({ "do": "unshare", "page": page, "person": ravis, "pin": PIN })).unwrap();
    let _ = shared::all(ravi);
    assert!(!tree(ravi).iter().any(|n| n["id"] == *page));
}) }

#[test]
fn the_files_of_a_shared_page_are_there_for_its_people() { two(|Two { ann, ravi, reach, org, family, ravis }| {
    let id = |v: Value| v["id"].as_str().unwrap().to_string();
    let both = || { for _ in 0..2 { shared::all(ann).unwrap(); ravi.shared_maintenance().unwrap(); shared::all(ravi).unwrap(); } };
    // larger than a piece, and two that are pictures by their name
    let (paper, pic) = ((0..3_000_000u32).map(|i| (i % 251) as u8).collect::<Vec<_>>(), b"a picture".to_vec());

    // hers alone, a page inside it too; one is only in what the page inside it names, and
    // one stands in a page she does not share
    let page = id(ann.pages(&json!({ "do": "add_page" })).unwrap());
    let inside = id(ann.pages(&json!({ "do": "add_page", "parent": page })).unwrap());
    let other = id(ann.pages(&json!({ "do": "add_page" })).unwrap());
    let (plan, photo) = (put(ann, &page, "plan.pdf", &paper).unwrap(), put(ann, &inside, "a.png", &pic).unwrap());
    let own = put(ann, &other, "salary.pdf", b"hers").unwrap();
    // a photo of her Photos and a file of her Files, which the app copies in before it shares
    let from = |d: &Device, page: &str, id: &str, kind: &str, key: &str, v: &str| d.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "add_block", "after": null, "new": id, "type": kind }, { "do": "set_prop", "block": id, "key": key, "value": v }] })).unwrap();
    from(ann, &inside, "ph", "photo", "photo", "ab12");
    from(ann, &page, "tx", "file", "name", "Money/taxes.pdf");
    let loose = |d: &Device| d.page_loose(&page).unwrap().iter().map(|l| (id(json!({ "id": l["page"] })), l["photo"].as_str().or(l["file"].as_str()).unwrap().to_string())).collect::<Vec<_>>();
    assert_eq!(loose(ann), [(page.clone(), "Money/taxes.pdf".to_string()), (inside.clone(), "ab12".to_string())]);
    // in her storage, and no more in the folder
    crate::attach::give_now(ann);
    ann.pages(&json!({ "do": "share", "page": page, "name": "ravi", "rung": "write", "pin": PIN })).unwrap();
    both();
    assert_eq!(ravi.page_file(&plan).unwrap(), paper);
    assert_eq!(saved(ravi, &plan).unwrap(), paper);
    assert_eq!(state(ravi, &inside, &photo), "boxes");
    assert!(ravi.pages(&json!({ "do": "file_show", "name": photo })).unwrap()["base64"].is_string());
    assert_eq!(state(ravi, &inside, &photo), "here", "a picture stays on the device");
    assert_eq!(ravi.page_file(&photo).unwrap(), pic);
    assert!(ravi.page_file(&own).is_err());

    // what is written there from now on brings nothing out of her Files
    from(ravi, &page, "his", "file", "name", "Money/salary.pdf");
    both();
    assert!(loose(ann).is_empty() && loose(ravi).is_empty());

    // the photo and the file that did not go along are said, on the page they stand in
    let unseen = |page: &str| ann.pages(&json!({ "do": "files", "page": page })).unwrap()["loose"].as_array().unwrap().iter().map(|l| l["photo"].as_str().or(l["file"].as_str()).unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!((unseen(&inside), unseen(&other).len()), (vec!["ab12".to_string()], 0));
    assert!(unseen(&page).contains(&"Money/taxes.pdf".to_string()));

    // he puts one in: hers at once after a sync, his own from the first
    let his = put(ravi, &page, "b.png", b"his").unwrap();
    assert_eq!((state(ravi, &page, &his).as_str(), ravi.page_file(&his).unwrap()), ("here", b"his".to_vec()));
    both();
    assert_eq!(ann.page_file(&his).unwrap(), b"his");

    // he writes the name of a file of hers into the page: it stays hers
    names(ravi, &page, &own);
    both();
    assert_eq!(state(ravi, &page, &own), "coming");
    assert!(ravi.page_file(&own).is_err());
    // she puts it in herself: now it is there
    let line = |v: &str| json!([{ "do": "add_block", "after": null, "new": v, "type": "file" }, { "do": "set_prop", "block": v, "key": "name", "value": own }]);
    ann.pages(&json!({ "do": "edit", "page": inside, "edits": line("again") })).unwrap();
    both();
    assert_eq!(ravi.page_file(&own).unwrap(), b"hers");

    // put in and locked before it was sent
    let late = put(ann, &page, "late.pdf", b"late").unwrap();
    ann.lock(Why::Asked);
    ann.unlock(Some(PIN)).unwrap();
    reach(ann);
    assert_eq!(ann.page_file(&late).unwrap(), b"late");
    both();
    assert_eq!(ravi.page_file(&late).unwrap(), b"late");

    // only to read: he puts none in, and once he is out he reads none that is not on his device
    ann.pages(&json!({ "do": "share", "page": page, "person": ravis, "rung": "read", "pin": PIN })).unwrap();
    let _ = shared::all(ravi);
    assert_eq!(put(ravi, &page, "no.png", b"no"), Err("You can read this page, not change it".into()));
    ann.pages(&json!({ "do": "unshare", "page": page, "person": ravis, "pin": PIN })).unwrap();
    let _ = shared::all(ravi);
    assert!(ravi.page_file(&plan).is_err());
    assert_eq!(ann.page_file(&plan).unwrap(), paper);

    // the same in a family's page, and Files shows none of it, nor does what is shared in it
    let page = id(ann.pages(&json!({ "do": "add_page", "section": family })).unwrap());
    let f = put(ann, &page, "trip.pdf", b"trip").unwrap();
    both();
    assert_eq!(ravi.page_file(&f).unwrap(), b"trip");
    assert!(ann.shared_things(&family).unwrap().iter().any(|t| t.name == f));
    for d in [ann, ravi] { assert!(d.space_things(&family).unwrap().is_empty()); }
    let choices = org(json!({ "do": "read", "id": family }))["things"].clone();
    assert_eq!(choices, json!([]));
}) }

// What this device kept of one shared page does not open: sealed to the key it had before the
// PIN was forgotten, or its `place` damaged. One's own pages and the other shared page open, it
// is said once, nothing is deleted, and the page comes again
#[test]
fn a_shared_page_whose_place_does_not_open_holds_up_nothing() { two(|Two { ann, ravi, reach, family, .. }| {
    let titled = |d: &Device, section: &str, title: &str| {
        let page = d.pages(&json!({ "do": "add_page", "section": section })).unwrap()["id"].as_str().unwrap().to_string();
        d.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": title }] })).unwrap();
        page
    };
    let own = titled(ravi, "private", "His own");
    let bad = titled(ann, &family, "Holiday");
    write(ann, &bad, "Tickets").unwrap();
    let good = titled(ann, "private", "For ravi");
    shared::all(ann).unwrap();
    ann.pages(&json!({ "do": "share", "page": good, "name": "ravi", "rung": "write", "pin": PIN })).unwrap();
    let shown = |d: &Device| tree(d).iter().map(|n| n["id"].as_str().unwrap().to_string()).collect::<std::collections::BTreeSet<_>>();
    let has = |all: &std::collections::BTreeSet<String>, want: &[&String]| want.iter().all(|w| all.contains(*w));
    // (a device looks after its shared contents once a minute: here the minute is over)
    let minute = |d: &Device| {
        let f = d.dir.join("shared/maintenance-cycle.json");
        if let Ok(b) = std::fs::read(&f) {
            let mut v: Value = serde_json::from_slice(&b).unwrap();
            v["next_at"] = json!(0);
            std::fs::write(&f, v.to_string()).unwrap();
        }
        d.shared_maintenance().unwrap();
    };
    let there = || (0..20).any(|_| {
        for d in [ravi, ann] { minute(d); }
        for d in [ann, ravi] { let _ = shared::all(d); }
        has(&shown(ravi), &[&own, &bad, &good]) || { std::thread::sleep(std::time::Duration::from_millis(300)); false }
    });
    assert!(there());
    let again = |change: &dyn Fn()| { ravi.lock(Why::Asked); change(); ravi.unlock(Some(PIN)).unwrap(); reach(ravi); };
    let dir = shared::folder_of(ravi, &bad);
    let names = |of: &std::path::Path| std::fs::read_dir(of).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();

    // not readable now is no damage: an error, and nothing is moved or written
    write(ravi, &bad, "typed first").unwrap();
    let (place, away) = (dir.join("place"), dir.join("away"));
    again(&|| { std::fs::rename(&place, &away).unwrap(); std::fs::create_dir(&place).unwrap(); });
    assert!(ravi.pages(&json!({ "do": "open" })).unwrap_err().contains("cannot be read now"));
    assert!(names(&dir).iter().all(|n| !n.contains("unread")), "{:?}", names(&dir));
    again(&|| { std::fs::remove_dir(&place).unwrap(); std::fs::rename(&away, &place).unwrap(); });
    assert!(lines(ravi, &bad).contains(&"typed first".to_string()));

    // `place` damaged, the words whole: they go out once the page is there again
    let bent = vec![7u8; 300];
    again(&|| std::fs::write(&place, &bent).unwrap());
    let open = ravi.pages(&json!({ "do": "open" })).unwrap();
    let said = open["said"].as_str().unwrap();
    assert!(said.contains("set aside, not deleted") && !said.contains("not sent yet"), "{said}");
    let now = shown(ravi);
    assert!(has(&now, &[&own, &good]) && !now.contains(&bad), "{now:?}");
    assert!(ravi.pages(&json!({ "do": "open" })).unwrap()["said"].is_null(), "said once");
    write(ravi, &own, "his own go on").unwrap();
    write(ravi, &good, "so does the other").unwrap();
    assert_eq!(std::fs::read(dir.join("place.unread-0")).unwrap(), bent);
    assert!(there());
    shared::all(ravi).unwrap();
    shared::all(ann).unwrap();
    assert!(lines(ann, &bad).contains(&"typed first".to_string()));
    assert!(lines(ann, &good).contains(&"so does the other".to_string()));

    // all of it sealed to another key, with words not sent and an object that waits
    write(ravi, &bad, "made, not sent").unwrap();
    shared::next_out(ravi, dir.file_name().unwrap().to_str().unwrap());
    write(ravi, &bad, "typed, not sent").unwrap();
    let old = SigningKey::from_bytes(&[99; 32]).verifying_key().to_bytes();
    again(&|| {
        let to = ann.with_client(|c| Ok(commonty_storage::keys::DeviceKey::seal_public(c.device_key().as_ref()))).unwrap();
        let out = dir.join("out");
        for n in names(&dir).iter().filter(|n| ["place", "state", "journal", "wanted"].contains(&n.as_str())) { std::fs::write(dir.join(n), commonty_storage::keys::seal_to(&to, b"{}").unwrap()).unwrap(); }
        for n in names(&out) {
            let mut of: Vec<String> = n.split('_').map(str::to_string).collect();
            if let Some(dev) = of.iter_mut().find(|p| p.len() == 64) { *dev = hex::encode(old); }
            std::fs::remove_file(out.join(&n)).unwrap();
            std::fs::write(out.join(of.join("_")), commonty_storage::keys::seal_to(&to, b"old").unwrap()).unwrap();
        }
        assert!(!names(&out).is_empty());
    });
    let open = ravi.pages(&json!({ "do": "open" })).unwrap();
    assert!(open["said"].as_str().unwrap().contains("that were not sent yet stay in the set-aside file"), "{}", open["said"]);
    let now = shown(ravi);
    assert!(has(&now, &[&own, &good]) && !now.contains(&bad), "{now:?}");
    for name in ["place.unread-1", "journal.unread-0", "state.unread-0"] { assert!(names(&dir).contains(&name.to_string()), "{name}: {:?}", names(&dir)); }
    assert!(there());
    let l = lines(ravi, &bad);
    assert!(l.contains(&"Tickets".to_string()) && !l.contains(&"typed, not sent".to_string()), "{l:?}");
    // and nothing old holds up what he writes now
    write(ravi, &bad, "after that").unwrap();
    shared::all(ravi).unwrap();
    shared::all(ann).unwrap();
    assert!(lines(ann, &bad).contains(&"after that".to_string()));
}) }

// The window and the work behind an unlock read what is kept at the same moment: that a page
// was set aside is told all the same, and once
#[test]
fn what_was_set_aside_is_told_once_however_many_ask() { two(|Two { ann, ravi, .. }| {
    let page = ann.pages(&json!({ "do": "add_page" })).unwrap()["id"].as_str().unwrap().to_string();
    write(ann, &page, "Tickets").unwrap();
    ann.pages(&json!({ "do": "share", "page": page, "name": "ravi", "rung": "write", "pin": PIN })).unwrap();
    for d in [ann, ravi] { d.shared_maintenance().unwrap(); shared::all(d).unwrap(); }
    assert!(lines(ravi, &page).contains(&"Tickets".to_string()));
    let dir = shared::folder_of(ravi, &page);
    for n in 0..12 {
        ravi.lock(Why::Asked);
        std::fs::write(dir.join("place"), [n; 300]).unwrap();
        ravi.unlock(Some(PIN)).unwrap();
        let told = std::thread::scope(|on| {
            let ask: Vec<_> = (0..6).map(|_| on.spawn(|| ravi.pages(&json!({ "do": "open" })).unwrap()["said"].is_string())).collect();
            ask.into_iter().map(|a| a.join().unwrap()).filter(|said| *said).count()
        });
        assert_eq!(told, 1, "round {n}");
    }
}) }

// A page inside the one that is shared is not read on this device yet: it is read first, and
// nobody is asked in to a blank one, also where no box answers for a while
#[test]
fn a_page_is_shared_when_all_in_it_has_been_read() { shared_when_read(true) }

// The same where its words are still on their way to storage, with core's saves
#[test]
fn a_page_is_shared_when_all_in_it_that_waits_here_has_been_read() { shared_when_read(false) }

fn shared_when_read(given: bool) { two(|Two { ann, ravi, .. }| {
    crate::register();
    let id = |v: Value| v["id"].as_str().unwrap().to_string();
    let page = id(ann.pages(&json!({ "do": "add_page" })).unwrap());
    let inside = id(ann.pages(&json!({ "do": "add_page", "parent": page })).unwrap());
    let deep = id(ann.pages(&json!({ "do": "add_page", "parent": inside })).unwrap());
    ann.pages(&json!({ "do": "edit", "page": deep, "edits": [{ "do": "set_title", "title": "Dough" }] })).unwrap();
    for (p, text) in [(&page, "Flour"), (&inside, "Yeast"), (&deep, "Wait an hour")] { write(ann, p, text).unwrap(); }
    // stored, and then as on a device that has the list and not that page
    let stored = || ann.with_client(|c| Ok(c.list().iter().any(|l| l.path.starts_with(&format!(".commonty/pages/{deep}/"))))).unwrap();
    if given { ann.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&ann.storage_dir()).give(c, true))).unwrap(); }
    assert!(stored() || !given);
    shared::not_read(ann, &deep);
    shared::reach(ann, false);
    let share = || ann.pages(&json!({ "do": "share", "page": page, "name": "ravi", "rung": "write", "pin": PIN }));
    let first = share().unwrap();
    assert_eq!((first["waits"]["title"].as_str(), first["waits"]["pages"].as_u64()), (Some("Dough"), Some(1)), "{first}");
    let ready = || ann.pages(&json!({ "do": "share_ready", "page": page })).unwrap();
    let until = |what: &str, f: &dyn Fn(&Value) -> bool| assert!((0..100).any(|_| f(&ready()["waits"]) || { std::thread::sleep(std::time::Duration::from_millis(100)); false }), "{what}: {}", ready());
    until("no box answers", &|w| w["away"] == true);
    assert_eq!(tree(ann).iter().find(|n| n["id"] == *page).unwrap()["section"], "private", "nothing is shared yet");
    shared::reach(ann, true);
    until("read", &|w| w.is_null());
    assert_eq!(share().unwrap()["people"].as_array().unwrap().len(), 2);
    ravi.shared_maintenance().unwrap();
    ann.shared_maintenance().unwrap();
    shared::all(ann).unwrap();
    ravi.shared_maintenance().unwrap();
    shared::all(ravi).unwrap();
    assert!(lines(ravi, &deep).contains(&"Wait an hour".to_string()));
    assert!(lines(ravi, &inside).contains(&"Yeast".to_string()));
}) }
