//! A password folder shared in a family, through the app's own path: a users
//! service, two boxes, and two members' devices. A program of its own: a
//! process has one Passwords, on one device
#![cfg(unix)]
use commonty_app_passwords::folders::{any_waiting, ask, carry, carry_at, forget, give_back, kept, refresh, shown, Folders};
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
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
use commonty_passwords::sharing::Shared;
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct Window(Device);
impl commonty_app_passwords::passwords::Shell for Window {
    fn device(&self, f: &mut dyn FnMut(&Device)) {
        f(&self.0)
    }
    fn tell(&self, _: &str) {}
    fn show(&self) {}
}

fn login(id: u8, name: &str, password: &str) -> Value {
    json!({ "id": format!("8a9b0c1d-0000-4000-8000-{id:012}"), "type": 1, "name": name, "login": { "username": "ann", "password": password } })
}

// a device's way to the users service, where one path can stop answering it, and all can be slow
struct Way(Http, String, Arc<Mutex<Option<(&'static str, &'static str)>>>, Arc<Mutex<std::time::Duration>>);
impl commonty_accounts::transport::Transport for Way {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<commonty_accounts::transport::Answer, String> {
        if self.2.lock().unwrap().is_some_and(|(who, p)| who == self.1 && path == p) {
            return Err(commonty_app_device::away::no_answer("made to fail"));
        }
        let slow = *self.3.lock().unwrap();
        std::thread::sleep(slow);
        self.0.call(method, path, body)
    }
}

// the folders, each change also carried into its folder before the test goes on
struct Now(Folders, Device);
impl Now {
    fn of(d: &Device) -> Now {
        Now(Folders(Arc::new(Window(d.clone()))), d.clone())
    }
    fn folders(&self) -> Vec<commonty_passwords::sharing::Folder> {
        self.0.folders()
    }
    fn put(&self, folder: &str, r: &Value, opened: Option<&Value>) -> Result<Value, String> {
        let r = self.0.put(folder, r, opened)?;
        carry(&self.1).map(|_| r)
    }
    fn delete(&self, folder: &str, item: &str, opened: &Value) -> Result<(), String> {
        self.0.delete(folder, item, opened)?;
        carry(&self.1).map(|_| ())
    }
}

// every file of the boxes
fn files(at: &Path) -> BTreeSet<PathBuf> {
    std::fs::read_dir(at).into_iter().flatten().flatten().flat_map(|e| if e.path().is_dir() { files(&e.path()) } else { [e.path()].into() }).collect()
}

fn entries(d: &Device) -> Vec<String> {
    let mut n: Vec<String> = kept(d).iter().flat_map(|f| f["items"].as_array().cloned().unwrap_or_default()).map(|i| i["item"]["name"].as_str().unwrap().to_string()).collect();
    n.sort();
    n
}

#[test]
fn a_folder_shared_in_a_family_is_read_written_and_taken_away() {
    commonty_app_passwords::register();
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
    let silent = Arc::new(Mutex::new(None));
    let slow = Arc::new(Mutex::new(std::time::Duration::ZERO));
    let device = |name: &str, boxes: &[BoxRec]| {
        let dir = tmp.path().join(name);
        Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Way(Http::new(&url), name.to_string(), silent.clone(), slow.clone())),
            owner: Some(owner_key),
            admins: vec![admin_public.clone()],
            boxes: boxes.to_vec(),
            mail_url: None,
            mail_keys: vec![],
            names_key: Some(names_key),
            users_url: None,
            storage_url: None,
            storage_key: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        }, None, None)
    };
    let signed_up = |name: &str| {
        let d = device(name, &[]);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        d
    };
    let ann = signed_up("ann");
    let ravi = signed_up("ravi");
    for d in [&ann, &ravi] { d.change_settings(|s| s.passwords = true).unwrap(); }

    // two boxes of ann's; ravi's device knows them as the album names them
    // and one of ravi's own, where what they need to read their folders again is kept
    let boxes: Vec<BoxRec> = (1..=3u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, if n == 3 { ravi.test_storage_root() } else { ann.test_storage_root() }, gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for (d, knows) in [(&ann, &boxes[..2]), (&ravi, &boxes[..])] {
        d.with_client_mut(|c| {
            for b in knows { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }
    let sync = |d: &Device| d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string()));
    sync(&ann).unwrap();
    sync(&ann).unwrap();
    let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
    let family = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    org(json!({ "do": "add", "id": family, "username": "ravi", "role": "member", "pin": PIN }));
    commonty_app_org::testing::agree(&ravi, family.as_str());
    let people = org(json!({ "do": "read", "id": family }));
    let ravi_key = people["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap()["key"].as_str().unwrap().to_string();
    let say = |d: &Device, v: Value| ask(d, &v).unwrap();

    // not offered while an app there has not said that it knows such folders; then by itself
    assert_eq!(say(&ann, json!({ "do": "sharedPlaces" })).unwrap(), json!([]));
    assert!(say(&ann, json!({ "do": "sharedNew", "org": family, "name": "House" })).is_err());
    refresh(&ravi).unwrap();
    assert_eq!(say(&ann, json!({ "do": "sharedPlaces" })).unwrap()[0]["id"], family.as_str());

    let folder = say(&ann, json!({ "do": "sharedNew", "org": family, "name": " House " })).unwrap()["id"].as_str().unwrap().to_string();
    let (of_ann, of_ravi) = (Now::of(&ann), Now::of(&ravi));
    of_ann.put(&folder, &login(1, "Broadband", "made-up"), None).unwrap();
    let _ = ravi.shared_maintenance();
    let _ = ann.shared_maintenance();
    assert!(refresh(&ravi).unwrap(), "something new");
    assert!(!refresh(&ravi).unwrap(), "nothing new");
    let seen = of_ravi.folders();
    assert_eq!((seen.len(), seen[0].name.as_str(), seen[0].account_name.as_str(), seen[0].items[0]["login"]["password"].as_str()), (1, "House", "family", Some("made-up")));

    // both opened the same version; ravi saves first, and ann's device has read that by the
    // time ann saves: ravi's stays, ann's goes beside it, and ann cannot delete what ann never saw
    let first = json!("2026-12-01T10:00:00.000Z");
    let at = |r: Value, day: u8| { let mut r = r; r["revisionDate"] = format!("2026-12-{day:02}T10:00:00.000Z").into(); r };
    of_ann.put(&folder, &at(login(1, "Broadband", "made-up"), 1), Some(&Value::Null)).unwrap();
    refresh(&ravi).unwrap();
    of_ravi.put(&folder, &at(login(1, "Broadband", "from-ravi"), 2), Some(&first)).unwrap();
    refresh(&ann).unwrap();
    let written = of_ann.put(&folder, &at(login(1, "Broadband", "from-ann"), 3), Some(&first)).unwrap();
    assert_eq!(written["name"], "Broadband (changed at the same time)");
    assert_eq!(entries(&ann), ["Broadband", "Broadband (changed at the same time)"]);
    let one = "8a9b0c1d-0000-4000-8000-000000000001";
    let password = |d: &Device| kept(d)[0]["items"].as_array().unwrap().iter().find(|i| i["item"]["id"] == one).unwrap()["item"]["login"]["password"].clone();
    assert_eq!(password(&ann), "from-ravi");
    assert!(of_ann.delete(&folder, one, &first).unwrap_err().contains("changed it meanwhile"));
    assert_eq!(entries(&ann).len(), 2);

    // what somebody's device writes that is no entry: left out alone, said, and never written over
    let ns = commonty_accounts_worker::content::Namespace { record: folder[..64].into(), service: commonty_accounts_worker::orgs::service_name(commonty_accounts_worker::orgs::PASSWORDS).into(), thing: folder[64..].into() };
    let bad = "8a9b0c1d-0000-4000-8000-000000000009";
    ravi.with_shared(ns.clone(), true, |c| {
        c.put(&format!("items/{bad}.json"), json!({ "id": bad, "type": 1, "login": { "password": "no name" } }).to_string().as_bytes(), 1_700_000_000)?;
        c.put("items/8a9b0c1d-0000-4000-8000-000000000008.json", b"{ half", 1_700_000_000)?;
        c.commit().map(|_| ())
    }).unwrap();
    refresh(&ann).unwrap();
    assert_eq!((entries(&ann).len(), of_ann.folders()[0].unread), (2, 2));
    assert!(!refresh(&ann).unwrap(), "said once");
    assert!(of_ann.put(&folder, &login(9, "Mine", "made-up"), Some(&Value::Null)).unwrap_err().contains("nothing was changed"));
    assert!(of_ann.put(&folder, &login(8, "Mine", "made-up"), None).is_err() && of_ann.delete(&folder, bad, &Value::Null).is_err());
    ravi.with_shared(ns.clone(), true, |c| {
        c.remove(&format!("items/{bad}.json"))?;
        c.remove("items/8a9b0c1d-0000-4000-8000-000000000008.json")?;
        c.commit().map(|_| ())
    }).unwrap();
    refresh(&ann).unwrap();
    assert_eq!((entries(&ann).len(), of_ann.folders()[0].unread), (2, 0));

    // one too large to be shown to anybody is refused, not written and hidden; one just under is shown
    let long = |n: usize| { let mut r = login(7, "Long", "made-up"); r["notes"] = "x".repeat(n).into(); r };
    assert!(of_ann.put(&folder, &long(1 << 20), None).unwrap_err().contains("too large for a shared folder"));
    assert_eq!((entries(&ann).len(), of_ann.folders()[0].unread), (2, 0));
    let held = of_ann.put(&folder, &long((1 << 20) - 1000), None).unwrap();
    assert_eq!((entries(&ann).len(), of_ann.folders()[0].unread), (3, 0));
    of_ann.delete(&folder, held["id"].as_str().unwrap(), &held["revisionDate"]).unwrap();
    // and so is one more than a folder shows
    let full = say(&ann, json!({ "do": "sharedNew", "org": family, "name": "Full" })).unwrap()["id"].as_str().unwrap().to_string();
    let its = commonty_accounts_worker::content::Namespace { thing: full[64..].into(), ..ns.clone() };
    ann.with_shared(its.clone(), true, |c| {
        for n in 0..4000 { c.put(&format!("items/8a9b0c1d-0000-4000-9000-{n:012}.json"), b"{}", 1_700_000_000)?; }
        c.commit().map(|_| ())
    }).unwrap();
    // ann's device has not read how many there are: what was typed comes back once, with why
    let typed = login(7, "One more", "made-up");
    of_ann.put(&full, &typed, None).unwrap();
    let mut back = Vec::new();
    let said = give_back(&ann, |e, _| { back.extend(e.map(|(_, r)| r)); true }).unwrap();
    assert!(said.len() == 1 && said[0].contains("this folder is full"), "{said:?}");
    assert_eq!((back.len(), back[0]["login"].clone(), back[0]["_shared"]["folder"].as_str()), (1, typed["login"].clone(), Some(full.as_str())));
    assert!(give_back(&ann, |_, _| true).unwrap().is_empty() && !any_waiting(&ann), "once");
    // and refused at once where it has
    refresh(&ann).unwrap();
    let f = of_ann.folders().into_iter().find(|f| f.id == full).unwrap();
    assert_eq!(f.items.len() + f.unread, 4000);
    assert!(of_ann.put(&full, &typed, None).unwrap_err().contains("this folder is full"));
    ann.with_shared(its, true, |c| {
        for n in 0..4000 { c.remove(&format!("items/8a9b0c1d-0000-4000-9000-{n:012}.json"))?; }
        c.commit().map(|_| ())
    }).unwrap();

    // an entry the boxes do not give just now stays as it was read; a new one is said to be missing
    refresh(&ravi).unwrap();
    let on_boxes = || (1..=3).flat_map(|n| files(&tmp.path().join(format!("box{n}")))).collect::<BTreeSet<_>>();
    let before = on_boxes();
    let newer = at(login(1, "Broadband", "newer"), 4);
    of_ann.put(&folder, &newer, Some(&json!("2026-12-02T10:00:00.000Z"))).unwrap();
    let mut away: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for f in on_boxes().difference(&before).filter(|f| f.parent().is_some_and(|p| p.ends_with("pieces"))) {
        away.push((f.clone(), std::fs::read(f).unwrap()));
        std::fs::remove_file(f).unwrap();
    }
    assert!(!away.is_empty(), "the pieces of the entry");
    refresh(&ravi).unwrap();
    assert_eq!((entries(&ravi).len(), password(&ravi)), (2, json!("from-ravi")), "kept as it was read");
    // a change to one that never can be read is given back after a day, and said
    of_ravi.put(&folder, &at(login(1, "Broadband", "stuck"), 5), Some(&json!("2026-12-02T10:00:00.000Z"))).unwrap();
    let hours = |n: u64| commonty_app_device::device::now() + n * 3600;
    carry_at(&ravi, hours(23)).unwrap();
    assert!(any_waiting(&ravi) && give_back(&ravi, |_, _| true).unwrap().is_empty());
    assert!(carry_at(&ravi, hours(25)).unwrap());
    let mut back = Vec::new();
    let said = give_back(&ravi, |e, _| { back.extend(e.map(|(_, r)| r)); true }).unwrap();
    assert!(said.len() == 1 && said[0].starts_with("The shared folder did not take it: what is there now could not be read"), "{said:?}");
    assert_eq!((back[0]["login"]["password"].as_str(), any_waiting(&ravi)), (Some("stuck"), false));
    // nor is it written over unread: ravi's change waits for it
    of_ravi.put(&folder, &at(login(1, "Broadband", "blind"), 5), Some(&json!("2026-12-02T10:00:00.000Z"))).unwrap();
    assert!(any_waiting(&ravi));
    for (f, bytes) in &away {
        std::fs::write(f, bytes).unwrap();
    }
    refresh(&ravi).unwrap();
    assert_eq!(password(&ravi), "newer", "read as soon as it can be");
    carry(&ravi).unwrap();
    let blind = of_ravi.folders().iter().flat_map(|f| f.items.clone()).find(|i| i["login"]["password"] == "blind").unwrap();
    assert_eq!((password(&ravi), blind["name"].as_str(), any_waiting(&ravi)), (json!("newer"), Some("Broadband (changed at the same time)"), false));
    of_ravi.delete(&folder, blind["id"].as_str().unwrap(), &blind["revisionDate"]).unwrap();
    refresh(&ann).unwrap();

    // an organisation whose record does not read just now keeps its folders here
    let dir = ravi.dir.clone();
    drop((of_ravi, ravi));
    let ravi = device("ravi", &boxes);
    ravi.unlock(Some(PIN)).unwrap();
    *silent.lock().unwrap() = Some(("ravi", "/v1/access/read"));
    let _ = refresh(&ravi);
    *silent.lock().unwrap() = None;
    assert_eq!(entries(&ravi).len(), 2);
    let of_ravi = Now::of(&ravi);

    // nothing of it is on the disk as it reads, and it is there again after a start with no box in reach
    let on_disk = std::fs::read(ravi.dir.join("passwords-shared/folders.sealed")).unwrap();
    assert!(!on_disk.windows(9).any(|w| w == b"Broadband" || w == b"from-ravi"));
    drop((of_ravi, ravi));
    let ravi = device("ravi", &boxes);
    ravi.unlock(Some(PIN)).unwrap();
    assert_eq!(entries(&ravi).len(), 2);

    // an entry taken out is gone for both
    of_ann.delete(&folder, one, &json!("2026-12-04T10:00:00.000Z")).unwrap();
    refresh(&ravi).unwrap();
    assert_eq!(entries(&ravi), ["Broadband (changed at the same time)"]);

    // no connection: a new entry and a change to it are there at once, over a lock and a
    // start of the app, and go into the folder once there is one
    let passwords = |d: &Device, name: &str| -> Vec<Value> { shown(d).iter().flat_map(|f| f["items"].as_array().cloned().unwrap()).map(|i| i["item"].clone()).filter(|i| i["name"] == name).map(|i| i["login"]["password"].clone()).collect() };
    let of_ravi = Folders(Arc::new(Window(ravi.clone())));
    let away = |yes: bool| *silent.lock().unwrap() = yes.then_some(("ravi", "/v1/access/read"));
    away(true);
    let first = at(login(20, "Gate", "typed"), 10);
    of_ravi.put(&folder, &first, None).unwrap();
    of_ravi.put(&folder, &at(login(20, "Gate", "typed-again"), 11), Some(&first["revisionDate"])).unwrap();
    assert!(carry(&ravi).is_err());
    assert_eq!(passwords(&ravi, "Gate"), ["typed-again"]);
    ravi.lock(commonty_app_core::lock::Why::Asked);
    assert!(carry(&ravi).is_err() && shown(&ravi).is_empty(), "locked");
    ravi.unlock(Some(PIN)).unwrap();
    assert_eq!(passwords(&ravi, "Gate"), ["typed-again"]);
    drop((of_ravi, ravi));
    let ravi = device("ravi", &boxes);
    ravi.unlock(Some(PIN)).unwrap();
    assert_eq!((passwords(&ravi, "Gate"), any_waiting(&ravi)), (vec![json!("typed-again")], true));
    // (what waits is not on the disk as it reads)
    assert!(!files(&ravi.dir).iter().filter_map(|f| std::fs::read(f).ok()).any(|b| b.windows(11).any(|w| w == b"typed-again")));
    away(false);
    carry(&ravi).unwrap();
    refresh(&ann).unwrap();
    assert_eq!((passwords(&ann, "Gate"), passwords(&ravi, "Gate"), any_waiting(&ravi)), (vec![json!("typed-again")], vec![json!("typed-again")], false));

    // a slow service holds nobody up
    let of_ravi = Folders(Arc::new(Window(ravi.clone())));
    *slow.lock().unwrap() = std::time::Duration::from_secs(3);
    let began = std::time::Instant::now();
    of_ravi.put(&folder, &at(login(20, "Gate", "quick"), 12), Some(&json!("2026-12-11T10:00:00.000Z"))).unwrap();
    assert!(began.elapsed() < std::time::Duration::from_secs(2) && passwords(&ravi, "Gate") == ["quick"], "{:?}", began.elapsed());
    *slow.lock().unwrap() = std::time::Duration::ZERO;
    carry(&ravi).unwrap();

    // one more changed the same meanwhile: both are there
    refresh(&ann).unwrap();
    away(true);
    of_ravi.put(&folder, &at(login(20, "Gate", "ravi's"), 13), Some(&json!("2026-12-12T10:00:00.000Z"))).unwrap();
    of_ann.put(&folder, &at(login(20, "Gate", "ann's"), 14), Some(&json!("2026-12-12T10:00:00.000Z"))).unwrap();
    away(false);
    carry(&ravi).unwrap();
    refresh(&ann).unwrap();
    let both: BTreeSet<String> = ["Gate", "Gate (changed at the same time)"].iter().flat_map(|n| passwords(&ann, n)).map(|p| p.as_str().unwrap().to_string()).collect();
    assert_eq!(both, BTreeSet::from(["ann's".to_string(), "ravi's".to_string()]));

    // one's own made a shared one: said to be there only once it is, and once
    let own = json!({ "id": "own-1", "mark": "m" });
    away(true);
    of_ravi.share(&folder, &at(login(22, "Bike", "own"), 15), &own).unwrap();
    let _ = carry(&ravi);
    assert_eq!((passwords(&ravi, "Bike"), of_ravi.moved().len()), (vec![json!("own")], 0));
    // changed before it is there: still made from that one
    of_ravi.put(&folder, &at(login(22, "Bike", "own-2"), 16), Some(&json!("2026-12-15T10:00:00.000Z"))).unwrap();
    away(false);
    carry(&ravi).unwrap();
    let moved = of_ravi.moved();
    assert_eq!((moved.len(), moved[0]["id"].as_str(), any_waiting(&ravi), passwords(&ravi, "Bike")), (1, Some("own-1"), false, vec![json!("own-2")]));
    of_ravi.settled(&moved[0]);
    assert!(of_ravi.moved().is_empty());

    // Passwords turned off while a change waits: it still goes into the folder, and
    // nothing of the folder comes back on this device
    away(true);
    of_ravi.put(&folder, &at(login(23, "Barn", "sent-while-off"), 17), None).unwrap();
    ravi.change_settings(|s| s.passwords = false).unwrap();
    forget(&ravi);
    away(false);
    carry(&ravi).unwrap();
    assert!(!any_waiting(&ravi) && kept(&ravi).is_empty() && !ravi.dir.join("passwords-shared").exists());
    refresh(&ann).unwrap();
    assert_eq!(passwords(&ann, "Barn"), ["sent-while-off"]);
    ravi.change_settings(|s| s.passwords = true).unwrap();
    refresh(&ravi).unwrap();
    assert_eq!(passwords(&ravi, "Barn"), ["sent-while-off"]);

    // typed with no connection, and taken off before there is one: it comes back below
    away(true);
    of_ravi.put(&folder, &login(21, "Shed", "kept-for-ravi"), None).unwrap();
    drop(of_ravi);

    // who sees it, and one no longer in the family has nothing of it left
    let people = say(&ann, json!({ "do": "sharedPeople", "folder": folder })).unwrap();
    assert_eq!(people["members"].as_array().unwrap().len(), 2, "{people}");
    let reader = |thing: &str| ann.users().unwrap().content_gate(&commonty_accounts_worker::content::Namespace { thing: thing[64..].into(), ..ns.clone() }).unwrap().reader();
    let before = [reader(&folder), reader(&full)];
    org(json!({ "do": "remove", "id": family, "person": ravi_key, "pin": PIN }));
    // the upkeep names each folder's new reader key, one folder a round, with
    // nobody opening them
    let cycle = ann.dir.join("shared/maintenance-cycle.json");
    for _ in 0..4 {
        let mut c: Value = serde_json::from_slice(&std::fs::read(&cycle).unwrap()).unwrap();
        assert!(c["next_at"].is_u64(), "{c}");
        c["next_at"] = 0.into();
        std::fs::write(&cycle, c.to_string()).unwrap();
        let _ = ann.shared_maintenance();
    }
    let after = [reader(&folder), reader(&full)];
    println!("readers named: {:?} before, {:?} after", before, after);
    assert!(after.iter().all(|k| k.is_some() && !before.contains(k)), "a folder's new reader key is not named");
    assert!(any_waiting(&ravi));
    away(false);
    carry(&ravi).unwrap();
    let mut back = Vec::new();
    let said = give_back(&ravi, |e, own| { assert!(own.is_null()); back.extend(e.map(|(_, r)| r)); true }).unwrap();
    assert_eq!((said, back.len()), (vec!["You can no longer change the shared folder this was typed in.".to_string()], 1));
    assert_eq!((back[0]["name"].as_str(), back[0]["login"]["password"].as_str(), back[0].get("id")), (Some("Shed"), Some("kept-for-ravi"), None));
    refresh(&ravi).unwrap();
    assert!(kept(&ravi).is_empty());
    assert!(Now::of(&ravi).put(&folder, &login(3, "Late", "made-up"), None).is_err());

    // Passwords turned off: the copy goes
    commonty_app_passwords::folders::forget(&ann);
    assert!(!ann.dir.join("passwords-shared").exists() && dir.exists());
    rt.shutdown_background();
}
