//! Stock git over HTTP with a limited key, against a member's computer with
//! one box (a directory).

use commonty_accounts_limited::level::Level;
use commonty_accounts_limited::rules::{Grant, Part, Reach};
use commonty_accounts_limited::store::{Keep, Made, Store};
use commonty_accounts_limited::services::Repository;
use commonty_agent::proto::{Request, Risk};
use commonty_agent::server::{Backend, Reply};
use commonty_git_keys::server::{serve, Owner, Running};
use commonty_git_keys::{chosen, give_id, id_of, thing, May, MOST_PUSH};
use commonty_git_testing::{open, FileBackend, TestAgent};
use commonty_storage::client::Client;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
struct Held(Mutex<Option<Vec<u8>>>);

impl Keep for Held {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn save(&self, state: &[u8]) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(state.to_vec());
        Ok(())
    }
}

struct Mine {
    backend: Arc<FileBackend>,
    storage: PathBuf,
    dir: PathBuf,
}

impl Owner for Mine {
    fn username(&self) -> Result<String, String> {
        Ok("ann".into())
    }
    fn handle(&self, req: Request, input: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        self.backend.serve(req, input, confirm)
    }
    fn id(&self, repo: &str) -> Result<Option<[u8; 16]>, String> {
        let mut c = open(&self.storage)?;
        c.sync().map_err(|e| e.to_string())?;
        Ok(id_of(&mut c, repo))
    }
    fn copy(&self, repo: &str) -> Result<PathBuf, String> {
        Ok(self.dir.join("repos").join(format!("{}.git", repo.to_ascii_lowercase())))
    }
    fn scratch(&self) -> Result<PathBuf, String> {
        let dir = self.dir.join("tmp");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }
}

struct World {
    tmp: tempfile::TempDir,
    keys: Arc<Store>,
    running: Running,
    agent: TestAgent,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

impl World {
    fn new(repos: &[&str]) -> World {
        let tmp = tempfile::tempdir().unwrap();
        let device = tmp.path().join("laptop");
        let (mut c, _) = Client::init(&device, "laptop").unwrap();
        c.add_box(&tmp.path().join("box1"), "r0", "h0", "box1").unwrap();
        c.sync().unwrap();
        drop(c);
        let agent = TestAgent::start(&device, "ann", &tmp.path().join("run/agent")).unwrap();
        for repo in repos {
            let action = serde_json::json!({ "do": "create", "repo": repo });
            agent.backend.serve(Request::GitTalk { action }, None, &mut |_| Ok(false)).unwrap();
        }
        let keys = Arc::new(Store::open(Box::new(Held::default())).unwrap());
        let owner = Arc::new(Mine { backend: agent.backend.clone(), storage: device.clone(), dir: device.join("agent-git") });
        let running = serve(keys.clone(), owner, 0).unwrap();
        World { tmp, keys, running, agent }
    }

    fn key(&self, repos: &[&str], may: May) -> Made {
        let mut c = open(&self.tmp.path().join("laptop")).unwrap();
        let repos: Vec<[u8; 16]> = repos.iter().map(|r| give_id(&mut c, &self.tmp.path().join("ids"), r).unwrap()).collect();
        self.keys.make(Grant::of("ci", vec![chosen(&repos, may)], 3600, now()), now()).unwrap()
    }

    fn url(&self, key: &Made, repo: &str) -> String {
        format!("http://{}:{}@{}/ann/{repo}.git", key.id, key.secret, self.running.address)
    }

    fn run(&self, dir: &str, args: &[&str]) -> Output {
        Command::new("git")
            .args(args)
            .current_dir(self.tmp.path().join(dir))
            .env("HOME", self.tmp.path())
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

    fn git(&self, dir: &str, args: &[&str]) -> String {
        let o = self.run(dir, args);
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    fn fails(&self, dir: &str, args: &[&str], saying: &str) {
        let o = self.run(dir, args);
        let said = String::from_utf8_lossy(&o.stderr);
        assert!(!o.status.success() && said.contains(saying), "git {args:?}: {said}");
    }

    fn commit(&self, dir: &str, file: &str, content: &[u8]) -> String {
        std::fs::write(self.tmp.path().join(dir).join(file), content).unwrap();
        self.git(dir, &["add", "-A"]);
        self.git(dir, &["commit", "-qm", file]);
        self.git(dir, &["rev-parse", "HEAD"])
    }

    // the branches as the owner's own `git` command would be told them
    fn branches(&self, repo: &str) -> Vec<String> {
        let Reply::Json(v) = self.agent.backend.serve(Request::GitList { repo: repo.into() }, None, &mut |_| Ok(false)).unwrap() else { panic!() };
        v["refs"].as_array().unwrap().iter().map(|r| format!("{} {}", r[1].as_str().unwrap(), r[0].as_str().unwrap())).collect()
    }

    fn start(&self, key: &Made, dir: &str) -> String {
        self.git(".", &["init", "-q", "-b", "main", dir]);
        let head = self.commit(dir, "README.md", b"# Garden\n");
        self.git(dir, &["remote", "add", "origin", &self.url(key, "garden")]);
        self.git(dir, &["push", "-q", "origin", "main"]);
        head
    }
}

const WRITE: May = May { write: true, force: false, delete: false, pulls: false, releases: false, packages: false, workflows: false };
const ALL: May = May { write: true, force: true, delete: true, pulls: false, releases: false, packages: false, workflows: false };

#[test]
fn a_key_clones_and_pushes_what_the_owner_then_sees() {
    let w = World::new(&["garden"]);
    let key = w.key(&["garden"], WRITE);
    let head = w.start(&key, "a");
    assert_eq!(w.branches("garden"), [format!("refs/heads/main {head}")]);

    w.git(".", &["clone", "-q", &w.url(&key, "garden"), "b"]);
    assert_eq!(w.git("b", &["rev-parse", "HEAD"]), head);
    // more than git sends uncompressed, and a second branch
    let next = w.commit("b", "data.bin", &(0..3_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 11) as u8).collect::<Vec<_>>());
    w.git("b", &["push", "-q", "origin", "main", "main:side"]);
    w.git("a", &["pull", "-q", "origin", "main"]);
    assert_eq!(w.git("a", &["rev-parse", "HEAD"]), next);
    assert_eq!(w.branches("garden").len(), 2);
    // a fetch with much to say for itself
    for n in 0..60 {
        w.git("a", &["branch", &format!("x{n}")]);
    }
    w.git("a", &["push", "-q", "origin", "--all"]);
    w.git(".", &["clone", "-q", &w.url(&key, "garden"), "c"]);
    w.git("c", &["fetch", "-q"]);
}

#[test]
fn force_and_delete_need_their_own_permission() {
    let w = World::new(&["garden"]);
    let plain = w.key(&["garden"], WRITE);
    let head = w.start(&plain, "a");
    w.git("a", &["push", "-q", "origin", "main:side"]);
    w.git("a", &["commit", "-q", "--amend", "-m", "again"]);
    let other = w.git("a", &["rev-parse", "HEAD"]);
    w.fails("a", &["push", "origin", "main"], "rejected");
    w.fails("a", &["push", "--force", "origin", "main"], "rejected");
    w.fails("a", &["push", "origin", ":side"], "may not delete");
    assert_eq!(w.branches("garden"), [format!("refs/heads/main {head}"), format!("refs/heads/side {head}")]);

    let all = w.key(&["garden"], ALL);
    w.git("a", &["remote", "set-url", "origin", &w.url(&all, "garden")]);
    w.git("a", &["push", "-q", "--force", "origin", "main"]);
    w.git("a", &["push", "-q", "origin", ":side"]);
    assert_eq!(w.branches("garden"), [format!("refs/heads/main {other}")]);
}

#[test]
fn a_key_reaches_only_its_repositories_and_stops_when_stopped() {
    let w = World::new(&["garden", "shed"]);
    let all = w.key(&["garden"], ALL);
    w.start(&all, "a");
    let read = w.key(&["garden"], May::default());
    w.git(".", &["clone", "-q", &w.url(&read, "garden"), "r"]);
    w.commit("r", "x", b"x");
    w.fails("r", &["push", "origin", "main"], "403");

    w.fails(".", &["clone", &w.url(&all, "shed"), "s"], "403");
    // a key makes no repository
    w.fails("a", &["push", &w.url(&all, "cellar"), "main"], "403");

    let wrong = Made { id: all.id.clone(), secret: read.secret.clone() };
    w.fails(".", &["clone", &w.url(&wrong, "garden"), "w"], "Authentication failed");
    let none = format!("http://{}/ann/garden.git", w.running.address);
    w.fails(".", &["clone", &none, "n"], "could not read Username");

    w.keys.stop(&read.id, now()).unwrap();
    w.fails("r", &["fetch", "origin"], "Authentication failed");
}

// a bucket's part of a key: `asks` in it, as Files offers
fn bucket(thing: [u8; 32], asks: bool) -> Part {
    let actions = ["bucket.find", "bucket.list", "bucket.read", "bucket.add", "bucket.overwrite", "bucket.delete"];
    Part {
        reach: vec![Reach { service: "bucket".into(), thing, parts: vec!["*".into()], level: None }],
        actions: actions.map(String::from).to_vec(),
        level: if asks { Level::Default } else { Level::All },
        max_bytes: 1 << 20,
    }
}

#[test]
fn a_key_for_a_bucket_is_refused_and_a_mixed_one_is_held_to_its_repositories() {
    let w = World::new(&["garden", "shed"]);
    let id = |repo: &str| give_id(&mut open(&w.tmp.path().join("laptop")).unwrap(), &w.tmp.path().join("ids"), repo).unwrap();
    let make = |parts| w.keys.make(Grant::of("k", parts, 3600, now()), now()).unwrap();
    // even one whose bucket has the repository's own id
    let s3 = make(vec![bucket(thing(&id("garden")), false)]);
    w.fails(".", &["clone", &w.url(&s3, "garden"), "b"], "403");

    // replacing asks in the bucket: a push that replaces history was chosen, and goes on
    // it may keep more in the bucket than git ever takes at once
    let roomy = Part { max_bytes: 10 << 30, ..bucket([1; 32], true) };
    let both = make(vec![roomy, chosen(&[id("garden")], May { releases: true, ..ALL })]);
    let release = |adds| commonty_git_keys::may(&w.keys, &both.id, thing(&id("garden")), Repository::Release, "", adds, now()).is_some();
    assert!(release(MOST_PUSH) && !release(MOST_PUSH + 1));
    w.start(&both, "a");
    w.git("a", &["commit", "-q", "--amend", "-m", "again"]);
    w.git("a", &["push", "-q", "--force", "origin", "main"]);
    w.fails(".", &["clone", &w.url(&both, "shed"), "s"], "403");
    // and what only the bucket's part may do gives git nothing
    let reads = make(vec![bucket([1; 32], false), chosen(&[id("garden")], May::default())]);
    w.git("a", &["remote", "set-url", "origin", &w.url(&reads, "garden")]);
    w.commit("a", "x", b"x");
    w.git("a", &["fetch", "-q"]);
    w.fails("a", &["push", "origin", "main"], "403");

    // the bucket goes: the repository is still reached
    w.keys.unreach("bucket", &[1; 32], now()).unwrap();
    w.git(".", &["clone", "-q", &w.url(&both, "garden"), "c"]);
    w.keys.stop(&both.id, now()).unwrap();
    w.fails("c", &["fetch", "origin"], "Authentication failed");
}

#[test]
fn a_repository_made_later_under_the_name_is_not_an_old_keys() {
    let w = World::new(&["garden"]);
    let old = w.key(&["garden"], ALL);
    w.start(&old, "a");
    let talk = |action: serde_json::Value| w.agent.backend.serve(Request::GitTalk { action }, None, &mut |_| Ok(true)).map(|_| ());
    talk(serde_json::json!({ "do": "delete", "repo": "garden" })).unwrap();
    talk(serde_json::json!({ "do": "create", "repo": "garden" })).unwrap();
    let new = w.key(&["garden"], ALL);
    w.git("a", &["push", "-q", &w.url(&new, "garden"), "main"]);
    w.fails("a", &["fetch", "origin"], "403");
    w.fails("a", &["push", "--force", "origin", "main"], "403");
}
