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
    let key = Action::Key { name: "ci".into(), repos: vec![repo.into()], write: true, force: false, delete: false };
    let view = act(device, 0, key).unwrap();
    let address = view["address"].as_str().unwrap().strip_prefix("http://").unwrap();
    let (id, secret) = (view["made"]["id"].as_str().unwrap(), view["made"]["secret"].as_str().unwrap());
    format!("http://{id}:{secret}@{address}{repo}.git")
}

// a fleet, and an account signed in on two devices with one box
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
fn a_jobs_token_does_what_its_permissions_say_once_and_stops() {
    use commonty_git::asks::left;
    let (w, a, _b, _service) = signed_in();
    ask(&a, json!({ "do": "create", "repo": "garden" }));
    let url = key_url(&a, "garden");
    let work = w.tmp.path().join("work");
    std::fs::create_dir_all(work.join(".commonty/workflows")).unwrap();
    ok(&work, &["init", "-q", "-b", "main"]);
    let workflow = "on: workflow_dispatch\npermissions:\n  contents: write\n  issues: write\njobs:\n  ship:\n    runs-on: nixos\n    steps: [{run: make}]\n";
    std::fs::write(work.join(".commonty/workflows/ship.yml"), workflow).unwrap();
    ok(&work, &["add", "-A"]);
    ok(&work, &["commit", "-qm", "first"]);
    ok(&work, &["push", "-q", &url, "main"]);
    ask(&a, json!({ "do": "runWorkflow", "repo": "garden", "workflow": "ship.yml", "ref": "main" }));

    let dir = a.dir.join("git");
    let local = commonty_app_device::gitlocal::local(&a, &dir, "ann");
    let spec = commonty_git::dispatch::Queue::at(&dir).list().remove(0);
    let (token, secret) = a.job_token(&local, &spec, 3600).unwrap().unwrap();
    let token = Some(token);

    // it shows under its run, not among the owner's keys, and lets no program in
    let jobs = act(&a, 0, Action::Jobs {}).unwrap()["jobs"].clone();
    assert_eq!(jobs[0]["run"].as_str(), spec.run_key.as_deref(), "{jobs}");
    assert_eq!(jobs[0]["actions"], json!(["repo.comment", "repo.create-branch", "repo.edit", "repo.fetch", "repo.push"]), "{jobs}");
    let shown = act(&a, 0, Action::List {}).unwrap();
    assert_eq!(shown["keys"].as_array().unwrap().len(), 1, "{shown}");
    let at = shown["address"].as_str().unwrap().strip_prefix("http://").unwrap().to_string();
    let as_job = format!("http://{}:{}@{at}garden.git", token.as_ref().unwrap().id, secret.as_str());
    refused(&work, &["ls-remote", &as_job], "Authentication failed");

    // what it asks: an issue, a commit pushed, and things it may not do
    std::fs::write(work.join("NOTES.md"), "made in the job\n").unwrap();
    ok(&work, &["add", "-A"]);
    ok(&work, &["commit", "-qm", "from the job"]);
    ok(&work, &["bundle", "create", "-q", "../notes.bundle", "HEAD~1..main"]);
    let bundle = std::fs::read(w.tmp.path().join("notes.bundle")).unwrap();
    let (head, tail) = secret.split_at(secret.len() / 2);
    let list = [
        json!({ "do": "newIssue", "title": "Build is slow" }),
        json!({ "do": "push", "branch": "main", "bundle": "notes.bundle" }),
        json!({ "do": "push", "branch": "other", "bundle": "notes.bundle" }),
        json!({ "do": "release", "tag": "v1" }),
        json!({ "do": "newIssue", "title": "token", "body": format!("{head}\n{tail}") }),
    ]
    .map(|j| j.to_string())
    .join("\n");
    let results = left(&[("asks.jsonl", list.as_bytes()), ("notes.bundle", &bundle)]);
    let taken = || a.job_asks(&spec, "ab12", &token, true, &results).unwrap();
    let failed = taken();
    assert_eq!(failed.len(), 3, "{failed:?}");
    assert!(failed[0].contains("push to other") && failed[1].contains("release v1") && failed[2].contains("holds the job's token"), "{failed:?}");
    assert!(!failed.iter().any(|l| l.contains(head) || l.contains(tail)));
    // taken in again: the same answer, and nothing done twice
    assert_eq!(taken(), failed);
    // numbers are signed by this test's names service, not the fleet's
    let mut checked = commonty_app_device::gitlocal::local(&a, &dir, "ann");
    checked.names_key = Some(ed25519_dalek::SigningKey::from_bytes(&[50; 32]).verifying_key().to_bytes());
    let listing = action(json!({ "do": "issues", "repo": "garden" })).unwrap();
    let issues = a.with_client_mut(|c| checked.run(c, listing)).unwrap();
    assert_eq!(issues.to_string().matches("Build is slow").count(), 1, "{issues}");
    assert!(!issues.to_string().contains(head), "{issues}");
    ok(&work, &["fetch", "-q", &url, "main"]);
    let tip = |name: &str| String::from_utf8(git(&work, &["rev-parse", name]).stdout).unwrap();
    assert_eq!(tip("FETCH_HEAD"), tip("main"));

    // a crash between doing and noting it: looked for, not done again
    let note = dir.join("ci/asks/ab12.json");
    let mut noted: Value = serde_json::from_slice(&std::fs::read(&note).unwrap()).unwrap();
    let began = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    noted["0"] = json!({ "doing": began });
    std::fs::write(&note, noted.to_string()).unwrap();
    assert!(a.with_client_mut(|c| {
        let asked = commonty_git::asks::read(&results);
        let job = commonty_git::asks::Job { id: "ab12", repo: "garden", passed: true, token: &secret, now: began };
        commonty_git::asks::carry(c, &checked, &job, &asked, &|_, _| Ok(()))
    })
    .is_ok());
    let listing = action(json!({ "do": "issues", "repo": "garden" })).unwrap();
    let issues = a.with_client_mut(|c| checked.run(c, listing)).unwrap();
    assert_eq!(issues.to_string().matches("Build is slow").count(), 1, "{issues}");

    // a job that passed an environment may release, with a file it left
    ok(&work, &["tag", "v1"]);
    ok(&work, &["push", "-q", &url, "v1"]);
    let mut deploying = spec.clone();
    deploying.environment = Some("release".into());
    let (release, _) = a.job_token(&local, &deploying, 3600).unwrap().unwrap();
    let release = Some(release);
    let asked = json!({ "do": "release", "tag": "v1", "files": ["app.tar"] }).to_string();
    let built = left(&[("asks.jsonl", asked.as_bytes()), ("app.tar", b"built")]);
    // not for a job that failed
    assert!(a.job_asks(&deploying, "aa01", &release, false, &built).unwrap()[0].contains("did not pass"));
    assert_eq!(a.job_asks(&deploying, "aa02", &release, true, &built).unwrap(), Vec::<String>::new());
    let releases = a.git(action(json!({ "do": "releases", "repo": "garden" })).unwrap()).unwrap();
    assert!(releases.to_string().contains("app.tar"), "{releases}");

    // a pull request's job asks what the branch it goes into says, not itself
    ok(&work, &["checkout", "-q", "-b", "wide"]);
    let wider = workflow.replace("  issues: write\n", "  issues: write\n  pull-requests: write\n  checks: write\n");
    std::fs::write(work.join(".commonty/workflows/ship.yml"), wider).unwrap();
    ok(&work, &["commit", "-qam", "wider"]);
    ok(&work, &["push", "-q", &url, "wide"]);
    let opened = a.git(action(json!({ "do": "newPull", "repo": "garden", "title": "Wider", "base": "main", "head": "wide" })).unwrap()).unwrap();
    let mut of_pull = spec.clone();
    of_pull.pull = opened["number"].as_u64();
    of_pull.event = "pull_request".into();
    of_pull.commit = tip("wide").trim().into();
    of_pull.run_key = Some("e".repeat(64));
    a.job_token(&checked, &of_pull, 3600).unwrap().unwrap();
    let jobs = act(&a, 0, Action::Jobs {}).unwrap()["jobs"].clone();
    let its = jobs.as_array().unwrap().iter().find(|j| j["run"] == "e".repeat(64).as_str()).unwrap();
    assert_eq!(its["actions"], json!(["repo.comment", "repo.create-branch", "repo.edit", "repo.fetch", "repo.push"]), "{jobs}");
    a.stop_token(&release).unwrap();
    let pulls_key = its["id"].as_str().unwrap().to_string();
    act(&a, 0, Action::StopJob { id: pulls_key }).unwrap();

    // stopped: nothing it asks is done, and it is gone from the run
    a.stop_token(&token).unwrap();
    let late = left(&[("asks.jsonl", json!({ "do": "newIssue", "title": "Too late" }).to_string().as_bytes())]);
    assert!(a.job_asks(&spec, "cd34", &token, true, &late).unwrap()[0].contains("stopped"));
    assert_eq!(act(&a, 0, Action::Jobs {}).unwrap()["jobs"], json!([]));
}
