//! Keys for git over HTTP from end to end: a signed-in device makes one, stock
//! git uses it, another of the account's devices replaces the repository it
//! names, and a lock closes the address.

use crate::git::{action, GitExt};
use crate::keys::{act, Action, Repos};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{box_gate, commonty, pin, place_id, runtime, serve_box, ssh_key, Kind, World};
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Output};
use std::sync::Arc;

fn git(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", "A")
        .env("GIT_AUTHOR_EMAIL", "a@example.invalid")
        .env("GIT_COMMITTER_NAME", "A")
        .env("GIT_COMMITTER_EMAIL", "a@example.invalid")
        .env("no_proxy", "127.0.0.1")
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) {
    let o = git(dir, args);
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

fn refused(dir: &Path, args: &[&str], saying: &str) {
    let o = git(dir, args);
    let said = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success() && said.contains(saying), "git {args:?}: {said}");
}

fn ask(device: &Device, j: Value) {
    let a = action(j.clone()).unwrap();
    device.git(a).unwrap_or_else(|e| panic!("{j}: {e}"));
}

// a new key for `repo` that may push, as the address its git uses
fn key_url(device: &Arc<Device>, repo: &str) -> String {
    let repos = Repos { names: vec![repo.into()], write: true, workflows: true, ..Default::default() };
    let view = act(device, 0, 0, Action::Key { name: "ci".into(), buckets: None, repos: Some(repos), ends: None }).unwrap();
    let made = &view["made"];
    let address = made["git"].as_str().unwrap().strip_prefix("http://").unwrap();
    let (id, secret) = (made["key"]["id"].as_str().unwrap(), made["key"]["secret"].as_str().unwrap());
    format!("http://{id}:{secret}@{address}{repo}.git")
}

// two devices of one account, signed in, with a box
fn signed_in() -> (World, Arc<Device>, Arc<Device>, impl Sized) {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let names = ed25519_dalek::SigningKey::from_bytes(&[50; 32]);
    let names_key = names.verifying_key().to_bytes();
    let mut service = Service::new(owner, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, served) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let mut w = World {
        url: url.clone(),
        owner,
        admins: vec![admin_public],
        boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")),
        tmp,
    };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let a = Arc::new(w.device_pinning("laptop", names_key));
    a.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    a.test_sign_up(pin()).unwrap();
    a.test_add_box(&w.tmp.path().join("box")).unwrap();
    w.boxes = a.test_boxes();
    let b = Arc::new(w.device_pinning("tablet", names_key));
    let code = b.sign_in(&SignIn::Join { name: "ann".into(), pin: pin() }).unwrap().joining.unwrap().code;
    a.manage(&Manage::Approve { code }).unwrap();
    assert!(b.sign_in(&SignIn::Poll { pin: pin() }).unwrap().done);

    (w, a, b, served)
}

#[test]
fn a_key_stays_with_its_repository_and_ends_at_a_lock() {
    let (w, a, b, _service) = signed_in();

    ask(&a, json!({ "do": "create", "repo": "garden" }));
    let old = key_url(&a, "garden");
    let work = w.tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    ok(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("README.md"), "# Garden\n").unwrap();
    ok(&work, &["add", "-A"]);
    ok(&work, &["commit", "-qm", "first"]);
    ok(&work, &["push", "-q", &old, "main"]);
    ok(&work, &["ls-remote", &old]);

    // the other device deletes it and makes another of the same name
    b.sync_now().expect("no sync under way").unwrap();
    ask(&b, json!({ "do": "delete", "repo": "garden" }));
    ask(&b, json!({ "do": "create", "repo": "garden" }));
    // with an id of its own, as its first key or issue gives it
    key_url(&b, "garden");
    // sent behind the change, as the app's loop does: a key waits for no sync
    b.sync_now().expect("no sync under way").unwrap();
    refused(&work, &["ls-remote", &old], "403");
    refused(&work, &["push", &old, "main"], "403");

    // a key made for the new one reaches it, until this device locks
    let new = key_url(&a, "garden");
    ok(&work, &["push", "-q", &new, "main"]);
    a.lock(Why::Asked);
    // the listener is closed as its runtime goes, which is not waited for
    let at: std::net::SocketAddr = new.split_once('@').unwrap().1.split('/').next().unwrap().parse().unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::net::TcpStream::connect(at).is_ok() {
        assert!(std::time::Instant::now() < until, "still listening after a lock");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    refused(&work, &["ls-remote", &new], "Failed to connect");
    assert!(act(&a, 0, 0, Action::List {}).is_err());
}

#[test]
fn a_key_ends_when_chosen_and_is_stopped_at_once() {
    let (w, a, _b, _service) = signed_in();
    ask(&a, json!({ "do": "create", "repo": "garden" }));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let key = |ends| Action::Key { name: "deploy".into(), buckets: None, repos: Some(Repos { names: vec!["garden".into()], ..Default::default() }), ends };
    // neither in the past nor past a year
    assert!(act(&a, 0, 0, key(Some(now - 1))).unwrap_err().contains("in the future"));
    assert!(act(&a, 0, 0, key(Some(now + 400 * 86400))).unwrap_err().contains("at most a year"));
    let view = act(&a, 0, 0, key(Some(now + 90 * 86400))).unwrap();
    let kept = &view["keys"][0];
    assert_eq!((kept["repos"]["reach"].as_u64(), view["keys"].as_array().unwrap().len()), (Some(1), 1));
    let lasts = kept["ends"].as_u64().unwrap() - now;
    assert!((90 * 86400 - 60..=90 * 86400).contains(&lasts), "{lasts}");

    let address = view["made"]["git"].as_str().unwrap().strip_prefix("http://").unwrap();
    let (id, secret) = (view["made"]["key"]["id"].as_str().unwrap(), view["made"]["key"]["secret"].as_str().unwrap());
    let url = format!("http://{id}:{secret}@{address}garden.git");
    let work = w.tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    ok(&work, &["init", "-q"]);
    ok(&work, &["ls-remote", &url]);
    // its use is on the list, and a stop counts from the next request
    let used = act(&a, 0, 0, Action::List {}).unwrap();
    assert!(used["keys"][0]["lastUsed"].as_u64().is_some(), "{used}");
    act(&a, 0, 0, Action::Stop { id: id.into() }).unwrap();
    refused(&work, &["ls-remote", &url], "Authentication failed");
}

// a key with these rights: its address, id and secret
fn key_of(device: &Arc<Device>, rights: Value) -> (String, String, String) {
    let mut repos = json!({ "names": ["garden"] });
    repos.as_object_mut().unwrap().extend(rights.as_object().unwrap().clone());
    let j = json!({ "do": "key", "name": "bot", "repos": repos });
    let view = act(device, 0, 0, serde_json::from_value(j).unwrap()).unwrap();
    let address = view["made"]["git"].as_str().unwrap();
    let address = address[..address.match_indices('/').nth(2).unwrap().0].to_string();
    (address, view["made"]["key"]["id"].as_str().unwrap().into(), view["made"]["key"]["secret"].as_str().unwrap().into())
}

#[test]
fn a_keys_rights_beyond_git_are_each_asked_for() {
    use commonty_agent::client::Client;
    use commonty_agent::proto::Request;
    let (w, a, _b, _service) = signed_in();
    ask(&a, json!({ "do": "create", "repo": "garden" }));
    let work = w.tmp.path().join("work");
    std::fs::create_dir_all(work.join(".commonty/workflows")).unwrap();
    ok(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("README.md"), "# Garden\n").unwrap();
    ok(&work, &["add", "-A"]);
    ok(&work, &["commit", "-qm", "first"]);

    let (address, id, secret) = key_of(&a, json!({ "write": true }));
    let url = |id: &str, secret: &str| format!("http://{id}:{secret}@{}/ann/garden.git", address.strip_prefix("http://").unwrap());
    ok(&work, &["push", "-q", &url(&id, &secret), "main"]);
    // a workflow runs with the secrets: `write` alone does not put one there
    std::fs::write(work.join(".commonty/workflows/ci.yml"), "on: push\njobs: {}\n").unwrap();
    ok(&work, &["add", "-A"]);
    ok(&work, &["commit", "-qm", "a workflow"]);
    refused(&work, &["push", &url(&id, &secret), "main"], "may not change workflow files");
    refused(&work, &["push", &url(&id, &secret), "main:side"], "may not change workflow files");
    let (_, flows, flows_secret) = key_of(&a, json!({ "write": true, "workflows": true }));
    ok(&work, &["push", "-q", &url(&flows, &flows_secret), "main"]);
    // with the workflows a branch already has, any writer goes on
    std::fs::write(work.join("README.md"), "# Garden, more\n").unwrap();
    ok(&work, &["commit", "-qam", "more"]);
    ok(&work, &["push", "-q", &url(&id, &secret), "main", "main:other"]);

    // the command, by a key
    let cli = |id: &str, secret: &str| Client::keyed(address.clone(), format!("{id}:{secret}"));
    let talk = |action: Value| Request::GitTalk { action };
    let issue = talk(json!({ "do": "newIssue", "repo": "garden", "title": "Weeds", "body": "" }));
    let said = cli(&id, &secret).call(&issue).unwrap_err();
    assert!(said.contains("may not: Comment"), "{said}");
    let (_, talks, talks_secret) = key_of(&a, json!({ "pulls": true }));
    cli(&talks, &talks_secret).call(&issue).unwrap();
    // listed through the key, and written: numbers are signed by this test's
    // names service, not the fleet's, so it is read back with that key
    cli(&talks, &talks_secret).call(&talk(json!({ "do": "issues", "repo": "garden" }))).unwrap();
    let mut checked = crate::local::local(&a, &a.dir.join("git"), "ann");
    checked.names_key = Some(ed25519_dalek::SigningKey::from_bytes(&[50; 32]).verifying_key().to_bytes());
    let listing = action(json!({ "do": "issues", "repo": "garden" })).unwrap();
    let listed = a.with_client_mut(|c| checked.run(c, listing)).unwrap();
    assert!(listed.to_string().contains("Weeds"), "{listed}");
    for never in [talk(json!({ "do": "merge", "repo": "garden", "number": 1, "method": "merge" })), Request::GitDelete { repo: "garden".into() }] {
        assert_eq!(cli(&talks, &talks_secret).call(&never).unwrap_err(), "a key cannot do this");
    }
    // a package's file follows its request
    let publish = Request::GitPackagePublish { repo: "garden".into(), kind: "npm".into(), file: "x.tgz".into(), size: 3, name: None, tag: None };
    let said = cli(&talks, &talks_secret).call_with(&publish, &mut &b"abc"[..]).unwrap_err();
    assert!(said.contains("may not: Publish and delete packages"), "{said}");
    let (_, packs, packs_secret) = key_of(&a, json!({ "packages": true }));
    let said = cli(&packs, &packs_secret).call_with(&publish, &mut &b"abc"[..]).unwrap_err();
    assert!(!said.contains("may not"), "read as a package, which these bytes are not: {said}");
    // and a wrong secret is told nothing
    assert!(cli(&talks, "x").call(&issue).unwrap_err().contains("id and secret"));
}

// the front page is answered with what is kept and counted behind it, through
// the device as the window asks
#[test]
fn a_front_pages_count_is_made_behind_it() {
    let (w, a, _b, _service) = signed_in();
    ask(&a, json!({ "do": "create", "repo": "garden" }));
    let url = key_url(&a, "garden");
    let work = w.tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    ok(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("beds.rs"), "fn water() {}\n").unwrap();
    ok(&work, &["add", "-A"]);
    ok(&work, &["commit", "-qm", "first"]);
    ok(&work, &["push", "-q", &url, "main"]);
    let about = || a.git(action(json!({ "do": "about", "repo": "garden" })).unwrap()).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let counted = loop {
        let said = about();
        if said["counting"] == false {
            break said;
        }
        assert!(std::time::Instant::now() < until, "never counted: {said}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!((&counted["commits"], &counted["languages"][0]["name"], &counted["cut"]), (&json!(1), &json!("rust"), &json!(false)));
    // and the account's: its repositories, from the same counts
    ask(&a, json!({ "do": "create", "repo": "empty" }));
    ask(&a, json!({ "do": "repos" }));
    let all = a.git(action(json!({ "do": "activity" })).unwrap()).unwrap();
    let garden = all["repos"].as_array().unwrap().iter().find(|r| r["name"] == "garden").unwrap();
    assert_eq!((&garden["days"], &garden["counting"], &all["elsewhere"]), (&counted["days"], &json!(false), &json!(0)), "{all}");
    assert_eq!(garden["days"][0][1], 1);
    // one pushed to since its copy was made is still on this device
    commonty_git::app::tell_moved("garden");
    let all = a.git(action(json!({ "do": "activity" })).unwrap()).unwrap();
    assert_eq!((&all["repos"][0]["days"], &all["elsewhere"]), (&counted["days"], &json!(0)), "{all}");
}

// One key for a bucket and a repository, as the form in Settings makes it: in
// the one list, used at both addresses, and the bucket taken out of it when
// the bucket goes
#[test]
fn one_key_reaches_a_bucket_and_a_repository_and_loses_only_what_goes() {
    use commonty_app_device::buckets;
    let (w, a, _b, _service) = signed_in();
    // a bucket is a shared space, which only a box that is served takes
    let rt = runtime();
    let key = ed25519_dalek::SigningKey::from_bytes(&[21; 32]);
    let place = key.verifying_key().to_bytes();
    let names_key = ed25519_dalek::SigningKey::from_bytes(&[50; 32]).verifying_key().to_bytes();
    let gate = box_gate(place, w.owner, names_key, &w.url);
    let at = serve_box(&rt, &w.tmp.path().join("served"), Kind::Plain, a.test_storage_root(), gate, key);
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    a.with_client_mut(|c| {
        c.know_box(place_id(&place), &at, "served").map_err(|e| e.to_string())?;
        a.net.connect(c);
        Ok(())
    }).unwrap();
    ask(&a, json!({ "do": "create", "repo": "garden" }));
    let bucket = |j: Value| buckets::act(&a, 0, serde_json::from_value(j).unwrap()).unwrap();
    bucket(json!({ "do": "make", "name": "docs" }));
    let keys = |j: Value| act(&a, 0, 0, serde_json::from_value(j).unwrap());
    let nothing = keys(json!({ "do": "key", "name": "none" })).unwrap_err();
    assert!(nothing.contains("choose what the key reaches"), "{nothing}");
    for other in [json!({ "buckets": { "names": ["cellar"], "may": "read" } }), json!({ "repos": { "names": ["cellar"] } })] {
        let mut j = json!({ "do": "key", "name": "none" });
        j.as_object_mut().unwrap().extend(other.as_object().unwrap().clone());
        assert!(keys(j).unwrap_err().contains("of yours"));
    }
    assert!(keys(json!({ "do": "list" })).unwrap()["keys"].as_array().unwrap().is_empty(), "a refused key is not made");

    let view = keys(json!({ "do": "key", "name": "both", "buckets": { "names": ["docs"], "may": "everything", "asks": true },
        "repos": { "names": ["garden"], "write": true, "force": true } })).unwrap();
    let (id, secret) = (view["made"]["key"]["id"].as_str().unwrap(), view["made"]["key"]["secret"].as_str().unwrap());
    let git_at = view["made"]["git"].as_str().unwrap().strip_prefix("http://").unwrap();
    let s3 = view["made"]["s3"].as_str().unwrap();
    std::net::TcpStream::connect(s3.strip_prefix("http://").unwrap()).unwrap();
    let k = &view["keys"][0];
    assert_eq!((&k["buckets"]["names"], &k["buckets"]["asks"]), (&json!(["docs"]), &json!(true)));
    assert_eq!((&k["repos"]["names"], &k["repos"]["asks"]), (&json!(["garden"]), &json!(false)));

    let work = w.tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let url = format!("http://{id}:{secret}@{git_at}garden.git");
    ok(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("README.md"), "# Garden\n").unwrap();
    ok(&work, &["add", "-A"]);
    ok(&work, &["commit", "-qm", "first"]);
    ok(&work, &["push", "-q", &url, "main"]);
    ok(&work, &["commit", "-q", "--amend", "-m", "again"]);
    ok(&work, &["push", "-q", "--force", &url, "main"]);

    bucket(json!({ "do": "forget", "name": "docs" }));
    bucket(json!({ "do": "make", "name": "docs" }));
    let k = keys(json!({ "do": "list" })).unwrap()["keys"][0].clone();
    assert!(k["buckets"].is_null(), "a new bucket under the name is not the old key's: {k}");
    assert_eq!(k["repos"]["names"], json!(["garden"]));
    ok(&work, &["ls-remote", &url]);

    // a new secret for the same, and the old one stops
    let made = keys(json!({ "do": "replace", "id": id })).unwrap()["made"].clone();
    assert!(made["s3"].is_null(), "it reaches no bucket now");
    refused(&work, &["ls-remote", &url], "Authentication failed");
    let url = format!("http://{}:{}@{git_at}garden.git", made["key"]["id"].as_str().unwrap(), made["key"]["secret"].as_str().unwrap());
    ok(&work, &["ls-remote", &url]);
    keys(json!({ "do": "stop", "id": made["key"]["id"] })).unwrap();
    refused(&work, &["ls-remote", &url], "Authentication failed");
    // not waited for: the box holds its open connections for a minute
    rt.shutdown_background();
}
