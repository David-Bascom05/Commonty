//! Keys for git over HTTP from end to end: a signed-in device makes one, stock
//! git uses it, another of the account's devices replaces the repository it
//! names, and a lock closes the address.

use crate::git::{action, GitExt};
use crate::keys::{act, Action};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{commonty, pin, ssh_key, World};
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
    let key = Action::Key { name: "ci".into(), repos: vec![repo.into()], write: true, force: false, delete: false, ends: None };
    let view = act(device, 0, key).unwrap();
    let address = view["address"].as_str().unwrap().strip_prefix("http://").unwrap();
    let (id, secret) = (view["made"]["id"].as_str().unwrap(), view["made"]["secret"].as_str().unwrap());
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
    ask(&b, json!({ "do": "refresh" }));
    ask(&b, json!({ "do": "delete", "repo": "garden" }));
    ask(&b, json!({ "do": "create", "repo": "garden" }));
    // with an id of its own, as its first key or issue gives it
    key_url(&b, "garden");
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
    assert!(act(&a, 0, Action::List {}).is_err());
}

#[test]
fn a_key_ends_when_chosen_and_is_stopped_at_once() {
    let (w, a, _b, _service) = signed_in();
    ask(&a, json!({ "do": "create", "repo": "garden" }));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let key = |ends| Action::Key { name: "deploy".into(), repos: vec!["garden".into()], write: false, force: false, delete: false, ends };
    // neither in the past nor past a year
    assert!(act(&a, 0, key(Some(now - 1))).unwrap_err().contains("in the future"));
    assert!(act(&a, 0, key(Some(now + 400 * 86400))).unwrap_err().contains("at most a year"));
    let view = act(&a, 0, key(Some(now + 90 * 86400))).unwrap();
    let kept = &view["keys"][0];
    assert_eq!((kept["reach"].as_u64(), view["keys"].as_array().unwrap().len()), (Some(1), 1));
    let lasts = kept["ends"].as_u64().unwrap() - now;
    assert!((90 * 86400 - 60..=90 * 86400).contains(&lasts), "{lasts}");

    let address = view["address"].as_str().unwrap().strip_prefix("http://").unwrap();
    let (id, secret) = (view["made"]["id"].as_str().unwrap(), view["made"]["secret"].as_str().unwrap());
    let url = format!("http://{id}:{secret}@{address}garden.git");
    let work = w.tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    ok(&work, &["init", "-q"]);
    ok(&work, &["ls-remote", &url]);
    // its use is on the list, and a stop counts from the next request
    let used = act(&a, 0, Action::List {}).unwrap();
    assert!(used["keys"][0]["lastUsed"].as_u64().is_some(), "{used}");
    act(&a, 0, Action::Stop { id: id.into() }).unwrap();
    refused(&work, &["ls-remote", &url], "Authentication failed");
}

