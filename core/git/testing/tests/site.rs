// A repository's site from its first look to its end (docs/design/sites.md),
// through what `commonty site` and the window both ask.

use commonty_agent::client::Client as Agent;
use commonty_agent::proto::{Request, Service};
use commonty_git::sites;
use commonty_git_testing::{open, TestAgent};
use commonty_storage::boxes::DirStore;
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const PACKAGE: &[u8] = br#"{"devDependencies":{"vite":"6"},"scripts":{"build":"vite build"}}"#;

struct World {
    tmp: tempfile::TempDir,
    agent: TestAgent,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let p = |s: &str| tmp.path().join(s);
        let (mut c, _) = Client::init(&p("laptop"), "laptop").unwrap();
        for (i, b) in ["box1", "box2"].iter().enumerate() {
            DirStore::create(&p(b)).unwrap();
            c.add_box(&p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
        }
        c.sync().unwrap();
        let agent = TestAgent::start(&p("laptop"), "ann", &p("agent/agent.sock")).unwrap();
        World { tmp, agent }
    }
    fn p(&self, s: &str) -> PathBuf {
        self.tmp.path().join(s)
    }
    fn git(&self, dir: &str, args: &[&str]) {
        // git-remote-commonty, built beside the test agent
        let bin = Path::new(env!("CARGO_BIN_EXE_commonty-test-agent")).parent().unwrap().to_path_buf();
        let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
        std::fs::create_dir_all(self.p(dir)).unwrap();
        let o = Command::new("git")
            .args(["-c", "user.name=Ann", "-c", "user.email=ann@example.org"])
            .args(args)
            .current_dir(self.p(dir))
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.p("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("COMMONTY_AGENT", &self.agent.address)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    }
    fn site(&self, repo: &str, change: Option<Value>) -> Result<Value, String> {
        Agent::connect_at(&self.agent.address, Service::Git, false)?.0.call(&Request::GitSite { repo: repo.into(), change })
    }
}

#[test]
fn a_site_is_set_up_from_what_the_repository_is_and_taken_down_again() {
    let w = World::new();
    let push = |dir: &str, repo: &str, file: &str, bytes: &[u8]| {
        w.git(dir, &["init", "-q", "-b", "main"]);
        std::fs::write(w.p(dir).join(file), bytes).unwrap();
        w.git(dir, &["add", "-A"]);
        w.git(dir, &["commit", "-q", "-m", file]);
        w.git(dir, &["remote", "add", "origin", &format!("commonty://ann/{repo}")]);
        w.git(dir, &["push", "-q", "origin", "main"]);
    };
    push("a", "My_Blog", "package.json", PACKAGE);
    push("s", "quiz", "package.json", br#"{"dependencies":{"next":"16"}}"#);
    let site = |repo: &str, change: Option<Value>| w.site(repo, change);
    let set_up = |name: &str| Some(json!({ "to": "setUp", "name": name, "install": "npm install", "build": "npm run build", "output": "dist" }));

    let v = site("My_Blog", None).unwrap();
    assert_eq!((&v["site"], &v["name"], &v["plan"]["framework"], &v["plan"]["output"]), (&Value::Null, &json!("my-blog"), &json!("Vite"), &json!("dist")));
    assert!(site("quiz", None).unwrap()["plan"]["needsServer"].as_str().unwrap().contains("next.config"));
    assert!(site("quiz", set_up("quiz")).unwrap_err().contains("next.config"));
    for name in ["", "Blog", "-x", "a--b"] {
        assert!(site("My_Blog", set_up(name)).is_err(), "{name:?}");
    }
    assert_eq!(site("My_Blog", None).unwrap()["site"], Value::Null, "nothing refused leaves a site behind");

    let v = site("My_Blog", set_up("blog")).unwrap();
    assert_eq!((&v["site"]["label"], &v["site"]["deployments"]), (&json!("blog--ann"), &json!([])));
    let asked = w.agent.backend.asked.lock().unwrap().join("; ");
    assert!(asked.contains("make a site from My_Blog, readable by anyone"), "{asked}");
    assert!(site("My_Blog", set_up("other")).unwrap_err().contains("already"));
    // the build is a commit like any other, on top of what was there
    w.git("a", &["pull", "-q", "origin", "main"]);
    let file = std::fs::read_to_string(w.p("a").join(commonty_git::siteapp::FILE)).unwrap();
    assert!(file.contains("npm run build") && file.contains("branches: [\"main\"]"), "{file}");
    assert_eq!(std::fs::read(w.p("a/package.json")).unwrap(), PACKAGE);

    push("b", "notes", "index.html", b"hello");
    assert!(site("notes", set_up("blog")).unwrap_err().contains("another repository"));
    assert_eq!(site("My_Blog", Some(json!({ "to": "mineOnly", "on": true }))).unwrap()["site"]["mineOnly"], true);
    assert!(site("My_Blog", Some(json!({ "to": "live", "id": "a".repeat(64), "hold": false }))).is_err());

    assert_eq!(site("My_Blog", Some(json!({ "to": "remove" }))).unwrap()["site"], Value::Null);
    let mut c = open(&w.p("laptop")).unwrap();
    assert_eq!(sites::gone(&mut c, "My_Blog").as_deref(), Some("blog--ann"));
    // the address is free again
    assert_eq!(site("notes", set_up("blog")).unwrap()["site"]["label"], "blog--ann");
}
