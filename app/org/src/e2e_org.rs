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
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_keystore::FileStore;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use zeroize::Zeroizing;

const PIN: &str = "654321";

fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(PIN.into()))
}

// `commonty account first-invite`: the admin key signs an invite for the fleet's key
fn first_invite(u: &Users, admin: &Path, invitee: Key) {
    let st = u.state().unwrap();
    let act = Act::Names(Entry { signer: u.owner(), seq: Users::next_names_seq(&st, &u.owner()), action: Action::Invite(invitee), at: 0 });
    let mut sign = Command::new("ssh-keygen")
        .args(["-Y", "sign", "-q", "-n", SSH_NAMESPACE, "-f"])
        .arg(admin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    sign.stdin.take().unwrap().write_all(&u.admin_bytes(&act)).unwrap();
    let out = sign.wait_with_output().unwrap();
    assert!(out.status.success());
    u.submit(vec![u.admin_signed(&act, String::from_utf8(out.stdout).unwrap())], json!({})).unwrap();
}

fn org(d: &Device, v: Value) -> Result<Value, String> {
    d.org(&serde_json::from_value::<Org>(v).unwrap())
}

#[test]
fn an_organisation_founded_shared_with_git_only_and_left() {
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = commonty_app_device::testing::ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let u = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&u, &admin, Speaker::public(&first));
    u.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = u.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let device = |name: &str| {
        let dir = tmp.path().join(name);
        let d = Device::with_parts(
            &dir,
            Box::new(FileStore::new(dir.join("keys"))),
            Config {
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
            },
            None,
            None,
        );
        let secret = new_secret().unwrap();
        u.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        d
    };
    let ann = device("ann");
    let ravi = device("ravi");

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

    // the last space is remembered on the device
    ravi.set_setting("space", &json!(id)).unwrap();
    assert_eq!(org(&ravi, json!({ "do": "spaces" })).unwrap()["current"], id);

    // removed, asked again: gone from his list, and his remembered space with it
    let ravi_key = people[1]["key"].as_str().unwrap().to_string();
    assert!(org(&ann, json!({ "do": "remove", "id": id, "person": ravi_key, "pin": "000000" })).is_err());
    org(&ann, json!({ "do": "remove", "id": id, "person": ravi_key, "pin": PIN })).unwrap();
    assert!(org(&ravi, json!({ "do": "list" })).unwrap().as_array().unwrap().is_empty());
    assert_eq!(org(&ravi, json!({ "do": "spaces" })).unwrap()["current"], Value::Null);
    // what was seen is kept on the device
    assert!(tmp.path().join("ravi").join("access-seen.json").exists());
}
