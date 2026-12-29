//! Organisations from end to end, headless: the users service's logic on
//! this machine over HTTP, and two members' app devices. One founds an
//! organisation and adds the other with Git only, asked again for it; the
//! other finds it in their list and spaces with Git alone and sees nothing
//! of anyone else; a removal, asked again too, takes them out.
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_keystore::FileStore;
use commonty_network::kept::{chain_record, Keeper, Rec, Signers};
use commonty_network::rules::Kind;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use zeroize::Zeroizing;

const PIN: &str = "654321";

fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(PIN.into()))
}

fn org(d: &Device, v: Value) -> Result<Value, String> {
    d.org(&serde_json::from_value::<Org>(v).unwrap())
}

struct World {
    tmp: tempfile::TempDir,
    url: String,
    admin: String,
    names_key: [u8; 32],
    users: Users,
    david: [u8; 32],
    laptop: SigningKey,
    _svc: Arc<std::sync::Mutex<Service>>,
}
const OWNER: [u8; 32] = [5; 32];

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let (admin, admin_public) = commonty_app_device::testing::ssh_key(tmp.path());
        let names = SigningKey::from_bytes(&[77; 32]);
        let names_key = Speaker::public(&names);
        let mut service = Service::new(OWNER, vec![admin_public.clone()]);
        service.set_names_key(names);
        let (addr, _svc) = serve(service).unwrap();
        let url = format!("http://{addr}");
        let users = Users::http(&url, OWNER, vec![admin_public.clone()]);
        let first = invite_key(&new_secret().unwrap());
        commonty_app_device::testing::first_invite(&users, &admin, Speaker::public(&first));
        users.hold(&first, "david").unwrap();
        let laptop = SigningKey::from_bytes(&[6; 32]);
        let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
        World { tmp, url, admin: admin_public, names_key, users, david, laptop, _svc }
    }

    fn signers(&self) -> Signers {
        let controller = SigningKey::from_bytes(&[88; 32]).verifying_key().to_bytes();
        Signers { owner: OWNER, admins: vec![self.admin.clone()], names: self.names_key, controller }
    }

    // the app on `name`'s device, started
    fn open(&self, name: &str) -> Device {
        self.open_over(name, Arc::new(Http::new(&self.url)))
    }

    fn open_over(&self, name: &str, transport: Arc<dyn Transport>) -> Device {
        let dir = self.tmp.path().join(name);
        let d = Device::with_parts(
            &dir,
            Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            Config {
                transport,
                owner: Some(OWNER),
                admins: vec![self.admin.clone()],
                boxes: vec![],
                mail_url: None,
                mail_keys: vec![],
                names_key: Some(self.names_key),
                users_url: None,
                storage_url: None,
                storage_key: None,
                transport_relays: Vec::new(),
                domain: "commonty.org".into(),
            },
            None,
            None,
        );
        d.privnet.keeper(&dir, Some(self.signers())).unwrap();
        d
    }

    fn member(&self, name: &str) -> Device {
        self.joined(name, self.open(name))
    }

    fn joined(&self, name: &str, d: Device) -> Device {
        let secret = new_secret().unwrap();
        self.users.invite(&self.david, &self.laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        d
    }
}

// the way to the users service, which takes this many more changes to records
struct Changes(Http, Arc<AtomicUsize>);
impl Transport for Changes {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if path == "/v1/access" && self.1.fetch_sub(1, SeqCst) == 0 {
            self.1.store(0, SeqCst);
            return Err("no network".into());
        }
        self.0.call(method, path, body)
    }
}

fn invited(d: &Device) -> Value {
    org(d, json!({ "do": "spaces" })).unwrap()["invited"].clone()
}

// the answer to the invitation into `id` as the person's page shows it now
fn answer(d: &Device, id: &str, yes: bool) -> Result<Value, String> {
    let all = invited(d);
    let i = all.as_array().unwrap().iter().find(|i| i["id"] == id).ok_or("no such invitation")?;
    org(d, json!({ "do": "answer", "id": id, "shown": i["shown"], "yes": yes }))
}

// An invitation changed after the page showed it: neither a yes nor a no
// counts for the new one, which is shown and answered by itself
#[test]
fn threat_an_answer_counts_only_for_the_invitation_that_was_shown() {
    let w = World::new();
    let (ann, ravi) = (w.member("ann"), w.member("ravi"));
    let id = org(&ann, json!({ "do": "found", "name": "acme", "kind": "work" })).unwrap()["id"].as_str().unwrap().to_string();
    let asks = |role: &str| org(&ann, json!({ "do": "add", "id": id, "username": "ravi", "role": role, "pin": PIN })).unwrap();
    asks("member");
    let old = invited(&ravi);
    asks("admin");
    for yes in [true, false] {
        let e = org(&ravi, json!({ "do": "answer", "id": id, "shown": old[0]["shown"], "yes": yes })).unwrap_err();
        assert!(e.contains("changed"), "{e}");
        let now = invited(&ravi);
        assert_eq!((&now[0]["role"], &now[0]["accepted"]), (&json!("admin"), &json!(false)));
    }
    answer(&ravi, &id, true).unwrap();
    let _ = ann.shared_maintenance(); // no box here: only the rest of it fails
    assert_eq!(org(&ravi, json!({ "do": "list" })).unwrap()[0]["role"], "admin");
}

// Two said yes, and the way is gone after the first of them: that one is in,
// and in what the box is handed, without waiting for the other
#[test]
fn who_came_in_before_it_stopped_is_handed_to_the_box() {
    let w = World::new();
    let left = Arc::new(AtomicUsize::new(100));
    let ann = w.joined("ann", w.open_over("ann", Arc::new(Changes(Http::new(&w.url), left.clone()))));
    let id = org(&ann, json!({ "do": "found", "name": "acme", "kind": "work" })).unwrap()["id"].as_str().unwrap().to_string();
    let two = ["ravi", "mia"].map(|name| {
        let d = w.member(name);
        org(&ann, json!({ "do": "add", "id": id, "username": name, "role": "member", "pin": PIN })).unwrap();
        d
    });
    for d in &two {
        answer(d, &id, true).unwrap();
    }
    let told = || ann.feed.offered().into_iter().filter(|r| matches!(Rec::decode(r), Some(Rec::Access { .. }))).collect::<Vec<_>>();
    let before = told();
    left.store(1, SeqCst);
    let _ = ann.shared_maintenance(); // no box here: only the rest of it fails
    assert_eq!(left.load(SeqCst), 0);
    assert!(told() != before, "in, and not handed over");
}

// Each change to who is in an organisation is in what the device hands the box
// followed, with no sync between; one made where no box was reached is still
// there after the app was closed, with nobody looking at the organisation
#[test]
fn a_change_is_handed_to_the_box_as_it_is_made() {
    let w = World::new();
    let (ann, ravi) = (w.member("ann"), w.member("ravi"));
    let device = commonty_transport::NodeKey(ravi.with_client(|c| Ok(c.device_key().public())).unwrap());
    let chains: Vec<Vec<u8>> = [&ann, &ravi].map(|d| d.with_client(|c| Ok(chain_record(c.account()))).unwrap()).to_vec();
    // what a box that heard all this from ann's device goes by
    let on = |ann: &Device| {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let k = Keeper::new(w.signers(), None);
        k.take(&ann.feed.offered(), t);
        k.take(&chains, t);
        k.networks(t).iter().any(|n| n.kind == Kind::Org && n.carries(&device))
    };
    let id = org(&ann, json!({ "do": "found", "name": "acme", "kind": "work" })).unwrap()["id"].as_str().unwrap().to_string();
    assert!(!on(&ann));
    org(&ann, json!({ "do": "add", "id": id, "username": "ravi", "role": "member", "pin": PIN })).unwrap();
    assert!(!on(&ann), "invited is not in");
    answer(&ravi, &id, true).unwrap();
    // taken in by the upkeep, with nobody looking
    let _ = ann.shared_maintenance(); // no box here: only the rest of it fails
    assert!(on(&ann));
    let v = org(&ann, json!({ "do": "read", "id": id })).unwrap();
    let key = v["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap()["key"].clone();
    org(&ann, json!({ "do": "remove", "id": id, "person": key, "pin": PIN })).unwrap();
    assert!(!on(&ann));
    // (that it is there at all, and says so)
    let told = |d: &Device| d.feed.offered().iter().filter(|r| matches!(Rec::decode(r), Some(Rec::Access { .. }))).count();
    assert_eq!(told(&ann), 1);
    let before = ann.feed.offered();
    drop(ann);
    let ann = w.open("ann");
    ann.unlock(Some(PIN)).unwrap();
    ann.offer_records();
    let access = |all: &[Vec<u8>]| all.iter().filter(|r| matches!(Rec::decode(r), Some(Rec::Access { .. }))).cloned().collect::<Vec<_>>();
    assert_eq!(access(&ann.feed.offered()), access(&before));
}

#[test]
fn an_organisation_founded_shared_with_git_only_and_left() {
    let w = World::new();
    let (ann, ravi) = (w.member("ann"), w.member("ravi"));

    let v = org(&ann, json!({ "do": "found", "name": "acme", "kind": "work" })).unwrap();
    let id = v["id"].as_str().unwrap().to_string();
    assert_eq!((v["title"].as_str(), v["role"].as_str()), (Some("acme"), Some("owner")));
    // a wrong PIN shares nothing
    let wrong = json!({ "do": "add", "id": id, "username": "ravi", "rung": "write", "at": { "service": "git" }, "pin": "000000" });
    assert!(org(&ann, wrong).is_err());
    assert!(org(&ravi, json!({ "do": "list" })).unwrap().as_array().unwrap().is_empty());
    // nobody unknown
    assert!(org(&ann, json!({ "do": "add", "id": id, "username": "nobody", "role": "guest", "pin": PIN })).is_err());
    let add = json!({ "do": "add", "id": id, "username": "ravi", "rung": "write", "at": { "service": "git" }, "pin": PIN });
    let v = org(&ann, add).unwrap();
    let people = v["people"].as_array().unwrap();
    assert_eq!(people.iter().map(|p| p["username"].as_str().unwrap()).collect::<Vec<_>>(), ["ann", "ravi"]);
    assert_eq!(people[1]["summary"], "Git · Write");

    // ravi: acme, Git alone, and nobody else in sight
    let l = org(&ravi, json!({ "do": "list" })).unwrap();
    assert_eq!(l[0]["title"], "acme");
    assert_eq!(l[0]["grantsOnly"], true);
    assert_eq!(l[0]["sections"], json!(["git"]));
    let s = org(&ravi, json!({ "do": "spaces" })).unwrap();
    assert_eq!(s["spaces"][0]["name"], "ravi");
    assert_eq!(s["spaces"][1]["sections"], json!(["git"]));
    let r = org(&ravi, json!({ "do": "read", "id": id })).unwrap();
    assert!(r["people"].as_array().unwrap().is_empty() && r["teams"].as_array().unwrap().is_empty());
    assert_eq!(r["mine"][0]["label"], "Git");
    // ravi raises nothing of his own
    assert!(org(&ravi, json!({ "do": "configure", "id": id, "storage": "shared", "leaving": "go" })).is_err());

    // to all of it he is invited, and is in it by his own yes alone
    let member = json!({ "do": "setRole", "id": id, "person": people[1]["key"], "role": "member", "pin": PIN });
    let v = org(&ann, member.clone()).unwrap();
    assert_eq!(v["invited"], json!([{ "key": people[1]["key"], "username": "ravi", "gives": "Member", "accepted": false }]));
    let _ = ann.shared_maintenance(); // no box here: only the rest of it fails
    let role = |d: &Device| org(d, json!({ "do": "list" })).unwrap()[0]["role"].clone();
    assert_eq!(role(&ravi), Value::Null, "in before his yes");
    let his = || invited(&ravi);
    let first = his();
    assert!(first[0]["shown"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(first, json!([{ "id": id, "title": "acme", "kind": "work", "role": "member", "gives": "Member", "by": "ann", "accepted": false, "shown": first[0]["shown"] }]));
    // no, and asked again; taken back, and his yes comes too late
    let answer = |yes: bool| answer(&ravi, &id, yes);
    answer(false).unwrap();
    assert_eq!((his(), &org(&ann, json!({ "do": "read", "id": id })).unwrap()["invited"]), (json!([]), &json!([])));
    org(&ann, member.clone()).unwrap();
    let v = org(&ann, json!({ "do": "withdraw", "id": id, "person": people[1]["key"] })).unwrap();
    assert_eq!(v["invited"], json!([]));
    let late = json!({ "do": "answer", "id": id, "shown": first[0]["shown"], "yes": true });
    assert!(org(&ravi, late).is_err());
    // yes: ann's device takes him in at its next pass, without her
    org(&ann, member).unwrap();
    answer(true).unwrap();
    assert_eq!((his()[0]["accepted"].clone(), role(&ravi)), (json!(true), Value::Null));
    let _ = ann.shared_maintenance(); // no box here: only the rest of it fails
    assert_eq!((role(&ravi), his()), (json!("member"), json!([])));

    // the last space is remembered on the device
    ravi.set_setting("space", &json!(id)).unwrap();
    assert_eq!(org(&ravi, json!({ "do": "spaces" })).unwrap()["current"], id);

    // removed, asked again: gone from his list, and his remembered space with it
    let ravi_key = people[1]["key"].as_str().unwrap().to_string();
    assert!(org(&ann, json!({ "do": "remove", "id": id, "person": ravi_key, "pin": "000000" })).is_err());
    org(&ann, json!({ "do": "remove", "id": id, "person": ravi_key, "pin": PIN })).unwrap();
    assert!(org(&ravi, json!({ "do": "list" })).unwrap().as_array().unwrap().is_empty());
    assert_eq!(org(&ravi, json!({ "do": "spaces" })).unwrap()["current"], Value::Null);
    // what was seen is kept on the device, twice
    assert!(commonty_storage::kept::twins(&w.tmp.path().join("ravi").join("access-seen.json")).iter().all(|f| f.exists()));
}
