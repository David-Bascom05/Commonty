//! Projects on two devices of one person, end to end and headless
//! (commonty_app_device::testing): the same issue changed on both while
//! neither hears of the other, then both synced through a box
use crate::{handle, register};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::SignIn;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::*;
use commonty_storage::catalog::BoxRec;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

fn ask(d: &Device, a: Value) -> Value {
    handle(d, &a).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn id(v: Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

// until the boxes have every save: core hands one on a few seconds after the
// last change of it (saves.rs), and tries again when a box was away
fn send(d: &Device) {
    let until = Instant::now() + Duration::from_secs(60);
    while !d.saves_waiting().is_empty() {
        assert!(Instant::now() < until, "not sent: {:?}, {:?}", d.saves_waiting(), d.status().uploads);
        let _ = d.send_now(Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn sync(d: &Device) {
    d.sync_now().expect("no sync under way").unwrap();
}

/// The box answering at an address, until its runtime ends: then nothing answers
type Answers = Box<dyn Fn(&str) -> (tokio::runtime::Runtime, String)>;

/// An account's world with one box: who may come in, and the box's address
fn world() -> (World, String, Answers, tokio::runtime::Runtime, String) {
    use commonty_storage_net::removed::{RootGate, UsersLog, LOG_EVERY};
    use commonty_storage_net::server::PieceServer;
    register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [5; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let key = ed25519_dalek::SigningKey::from_bytes(&[12; 32]);
    let gate = Arc::new(RootGate::new(Box::new(UsersLog::new(&url, owner, vec![admin_public.clone()])), LOG_EVERY));
    let disk = Arc::new(commonty_storage::boxes::DirStore::create(&tmp.path().join("box")).unwrap());
    let server = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30).with_roots(gate));
    let served = key.clone();
    let answer = move |at: &str| {
        let rt = runtime();
        let listener = rt.block_on(tokio::net::TcpListener::bind(at)).unwrap();
        let at = listener.local_addr().unwrap().to_string();
        rt.spawn(commonty_storage_net::service::direct_with(listener, server.clone(), served.clone(), commonty_storage_net::resource::per_server()));
        (rt, at)
    };
    let (rt, at) = answer("127.0.0.1:0");
    let public = key.verifying_key().to_bytes();
    let spec = commonty_storage_net::remote::spec(&public, &[commonty_storage_net::remote::Route::Direct(format!("http://{at}"))]);
    let boxes = vec![BoxRec { place: place_id(&public), path: spec, region: "r".into(), home: "h".into(), name: "box".into() }];
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes, key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    (w, invite, Box::new(answer), rt, at)
}

#[test]
fn one_issue_changed_on_two_devices_offline_is_the_same_on_both_after_a_sync() {
    let (w, invite, answer, rt, at) = world();
    let laptop = Arc::new(w.device("laptop"));
    laptop.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
    let phone = Arc::new(w.device("phone"));
    // the laptop's team and issue, on the phone too
    let team = id(ask(&laptop, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    let issue = id(ask(&laptop, json!({ "do": "create", "team": team, "title": "Paint the door" })));
    let meta = ask(&laptop, json!({ "do": "team", "team": team }));
    let label = |n: usize| meta["labels"][n]["id"].as_str().unwrap().to_string();
    ask(&laptop, json!({ "do": "label", "id": issue, "label": label(0), "on": true }));
    for d in [&laptop, &phone] {
        let d = d.clone();
        std::thread::spawn(move || d.upload_loop());
    }
    send(&laptop);
    phone.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    let seen = |d: &Device| {
        let mut v = ask(d, json!({ "do": "issue", "id": issue }));
        // how often this device's own copy moved on: its window's caches
        v["team"]["version"] = Value::Null;
        v
    };
    assert_eq!(seen(&phone)["issue"]["title"], "Paint the door");

    // the laptop's own files are on the box, and their copies in its cache
    // let go by the sender
    let until = Instant::now() + Duration::from_secs(30);
    while laptop.with_client(|c| Ok(!c.cached_stored().is_empty())).unwrap() {
        assert!(Instant::now() < until, "still in the laptop's cache");
        std::thread::sleep(Duration::from_millis(50));
    }
    // a moment for what the sender does next, and no sync
    std::thread::sleep(Duration::from_secs(1));
    // the box is out of reach for both
    rt.shutdown_background();
    let opened_again = |d: &Arc<Device>, title: &str| {
        d.lock(Why::Asked);
        d.unlock(Some(PIN)).unwrap();
        let got = handle(d, &json!({ "do": "issue", "id": issue })).map(|v| v["issue"]["title"].clone());
        assert_eq!(got, Ok(json!(title)), "opened with no network");
        // the lock ended its sender, which the app's own loop starts again
        let d = d.clone();
        std::thread::spawn(move || d.upload_loop());
    };
    // what each has from the box, its own files and the other's, opens
    opened_again(&laptop, "Paint the door");
    opened_again(&phone, "Paint the door");
    let set = |d: &Device, field: &str, value: Value| ask(d, json!({ "do": "set", "id": issue, "field": field, "value": value }));
    set(&laptop, "priority", json!(1));
    set(&laptop, "title", json!("Paint the front door"));
    ask(&laptop, json!({ "do": "label", "id": issue, "label": label(1), "on": true }));
    ask(&laptop, json!({ "do": "comment", "id": issue, "text": "Two coats" }));
    set(&phone, "estimate", json!(3));
    set(&phone, "title", json!("Paint the back door"));
    ask(&phone, json!({ "do": "label", "id": issue, "label": label(0), "on": false }));
    ask(&phone, json!({ "do": "comment", "id": issue, "text": "Bought the paint" }));
    // neither has heard of the other
    assert_eq!((&seen(&laptop)["issue"]["title"], &seen(&phone)["issue"]["title"]), (&json!("Paint the front door"), &json!("Paint the back door")));
    // what was not sent is still there
    opened_again(&laptop, "Paint the front door");
    opened_again(&phone, "Paint the back door");

    // it answers again
    let (rt, _) = answer(&at);
    send(&laptop);
    sync(&phone);
    send(&phone);
    sync(&laptop);
    let both = || (seen(&laptop), seen(&phone));
    let check = |when: &str| {
        // the sync's word to Projects is given on a thread of its own
        let until = Instant::now() + Duration::from_secs(10);
        while both().0 != both().1 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        let (a, b) = both();
        assert_eq!(a, b, "{when}");
        let i = &a["issue"];
        assert_eq!((&i["priority"], &i["estimate"]), (&json!(1), &json!(3)), "each device's own field stays, {when}");
        assert_eq!(i["labels"], json!([label(1)]), "one label added and one taken off, {when}");
        let said: Vec<&str> = a["comments"].as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap()).collect();
        assert!(said.len() == 2 && said.contains(&"Two coats") && said.contains(&"Bought the paint"), "{said:?}, {when}");
        // one title, the same on both, and the other one in the activity
        assert!(["Paint the front door", "Paint the back door"].contains(&i["title"].as_str().unwrap()), "{when}");
        let titles: Vec<&Value> = a["activity"].as_array().unwrap().iter().filter(|x| x["field"] == "title").map(|x| &x["to"]).collect();
        assert!(titles.contains(&&json!("Paint the front door")) && titles.contains(&&json!("Paint the back door")), "{titles:?}, {when}");
        // and still one issue
        assert_eq!(ask(&laptop, json!({ "do": "list", "team": team }))["rows"].as_object().unwrap().len(), 1, "{when}");
    };
    check("after the sync");

    // changed once more on each in turn: the one made knowing the other's wins
    set(&phone, "title", json!("Paint both doors"));
    send(&phone);
    sync(&laptop);
    for _ in 0..100 {
        if seen(&laptop)["issue"]["title"] == "Paint both doors" { break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(seen(&laptop)["issue"]["title"], "Paint both doors");
    for d in [&laptop, &phone] {
        d.lock(Why::Asked);
        d.unlock(Some(PIN)).unwrap();
    }
    assert_eq!(seen(&laptop)["issue"]["title"], "Paint both doors");
    check_same(&seen(&laptop), &seen(&phone));
    phone.lock(Why::Asked);
    laptop.lock(Why::Asked);
    rt.shutdown_background();
}

fn check_same(a: &Value, b: &Value) {
    assert_eq!(a, b, "the same on both after a lock");
}

// each device numbers issues while neither hears of the other: one number is
// on two issues, and once both synced one of them has a new one, on both
#[test]
fn issues_numbered_on_two_devices_offline_each_end_with_one_number() {
    let (w, invite, answer, rt, at) = world();
    let laptop = Arc::new(w.device("laptop"));
    laptop.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
    let phone = Arc::new(w.device("phone"));
    let team = id(ask(&laptop, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    let make = |d: &Device, title: &str| id(ask(d, json!({ "do": "create", "team": team, "title": title })));
    make(&laptop, "Paint the door");
    let sending = |d: &Arc<Device>| {
        let d = d.clone();
        std::thread::spawn(move || d.upload_loop());
    };
    sending(&laptop);
    send(&laptop);
    phone.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    sending(&phone);
    let issue = |d: &Device, i: &str| ask(d, json!({ "do": "issue", "id": i }))["issue"].clone();
    let list = |d: &Device| {
        let mut v: Vec<(String, String, bool)> = ask(d, json!({ "do": "list", "team": team }))["rows"]
            .as_object()
            .unwrap()
            .values()
            .map(|r| (r["title"].as_str().unwrap().to_string(), r["key"].as_str().unwrap().to_string(), r["clash"].as_bool().unwrap()))
            .collect();
        v.sort();
        v
    };
    assert_eq!(list(&phone).len(), 1);
    rt.shutdown_background();
    let here: Vec<String> = (0..10).map(|n| make(&laptop, &format!("Laptop {n}"))).collect();
    let there = make(&phone, "On the train");
    assert_eq!((&issue(&laptop, &here[9])["key"], &issue(&phone, &there)["key"]), (&json!("HM-11"), &json!("HM-11")), "one number twice");

    let (rt, _) = answer(&at);
    // as the app goes on: each sends what it has and syncs now and then
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        for d in [&laptop, &phone] {
            send(d);
            sync(d);
        }
        std::thread::sleep(Duration::from_millis(300));
        let (a, b) = (list(&laptop), list(&phone));
        if a.len() == 12 && a == b && a.iter().all(|r| !r.2) {
            break;
        }
        assert!(Instant::now() < until, "{a:?} {b:?}");
    }
    let mut keys: Vec<String> = list(&laptop).into_iter().map(|r| r.1).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), 12, "each its own");
    let (x, y) = (issue(&laptop, &here[9]), issue(&laptop, &there));
    let (kept, moved) = if x["key"] == "HM-11" { (x, y) } else { (y, x) };
    assert_eq!((&kept["key"], &moved["was"]), (&json!("HM-11"), &json!(["HM-11"])));
    // it lasts over more syncs, once each said its numbers are there, and a lock
    for d in [&laptop, &phone, &laptop, &phone] {
        send(d);
        sync(d);
        std::thread::sleep(Duration::from_millis(300));
    }
    let unsaid = |d: &Device| crate::with(d, "ann", |w| w.numbers_unsaid()).unwrap();
    assert_eq!((unsaid(&laptop), unsaid(&phone)), (vec![], vec![]));
    for d in [&laptop, &phone] {
        d.lock(Why::Asked);
        d.unlock(Some(PIN)).unwrap();
        assert_eq!((&issue(d, kept["id"].as_str().unwrap())["key"], &issue(d, moved["id"].as_str().unwrap())["key"]), (&kept["key"], &moved["key"]));
        let found = ask(d, json!({ "do": "search", "text": "HM-11" }));
        assert_eq!(found["rows"].as_array().unwrap().iter().map(|r| &r["id"]).collect::<Vec<_>>(), [&kept["id"], &moved["id"]]);
        d.lock(Why::Asked);
    }
    rt.shutdown_background();
}
