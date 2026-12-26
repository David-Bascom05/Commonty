//! Repositories of an organisation, on three people's devices: a users
//! service, two boxes, one who founded it, one who may write and one who may
//! read
use crate::prelude::*;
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
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

fn org(d: &Device, v: Value) -> Value {
    d.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = std::process::Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=Ann", "-c", "user.email=ann@example.org"]).args(args).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap().trim().into()
}

// what `git push` to commonty://acme/<repo> asks the app
fn push(d: &Device, src: &Path, repo: &str, saw: Option<&str>) -> Result<(), String> {
    let commit = git(src, &["rev-parse", "HEAD"]);
    let (pack, _) = commonty_git::gitcli::Git::at(&src.join(".git")).pack(std::slice::from_ref(&commit), &[])?;
    let file = src.with_extension("pack");
    std::fs::write(&file, &pack).unwrap();
    let request = json!({ "do": "git.push", "repo": repo, "size": pack.len(), "listed": saw.map_or(json!({}), |s| json!({ "refs/heads/main": s })), "updates": [{ "src": commit, "dst": "refs/heads/main", "force": false }] });
    let reply = d.shared_git_agent("acme", serde_json::from_value(request).unwrap(), Some(&file), &mut |_| Ok(true))?;
    match reply {
        commonty_agent::server::Reply::Json(v) if v.to_string().contains("refs/heads/main") && !v.to_string().contains("error") => Ok(()),
        commonty_agent::server::Reply::Json(v) => Err(v.to_string()),
        _ => Err("another answer".into()),
    }
}

#[test]
fn an_organisations_repositories_are_made_listed_and_opened_beside_ones_own() {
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
    let signed_up = |name: &str| {
        let dir = tmp.path().join(name);
        let d = Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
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
        }, None, None);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        let owner = d.with_client(|c| Ok(c.owner())).unwrap();
        commonty_git::order::set(&owner, Some(Arc::new(crate::gitworld::MemoryOrder::default())));
        d
    };
    let (ann, ravi, mira) = (signed_up("ann"), signed_up("ravi"), signed_up("mira"));
    let boxes: Vec<BoxRec> = (1..=2u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box_of(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, &[&ann, &ravi, &mira].map(|d| d.test_storage_root()), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for d in [&ann, &ravi, &mira] {
        d.with_client_mut(|c| {
            for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }
    let acme = org(&ann, json!({ "do": "found", "name": "acme", "kind": "work" }))["id"].as_str().unwrap().to_string();
    for (who, rung) in [("ravi", "write"), ("mira", "read")] {
        org(&ann, json!({ "do": "add", "id": acme, "username": who, "rung": rung, "at": { "service": "git" }, "pin": PIN }));
    }
    let ask = |d: &Device, v: Value| d.git_in(Some(&acme), crate::git::action(v).unwrap());
    let listed = |d: &Device| ask(d, json!({ "do": "repos" })).map(|l| l.as_array().unwrap().iter().map(|r| format!("{}/{}", r["owner"].as_str().unwrap(), r["name"].as_str().unwrap())).collect::<Vec<_>>());
    // the picked space is one's own all the while
    assert!(ann.settings().space.is_none());
    // each app's own work as it syncs: a member's device says it can be given
    // the keys, one that has them gives them
    for d in [&ravi, &mira, &ann, &ravi, &mira] { d.shared_maintenance().unwrap(); }
    assert_eq!((listed(&ravi), listed(&mira)), (Ok(vec![]), Ok(vec![])));

    let made = ask(&ann, json!({ "do": "create", "repo": "planner", "description": "What to sow" })).unwrap();
    assert_eq!((made["owner"].as_str(), made["name"].as_str(), made["public"].as_bool()), (Some("acme"), Some("planner"), Some(false)));
    assert!(ask(&ann, json!({ "do": "create", "repo": "planner" })).is_err());
    let src = tmp.path().join("src");
    std::fs::create_dir(&src).unwrap();
    git(&src, &["init", "-q", "-b", "main"]);
    std::fs::write(src.join("beds.md"), "Peas along the fence.\n").unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "The first beds"]);
    push(&ann, &src, "planner", None).unwrap();
    let first = git(&src, &["rev-parse", "HEAD"]);

    for d in [&ravi, &mira] {
        assert_eq!(listed(d), Ok(vec!["acme/planner".to_string()]));
        assert_eq!(ask(d, json!({ "do": "tree", "repo": "planner" })).unwrap()["entries"][0]["name"], "beds.md");
        // what a repository's page draws beside its files
        assert_eq!(ask(d, json!({ "do": "about", "repo": "planner" })).unwrap()["commits"], 1);
        for what in ["releases", "packages", "runs", "branches", "tags"] {
            assert!(ask(d, json!({ "do": what, "repo": "planner" })).is_ok(), "{what}");
        }
    }
    // one who may write makes one, and one who may read does not
    ask(&ravi, json!({ "do": "create", "repo": "seeds" })).unwrap();
    assert!(ask(&mira, json!({ "do": "create", "repo": "weeds" })).is_err());
    std::fs::write(src.join("beds.md"), "Peas, and beans.\n").unwrap();
    git(&src, &["commit", "-qam", "Beans"]);
    assert!(push(&mira, &src, "planner", Some(&first)).is_err());
    assert_eq!(ask(&ann, json!({ "do": "about", "repo": "planner" })).unwrap()["commits"], 1);

    // a name is one in any case: not made or taken twice, and opened by either
    for d in [&ann, &ravi] {
        assert!(ask(d, json!({ "do": "create", "repo": "Planner" })).unwrap_err().contains("already here"));
        assert!(ask(d, json!({ "do": "create", "repo": "SEEDS" })).unwrap_err().contains("already here"));
    }
    assert!(ask(&ann, json!({ "do": "rename", "repo": "seeds", "to": "PLANNER" })).unwrap_err().contains("already here"));
    assert_eq!(ask(&mira, json!({ "do": "tree", "repo": "Planner" })).unwrap()["entries"][0]["name"], "beds.md");
    // its own name in another case, and back
    for to in ["Planner", "planner"] {
        ask(&ann, json!({ "do": "rename", "repo": "planner", "to": to })).unwrap();
        assert_eq!(listed(&ravi).map(|mut l| { l.sort(); l }), Ok(vec![format!("acme/{to}"), "acme/seeds".to_string()]));
    }

    // renamed on one device: the other, which knows it by its old name, finds it
    ask(&ann, json!({ "do": "rename", "repo": "planner", "to": "garden" })).unwrap();
    assert!(ask(&ravi, json!({ "do": "tree", "repo": "planner" })).is_err());
    assert_eq!(ask(&ravi, json!({ "do": "tree", "repo": "garden" })).unwrap()["entries"][0]["name"], "beds.md");
    // and ravi pushes to it by the new name
    push(&ravi, &src, "garden", Some(&first)).unwrap();
    // (the look a page asks for behind what it draws)
    ask(&ann, json!({ "do": "refresh", "repo": "garden" })).unwrap();
    assert_eq!(ask(&ann, json!({ "do": "about", "repo": "garden" })).unwrap()["commits"], 2);
    assert_eq!(listed(&ravi).map(|mut l| { l.sort(); l }), Ok(vec!["acme/garden".to_string(), "acme/seeds".to_string()]));

    // none of it is among one's own, and nobody taken out reads on
    assert_eq!(ravi.git_in(None, crate::git::action(json!({ "do": "repos" })).unwrap()).unwrap(), json!([]));
    let out = org(&ann, json!({ "do": "read", "id": acme }))["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap()["key"].clone();
    org(&ann, json!({ "do": "remove", "id": acme, "person": out, "pin": PIN }));
    assert!(ask(&ravi, json!({ "do": "tree", "repo": "garden" })).is_err());
}
