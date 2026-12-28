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
    push_to(d, src, repo, "refs/heads/main", saw)
}

fn push_to(d: &Device, src: &Path, repo: &str, to: &str, saw: Option<&str>) -> Result<(), String> {
    let commit = git(src, &["rev-parse", "HEAD"]);
    let (pack, _) = commonty_git::gitcli::Git::at(&src.join(".git")).pack(std::slice::from_ref(&commit), &[])?;
    let file = src.with_extension("pack");
    std::fs::write(&file, &pack).unwrap();
    let request = json!({ "do": "git.push", "repo": repo, "size": pack.len(), "listed": saw.map_or(json!({}), |s| json!({ to: s })), "updates": [{ "src": commit, "dst": to, "force": false }] });
    let reply = d.shared_git_agent("acme", serde_json::from_value(request).unwrap(), Some(&file), &mut |_| Ok(true))?;
    match reply {
        commonty_agent::server::Reply::Json(v) if v.to_string().contains(to) && !v.to_string().contains("error") => Ok(()),
        commonty_agent::server::Reply::Json(v) => Err(v.to_string()),
        _ => Err("another answer".into()),
    }
}

struct World {
    ann: Device,
    ravi: Device,
    mira: Device,
    acme: String,
    tmp: tempfile::TempDir,
    // the boxes and the users service, while the test runs
    _up: Box<dyn std::any::Any>,
}

impl World {
    fn ask(&self, d: &Device, v: Value) -> Result<Value, String> {
        d.git_in(Some(&self.acme), crate::git::action(v).unwrap())
    }
    // ann puts someone at a rung, or takes them out
    fn put(&self, who: &str, rung: Option<&str>) {
        let key = org(&self.ann, json!({ "do": "read", "id": self.acme }))["people"].as_array().unwrap().iter().find(|p| p["username"] == who).unwrap()["key"].clone();
        match rung {
            Some(rung) => org(&self.ann, json!({ "do": "grant", "id": self.acme, "who": { "person": key }, "rung": rung, "at": { "service": "git" }, "pin": PIN })),
            None => org(&self.ann, json!({ "do": "remove", "id": self.acme, "person": key, "pin": PIN })),
        };
    }
}

// what a computer would show
struct Screen(std::sync::mpsc::Sender<String>);
impl commonty_shared_notify::System for Screen {
    fn show(&mut self, n: &commonty_shared_notify::Shown) {
        let _ = self.0.send(format!("{} | {}", n.title, n.text));
    }
    fn take(&mut self, _: &[String]) {}
}

// ann founded acme; ravi may write in its Git and mira may read
fn world() -> World {
    crate::register();
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, svc) = serve(service).unwrap();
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
    // each app's own work as it syncs: a member's device says it can be given
    // the keys, one that has them gives them
    for d in [&ravi, &mira, &ann, &ravi, &mira] { d.shared_maintenance().unwrap(); }
    World { ann, ravi, mira, acme, tmp, _up: Box::new((rt, svc)) }
}

#[test]
fn an_organisations_repositories_are_made_listed_and_opened_beside_ones_own() {
    let w = world();
    let World { ann, ravi, mira, acme, tmp, .. } = &w;
    let ask = |d: &Device, v: Value| w.ask(d, v);
    let listed = |d: &Device| ask(d, json!({ "do": "repos" })).map(|l| l.as_array().unwrap().iter().map(|r| format!("{}/{}", r["owner"].as_str().unwrap(), r["name"].as_str().unwrap())).collect::<Vec<_>>());
    // the picked space is one's own all the while
    assert!(ann.settings().space.is_none());
    assert_eq!((listed(ravi), listed(mira)), (Ok(vec![]), Ok(vec![])));

    let made = ask(ann, json!({ "do": "create", "repo": "planner", "description": "What to sow" })).unwrap();
    assert_eq!((made["owner"].as_str(), made["name"].as_str(), made["public"].as_bool()), (Some("acme"), Some("planner"), Some(false)));
    assert!(ask(ann, json!({ "do": "create", "repo": "planner" })).is_err());
    let src = tmp.path().join("src");
    std::fs::create_dir(&src).unwrap();
    git(&src, &["init", "-q", "-b", "main"]);
    std::fs::write(src.join("beds.md"), "Peas along the fence.\n").unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "The first beds"]);
    push(ann, &src, "planner", None).unwrap();
    let first = git(&src, &["rev-parse", "HEAD"]);

    for d in [ravi, mira] {
        assert_eq!(listed(d), Ok(vec!["acme/planner".to_string()]));
        assert_eq!(ask(d, json!({ "do": "tree", "repo": "planner" })).unwrap()["entries"][0]["name"], "beds.md");
        // what a repository's page draws beside its files
        assert_eq!(ask(d, json!({ "do": "about", "repo": "planner" })).unwrap()["commits"], 1);
        for what in ["releases", "packages", "runs", "branches", "tags"] {
            assert!(ask(d, json!({ "do": what, "repo": "planner" })).is_ok(), "{what}");
        }
    }
    // one who may write makes one, and one who may read does not
    ask(ravi, json!({ "do": "create", "repo": "seeds" })).unwrap();
    assert!(ask(mira, json!({ "do": "create", "repo": "weeds" })).is_err());
    std::fs::write(src.join("beds.md"), "Peas, and beans.\n").unwrap();
    git(&src, &["commit", "-qam", "Beans"]);
    assert!(push(mira, &src, "planner", Some(&first)).is_err());
    assert_eq!(ask(ann, json!({ "do": "about", "repo": "planner" })).unwrap()["commits"], 1);

    // a name is one in any case: not made or taken twice, and opened by either
    for d in [&ann, &ravi] {
        assert!(ask(d, json!({ "do": "create", "repo": "Planner" })).unwrap_err().contains("already here"));
        assert!(ask(d, json!({ "do": "create", "repo": "SEEDS" })).unwrap_err().contains("already here"));
    }
    assert!(ask(ann, json!({ "do": "rename", "repo": "seeds", "to": "PLANNER" })).unwrap_err().contains("already here"));
    assert_eq!(ask(mira, json!({ "do": "tree", "repo": "Planner" })).unwrap()["entries"][0]["name"], "beds.md");
    // its own name in another case, and back
    for to in ["Planner", "planner"] {
        ask(ann, json!({ "do": "rename", "repo": "planner", "to": to })).unwrap();
        assert_eq!(listed(ravi).map(|mut l| { l.sort(); l }), Ok(vec![format!("acme/{to}"), "acme/seeds".to_string()]));
    }

    // renamed on one device: the other, which knows it by its old name, finds it
    ask(ravi, json!({ "do": "watch", "repo": "planner", "level": "custom-releases" })).unwrap();
    ask(ann, json!({ "do": "rename", "repo": "planner", "to": "garden" })).unwrap();
    // (what he hears of it goes along, though he did not rename it)
    assert_eq!(ask(ravi, json!({ "do": "watch", "repo": "garden" })).unwrap()["level"], "custom-releases");
    assert!(ask(ravi, json!({ "do": "tree", "repo": "planner" })).is_err());
    assert_eq!(ask(ravi, json!({ "do": "tree", "repo": "garden" })).unwrap()["entries"][0]["name"], "beds.md");
    // and ravi pushes to it by the new name
    push(ravi, &src, "garden", Some(&first)).unwrap();
    // (the look a page asks for behind what it draws)
    ask(ann, json!({ "do": "refresh", "repo": "garden" })).unwrap();
    assert_eq!(ask(ann, json!({ "do": "about", "repo": "garden" })).unwrap()["commits"], 2);
    assert_eq!(listed(ravi).map(|mut l| { l.sort(); l }), Ok(vec!["acme/garden".to_string(), "acme/seeds".to_string()]));

    // none of it is among one's own, and nobody taken out reads on
    assert_eq!(ravi.git_in(None, crate::git::action(json!({ "do": "repos" })).unwrap()).unwrap(), json!([]));
    let out = org(ann, json!({ "do": "read", "id": acme }))["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap()["key"].clone();
    org(ann, json!({ "do": "remove", "id": acme, "person": out, "pin": PIN }));
    assert!(ask(ravi, json!({ "do": "tree", "repo": "garden" })).is_err());
}

// Issues and pull requests of an organisation's repository, by three people
#[test]
fn an_organisations_repository_has_issues_and_pull_requests() {
    let w = world();
    let World { ann, ravi, mira, tmp, .. } = &w;
    let ask = |d: &Device, v: Value| w.ask(d, v);
    ask(ann, json!({ "do": "create", "repo": "garden" })).unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir(&src).unwrap();
    git(&src, &["init", "-q", "-b", "main"]);
    std::fs::write(src.join("beds.md"), "Peas along the fence.\n").unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "The first beds"]);
    push(ann, &src, "garden", None).unwrap();

    // opened by one who may write, answered by another, read by all
    let n = ask(ravi, json!({ "do": "newIssue", "owner": "acme", "repo": "garden", "title": "Slugs", "body": "On the peas" })).unwrap()["number"].as_u64().unwrap();
    assert_eq!(n, 1);
    ask(ann, json!({ "do": "comment", "owner": "acme", "repo": "garden", "number": 1, "text": "Beer traps" })).unwrap();
    for d in [ann, ravi, mira] {
        let t = ask(d, json!({ "do": "issue", "owner": "acme", "repo": "garden", "number": 1 })).unwrap();
        assert_eq!((t["author"].as_str(), t["comments"][0]["author"].as_str(), t["comments"][0]["text"].as_str()), (Some("ravi"), Some("ann"), Some("Beer traps")));
        assert_eq!(t["mine"], json!(std::ptr::eq(d, ravi)));
        assert_eq!((&t["canTalk"], &t["canDelete"]), (&json!(!std::ptr::eq(d, mira)), &json!(std::ptr::eq(d, ann))));
        let l = ask(d, json!({ "do": "issues", "owner": "acme", "repo": "garden" })).unwrap();
        assert_eq!((&l["open"], &l["canOpen"]), (&json!(1), &json!(!std::ptr::eq(d, mira))));
    }
    // one who may only read writes nothing
    for v in [
        json!({ "do": "newIssue", "repo": "garden", "title": "Mine" }),
        json!({ "do": "comment", "repo": "garden", "number": 1, "text": "Mine" }),
        json!({ "do": "setIssue", "repo": "garden", "number": 1, "field": "state", "value": "done" }),
        json!({ "do": "review", "repo": "garden", "number": 1, "verdict": "approve" }),
        json!({ "do": "merge", "repo": "garden", "number": 1, "method": "merge" }),
    ] {
        assert!(ask(mira, v.clone()).is_err(), "{v}");
    }

    // two write at the same time: each is taken
    std::thread::scope(|s| {
        for (d, text) in [(ann, "One"), (ravi, "Two")] {
            let acme = &w.acme;
            s.spawn(move || d.git_in(Some(acme), crate::git::action(json!({ "do": "comment", "repo": "garden", "number": 1, "text": text })).unwrap()).unwrap());
        }
    });
    let t = ask(mira, json!({ "do": "issue", "repo": "garden", "number": 1 })).unwrap();
    assert_eq!(t["comments"].as_array().unwrap().len(), 3);

    // a pull request, whose branch goes on, reviewed and merged by another
    let head = |b: &str| git(&src, &["rev-parse", b]);
    let push_branch = |text: &str, saw: Option<&str>| {
        std::fs::write(src.join("beds.md"), text).unwrap();
        git(&src, &["commit", "-qam", "Beans"]);
        push_to(ravi, &src, "garden", "refs/heads/beans", saw).unwrap();
        head("HEAD")
    };
    git(&src, &["checkout", "-qb", "beans"]);
    let one = push_branch("Peas, and beans.\n", None);
    let pull = ask(ravi, json!({ "do": "newPull", "repo": "garden", "title": "Beans", "base": "main", "head": "beans" })).unwrap()["number"].as_u64().unwrap();
    let d = ask(mira, json!({ "do": "pullDiff", "repo": "garden", "number": pull })).unwrap();
    assert_eq!((d["head"].as_str(), d["files"][0]["path"].as_str()), (Some(one.as_str()), Some("beds.md")));
    let two = push_branch("Peas, beans and leeks.\n", Some(&one));
    // a reader's look writes no revision, a writer's does
    let revisions = |d: &Device| ask(d, json!({ "do": "issue", "repo": "garden", "number": pull })).unwrap()["revisions"].as_array().unwrap().len();
    assert_eq!((revisions(mira), revisions(ann), revisions(mira)), (1, 2, 2));
    assert!(ask(ravi, json!({ "do": "review", "repo": "garden", "number": pull, "verdict": "approve" })).is_err());
    ask(ann, json!({ "do": "lineComment", "repo": "garden", "number": pull, "path": "beds.md", "line": 1, "text": "How many?" })).unwrap();
    ask(ann, json!({ "do": "review", "repo": "garden", "number": pull, "verdict": "approve", "text": "Good" })).unwrap();
    let t = ask(ann, json!({ "do": "issue", "repo": "garden", "number": pull })).unwrap();
    assert_eq!(t["merge"]["ready"], true, "{}", t["merge"]);
    let merged = ask(ann, json!({ "do": "merge", "repo": "garden", "number": pull, "method": "merge" })).unwrap()["merged"].as_str().unwrap().to_string();
    for d in [ann, ravi, mira] {
        let t = ask(d, json!({ "do": "issue", "repo": "garden", "number": pull })).unwrap();
        assert_eq!((t["state"].as_str(), t["reviews"][0]["author"].as_str()), (Some("merged"), Some("ann")), "{t}");
        let c = ask(d, json!({ "do": "commit", "repo": "garden", "id": merged })).unwrap();
        assert!(c.to_string().contains("ann"), "the merge is ann's: {c}");
        assert!(ask(d, json!({ "do": "commits", "repo": "garden" })).unwrap().to_string().contains(&two));
    }

    // the bell: threads one takes part in and mentions, until they ask for all
    let heard = |d: &Device| {
        let v = ask(d, json!({ "do": "notifications" })).unwrap();
        let of: Vec<String> = v["items"].as_array().unwrap().iter().map(|i| format!("{}/{} {} {} {}", i["owner"].as_str().unwrap(), i["repo"].as_str().unwrap(), i["by"].as_str().unwrap(), i["what"].as_str().unwrap(), i["why"].as_str().unwrap())).collect();
        (v["unread"].as_u64().unwrap(), of)
    };
    assert_eq!(heard(mira), (0, vec![]));
    // and said outside the app, once each, from the first look on
    let (tx, said) = std::sync::mpsc::channel();
    assert!(mira.notes.set(commonty_shared_notify::Board::new(move || Some(Box::new(Screen(tx))))).is_ok());
    mira.in_front.store(false, std::sync::atomic::Ordering::SeqCst);
    mira.locks_with_computer.store(true, std::sync::atomic::Ordering::SeqCst);
    let news = |wait: u64| {
        crate::tell::news(mira, true);
        said.recv_timeout(std::time::Duration::from_secs(wait)).ok()
    };
    assert_eq!(news(3), None, "the first look says something");
    ask(ravi, json!({ "do": "comment", "repo": "garden", "number": 1, "text": "What says @mira?" })).unwrap();
    assert_eq!(news(30), Some("ravi commented on #1 | acme/garden #1 Slugs: What says @mira?".to_string()));
    assert_eq!(news(3), None, "said twice");
    let (unread, of) = heard(mira);
    assert!(unread >= 1 && of.contains(&"acme/garden ravi commented mention".to_string()), "{of:?}");
    assert!(heard(ravi).1.contains(&"acme/garden ann merged yours".to_string()));
    assert!(heard(ravi).1.iter().all(|e| !e.contains(" ravi ")), "one's own");
    assert_eq!(ask(mira, json!({ "do": "watch", "repo": "garden" })).unwrap()["level"], "participating");
    ask(mira, json!({ "do": "watch", "repo": "garden", "level": "all" })).unwrap();
    assert!(heard(mira).1.contains(&"acme/garden ann merged watching".to_string()));
    assert_eq!(news(3), None, "a choice says what it brings");
    ask(mira, json!({ "do": "notificationsRead", "upto": commonty_git::repo::now() + 1 })).unwrap();
    assert_eq!(heard(mira).0, 0);
    // whoever pushed is told by name, to who asked for it; one's own never
    ask(mira, json!({ "do": "watch", "repo": "garden", "level": "custom-pushes" })).unwrap();
    let of = heard(mira).1;
    assert!(of.contains(&"acme/garden ravi pushed watching".to_string()) && !of.iter().any(|e| e.contains("merged")), "{of:?}");
    ask(ravi, json!({ "do": "watch", "repo": "garden", "level": "custom-pushes" })).unwrap();
    assert!(heard(ravi).1.iter().all(|e| !e.contains("ravi pushed")));
    // one thread, whatever the repository's level
    ask(mira, json!({ "do": "watch", "repo": "garden", "number": pull, "level": "follow" })).unwrap();
    assert!(heard(mira).1.contains(&"acme/garden ann merged following".to_string()));
    ask(mira, json!({ "do": "watch", "repo": "garden", "number": pull, "level": "usual" })).unwrap();
    ask(mira, json!({ "do": "watch", "repo": "garden", "level": "ignore" })).unwrap();
    assert_eq!(heard(mira), (0, vec![]));

    // stars: given by those who may write, seen by all, listed as one's own
    let star = |d: &Device, on: Option<bool>| ask(d, json!({ "do": "star", "repo": "garden", "on": on }));
    assert!(star(mira, Some(true)).is_err());
    assert_eq!(star(ravi, Some(true)).unwrap()["starred"], true);
    let s = star(mira, None).unwrap();
    assert_eq!((&s["stars"], &s["starred"], &s["may"]), (&json!(1), &json!(false), &json!(false)));
    let mine = |d: &Device| d.git_in(None, crate::git::action(json!({ "do": "stars" })).unwrap()).unwrap()["repos"].clone();
    assert_eq!(mine(ravi), json!([{ "owner": "acme", "name": "garden" }]));
    assert_eq!(star(ravi, Some(false)).unwrap()["stars"], 0);
    assert_eq!(mine(ravi), json!([]));

    // what someone wrote stays after they may no longer, or are taken out
    w.put("ravi", Some("read"));
    assert!(ask(ravi, json!({ "do": "comment", "repo": "garden", "number": 1, "text": "Late" })).is_err());
    w.put("ravi", None);
    assert!(ask(ravi, json!({ "do": "issues", "repo": "garden" })).is_err());
    let t = ask(mira, json!({ "do": "issue", "repo": "garden", "number": 1 })).unwrap();
    assert_eq!((t["author"].as_str(), t["comments"].as_array().unwrap().len()), (Some("ravi"), 4), "{t}");
}
