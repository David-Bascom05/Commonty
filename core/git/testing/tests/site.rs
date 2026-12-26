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

    secrets_of_a_site(&w);
    builds_and_their_logs(&w);
    started_once_it_can_be(&w);
    seen_while_it_is_built(&w);
    built_again_when_due(&w);
    assert_eq!(site("My_Blog", Some(json!({ "to": "remove" }))).unwrap()["site"], Value::Null);
    let mut c = open(&w.p("laptop")).unwrap();
    assert!(!c.list().iter().any(|l| l.path.contains("ci-secrets")), "its secrets went with it");
    assert_eq!(sites::gone(&mut c, "My_Blog").as_deref(), Some("blog--ann"));
    // the address is free again
    assert_eq!(site("notes", set_up("blog")).unwrap()["site"]["label"], "blog--ann");
}

// a secret is given to the build by a commit of the site's own, for each
// environment its own value, and goes with the site
fn secrets_of_a_site(w: &World) {
    let set = |name: &str, value: &str, production: bool| {
        w.site("My_Blog", Some(json!({ "to": "setSecret", "name": name, "value": value, "production": production, "preview": !production })))
    };
    let live = "the-live-value-of-it";
    let v = set("FEED_KEY", live, true).unwrap();
    assert_eq!(v["site"]["secrets"], json!([{ "name": "FEED_KEY", "production": true, "preview": false }]));
    let v = set("FEED_KEY", "the-previews-value", false).unwrap();
    assert_eq!(v["site"]["secrets"], json!([{ "name": "FEED_KEY", "production": true, "preview": true }]));
    set("MAP_KEY", "another-long-value", false).unwrap();
    assert!(set("feed", "a-long-value", true).is_err() && set("SHORT", "abc", true).unwrap_err().contains("8 characters"));
    assert!(!w.site("My_Blog", None).unwrap().to_string().contains(live));
    let asked = w.agent.backend.asked.lock().unwrap().join("; ");
    assert!(asked.contains("change a secret of the site of My_Blog") && !asked.contains(live), "{asked}");
    let file = || {
        w.git("a", &["pull", "-q", "origin", "main"]);
        std::fs::read_to_string(w.p("a").join(commonty_git::siteapp::FILE)).unwrap()
    };
    let text = file();
    assert!(text.contains("FEED_KEY: ${{ secrets.FEED_KEY }}") && text.contains("MAP_KEY:") && !text.contains(live), "{text}");

    // what the job of each kind of run is given
    let mut c = open(&w.p("laptop")).unwrap();
    c.sync().unwrap();
    let mut given = |environment: &str, git_ref: &str| {
        let names = ["FEED_KEY".to_string(), "MAP_KEY".to_string()].into();
        let given = commonty_git::secrets::for_job(&mut c, "My_Blog", Some(environment), &names, git_ref, commonty_git::siteapp::FILE, false).unwrap();
        given.into_iter().map(|g| format!("{}={}", g.name, *g.value)).collect::<Vec<_>>()
    };
    assert_eq!(given("production", "refs/heads/main"), ["FEED_KEY=the-live-value-of-it"]);
    assert_eq!(given("preview", "refs/pull/1/merge"), ["FEED_KEY=the-previews-value", "MAP_KEY=another-long-value"]);
    assert_eq!(given("production", "refs/pull/1/merge"), [""; 0], "a pull request that says it is live");

    // a file changed so that there is no place for one is left alone
    let v = w.site("My_Blog", Some(json!({ "to": "dropSecret", "name": "MAP_KEY" }))).unwrap();
    assert_eq!(v["site"]["secrets"].as_array().unwrap().len(), 1);
    assert!(!file().contains("MAP_KEY"));
    assert!(w.site("My_Blog", Some(json!({ "to": "dropSecret", "name": "MAP_KEY" }))).is_err());
    let own = file().replace("  build:\n", "  mine:\n");
    std::fs::write(w.p("a").join(commonty_git::siteapp::FILE), &own).unwrap();
    w.git("a", &["commit", "-q", "-am", "mine"]);
    w.git("a", &["push", "-q", "origin", "main"]);
    assert!(set("NEW_KEY", "a-long-value", true).unwrap_err().contains("no place for a secret"));
    assert_eq!(file(), own);
}

// a site says how often it is built without a push; a line that came due is
// raised once, by whichever device looks first, and only the site's own
// workflow runs; a build that changed nothing is not one more to go back to
fn built_again_when_due(w: &World) {
    use commonty_git::{dispatch::Queue, repo::Fresh, siteapp};
    let every = |e: &str| w.site("My_Blog", Some(json!({ "to": "again", "every": e })));
    let put = |text: &str| {
        std::fs::write(w.p("a").join(siteapp::FILE), text).unwrap();
        w.git("a", &["add", "-A"]);
        w.git("a", &["commit", "-q", "-m", "mine"]);
        w.git("a", &["push", "-q", "origin", "main"]);
    };
    w.git("a", &["pull", "-q", "origin", "main"]);
    // another workflow with the same line is not the site's to start
    std::fs::write(w.p("a/.commonty/workflows/other.yml"), "on:\n  schedule:\n    - cron: '7 * * * *'\njobs:\n  t:\n    runs-on: ubuntu-latest\n    steps: [{run: make}]\n").unwrap();
    let own = std::fs::read_to_string(w.p("a").join(siteapp::FILE)).unwrap();
    assert_eq!(w.site("My_Blog", None).unwrap()["site"]["again"], "never");
    // an action that cannot be had now: it is not counted as built
    let line = "on:\n  schedule:\n    - cron: '7 * * * *'\njobs:\n  site:\n    runs-on: ubuntu-latest\n    steps:\n";
    put(&format!("{line}      - uses: nobody/nothing@v1\n"));
    assert_eq!(w.site("My_Blog", None).unwrap()["site"]["again"], "own");
    assert!(every("day").unwrap_err().contains("a schedule of its own"));

    let at = |device: &str, t: u64| {
        let mut c = open(&w.p("laptop")).unwrap();
        c.sync().unwrap();
        let local = commonty_git::app::Local::new(&w.p(device), "ann");
        siteapp::build_again(&mut c, &local, "My_Blog", t).unwrap();
        let list = Queue::at(&local.dir).list();
        assert!(list.iter().all(|s| s.workflow == siteapp::FILE && s.event == "schedule" && s.branch == "main"));
        let n = list.len();
        list.iter().for_each(|s| drop(Queue::at(&local.dir).take(&s.job)));
        n
    };
    let hour = 3_600;
    let t = 2_000_000_000 / hour * hour;
    assert_eq!(at("one", t), 0, "counted from the first look");
    assert_eq!(at("one", t + 60), 0, "not due yet");
    assert_eq!(at("one", t + 8 * 60), 0);
    put(&format!("{line}      - run: make\n"));
    assert_eq!(at("one", t + 8 * 60 + 1), 1, "raised as soon as it can be");
    assert_eq!(at("two", t + 9 * 60), 0, "the other device sees that it was raised");
    assert_eq!(at("two", t + 9 * hour), 1, "one for all that was missed");
    assert_eq!(at("one", t + 9 * hour + 60), 0);
    assert_eq!(at("one", t), 0, "a clock that was ahead");
    assert_eq!(at("one", t + hour), 1, "holds nothing up");

    put(&own);
    assert_eq!(every("hour").unwrap()["site"]["again"], "hour");
    assert_eq!(every("never").unwrap()["site"]["again"], "never");
    assert_eq!(at("one", t + 99 * hour), 0);

    let archive = |page: &str| {
        std::fs::write(w.p("built/index.html"), page).unwrap();
        w.git("built", &["commit", "-q", "--allow-empty", "-am", page]);
        let prefix = format!("--prefix={}/", commonty_sites::build::ARTIFACT);
        w.git("built", &["archive", "--format=tar", &prefix, "--output=../again.tar", "HEAD"]);
        std::fs::read(w.p("again.tar")).unwrap()
    };
    let mut c = open(&w.p("laptop")).unwrap();
    c.sync().unwrap();
    let mut built = |page: &str, turn: u64| {
        let fresh = Fresh::sync(&mut c, 0);
        let built = sites::Built { commit: &"e".repeat(40), branch: "main", pull: None, turn, now: turn, again: true };
        let id = sites::deploy(&mut c, "My_Blog", &built, &mut &archive(page)[..], commonty_sites::way::TUNNEL, &fresh).unwrap().unwrap().id;
        (id, sites::now(&mut c, "My_Blog").unwrap().unwrap())
    };
    let (new, before) = built("news of today", 3_000_000_000);
    let (same, after) = built("news of today", 3_000_000_001);
    assert_eq!((&same, after.deployments.len()), (&new, before.deployments.len()));
    assert_eq!(after.live.production.as_ref(), Some(&new));
    let (next, after) = built("news of tomorrow", 3_000_000_002);
    assert_eq!((after.deployments.len(), after.live.production), (before.deployments.len() + 1, Some(next)));
}

// each deployment has the log of the build it came from; the last build says
// so when it left nothing to show; a long log is given from a whole line on
fn builds_and_their_logs(w: &World) {
    use commonty_git::{ci, record::OutputKind, repo::Fresh, siteapp};
    w.git("built", &["init", "-q", "-b", "main"]);
    std::fs::write(w.p("built/index.html"), "hi").unwrap();
    w.git("built", &["add", "-A"]);
    w.git("built", &["commit", "-q", "-m", "built"]);
    let prefix = format!("--prefix={}/", commonty_sites::build::ARTIFACT);
    w.git("built", &["archive", "--format=tar", &prefix, "--output=../built.tar", "HEAD"]);
    let archive = std::fs::read(w.p("built.tar")).unwrap();
    // opened for each: the agent opens the folder too, and only the last
    // opening writes
    let fresh_client = || {
        let mut c = open(&w.p("laptop")).unwrap();
        c.sync().unwrap();
        c
    };
    let kept = |run: &str, commit: &str, workflow: &str, conclusion: &str, finished: u64, more: &[&str], log: &str| {
        let at = w.p("run.log");
        std::fs::write(&at, log).unwrap();
        let file = |name: &str, kind| ci::File { name: name.into(), kind, path: at.clone() };
        let files: Vec<_> = std::iter::once(file("log", OutputKind::Log)).chain(more.iter().map(|n| file(n, OutputKind::Artifact))).collect();
        let run = ci::Run { run: run.into(), commit: commit.repeat(40), workflow: workflow.into(), job: "build".into(), conclusion: conclusion.into(), started: finished - 5, finished };
        let mut c = fresh_client();
        let fresh = Fresh::sync(&mut c, 0);
        ci::store(&mut c, "My_Blog", run, &files, &[], &fresh).unwrap();
    };
    let sent = |commit: &str, turn: u64| {
        let mut c = fresh_client();
        let fresh = Fresh::sync(&mut c, 0);
        let commit = commit.repeat(40);
        let built = sites::Built { commit: &commit, branch: "main", pull: None, turn, now: turn, again: false };
        sites::deploy(&mut c, "My_Blog", &built, &mut &archive[..], commonty_sites::way::TUNNEL, &fresh).unwrap().unwrap();
    };
    kept("early", "a", siteapp::FILE, "success", 900, &[], "before it");
    sent("a", 1_000);
    kept("first", "a", siteapp::FILE, "success", 1_001, &[], "one");
    kept("tests", "b", ".commonty/workflows/ci.yml", "success", 2_000, &[], "another workflow's");
    sent("b", 2_000);
    let seen = |w: &World| w.site("My_Blog", None).unwrap()["site"].clone();
    let runs = |v: &Value| v["deployments"].as_array().unwrap().iter().map(|d| d["run"].clone()).collect::<Vec<_>>();
    let v = seen(w);
    assert_eq!(runs(&v), [Value::Null, json!("first")], "no log kept, and its own");
    assert_eq!(v["failed"], Value::Null);

    kept("bad", "c", siteapp::FILE, "failure", 3_000, &[], "it broke");
    let v = seen(w);
    assert_eq!((&v["failed"]["run"], &v["failed"]["passed"]), (&json!("bad"), &json!(false)));
    kept("refused", "d", siteapp::FILE, "success", 4_000, &[siteapp::REFUSED], "no index.html");
    let v = seen(w);
    assert_eq!((&v["failed"]["run"], &v["failed"]["passed"]), (&json!("refused"), &json!(true)));
    assert_eq!(v["refused"], json!({ "d".repeat(40): "refused" }), "the pull request it is of can say so");
    sent("e", 5_000);
    kept("good", "e", siteapp::FILE, "success", 5_001, &[], &"a line of it\n".repeat(40_000));
    let v = seen(w);
    assert_eq!((&v["failed"], &runs(&v)[0]), (&Value::Null, &json!("good")), "a later build that worked ends it");
    sent("d", 5_500);
    assert_eq!(seen(w)["refused"], json!({}), "nor one whose commit was deployed after all");

    let mut c = fresh_client();
    let local = commonty_git::app::Local::new(&w.p("appgit"), "ann");
    let mut log = |run: &str| local.run(&mut c, serde_json::from_value(json!({ "do": "runLog", "repo": "My_Blog", "run": run })).unwrap());
    assert_eq!(log("first").unwrap(), json!({ "text": "one", "cut": false }));
    let long = log("good").unwrap();
    let text = long["text"].as_str().unwrap();
    assert!(long["cut"] == true && text.len() <= 256 << 10 && text.lines().all(|l| l == "a line of it"));
    assert!(log("none").is_err());
}

// the Site tab says a build waits, goes on and is over, not a pull request's;
// the site's address is given once it answers there
fn seen_while_it_is_built(w: &World) {
    use commonty_ci_workflow::{event::Event, event::Repo, graph::Conclusion, Who};
    use commonty_git::{dispatch, siteapp};
    let local = commonty_git::app::Local::new(&w.p("building"), "ann").with_sites(Some("sites.example".into()));
    let mut c = open(&w.p("laptop")).unwrap();
    c.sync().unwrap();
    let mut seen = || local.run(&mut c, serde_json::from_value(json!({ "do": "site", "repo": "My_Blog" })).unwrap()).unwrap()["site"]["building"].clone();
    assert_eq!(seen(), Value::Null);

    let queue = dispatch::Queue::at(&local.dir);
    let text = std::fs::read(w.p("a").join(siteapp::FILE)).unwrap();
    let of = Repo { owner: "ann".into(), name: "My_Blog".into(), default_branch: "main".into(), public: false };
    let begin = |commit: &str, pull: Option<u64>| {
        let event = Event::push(&of, "refs/heads/main", &"0".repeat(40), &commit.repeat(40), false, "ann", None, vec![]);
        let d = dispatch::Dispatch {
            repo: &of, settings: &Default::default(), account_mode: dispatch::SecretMode::Broker, who: Who { writer: true, approved: false },
            allowance_left: false, now: 10, actions: None, pull: pull.map(|number| dispatch::PullSource { number, fork: None }),
        };
        let (specs, wrong) = dispatch::dispatch(&d, &[(siteapp::FILE.into(), text.clone())], &event, &queue).unwrap();
        assert!(wrong.is_empty(), "{wrong:?}");
        specs.into_iter().next().unwrap()
    };
    begin("7", Some(3));
    assert_eq!(seen(), Value::Null, "a pull request's build is not the site's");
    let one = begin("8", None);
    assert_eq!(seen(), json!({ "commit": "8".repeat(40), "summary": null, "waits": true }));
    queue.take(&one.job).unwrap();
    assert_eq!(seen()["waits"], false);
    queue.runs().report(&one, Conclusion::Success, Default::default(), &queue, 20).unwrap();
    assert_eq!(seen(), Value::Null);

    let mut address = |pull| siteapp::address(&mut c, &local, "My_Blog", pull);
    assert!(address(None).unwrap_err().contains("your hardware only"));
    w.site("My_Blog", Some(json!({ "to": "mineOnly", "on": false }))).unwrap();
    let mut c = open(&w.p("laptop")).unwrap();
    c.sync().unwrap();
    let mut address = |pull| siteapp::address(&mut c, &local, "My_Blog", pull);
    assert_eq!(address(None).unwrap(), "https://blog--ann.sites.example/");
    assert!(address(Some(3)).is_err(), "no preview is there");
}

// a push whose build cannot start says why on the Site tab and is started by
// itself, ever more seldom; one that started, or a newer push, ends it
fn started_once_it_can_be(w: &World) {
    use commonty_git::{dispatch::Queue, repo::now, siteapp};
    let local = commonty_git::app::Local::new(&w.p("unbuilt"), "ann");
    let push = |text: &str| {
        std::fs::write(w.p("a").join(siteapp::FILE), text).unwrap();
        w.git("a", &["add", "-A"]);
        w.git("a", &["commit", "-q", "-m", "a build"]);
        w.git("a", &["push", "-q", "origin", "main"]);
    };
    let build = |uses: &str| format!("on: push\njobs:\n  site:\n    runs-on: ubuntu-latest\n    steps:\n      - {uses}\n");
    let fresh = || {
        let mut c = open(&w.p("laptop")).unwrap();
        c.sync().unwrap();
        c
    };
    let start = |at: u64| siteapp::build_unbuilt(&mut fresh(), &local, "My_Blog", at).unwrap();
    let said = || local.run(&mut fresh(), serde_json::from_value(json!({ "do": "site", "repo": "My_Blog" })).unwrap()).unwrap()["site"]["unbuilt"].clone();
    w.git("a", &["pull", "-q", "origin", "main"]);
    let own = std::fs::read_to_string(w.p("a").join(siteapp::FILE)).unwrap();
    assert_eq!((start(now()), said()), (0, Value::Null));

    push(&build("uses: nobody/nothing@v1"));
    assert_eq!(commonty_git::queue::pushed_again(&mut fresh(), &local, "My_Blog", siteapp::FILE).unwrap(), 0);
    let v = said();
    assert!(v["summary"] == "a build" && v["why"].as_str().unwrap().contains("nobody/nothing"), "{v}");
    assert_eq!(siteapp::unbuilts(&local).unwrap(), ["My_Blog"]);
    let due = |commit: &str| -> Value { serde_json::from_slice::<Value>(&std::fs::read(w.p("unbuilt/site-unbuilt/My_Blog.note")).unwrap()).unwrap()[commit].clone() };
    assert_eq!((start(now() + 30), due("tries")), (0, json!(0)), "not at once");
    assert_eq!((start(now() + 70), due("tries")), (0, json!(1)), "a minute later");
    assert_eq!((start(now() + 70), due("tries")), (0, json!(1)), "then two");

    // a newer push, made and built elsewhere
    push(&build("run: make"));
    assert_eq!((said(), start(now() + 130), siteapp::unbuilts(&local).unwrap()), (Value::Null, 0, vec![]));
    // what stood in its way is gone
    w.git("a", &["fetch", "-q", "origin", "main"]);
    let tip = std::fs::read_to_string(w.p("a/.git/refs/heads/main")).unwrap();
    std::fs::write(w.p("unbuilt/site-unbuilt/My_Blog.note"), json!({ "commit": tip.trim(), "why": "no answer", "at": now() - 90, "tries": 0 }).to_string()).unwrap();
    assert_eq!(said()["why"], "no answer");
    assert_eq!(start(now()), 1, "started by itself");
    assert_eq!((said(), siteapp::unbuilts(&local).unwrap()), (Value::Null, vec![]));
    let queue = Queue::at(&local.dir);
    assert!(queue.list().iter().all(|s| s.workflow == siteapp::FILE && s.event == "push" && s.branch == "main"));
    push(&own);
}
