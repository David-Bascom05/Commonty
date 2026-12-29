//! Links for people without Commonty, from the app to a stranger's browser
//! (testing/links.rs), as Files makes them.
use crate::device::Device;
use crate::testing::links::*;
use crate::testing::*;
use commonty_accounts::transport::Http;
use commonty_app_core::commands::Manage;
use commonty_app_core::lock::Why;
use commonty_links::link::Link;
use commonty_links::seal::WHOLE;
use commonty_links_boxes::{list_id, serving};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[test]
fn a_link_made_in_files_opens_in_a_browser_until_it_is_ended() {
    let LinkWorld { ann, phone, users, site, listen, door, config, url, rt, tmp, _svc, _one, other: _ } = world();
    let picture: Vec<u8> = (0..700_000u32).map(|i| (i / 7) as u8).collect();
    put(&ann, "Summer/notes.txt", b"sun");
    put(&ann, "Summer/deep/beach.jpg", &picture);
    put(&ann, "Summer 2/no.txt", b"not shared");
    sync(&ann);
    let files = |d: &Device| d.files(&serde_json::from_value(json!({ "do": "list" })).unwrap()).unwrap();
    let stored = |d: &Device| d.with_client(|c| Ok(c.list().into_iter().map(|l| (l.path, l.version, l.size)).collect::<Vec<_>>())).unwrap();
    let (files_before, before) = (files(&ann), stored(&ann));

    // a folder: with its own names, and nothing beside it
    let made = ask(&ann, json!({ "do": "make", "app": "files", "from": ["Summer/"] }));
    let id = made["made"].as_str().unwrap().to_string();
    assert_eq!(ask(&ann, json!({ "do": "make", "app": "files", "from": ["Summer/"] }))["made"], id.as_str(), "the one there is");
    let said = ready(&ann, &id);
    let address = said["address"].as_str().unwrap().to_string();
    assert_eq!((said["title"].as_str(), said["files"].as_u64()), (Some("Summer"), Some(2)));
    let (list, got) = opened(site, &address, None).unwrap();
    assert_eq!((list.kind.as_str(), list.title.as_str(), list.coming), ("files", "Summer", 0));
    assert_eq!(got, BTreeMap::from([("deep/beach.jpg".to_string(), picture.clone()), ("notes.txt".to_string(), b"sun".to_vec())]));

    // the phone gets the links and, once it asked, their keys
    sync(&ann);
    sync(&phone);
    phone.links_now();

    // what was there is as it was, and what is new is where no version of the
    // app shows, changes or clears anything (names.rs, `.commonty/**`)
    assert_eq!(files(&ann), files_before);
    let after = stored(&ann);
    assert!(before.iter().all(|f| after.contains(f)));
    assert!(after.iter().filter(|f| !before.contains(f)).all(|f| f.0.starts_with(".commonty/links/") || f.0.starts_with("shared-keys/")), "{after:?}");

    // a password, and an end: no new address
    ask(&ann, json!({ "do": "set", "id": id, "until": crate::device::now() + 90_000, "password": "a word" }));
    let said = ready(&ann, &id);
    assert_eq!((said["address"].as_str(), said["password"].as_str()), (Some(address.as_str()), Some("a word")));
    until("the password is asked for", || (opened(site, &address, None).err() == Some(401)).then_some(()));
    assert_eq!(opened(site, &address, Some("a word")).unwrap().1.len(), 2);
    let bad = json!({ "do": "set", "id": id, "until": 5, "password": null });
    assert!(ann.links(&serde_json::from_value(bad).unwrap()).is_err(), "a day that is over");
    ask(&ann, json!({ "do": "set", "id": id, "until": 0, "password": null }));
    ready(&ann, &id);

    // the folder changes: one comes, one is changed, one goes
    put(&ann, "Summer/new.txt", b"rain");
    put(&ann, "Summer/notes.txt", b"sun and wind");
    ann.with_client_mut(|c| c.delete("Summer/deep/beach.jpg").map_err(|e| e.to_string())).unwrap();
    until("it follows", || {
        ann.links_now();
        let names = opened(site, &address, None).ok()?.1;
        (names == BTreeMap::from([("new.txt".to_string(), b"rain".to_vec()), ("notes.txt".to_string(), b"sun and wind".to_vec())])).then_some(())
    });

    // a long file goes on after a lock, in the pack it was in
    let film: Vec<u8> = (0..14_000_000u32).map(|i| (i / 13) as u8).collect();
    put(&ann, "film.mp4", &film);
    sync(&ann);
    let long = ask(&ann, json!({ "do": "make", "app": "files", "from": ["film.mp4"] }))["made"].as_str().unwrap().to_string();
    let making = format!(".commonty/links/{long}/making");
    let there = |d: &Device| d.with_client(|c| Ok(c.list().iter().any(|l| l.path == making))).unwrap_or(false);
    until("it is being sent", || there(&ann).then_some(()));
    let pack = |d: &Device| serde_json::from_slice::<Value>(&d.get_file(&making).unwrap()).unwrap();
    let was = pack(&ann);
    ann.lock(Why::Asked);
    ann.unlock(Some(PIN)).unwrap();
    // what is locked in the middle is not left half way
    assert!(there(&ann), "the lock came before it was all sent");
    ann.links_now();
    let said = ready(&ann, &long);
    let (list, got) = opened(site, said["address"].as_str().unwrap(), None).unwrap();
    assert!(got["film.mp4"] == film);
    assert_eq!(serde_json::to_value(&list.items[0].parts[WHOLE]).unwrap(), was["layout"][0], "sealed once, not anew");

    // another device of the account's has the same links, and ends one
    sync(&ann);
    sync(&phone);
    assert_eq!(link(&phone, &id).unwrap()["address"], address.as_str());
    ask(&phone, json!({ "do": "end", "id": id }));
    until("ended", || link(&phone, &id).is_none().then_some(()));
    until("ended on the box", || (opened_as(site, &address, None, &|| phone.links_look()).err() == Some(404)).then_some(()));
    assert!(opened_as(site, said["address"].as_str().unwrap(), None, &|| phone.links_look()).is_ok(), "the other goes on");
    sync(&phone);
    sync(&ann);
    ann.links_now();
    assert!(link(&ann, &id).is_none());

    // that device is taken away: what it could read stops, the link does not
    let account = ann.account_key().unwrap();
    let order = || users.read_list(&account, &list_id(&account)).unwrap().0.unwrap();
    let was = order();
    let key = phone.with_client(|c| Ok(hex::encode(c.device_key().public()))).unwrap();
    ann.manage(&Manage::Revoke { key, pin: pin() }).unwrap();
    until("openers made anew", || {
        ann.links_now();
        (order().number > was.number).then_some(())
    });
    std::fs::read_dir(tmp.path().join("cache")).into_iter().flatten().flatten().for_each(|f| { let _ = std::fs::remove_file(f.path()); });
    assert!(until("it opens", || opened(site, said["address"].as_str().unwrap(), None).ok()).1["film.mp4"] == film);

    // the site does not answer: an end is ordered all the same, and the others
    // open once it answers and was given the list
    let small = ask(&ann, json!({ "do": "make", "app": "files", "from": ["Summer/notes.txt"] }))["made"].as_str().unwrap().to_string();
    let small = ready(&ann, &small)["address"].as_str().unwrap().to_string();
    assert_eq!(ask(&ann, json!({ "do": "on" })), json!({ "on": true, "any": true }));
    door.abort();
    let was = order();
    ask(&ann, json!({ "do": "end", "id": long }));
    until("ordered", || (order().number > was.number).then_some(()));
    until("ended", || link(&ann, &long).is_none().then_some(()));
    let listener = until("the port again", || rt.block_on(tokio::net::TcpListener::bind(listen)).ok());
    rt.spawn(serving::run(config(), Box::new(Http::new(&url)), listener));
    let look = || ann.links_look();
    assert_eq!(opened_as(site, &small, None, &look).unwrap().1["notes.txt"], b"sun and wind");
    assert_eq!(opened_as(site, said["address"].as_str().unwrap(), None, &look).err(), Some(404));
    ann.lock(Why::Asked);
    rt.shutdown_background();
}

/// The sealed bytes of the packs `d` last showed a link with are all there.
fn all_there(d: &Device, id: &str) -> bool {
    let shown: Value = serde_json::from_slice(&d.get_file(&format!(".commonty/links/{id}/shown")).unwrap()).unwrap();
    shown["parts"]["packs"].as_object().unwrap().keys().all(|n| d.test_link_pack(id, n.parse().unwrap()).unwrap())
}

#[test]
fn what_is_chosen_while_a_link_is_still_sending_counts_at_once() {
    let w = world();
    let film: Vec<u8> = (0..40_000_000u32).map(|i| (i / 13) as u8).collect();
    put(&w.ann, "Trip/notes.txt", b"sun");
    put(&w.ann, "Trip/film.mp4", &film);
    sync(&w.ann);
    // each step takes two seconds, as on a slow line
    crate::links::SLOW.store(2000, std::sync::atomic::Ordering::SeqCst);
    let id = ask(&w.ann, json!({ "do": "make", "app": "files", "from": ["Trip/"] }))["made"].as_str().unwrap().to_string();
    until("it opens", || link(&w.ann, &id).unwrap()["opens"].as_bool().unwrap().then_some(()));
    let address = link(&w.ann, &id).unwrap()["address"].as_str().unwrap().to_string();
    assert!(opened(w.site, &address, None).unwrap().0.coming > 0, "with the film still coming");
    let end = crate::device::now() + 90_000;
    let said = ask(&w.ann, json!({ "do": "set", "id": id, "until": end, "password": "a word" }));
    let said = said["links"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap().clone();
    let still_open = opened(w.site, &address, None).is_ok();
    assert!(!still_open || said["holds"] == false, "it is not said to hold before it does");
    until("said to hold", || (link(&w.ann, &id).unwrap()["holds"] == true).then_some(()));
    until("it asks for the password", || (opened(w.site, &address, None).err() == Some(401)).then_some(()));
    assert!(opened(w.site, &address, Some("a word")).unwrap().0.coming > 0, "long before the film is there");
    let account = w.ann.account_key().unwrap();
    let index = w.users.read_list(&account, &list_id(&account)).unwrap().0.unwrap();
    let kept: Vec<Value> = serde_json::from_slice(&w.ann.get_file(".commonty/links/index").unwrap()).unwrap();
    let kept = kept.iter().find(|i| i["number"] == index.number).unwrap();
    assert_eq!(kept["links"][&id]["until"], end);
    crate::links::SLOW.store(0, std::sync::atomic::Ordering::SeqCst);
    ready(&w.ann, &id);
    until("and it came whole", || opened(w.site, &address, Some("a word")).unwrap().1.get("film.mp4").is_some_and(|got| *got == film).then_some(()));
    w.ann.lock(Why::Asked);
    w.rt.shutdown_background();
}

#[test]
fn an_ended_link_stays_ended_whatever_a_device_that_was_away_did() {
    let w = world();
    put(&w.ann, "Trip/notes.txt", b"sun");
    sync(&w.ann);
    let id = ask(&w.ann, json!({ "do": "make", "app": "files", "from": ["Trip/"] }))["made"].as_str().unwrap().to_string();
    let address = ready(&w.ann, &id)["address"].as_str().unwrap().to_string();
    assert!(opened(w.site, &address, None).is_ok());
    known_to_both(&w, &id);
    // written down with no line, while the phone ends it
    w.ann.test_link_set(&id, "a word");
    ask(&w.phone, json!({ "do": "end", "id": id }));
    until("ended", || link(&w.phone, &id).is_none().then_some(()));
    until("on the box", || (opened(w.site, &address, None).err() == Some(404)).then_some(()));
    let at = format!(".commonty/links/{id}/");
    until("nothing of it left but that it ended", || {
        w.phone.links_now();
        let left = w.phone.with_client(|c| Ok(c.list().into_iter().map(|l| l.path).filter(|p| p.starts_with(&at)).collect::<Vec<_>>())).unwrap();
        let mark = |p: &String| serde_json::from_slice::<Value>(&w.phone.get_file(p).unwrap()).unwrap()["gone"] == true;
        left.iter().all(mark).then_some(())
    });
    sync(&w.phone);
    sync(&w.ann);
    for _ in 0..12 {
        w.ann.links_now();
        std::thread::sleep(Duration::from_millis(500));
        assert!(link(&w.ann, &id).is_none(), "it is not shown again");
    }
    assert_eq!(opened(w.site, &address, None).err(), Some(404), "nor opens again");
    let bad = json!({ "do": "set", "id": id, "until": 0, "password": null });
    assert!(w.ann.links(&serde_json::from_value(bad).unwrap()).is_err());
    // the same thing can be shared anew, under another address
    let new = ask(&w.ann, json!({ "do": "make", "app": "files", "from": ["Trip/"] }))["made"].as_str().unwrap().to_string();
    assert!(new != id && opened(w.site, ready(&w.ann, &new)["address"].as_str().unwrap(), None).is_ok());
    w.ann.lock(Why::Asked);
    w.rt.shutdown_background();
}

#[test]
fn two_devices_that_send_one_link_leave_each_others_files() {
    let w = world();
    put(&w.ann, "Trip/notes.txt", b"sun");
    sync(&w.ann);
    let id = ask(&w.ann, json!({ "do": "make", "app": "files", "from": ["Trip/"] }))["made"].as_str().unwrap().to_string();
    let address = ready(&w.ann, &id)["address"].as_str().unwrap().to_string();
    known_to_both(&w, &id);
    // a new file, which both know of; the phone does it, as the other did not
    put(&w.ann, "Trip/more.txt", b"rain");
    sync(&w.ann);
    sync(&w.phone);
    ready(&w.phone, &id);
    let both = BTreeMap::from([("more.txt".to_string(), b"rain".to_vec()), ("notes.txt".to_string(), b"sun".to_vec())]);
    until("both files", || opened(w.site, &address, None).ok().filter(|(_, got)| *got == both));
    // the first one goes on from what it knew: the link has changed since
    for _ in 0..10 {
        w.ann.links_now();
        std::thread::sleep(Duration::from_millis(500));
        assert!(all_there(&w.phone, &id), "what the phone sent is gone");
        assert!(opened(w.site, &address, None).unwrap().1 == both);
    }
    // and once it has the phone's changes it has nothing to do
    sync(&w.phone);
    sync(&w.ann);
    ready(&w.ann, &id);
    assert!(all_there(&w.ann, &id) && all_there(&w.phone, &id));
    assert!(opened(w.site, &address, None).unwrap().1 == both);
    w.ann.lock(Why::Asked);
    w.rt.shutdown_background();
}

/// Adds a file as the page does.
fn add_to(w: &LinkWorld, address: &str, name: &str, data: &[u8]) -> u16 {
    let keys = Link::read(address).unwrap().keys(None);
    let (list, _) = opened(w.site, address, None).unwrap();
    let Some(adds) = list.adds else { return 0 };
    let sealed = commonty_links::added::seal_added(&adds, &keys.id, name, &mut &data[..]).unwrap();
    add_sealed(w, &keys.id, &sealed)
}

fn add_sealed(w: &LinkWorld, id: &[u8; 32], sealed: &[u8]) -> u16 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    let agent = ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
    let to = format!("{}/v1/added/{}/{:064x}?at=0&of={}", w.site, hex::encode(id), N.fetch_add(1, Ordering::SeqCst), sealed.len());
    until("the box answers", || {
        let status = agent.put(&to).header("cf-connecting-ip", "192.0.2.7").send(sealed).unwrap().status().as_u16();
        (status != 429).then_some(status)
    })
}

#[test]
fn what_others_add_through_a_link_comes_to_a_folder_of_its_own() {
    let w = world();
    put(&w.ann, "Trip/notes.txt", b"sun");
    put(&w.ann, "Added by link/Trip/beach.jpg", b"mine, from before");
    sync(&w.ann);
    let id = ask(&w.ann, json!({ "do": "make", "app": "files", "from": ["Trip/"] }))["made"].as_str().unwrap().to_string();
    let address = ready(&w.ann, &id)["address"].as_str().unwrap().to_string();
    assert_eq!(add_to(&w, &address, "beach.jpg", b"x"), 0, "nobody said so");
    ask(&w.ann, json!({ "do": "set", "id": id, "until": 0, "password": null, "adds": true }));
    until("the page may add", || { sent_and_looked(&w.ann);  opened(w.site, &address, None).unwrap().0.adds });
    ready(&w.ann, &id);

    let picture: Vec<u8> = (0..700_000u32).map(|i| (i / 7) as u8).collect();
    let stored = |d: &Device| d.with_client(|c| Ok(c.list().into_iter().filter(|l| !l.path.starts_with(".commonty/")).map(|l| (l.path, l.version)).collect::<BTreeMap<_, _>>())).unwrap();
    let before = stored(&w.ann);
    // a name that is taken, one that climbs, one that would be the app's own,
    // and what was sealed for nobody
    assert_eq!(add_to(&w, &address, "beach.jpg", &picture), 200);
    assert_eq!(add_to(&w, &address, "../../Trip/notes.txt", b"not yours"), 200);
    assert_eq!(add_to(&w, &address, "..\\.commonty/links/index", b"nor this"), 200);
    let link_id = Link::read(&address).unwrap().keys(None).id;
    assert_eq!(add_sealed(&w, &link_id, &[7; 5000]), 200);
    let count = |d: &Device| link(d, &id).unwrap()["added"]["count"].as_u64().unwrap();
    until("it came", || { sent_and_looked(&w.ann); (count(&w.ann) == 3).then_some(()) });
    let after = stored(&w.ann);
    assert!(before.iter().all(|(name, v)| after.get(name) == Some(v)), "nothing there was touched");
    let new: Vec<&str> = after.keys().filter(|k| !before.contains_key(*k)).map(|k| k.as_str()).collect();
    assert_eq!(new, ["Added by link/Trip/beach (2).jpg", "Added by link/Trip/index", "Added by link/Trip/notes.txt"]);
    assert!(w.ann.get_file("Added by link/Trip/beach (2).jpg").unwrap().to_vec() == picture);
    assert_eq!(w.ann.get_file("Added by link/Trip/notes.txt").unwrap().to_vec(), b"not yours");
    // no visitor sees it, and the box has it no more
    assert_eq!(opened(w.site, &address, None).unwrap().1, BTreeMap::from([("notes.txt".to_string(), b"sun".to_vec())]));
    until("the box let go of it", || {
        sent_and_looked(&w.ann);
        std::fs::read_dir(w.tmp.path().join("state/added")).unwrap().next().is_none().then_some(())
    });
    assert_eq!(count(&w.ann), 3, "and each came once");

    // so much, and no more: the link then takes none
    assert_eq!(add_to(&w, &address, "large.bin", &vec![1; 2_900_000]), 200);
    until("it is full", || { sent_and_looked(&w.ann); (link(&w.ann, &id).unwrap()["added"]["full"] == true).then_some(()) });
    until("and says so", || opened(w.site, &address, None).unwrap().0.adds.is_none().then_some(()));
    until("and the box takes none", || (add_sealed(&w, &link_id, &[7; 5000]) == 404).then_some(()));
    ready(&w.ann, &id);

    // what came just before the end is still the owner's
    for adds in [false, true] {
        ask(&w.ann, json!({ "do": "set", "id": id, "until": 0, "password": null, "adds": adds }));
    }
    until("turned on again", || { sent_and_looked(&w.ann); opened(w.site, &address, None).unwrap().0.adds });
    let hold = w.ann.test_collect_none();
    assert_eq!(add_to(&w, &address, "last.txt", b"bye"), 200);
    ask(&w.ann, json!({ "do": "end", "id": id }));
    until("ended", || link(&w.ann, &id).is_none().then_some(()));
    drop(hold);
    until("it came all the same", || { sent_and_looked(&w.ann); w.ann.get_file("Added by link/Trip/last.txt").ok().map(|b| assert_eq!(b.to_vec(), b"bye")) });
    let key = format!(".commonty/links/{id}/adding");
    until("then the key goes", || { sent_and_looked(&w.ann); w.ann.get_file(&key).is_err().then_some(()) });
    w.ann.lock(Why::Asked);
    w.rt.shutdown_background();
}

#[test]
fn a_file_sealed_to_a_key_that_is_not_here_yet_waits_for_it() {
    let w = world();
    put(&w.ann, "Trip/notes.txt", b"sun");
    sync(&w.ann);
    let id = ask(&w.ann, json!({ "do": "make", "app": "files", "from": ["Trip/"] }))["made"].as_str().unwrap().to_string();
    let address = ready(&w.ann, &id)["address"].as_str().unwrap().to_string();
    known_to_both(&w, &id);
    // both devices turn adding on, each with a key of its own
    let hold = w.phone.test_collect_none();
    let on = json!({ "do": "set", "id": id, "until": 0, "password": null, "adds": true });
    ask(&w.phone, on.clone());
    until("the page may add", || { sent_and_looked(&w.phone); opened(w.site, &address, None).unwrap().0.adds });
    ask(&w.ann, on);
    assert_eq!(add_to(&w, &address, "from Oma.txt", b"for you"), 200);
    let there = || std::fs::read_dir(w.tmp.path().join("state/added")).unwrap().count();
    until("the laptop looked", || { w.ann.links_now(); link(&w.ann, &id).unwrap()["added"]["failed"].is_string().then_some(()) });
    assert_eq!(there(), 1, "it still waits");
    // the keys meet: the one it was sealed to is among them
    sync(&w.phone);
    sync(&w.ann);
    until("the laptop has it", || { w.ann.links_now(); w.ann.get_file("Added by link/Trip/from Oma.txt").ok().map(|b| assert_eq!(b.to_vec(), b"for you")) });
    drop(hold);
    w.ann.lock(Why::Asked);
    w.phone.lock(Why::Asked);
    w.rt.shutdown_background();
}

/// An app whose library cannot always be read.
struct Shelf;
static READABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
impl crate::hooks::Service for Shelf {
    fn forget(&self, _: &Device, _: u64) {}
    fn linked(&self, _: &Device, _: &[String]) -> Option<Result<(String, Vec<crate::links::Want>), String>> {
        let make = |_: &Device| Ok(vec![(WHOLE.to_string(), b"one book".to_vec())]);
        let want = || crate::links::Want { name: "book.txt".into(), version: "1".into(), thing: None, size: 8, about: json!(null), from: crate::links::From::Made(Box::new(make)) };
        Some(if READABLE.load(std::sync::atomic::Ordering::SeqCst) { Ok(("Books".into(), vec![want()])) } else { Err("the shelf cannot be read".into()) })
    }
}

#[test]
fn an_app_that_cannot_be_read_hides_no_link_and_keeps_none_from_ending() {
    crate::hooks::register("shelf", &Shelf);
    let w = world();
    let d = &w.ann;
    put(d, "notes.txt", b"sun");
    sync(d);
    let make = |app: &str, from: &str| ask(d, json!({ "do": "make", "app": app, "from": [from] }))["made"].as_str().unwrap().to_string();
    let (files, books) = (make("files", "notes.txt"), make("shelf", "all"));
    ready(d, &files);
    let address = ready(d, &books)["address"].as_str().unwrap().to_string();
    READABLE.store(false, std::sync::atomic::Ordering::SeqCst);
    // it is said as it was, still opens, and the other is as it is
    let said = link(d, &books).unwrap();
    assert_eq!((said["title"].as_str(), said["files"].as_u64(), said["failed"].as_str()), (Some("Books"), Some(1), Some("the shelf cannot be read")));
    assert_eq!(link(d, &files).unwrap()["state"], "ready");
    d.links_now();
    assert_eq!(opened(w.site, &address, None).unwrap().1["book.txt"], b"one book");
    // and is ended
    ask(d, json!({ "do": "end", "id": books }));
    until("it is ended", || { d.links_now(); (opened(w.site, &address, None).err() == Some(404)).then_some(()) });
    until("and gone from the list", || { d.links_now(); link(d, &books).is_none().then_some(()) });
    d.lock(Why::Asked);
    w.rt.shutdown_background();
}

/// An app whose things are these: a name, and whether it can be read.
struct Crate;
static IN_IT: std::sync::Mutex<Vec<(&str, bool)>> = std::sync::Mutex::new(Vec::new());
impl crate::hooks::Service for Crate {
    fn forget(&self, _: &Device, _: u64) {}
    fn linked(&self, _: &Device, _: &[String]) -> Option<Result<(String, Vec<crate::links::Want>), String>> {
        use crate::links::{From, Want};
        let want = |(name, reads): &(&'static str, bool)| {
            // `1.2|a.txt`: a thing that its name does not say, 1, as it is now, 1.2
            let (thing, name, reads) = name.split_once('|').map_or((None, *name, *reads), |(t, n)| (Some(t), n, *reads));
            let version = thing.unwrap_or(name);
            let thing = thing.and_then(|t| t.split('.').next());
            let bytes = move || if reads { Ok(version.as_bytes().to_vec()) } else { Err("it is broken".to_string()) };
            let from = match name.ends_with(".mp4") {
                true => From::Read(Box::new(move |_, from, to| bytes().map(|b| b[from as usize..to as usize].to_vec())), Box::new(|_| Ok(Vec::new()))),
                false => From::Made(Box::new(move |_| Ok(vec![(WHOLE.to_string(), bytes()?)]))),
            };
            Want { name: name.into(), version: version.into(), thing: thing.map(String::from), size: version.len() as u64, about: json!(null), from }
        };
        Some(Ok(("Crate".into(), IN_IT.lock().unwrap().iter().map(want).collect())))
    }
}

#[test]
fn what_cannot_be_read_is_passed_over_and_named_and_the_rest_goes_on() {
    crate::hooks::register("crate", &Crate);
    let w = world();
    let d = &w.ann;
    let is = |all: &[(&'static str, bool)]| *IN_IT.lock().unwrap() = all.to_vec();
    is(&[("a.txt", true), ("b.txt", true)]);
    let id = ask(d, json!({ "do": "make", "app": "crate", "from": ["all"] }))["made"].as_str().unwrap().to_string();
    let address = ready(d, &id)["address"].as_str().unwrap().to_string();
    let shows = |names: &[&str]| {
        d.links_now();
        let (list, got) = opened(w.site, &address, None).ok()?;
        assert!(got.iter().all(|(name, bytes)| name.as_bytes() == &bytes[..]));
        let mut all: Vec<String> = list.items.into_iter().map(|i| i.name).collect();
        all.sort();
        (all == names).then_some(list.coming)
    };
    // one is taken out while two that came cannot be read, whichever way
    is(&[("b.txt", true), ("bad.jpg", false), ("bad.mp4", false), ("c.txt", true), ("d.mp4", true)]);
    assert_eq!(until("the rest is as it is now", || shows(&["b.txt", "c.txt", "d.mp4"])), 2);
    let said = until("the one that sends is done", || link(d, &id).filter(|l| l["failed"].is_string()));
    assert_eq!((said["failed"].as_str(), said["opens"].as_bool()), (Some("“bad.jpg” and 1 more could not be read: it is broken"), Some(true)));
    // with nothing but those left to send, what is taken out still goes
    is(&[("bad.jpg", false), ("bad.mp4", false), ("c.txt", true)]);
    assert_eq!(until("it is taken out", || shows(&["c.txt"])), 2);
    // they can be read again
    is(&[("bad.jpg", true), ("c.txt", true)]);
    assert_eq!(until("it comes", || shows(&["bad.jpg", "c.txt"])), 0);
    assert!(ready(d, &id)["failed"].is_null());
    // a new link of one that cannot be read shows no empty page
    is(&[("bad.jpg", false)]);
    let other = ask(d, json!({ "do": "make", "app": "crate", "from": ["one"] }))["made"].as_str().unwrap().to_string();
    let said = until("it is said why", || { d.links_now(); link(d, &other).filter(|l| l["failed"].is_string()) });
    assert_eq!((said["failed"].as_str(), said["opens"].as_bool()), (Some("“bad.jpg” could not be read: it is broken"), Some(false)));
    // the first of two that one name would say is taken out: the second has the
    // name now and cannot be read, and what is gone is not shown in its place
    is(&[("1|day.jpg", true), ("2|day (2).jpg", false)]);
    let twins = ask(d, json!({ "do": "make", "app": "crate", "from": ["two"] }))["made"].as_str().unwrap().to_string();
    let address = until("one is there", || { d.links_now(); link(d, &twins).filter(|l| l["opens"] == true) })["address"].as_str().unwrap().to_string();
    let there = || opened(w.site, &address, None).map(|(l, got)| (l.items.len(), got.into_values().collect::<Vec<_>>())).unwrap();
    assert_eq!(there(), (1, vec![b"1".to_vec()]));
    is(&[("2|day.jpg", false)]);
    until("it is gone", || { d.links_now(); (there().0 == 0).then_some(()) });
    is(&[("2|day.jpg", true)]);
    until("the other comes", || { d.links_now(); (there() == (1, vec![b"2".to_vec()])).then_some(()) });
    // one that was changed and cannot be read is shown as it was, and that is said
    is(&[("2.1|day.jpg", false)]);
    let failed = || { d.links_now(); link(d, &twins).and_then(|l| l["failed"].as_str().map(String::from)) };
    let waits = |what: &str| until(what, || failed().filter(|f| f.contains(what)));
    assert_eq!(waits("earlier"), "“day.jpg” could not be read: it is broken. The link still shows its earlier version");
    assert_eq!(there(), (1, vec![b"2".to_vec()]));
    // beside one that was never there, which one is named
    is(&[("2.1|day.jpg", false), ("1|bad.jpg", false)]);
    assert_eq!(waits("1 more"), "“day.jpg” and 1 more could not be read: it is broken. The link still shows the earlier version of “day.jpg”");
    is(&[("2.1|day.jpg", true)]);
    until("the newer comes, and nothing is said", || { (failed().is_none() && there() == (1, vec![b"2.1".to_vec()])).then_some(()) });
    d.lock(Why::Asked);
    w.rt.shutdown_background();
}

/// What the app's sender does meanwhile, and a look.
fn sent_and_looked(d: &Device) {
    sync(d);
    d.links_now();
}

fn a_few_looks(d: &Device) {
    for _ in 0..8 {
        d.links_now();
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn waits_there(w: &LinkWorld) -> usize {
    std::fs::read_dir(w.tmp.path().join("state/added")).unwrap().count()
}

/// A link others may add through, as this device alone knows it so far.
fn a_link_that_takes(w: &LinkWorld, password: Option<&str>) -> (String, String) {
    put(&w.ann, "Trip/notes.txt", b"sun");
    sync(&w.ann);
    let id = ask(&w.ann, json!({ "do": "make", "app": "files", "from": ["Trip/"] }))["made"].as_str().unwrap().to_string();
    let address = ready(&w.ann, &id)["address"].as_str().unwrap().to_string();
    ask(&w.ann, json!({ "do": "set", "id": id, "until": 0, "password": password, "adds": true }));
    (id, address)
}

#[test]
fn a_link_takes_files_only_once_its_key_would_outlive_this_device() {
    let w = world();
    let (id, address) = a_link_that_takes(&w, Some("horse"));
    until("the password holds at once", || { w.ann.links_now(); opened(w.site, &address, Some("horse")).ok() });
    a_few_looks(&w.ann);
    assert!(opened(w.site, &address, Some("horse")).unwrap().0.adds.is_none(), "files were asked for with a key that is on this device alone");
    assert_ne!(link(&w.ann, &id).unwrap()["state"], "ready", "nor is it said to be as chosen");
    let adds = until("the page may add", || { sent_and_looked(&w.ann); opened(w.site, &address, Some("horse")).unwrap().0.adds });
    // the laptop is lost now: the key is not
    sync(&w.phone);
    let kept: Value = serde_json::from_slice(&w.phone.get_file(&format!(".commonty/links/{id}/adding")).unwrap()).unwrap();
    let mine = commonty_links::added::Owner::from_bytes(&hex::decode(kept["secrets"][0].as_str().unwrap()).unwrap().try_into().unwrap()).unwrap();
    assert_eq!(mine.adds().to, adds.to);
    w.ann.lock(Why::Asked);
    w.phone.lock(Why::Asked);
    w.rt.shutdown_background();
}

#[test]
fn the_box_keeps_what_was_added_until_it_would_outlive_this_device() {
    let w = world();
    let (id, address) = a_link_that_takes(&w, None);
    until("the page may add", || { sent_and_looked(&w.ann); opened(w.site, &address, None).unwrap().0.adds });
    let picture: Vec<u8> = (0..700_000u32).map(|i| (i / 7) as u8).collect();
    assert_eq!(add_to(&w, &address, "beach.jpg", &picture), 200);
    until("it came", || { w.ann.links_now(); (link(&w.ann, &id).unwrap()["added"]["count"] == 1).then_some(()) });
    a_few_looks(&w.ann);
    assert_eq!(waits_there(&w), 1, "the box let go of it while this device had the only copy");
    until("the box let go of it", || { sent_and_looked(&w.ann); (waits_there(&w) == 0).then_some(()) });
    assert_eq!(link(&w.ann, &id).unwrap()["added"]["count"], 1, "it came once");
    // the laptop is lost now: the picture is not
    sync(&w.phone);
    assert!(w.phone.get_file("Added by link/Trip/beach.jpg").unwrap().to_vec() == picture);
    w.ann.lock(Why::Asked);
    w.phone.lock(Why::Asked);
    w.rt.shutdown_background();
}

#[test]
fn a_file_that_did_not_come_whole_is_told_of() {
    let w = world();
    let (id, address) = a_link_that_takes(&w, None);
    let adds = until("the page may add", || { sent_and_looked(&w.ann); opened(w.site, &address, None).unwrap().0.adds });
    let to = Link::read(&address).unwrap().keys(None).id;
    let mut cut = commonty_links::added::seal_added(&adds, &to, "beach.jpg", &mut &[7; 300_000][..]).unwrap();
    *cut.last_mut().unwrap() ^= 1;
    assert_eq!(add_sealed(&w, &to, &cut), 200);
    assert_eq!(add_sealed(&w, &to, &[7; 5000]), 200);
    let told = |d: &Device| link(d, &id).unwrap()["added"]["broken"].clone();
    until("both are told of", || { w.ann.links_now(); (told(&w.ann) == 2).then_some(()) });
    assert_eq!(link(&w.ann, &id).unwrap()["added"]["count"], 0);
    until("and the box let go of them", || { sent_and_looked(&w.ann); (waits_there(&w) == 0).then_some(()) });
    sync(&w.phone);
    assert_eq!(told(&w.phone), 2, "on every device");
    assert!(w.ann.with_client(|c| Ok(c.list().iter().all(|l| !l.path.starts_with("Added by link/")))).unwrap(), "no half of it is kept");
    // turned on anew it is a new count
    for adds in [false, true] {
        ask(&w.ann, json!({ "do": "set", "id": id, "until": 0, "password": null, "adds": adds }));
    }
    assert_eq!(told(&w.ann), 0);
    w.ann.lock(Why::Asked);
    w.phone.lock(Why::Asked);
    w.rt.shutdown_background();
}

#[test]
fn what_a_lost_device_had_fetched_comes_to_another() {
    let w = world();
    let (id, address) = a_link_that_takes(&w, None);
    until("the page may add", || { sent_and_looked(&w.ann); opened(w.site, &address, None).unwrap().0.adds });
    let picture: Vec<u8> = (0..700_000u32).map(|i| (i / 7) as u8).collect();
    assert_eq!(add_to(&w, &address, "beach.jpg", &picture), 200);
    until("it came", || { w.ann.links_now(); (link(&w.ann, &id).unwrap()["added"]["count"] == 1).then_some(()) });
    // the others hear of it, and the laptop is lost before the picture is
    // sent: what is written after it goes up first
    let waiting = |c: &mut commonty_storage::client::Client| {
        c.upload_elsewhere = true;
        c.seal_open().unwrap();
        let (mut all, mut last) = (std::collections::BTreeSet::new(), None);
        while let Some(u) = c.take_upload_after(last.as_ref()).filter(|u| all.insert(u.bundle())) {
            last = Some(u.bundle());
        }
        all
    };
    let before = w.ann.with_client_mut(|c| Ok(waiting(c))).unwrap();
    assert!(!before.is_empty());
    for adds in [false, true] {
        ask(&w.ann, json!({ "do": "set", "id": id, "until": 0, "password": null, "adds": adds }));
    }
    w.ann.with_client_mut(|c| {
        for bundle in waiting(c).difference(&before) {
            let mut last = None;
            let up = loop {
                let u = c.take_upload_after(last.as_ref()).unwrap();
                if u.bundle() == *bundle { break u; }
                last = Some(u.bundle());
            };
            let p = up.prepare().unwrap();
            assert!(c.start_upload(&p).unwrap());
            p.send().unwrap();
            c.finish_upload(p).unwrap();
        }
        c.send_catalog(c.writes().now().count).map(|_| ()).map_err(|e| e.to_string())
    }).unwrap();
    w.ann.lock(Why::Asked);
    sync(&w.phone);
    let mine = || w.phone.with_client(|c| Ok(c.list().into_iter().filter(|l| l.path.starts_with("Added by link/")).map(|l| l.path).collect::<Vec<_>>())).unwrap();
    assert_eq!(link(&w.phone, &id).unwrap()["added"]["count"], 1);
    // ten minutes on, the box no longer keeps it for the laptop: here it is
    // started again, which forgets that too
    w.door.abort();
    let listener = until("the port again", || w.rt.block_on(tokio::net::TcpListener::bind(w.listen)).ok());
    w.rt.spawn(serving::run((w.config)(), Box::new(Http::new(&w.url)), listener));
    a_few_looks(&w.phone);
    assert_eq!(waits_there(&w), 1);
    until("the phone took it", || { sent_and_looked(&w.phone); (waits_there(&w) == 0).then_some(()) });
    assert!(mine().iter().any(|p| w.phone.get_file(p).is_ok_and(|b| b.to_vec() == picture)), "{:?}", mine());
    assert_eq!(link(&w.phone, &id).unwrap()["added"]["count"], 1, "one file was added");
    w.phone.lock(Why::Asked);
    w.rt.shutdown_background();
}

#[test]
fn a_links_key_stays_while_a_file_for_it_is_left_with_another_device() {
    let w = world();
    let (id, address) = a_link_that_takes(&w, None);
    until("the page may add", || { sent_and_looked(&w.ann); opened(w.site, &address, None).unwrap().0.adds });
    sync(&w.phone);
    let hold = w.ann.test_collect_none();
    let film: Vec<u8> = (0..700_000u32).map(|i| (i / 7) as u8).collect();
    assert_eq!(add_to(&w, &address, "film.mp4", &film), 200);
    // the phone begins to fetch it and is closed: for ten minutes the box
    // tells the laptop nothing of it
    let account = w.phone.account_key().unwrap();
    let list: Value = serde_json::from_slice(&w.phone.link_waits("GET", &account, "list", "").unwrap().1).unwrap();
    let one = list["files"][0].clone();
    let (to, file) = (one["link"].as_str().unwrap(), one["id"].as_str().unwrap());
    let got = w.phone.link_waits("GET", &account, &format!("get {to} {file}"), &format!("/{to}/{file}?from=0&to=100")).unwrap();
    assert_eq!((got.0, got.1.len()), (200, 100));
    w.phone.lock(Why::Asked);
    ask(&w.ann, json!({ "do": "end", "id": id }));
    drop(hold);
    let key = || w.ann.get_file(&format!(".commonty/links/{id}/adding")).is_ok();
    let from = Instant::now();
    while from.elapsed() < Duration::from_secs(6) {
        sent_and_looked(&w.ann);
    }
    assert_eq!(waits_there(&w), 1);
    assert!(key(), "the only key to a file that still waits is gone");
    // (started again, the box forgets who was fetching)
    w.door.abort();
    let listener = until("the port again", || w.rt.block_on(tokio::net::TcpListener::bind(w.listen)).ok());
    w.rt.spawn(serving::run((w.config)(), Box::new(Http::new(&w.url)), listener));
    until("the laptop took it", || { sent_and_looked(&w.ann); (waits_there(&w) == 0).then_some(()) });
    assert!(w.ann.get_file("Added by link/Trip/film.mp4").unwrap().to_vec() == film);
    until("and then the key goes", || { sent_and_looked(&w.ann); (!key()).then_some(()) });
    w.ann.lock(Why::Asked);
    w.rt.shutdown_background();
}

#[test]
fn two_devices_that_fetch_at_once_take_each_file_once() {
    let w = world();
    let (id, address) = a_link_that_takes(&w, None);
    until("the page may add", || { sent_and_looked(&w.ann); opened(w.site, &address, None).unwrap().0.adds });
    sync(&w.phone);
    let count = |d: &Device| link(d, &id).unwrap()["added"]["count"].as_u64().unwrap();
    assert_eq!(add_to(&w, &address, "one.txt", b"1"), 200);
    until("the laptop has the first", || { w.ann.links_now(); (count(&w.ann) == 1).then_some(()) });
    // it is not dropped yet, and the box keeps it from the phone, which takes
    // the next one and notes that
    let hold = w.ann.test_collect_none();
    assert_eq!(waits_there(&w), 1);
    sync(&w.ann);
    sync(&w.phone);
    assert_eq!(add_to(&w, &address, "two.txt", b"2"), 200);
    until("the phone has the second", || { w.phone.links_now(); (count(&w.phone) == 2).then_some(()) });
    sync(&w.phone);
    sync(&w.ann);
    drop(hold);
    until("the box let go of both", || { sent_and_looked(&w.ann); sent_and_looked(&w.phone); (waits_there(&w) == 0).then_some(()) });
    sync(&w.ann);
    let there = w.ann.with_client(|c| Ok(c.list().into_iter().filter(|l| l.path.starts_with("Added by link/")).map(|l| l.name).collect::<Vec<_>>())).unwrap();
    assert_eq!((there, count(&w.ann)), (vec!["Added by link/Trip/one.txt".to_string(), "Added by link/Trip/two.txt".to_string()], 2));
    w.ann.lock(Why::Asked);
    w.phone.lock(Why::Asked);
    w.rt.shutdown_background();
}
