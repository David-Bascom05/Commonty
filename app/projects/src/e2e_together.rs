//! A team shared by two people, end to end and headless: a users service, two
//! boxes, and each person's own device and account
use crate::{carry_now, handle, register, together};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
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
use commonty_shared_notify::{Board, Shown, System};
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::Arc;

fn ask(d: &Device, a: Value) -> Value {
    handle(d, &a).unwrap_or_else(|e| panic!("{a}: {e}"))
}

fn id(v: Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

struct People {
    ann: Device,
    ravi: Device,
    family: String,
    rt: Option<tokio::runtime::Runtime>,
    _tmp: tempfile::TempDir,
}

// the boxes gone at once, not when their last connection has idled out
impl Drop for People {
    fn drop(&mut self) {
        self.rt.take().unwrap().shutdown_background();
    }
}

fn org(d: &Device, v: Value) -> Value {
    d.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap()
}

/// Ann's family, Ravi in it as `role` ("": not in it)
fn people(role: &str) -> People {
    register();
    let (rt, tmp) = (runtime(), tempfile::tempdir().unwrap());
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let signed_up = |name: &str| {
        let dir = tmp.path().join(name);
        let config = Config {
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
        };
        let d = Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), config, None, None);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        d
    };
    let (ann, ravi) = (signed_up("ann"), signed_up("ravi"));
    let boxes: Vec<BoxRec> = (1..=2u8)
        .map(|n| {
            let key = SigningKey::from_bytes(&[20 + n; 32]);
            let public = key.verifying_key().to_bytes();
            let gate = box_gate(public, owner_key, names_key, &url);
            // both keep their own storage there too, as on a fleet
            let disk = Arc::new(commonty_storage::boxes::DirStore::create(&tmp.path().join(format!("box{n}"))).unwrap());
            let roots = [ann.test_storage_root(), ravi.test_storage_root()];
            let server = Arc::new(commonty_storage_net::server::PieceServer::new(disk, key.clone(), &roots, &[], &[], 1 << 30).with_shared(Arc::new(gate)));
            let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            let at = listener.local_addr().unwrap();
            rt.spawn(commonty_storage_net::service::direct(listener, server, key));
            let path = commonty_storage_net::remote::spec(&public, &[commonty_storage_net::remote::Route::Direct(format!("http://{at}"))]);
            BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
        })
        .collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for d in [&ann, &ravi] {
        d.with_client_mut(|c| {
            for b in &boxes {
                c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?;
            }
            d.net.connect(c);
            c.sync().map(|_| ()).map_err(|e| e.to_string())
        })
        .unwrap();
    }
    let family = id(org(&ann, json!({ "do": "found", "name": "family", "kind": "family" })));
    if !role.is_empty() {
        org(&ann, json!({ "do": "add", "id": family, "username": "ravi", "role": role, "pin": PIN }));
        commonty_app_org::testing::agree(&ravi, family.as_str());
        org(&ann, json!({ "do": "read", "id": family }));
    }
    // as the app does by itself: from then on he can be given a namespace's keys
    ravi.shared_maintenance().unwrap();
    People { ann, ravi, family, rt: Some(rt), _tmp: tmp }
}

/// What a person is told outside the app
fn board(d: &Device) -> std::sync::mpsc::Receiver<Shown> {
    struct Screen(std::sync::mpsc::Sender<Shown>);
    impl System for Screen {
        fn show(&mut self, n: &Shown) {
            let _ = self.0.send(n.clone());
        }
        fn take(&mut self, _: &[String]) {}
    }
    let (tx, rx) = std::sync::mpsc::channel();
    // a computer whose own lock locks the app: a note has its words
    d.locks_with_computer.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(d.notes.set(Board::new(move || Some(Box::new(Screen(tx))))).is_ok());
    rx
}

/// One round behind the window, waited for
fn round(d: &Device) {
    let s = d.this_sitting().unwrap();
    // one begun by an action goes first, and ends
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while s.memory(|o: &mut crate::Open| o.carrying).unwrap() {
        assert!(std::time::Instant::now() < until, "the round behind the window does not end");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    carry_now(&s);
}

/// A picture put in a new comment on `issue`: its address
fn pictured(d: &Device, team: &str, issue: &str, of: &str) -> String {
    let url = ask(d, json!({ "do": "picture", "team": team, "base64": STANDARD.encode([b"\x89PNG\r\n\x1a\n", of.as_bytes()].concat()) }))["url"].as_str().unwrap().to_string();
    ask(d, json!({ "do": "comment", "id": issue, "text": format!("![it]({url})") }));
    url
}

fn seen(d: &Device, url: &str) -> Result<Vec<u8>, String> {
    let p = handle(d, &json!({ "do": "pictureShow", "name": url }))?;
    Ok(STANDARD.decode(p["base64"].as_str().unwrap()).unwrap()[8..].to_vec())
}

fn teams(d: &Device) -> Vec<Value> {
    ask(d, json!({ "do": "home" }))["teams"].as_array().unwrap().clone()
}

fn issue(d: &Device, id: &str) -> Value {
    ask(d, json!({ "do": "issue", "id": id }))["issue"].clone()
}

#[test]
fn two_people_change_one_issue_of_a_shared_team_and_both_changes_stay() {
    let p = people("member");
    let team = id(ask(&p.ann, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": p.family })));
    let door = id(ask(&p.ann, json!({ "do": "create", "team": team, "title": "Paint the door" })));
    round(&p.ann);
    assert_eq!(together::waiting(&p.ann), Ok(Default::default()));
    round(&p.ravi);
    assert_eq!(teams(&p.ravi).iter().map(|t| (t["id"].clone(), t["name"].clone())).collect::<Vec<_>>(), [(json!(team), json!("House"))]);
    assert_eq!(issue(&p.ravi, &door)["title"], "Paint the door");
    let meta = ask(&p.ravi, json!({ "do": "team", "team": team }));
    let mut names: Vec<_> = meta["people"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap().to_string()).collect();
    names.sort();
    assert_eq!(names, ["ann", "ravi"]);

    // both change it while neither hears of the other
    let set = |d: &Device, field: &str, value: Value| ask(d, json!({ "do": "set", "id": door, "field": field, "value": value }));
    set(&p.ann, "priority", json!(1));
    set(&p.ravi, "estimate", json!(3));
    set(&p.ravi, "assignee", meta["me"].clone());
    ask(&p.ravi, json!({ "do": "comment", "id": door, "text": "@ann two coats" }));
    for d in [&p.ann, &p.ravi, &p.ann] {
        round(d);
    }
    let (a, r) = (issue(&p.ann, &door), issue(&p.ravi, &door));
    for i in [&a, &r] {
        assert_eq!((&i["priority"], &i["estimate"], &i["assignee"]), (&json!(1), &json!(3), &meta["me"]));
    }
    assert_eq!(a["key"], r["key"]);
    // the mention reached her inbox, by name
    let inbox = ask(&p.ann, json!({ "do": "inbox" })).to_string();
    assert!(inbox.contains("mentioned") && inbox.contains("ravi"), "{inbox}");

    // a picture of either is the other's to see, and no text makes hers of
    // another team go anywhere
    let hers = pictured(&p.ann, &team, &door, "green");
    let own = id(ask(&p.ann, json!({ "do": "newTeam", "name": "Mine", "prefix": "MI" })));
    let note = id(ask(&p.ann, json!({ "do": "create", "team": own, "title": "Diary" })));
    let taken = pictured(&p.ann, &team, &door, "taken back");
    let last = ask(&p.ann, json!({ "do": "issue", "id": door }))["comments"].as_array().unwrap().iter().find(|c| c["text"].as_str().unwrap().contains(&taken)).unwrap()["id"].clone();
    ask(&p.ann, json!({ "do": "deleteComment", "id": last, "issue": door }));
    let private = pictured(&p.ann, &own, &note, "secret");
    round(&p.ann);
    round(&p.ravi);
    assert_eq!(seen(&p.ravi, &hers), Ok(b"green".to_vec()));
    assert!(seen(&p.ravi, &hers).is_ok(), "kept here once it was seen");
    let his = pictured(&p.ravi, &team, &door, "red");
    ask(&p.ravi, json!({ "do": "comment", "id": door, "text": format!("![give]({private})") }));
    for d in [&p.ravi, &p.ann, &p.ravi] {
        round(d);
    }
    assert_eq!(seen(&p.ann, &his), Ok(b"red".to_vec()));
    assert!(seen(&p.ravi, &private).is_err());

    // what both wrote opens again after a lock
    p.ravi.lock(Why::Asked);
    p.ravi.unlock(Some(PIN)).unwrap();
    assert_eq!(issue(&p.ravi, &door)["priority"], 1);
    // none of it is among the person's files
    assert!(p.ravi.personal_things().unwrap().is_empty());
}

#[test]
fn a_moved_issue_takes_the_pictures_of_its_texts_along_and_no_others() {
    let p = people("member");
    let new = |name: &str, prefix: &str, space: Value| id(ask(&p.ann, json!({ "do": "newTeam", "name": name, "prefix": prefix, "space": space })));
    let (house, garden, own) = (new("House", "HM", json!(p.family)), new("Garden", "GD", json!(p.family)), new("Mine", "MI", Value::Null));
    let door = id(ask(&p.ann, json!({ "do": "create", "team": house, "title": "Paint the door" })));
    let hers = pictured(&p.ann, &house, &door, "green");
    let note = id(ask(&p.ann, json!({ "do": "create", "team": own, "title": "Diary" })));
    let private = pictured(&p.ann, &own, &note, "secret");
    round(&p.ann);
    round(&p.ravi);
    let his = pictured(&p.ravi, &house, &door, "red");
    // he names one she shows nobody, in a comment and in the description
    ask(&p.ravi, json!({ "do": "comment", "id": door, "text": format!("![give]({private})") }));
    ask(&p.ravi, json!({ "do": "set", "id": door, "field": "description", "value": format!("![it]({his}) ![give]({private})") }));
    round(&p.ravi);
    round(&p.ann);
    let moved = id(ask(&p.ann, json!({ "do": "moveIssue", "id": door, "team": garden })));
    for d in [&p.ann, &p.ravi, &p.ann, &p.ravi] {
        round(d);
    }
    let v = ask(&p.ravi, json!({ "do": "issue", "id": door }));
    assert_eq!(v["issue"]["id"], json!(moved));
    let there = super::together::pictures_of(&p.ravi, &garden);
    assert!(there.contains(&hers) && there.contains(&his), "{there:?}");
    assert!(!there.contains(&private));
    assert_eq!((seen(&p.ravi, &hers), seen(&p.ann, &his)), (Ok(b"green".to_vec()), Ok(b"red".to_vec())));
    assert!(seen(&p.ravi, &private).is_err());
}

#[test]
fn a_member_sets_no_status_of_anothers_team_and_a_guest_sees_none_until_added() {
    let p = people("guest");
    let team = id(ask(&p.ann, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": p.family })));
    round(&p.ann);
    round(&p.ravi);
    let meta = ask(&p.ravi, json!({ "do": "team", "team": team }));
    assert_eq!(meta["rung"], "read");
    let _ = handle(&p.ravi, &json!({ "do": "create", "team": team, "title": "Not his to make" }));
    round(&p.ravi);
    round(&p.ann);
    assert_eq!(teams(&p.ann)[0]["open"], 0);
}

#[test]
fn a_guest_on_one_project_reads_and_answers_it_and_reaches_nothing_else() {
    let p = people("");
    let team = id(ask(&p.ann, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": p.family })));
    let project = |name: &str| id(ask(&p.ann, json!({ "do": "newProject", "team": team, "name": name })));
    let (gate, cellar) = (project("Gate"), project("Cellar"));
    let make = |of: &str, title: &str| id(ask(&p.ann, json!({ "do": "create", "team": team, "project": of, "title": title })));
    let (hinge, wine) = (make(&gate, "Oil the hinge"), make(&cellar, "Count the wine"));
    round(&p.ann);
    let before = ask(&p.ann, json!({ "do": "guests", "project": gate }));
    assert_eq!((&before["guests"], &before["at"], &before["can"]), (&json!([]), &json!(null), &json!(true)));
    let at = ask(&p.ann, json!({ "do": "guests", "project": gate, "make": true }))["at"].clone();
    // he has looked before, as after any sync
    round(&p.ravi);
    let (to_ann, to_ravi) = (board(&p.ann), board(&p.ravi));
    org(&p.ann, json!({ "do": "add", "id": p.family, "username": "ravi", "rung": "write", "at": at, "pin": PIN }));
    round(&p.ann);
    let guests = ask(&p.ann, json!({ "do": "guests", "project": gate }))["guests"].clone();
    assert_eq!(guests[0]["name"], "ravi", "{guests}");

    round(&p.ravi);
    let told = to_ravi.recv_timeout(std::time::Duration::from_secs(20)).expect("nobody told him of the project");
    assert_eq!(told.title, "ann shared Gate with you");
    assert!(p.ravi.notes.get().unwrap().press(&told.key));
    assert_eq!(p.ravi.notes.get().unwrap().take_pressed(), Some(json!({ "app": "projects", "place": { "place": { "kind": "project", "team": team, "project": gate } } })));
    assert_eq!(teams(&p.ravi).iter().map(|t| t["name"].clone()).collect::<Vec<_>>(), [json!("House")]);
    assert_eq!(issue(&p.ravi, &hinge)["title"], "Oil the hinge");
    // nothing of the rest is on his device, opened or not
    let there = p.ravi.shared_namespaces(&p.family, commonty_accounts_core::access::Service::Files).unwrap();
    assert_eq!(there.iter().map(together::given::project_of).collect::<Vec<_>>(), [Some(gate.clone())]);
    assert!(handle(&p.ravi, &json!({ "do": "issue", "id": wine })).is_err());

    // the picture of his project is his to see, the other project's is not
    let (oil, cask) = (pictured(&p.ann, &team, &hinge, "oil"), pictured(&p.ann, &team, &wine, "cask"));
    round(&p.ann);
    round(&p.ravi);
    assert_eq!(seen(&p.ravi, &oil), Ok(b"oil".to_vec()));
    assert!(seen(&p.ravi, &cask).is_err());
    let rust = pictured(&p.ravi, &team, &hinge, "rust");
    round(&p.ravi);
    round(&p.ann);
    assert_eq!(seen(&p.ann, &rust), Ok(b"rust".to_vec()));

    // he answers and makes an issue; she sees both, his issue in triage
    ask(&p.ravi, json!({ "do": "comment", "id": hinge, "text": "Which oil?" }));
    let squeak = id(ask(&p.ravi, json!({ "do": "create", "team": team, "title": "It squeaks" })));
    let _ = handle(&p.ravi, &json!({ "do": "set", "id": hinge, "field": "title", "value": "Hijacked" }));
    round(&p.ravi);
    round(&p.ann);
    assert!(ask(&p.ann, json!({ "do": "issue", "id": hinge })).to_string().contains("Which oil?"));
    assert_eq!(issue(&p.ann, &hinge)["title"], "Oil the hinge");
    assert_eq!((&issue(&p.ann, &squeak)["title"], &issue(&p.ann, &squeak)["project"]), (&json!("It squeaks"), &json!(gate)));
    assert_eq!(teams(&p.ann)[0]["triage"], 1);
    ask(&p.ann, json!({ "do": "triage", "id": squeak, "action": "accept" }));
    ask(&p.ann, json!({ "do": "comment", "id": hinge, "text": "Olive" }));
    round(&p.ann);
    round(&p.ravi);
    assert!(ask(&p.ravi, json!({ "do": "issue", "id": hinge })).to_string().contains("Olive"));
    assert_eq!(issue(&p.ravi, &squeak)["key"], issue(&p.ann, &squeak)["key"]);

    // once, and never to who gave it, who hears of his
    // first answer; the next waits to be told with what else comes
    let told: Vec<_> = to_ann.try_iter().map(|n| (n.title, n.text)).collect();
    assert_eq!(told, [("ravi commented on HM-1".to_string(), "Picture".to_string())]);
    assert!(!to_ravi.try_iter().any(|n| n.title.contains("shared")));

    // taken out again: what comes after does not reach him
    let key = guests[0]["key"].clone();
    org(&p.ann, json!({ "do": "ungrant", "id": p.family, "who": { "person": key }, "at": at, "pin": PIN }));
    ask(&p.ann, json!({ "do": "set", "id": hinge, "field": "title", "value": "Oil it again" }));
    round(&p.ann);
    round(&p.ravi);
    assert_ne!(handle(&p.ravi, &json!({ "do": "issue", "id": hinge })).map(|i| i["issue"]["title"].clone()).ok(), Some(json!("Oil it again")));
    assert_eq!(ask(&p.ann, json!({ "do": "guests", "project": gate }))["guests"], json!([]));
}

#[test]
fn a_team_of_ones_own_goes_to_the_family_and_both_go_on_in_it() {
    let p = people("member");
    let own = id(ask(&p.ann, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    let old = id(ask(&p.ann, json!({ "do": "create", "team": own, "title": "Paint the door", "assignee": "ann" })));
    ask(&p.ann, json!({ "do": "comment", "id": old, "text": "Two coats" }));
    let before = pictured(&p.ann, &own, &old, "before");
    // each has looked before, as after any sync
    round(&p.ann);
    round(&p.ravi);
    let (to_ann, to_ravi) = (board(&p.ann), board(&p.ravi));
    let team = id(ask(&p.ann, json!({ "do": "moveTeam", "team": own, "space": p.family })));
    round(&p.ann);
    round(&p.ravi);
    let told = to_ravi.recv_timeout(std::time::Duration::from_secs(20)).expect("nobody told him of the team");
    assert_eq!((told.title.as_str(), told.quiet().title.as_str()), ("ann shared House with you", "Projects"));
    assert!(p.ravi.notes.get().unwrap().press(&told.key));
    assert_eq!(p.ravi.notes.get().unwrap().take_pressed(), Some(json!({ "app": "projects", "place": { "place": { "kind": "list", "team": team, "scope": "" } } })));
    let door = ask(&p.ravi, json!({ "do": "list", "team": team }))["rows"].as_object().unwrap().keys().next().unwrap().clone();
    let there = issue(&p.ravi, &door);
    assert_eq!((&there["title"], &there["key"]), (&json!("Paint the door"), &json!("HM-1")));
    assert!(ask(&p.ravi, json!({ "do": "issue", "id": door })).to_string().contains("Two coats"));
    assert_eq!(seen(&p.ravi, &before), Ok(b"before".to_vec()));
    ask(&p.ravi, json!({ "do": "set", "id": door, "field": "priority", "value": 1 }));
    round(&p.ravi);
    round(&p.ann);
    assert_eq!(issue(&p.ann, &door)["priority"], 1);
    // once, and never to who shared it
    round(&p.ravi);
    assert_eq!((to_ravi.try_recv().ok(), to_ann.try_recv().ok()), (None, None));
    // read again after a lock: one team, not two, and nothing written twice
    p.ann.lock(Why::Asked);
    p.ann.unlock(Some(PIN)).unwrap();
    assert_eq!(teams(&p.ann).iter().map(|t| t["id"].clone()).collect::<Vec<_>>(), [json!(team)]);
    assert_eq!(issue(&p.ann, &door)["priority"], 1);
}

/// What `d`'s inbox says, newest first
fn inbox(d: &Device) -> Vec<String> {
    let all = ask(d, json!({ "do": "inbox" }));
    all["notes"].as_array().unwrap().iter().map(|n| format!("{} {}", n["what"].as_str().unwrap(), n["title"].as_str().unwrap())).collect()
}

#[test]
fn an_issue_given_with_the_team_is_in_the_inbox() {
    let p = people("member");
    round(&p.ravi);
    let team = id(ask(&p.ann, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": p.family })));
    round(&p.ann);
    let ravi = ask(&p.ann, json!({ "do": "team", "team": team }))["people"].as_array().unwrap().iter().find(|x| x["name"] == "ravi").unwrap()["account"].clone();
    ask(&p.ann, json!({ "do": "create", "team": team, "title": "Paint the door", "assignee": ravi }));
    round(&p.ann);
    round(&p.ravi);
    assert_eq!(inbox(&p.ravi), ["assigned Paint the door"]);
}

#[test]
fn the_inbox_and_a_notice_say_what_came_since_the_last_sitting() {
    let p = people("member");
    let team = id(ask(&p.ann, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": p.family })));
    round(&p.ann);
    round(&p.ravi);
    assert_eq!(inbox(&p.ravi), [""; 0]);
    let ravi = ask(&p.ann, json!({ "do": "team", "team": team }))["people"].as_array().unwrap().iter().find(|x| x["name"] == "ravi").unwrap()["account"].clone();
    let to_ravi = board(&p.ravi);
    p.ravi.lock(Why::Asked);
    ask(&p.ann, json!({ "do": "create", "team": team, "title": "Paint the door", "assignee": ravi }));
    round(&p.ann);
    // unlocked, and in another app while it comes
    p.ravi.unlock(Some(PIN)).unwrap();
    round(&p.ravi);
    let told = to_ravi.recv_timeout(std::time::Duration::from_secs(20)).expect("nobody told him of it");
    assert_eq!((told.title.as_str(), told.text.as_str()), ("ann assigned you HM-1", "Paint the door"));
    assert_eq!(inbox(&p.ravi), ["assigned Paint the door"]);
}

// a round behind the window begins with the first and ends after the second
#[test]
fn teams_made_one_after_the_other_all_reach_the_others() {
    let p = people("member");
    let names = ["House", "Garden", "Boat", "Shed"];
    for (name, prefix) in names.iter().zip(["HM", "GD", "BT", "SH"]) {
        ask(&p.ann, json!({ "do": "newTeam", "name": name, "prefix": prefix, "space": p.family }));
    }
    for d in [&p.ann, &p.ravi, &p.ann, &p.ravi] {
        round(d);
    }
    let there: Vec<Value> = teams(&p.ravi).iter().map(|t| t["name"].clone()).collect();
    assert!(names.iter().all(|n| there.contains(&json!(n))), "{there:?}");
}

#[test]
fn a_team_made_between_a_rounds_two_readings_is_not_lost() {
    let p = people("member");
    let new = |name: &str, prefix: &str| ask(&p.ann, json!({ "do": "newTeam", "name": name, "prefix": prefix, "space": p.family }));
    new("House", "HM");
    round(&p.ann);
    // a round reads the person's own files; Boat is made before it reads the
    // list of teams (no other round begins meanwhile)
    let s = p.ann.this_sitting().unwrap();
    s.memory(|o: &mut crate::Open| o.carrying = true).unwrap();
    let mine = crate::together::mine(&p.ann).unwrap();
    new("Boat", "BT");
    crate::together::carry_with(&s, &mine).unwrap();
    s.memory(|o: &mut crate::Open| (o.carrying, o.again) = (false, false)).unwrap();
    for d in [&p.ann, &p.ravi] {
        round(d);
    }
    for d in [&p.ann, &p.ravi] {
        let mut there: Vec<String> = teams(d).iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        there.sort();
        assert_eq!(there, ["Boat", "House"]);
    }
}

// as a round that ended after the team was made once left it: made, kept in the
// person's storage, and gone from the device's list before it was carried
fn dropped(d: &Device, name: &str, prefix: &str, space: &str) -> String {
    round(d);
    let s = d.this_sitting().unwrap();
    let list = d.saves(crate::APP);
    let before = list.read_here(".commonty/projects/shared").unwrap().unwrap_or_else(|| b"{}".to_vec());
    s.memory(|o: &mut crate::Open| o.carrying = true).unwrap();
    let team = id(ask(d, json!({ "do": "newTeam", "name": name, "prefix": prefix, "space": space })));
    ask(d, json!({ "do": "create", "team": team, "title": format!("{name}'s first") }));
    list.keep_here(".commonty/projects/shared", &before).unwrap();
    s.memory(|o: &mut crate::Open| (o.carrying, o.again) = (false, false)).unwrap();
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    round(d);
    team
}

#[test]
fn a_team_that_fell_out_of_the_list_comes_back_when_its_maker_asks() {
    let p = people("member");
    let names = |d: &Device| teams(d).iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let aside = |d: &Device| ask(d, json!({ "do": "aside" }))["teams"].clone();
    ask(&p.ann, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": p.family }));
    assert_eq!(aside(&p.ann), json!([]));
    let boat = dropped(&p.ann, "Boat", "BT", &p.family);
    round(&p.ravi);
    assert_eq!((names(&p.ann), names(&p.ravi)), (vec!["House".to_string()], vec!["House".to_string()]));
    // offered to whoever made it, and to nobody else; nothing goes by itself
    assert_eq!(aside(&p.ann), json!([{ "id": boat, "name": "Boat", "space": p.family }]));
    assert_eq!(aside(&p.ravi), json!([]));
    assert!(handle(&p.ravi, &json!({ "do": "putBack", "team": boat })).is_err());
    ask(&p.ann, json!({ "do": "putBack", "team": boat }));
    assert_eq!((names(&p.ann).len(), aside(&p.ann)), (2, json!([])));
    for d in [&p.ann, &p.ravi] {
        round(d);
    }
    assert!(names(&p.ravi).contains(&"Boat".to_string()));
    let all = ask(&p.ravi, json!({ "do": "list", "team": boat, "scope": "" }));
    assert_eq!(all["rows"].as_object().unwrap().values().map(|r| r["title"].clone()).collect::<Vec<_>>(), ["Boat's first"]);
    // still there after a lock
    p.ann.lock(Why::Asked);
    p.ann.unlock(Some(PIN)).unwrap();
    assert_eq!(names(&p.ann).len(), 2);
}

#[test]
fn a_team_of_a_family_the_person_left_does_not_come_back() {
    let p = people("member");
    // (the family's first team brings him its keys)
    ask(&p.ann, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": p.family }));
    round(&p.ann);
    round(&p.ravi);
    let shed = id(ask(&p.ravi, json!({ "do": "newTeam", "name": "Shed", "prefix": "SH", "space": p.family })));
    round(&p.ravi);
    round(&p.ann);
    assert!(teams(&p.ann).iter().any(|t| t["name"] == "Shed"));
    let boat = dropped(&p.ravi, "Boat", "BT", &p.family);
    assert_eq!(ask(&p.ravi, json!({ "do": "aside" }))["teams"].as_array().unwrap().len(), 1);
    org(&p.ann, json!({ "do": "remove", "id": p.family, "person": hex::encode(p.ravi.account_key().unwrap()), "pin": PIN }));
    round(&p.ravi);
    p.ravi.lock(Why::Asked);
    p.ravi.unlock(Some(PIN)).unwrap();
    assert_eq!(ask(&p.ravi, json!({ "do": "aside" }))["teams"], json!([]));
    for team in [shed, boat] {
        assert!(handle(&p.ravi, &json!({ "do": "putBack", "team": team })).is_err());
    }
}
