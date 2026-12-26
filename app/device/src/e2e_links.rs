//! Links for people without Commonty, from the app to a stranger's browser: a
//! users service, two boxes, the door's own program and two devices.
use crate::device::Device;
use crate::links::Action;
use crate::signin::{stand_in, Config};
use crate::testing::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_keystore::FileStore;
use commonty_links::link::Link;
use commonty_links::seal::{sealed_len, List, WHOLE};
use commonty_links_boxes::{list_id, serving};
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

fn ask(d: &Device, action: Value) -> Value {
    d.links(&serde_json::from_value::<Action>(action).unwrap()).unwrap()
}

fn put(d: &Device, name: &str, bytes: &[u8]) {
    d.with_client_mut(|c| c.put(name, bytes).map(|_| ()).map_err(|e| e.to_string())).unwrap();
}

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let began = Instant::now();
    let end = began + Duration::from_secs(75);
    loop {
        if let Some(t) = f() {
            eprintln!("{what}: after {:?}", began.elapsed());
            return t;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn link(d: &Device, id: &str) -> Option<Value> {
    ask(d, json!({ "do": "list" }))["links"].as_array().unwrap().iter().find(|l| l["id"] == id).cloned()
}

fn ready(d: &Device, id: &str) -> Value {
    until("ready", || {
        let l = link(d, id).unwrap();
        if l["state"] != "ready" { d.links_now(); }
        (l["state"] == "ready").then_some(l)
    })
}

// a stranger's browser: what there is, by name, or the door's refusal
fn opened(site: &str, address: &str, password: Option<&str>) -> Result<(List, BTreeMap<String, Vec<u8>>), u16> {
    opened_as(site, address, password, &|| {})
}

// `meanwhile`: what the app's own clock does
fn opened_as(site: &str, address: &str, password: Option<&str>, meanwhile: &dyn Fn()) -> Result<(List, BTreeMap<String, Vec<u8>>), u16> {
    let agent = ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
    let keys = Link::read(address).unwrap().keys(password);
    let end = Instant::now() + Duration::from_secs(75);
    let get = |pack: &str, from: u64, to: u64| loop {
        assert!(Instant::now() < end, "the door says: later");
        let mut r = agent.get(format!("{site}/v1/packs/{}/{pack}?from={from}&to={to}", hex::encode(keys.id)));
        if let Some(p) = keys.proof {
            r = r.header("link-proof", hex::encode(p));
        }
        let mut r = r.header("cf-connecting-ip", "192.0.2.7").call().unwrap();
        match r.status().as_u16() {
            200 => return Ok((r.headers()["link-length"].to_str().unwrap().parse::<u64>().unwrap(), r.body_mut().with_config().limit(1 << 26).read_to_vec().unwrap())),
            429 | 503 => {
                std::thread::sleep(Duration::from_millis(200));
                meanwhile();
            }
            other => return Err(other),
        }
    };
    let (len, _) = get("list", 0, 4096)?;
    let list = List::open(&get("list", 0, len)?.1, &keys).unwrap();
    let mut files = BTreeMap::new();
    for i in &list.items {
        let part = &i.parts[WHOLE];
        let (mut at, end, mut sealed) = (part.at, part.at + sealed_len(part.size), Vec::new());
        while at < end {
            let to = (at + (4 << 20)).min(end);
            sealed.extend(get(&part.pack.to_string(), at, to)?.1);
            at = to;
        }
        files.insert(i.name.clone(), part.open_all(&sealed).unwrap().to_vec());
    }
    Ok((list, files))
}

#[test]
fn a_link_made_in_files_opens_in_a_browser_until_it_is_ended() {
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
    users.set_names_key(Some(names_key));
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let way = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &way, None).unwrap();
    let device = |name: &str, boxes: &[BoxRec]| {
        let dir = tmp.path().join(name);
        Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Http::new(&url)), owner: Some(owner_key), admins: vec![admin_public.clone()], boxes: boxes.to_vec(),
            mail_url: None, mail_keys: vec![], names_key: Some(names_key), users_url: None, storage_url: None, storage_key: None,
            transport_relays: Vec::new(), domain: "commonty.org".into(),
        }, None, None)
    };
    let ann = device("ann", &[]);
    let secret = new_secret().unwrap();
    users.invite(&david, &way, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    ann.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: "ann".into() }).unwrap();
    let recovery = ann.test_sign_up(pin()).unwrap().recovery.unwrap();
    let boxes: Vec<BoxRec> = (1..=2u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, ann.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    let sync = |d: &Device| d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
    ann.with_client_mut(|c| {
        for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
        ann.net.connect(c);
        Ok(())
    }).unwrap();

    // (known to the door as it starts: one that comes later is within a minute)
    sync(&ann);
    let phone = device("phone", &boxes);
    phone.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    phone.with_client_mut(|c| { phone.net.connect(c); Ok(()) }).unwrap();

    // the door's own program
    let page = tmp.path().join("page");
    std::fs::create_dir_all(&page).unwrap();
    std::fs::write(page.join("index.html"), "").unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let site: &'static str = Box::leak(format!("http://{}", listener.local_addr().unwrap()).into_boxed_str());
    stand_in("linksUrl", site);
    let listen = listener.local_addr().unwrap();
    let config = || serving::Config {
        listen, users_url: String::new(), fleet: hex::encode(owner_key), names_key: hex::encode(names_key),
        admins: vec![admin_public.clone()], boxes: boxes.iter().map(|b| b.path.clone()).collect(), state: tmp.path().join("state"),
        cache: tmp.path().join("cache"), cache_bytes: 64 << 20, page: page.clone(), tunnelled: true,
    };
    let door = rt.spawn(serving::run(config(), Box::new(Http::new(&url)), listener));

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
