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

    in_a_folder(&w);
    with_a_server(&w);
    push("b", "notes", "index.html", b"hello");
    assert!(site("notes", set_up("blog")).unwrap_err().contains("another repository"));
    assert_eq!(site("My_Blog", Some(json!({ "to": "mineOnly", "on": true }))).unwrap()["site"]["mineOnly"], true);
    assert!(site("My_Blog", Some(json!({ "to": "live", "id": "a".repeat(64), "hold": false }))).is_err());

    builds_and_their_logs(&w);
    started_once_it_can_be(&w);
    seen_while_it_is_built(&w);
    built_again(&w);
    assert_eq!(site("My_Blog", Some(json!({ "to": "remove" }))).unwrap()["site"], Value::Null);
    let mut c = open(&w.p("laptop")).unwrap();
    assert_eq!(sites::gone(&mut c, "My_Blog").as_deref(), Some("blog--ann"));
    // the address is free again
    assert_eq!(site("notes", set_up("blog")).unwrap()["site"]["label"], "blog--ann");
}

// a site with a server is set up with what starts it, which can be changed;
// where sites have no servers it is refused as before
fn with_a_server(w: &World) {
    let v = w.site("quiz", None).unwrap();
    assert_eq!((&v["servers"], &v["plan"]["framework"], &v["plan"]["start"]), (&json!(true), &json!("Next.js"), &json!("HOSTNAME=0.0.0.0 node server.js")));
    let set_up = |start: &str| json!({ "to": "setUp", "name": "quiz", "install": "npm install", "build": "npm run build", "output": ".commonty/site", "start": start });
    for wrong in ["a\nb", &"x".repeat(1_025)] {
        assert!(w.site("quiz", Some(set_up(wrong))).is_err(), "{wrong:?}");
    }
    let mut c = open(&w.p("laptop")).unwrap();
    let local = commonty_git::app::Local::new(&w.p("no-servers"), "ann").with_sites(Some("sites.example".into()));
    let run = |c: &mut Client, change: Option<Value>| commonty_git::siteapp::run(c, &local, "quiz", change.map(|v| serde_json::from_value(v).unwrap()));
    let v = run(&mut c, None).unwrap();
    assert_eq!(v["servers"], false);
    assert!(v["plan"]["needsServer"].as_str().unwrap().contains("next.config"));
    assert!(run(&mut c, Some(set_up("node server.js"))).unwrap_err().contains("no servers yet"));
    drop(c);

    let v = w.site("quiz", Some(set_up(" node server.js "))).unwrap();
    assert_eq!(v["site"]["start"], "node server.js");
    let file = |dir: &str| {
        w.git(dir, &["pull", "-q", "origin", "main"]);
        std::fs::read_to_string(w.p(dir).join(commonty_git::siteapp::FILE)).unwrap()
    };
    let text = file("s");
    assert!(text.contains("name: commonty-site-server") && text.contains(".next/standalone"), "{text}");
    let v = w.site("quiz", Some(json!({ "to": "start", "start": "node other.js" }))).unwrap();
    assert_eq!(v["site"]["start"], "node other.js");
    assert!(w.site("quiz", Some(json!({ "to": "start", "start": " " }))).is_err());
    assert!(w.site("My_Blog", Some(json!({ "to": "start", "start": "node x.js" }))).unwrap_err().contains("no server"));
    // the build kept in the repository is for a server: files alone would fail
    w.site("quiz", Some(json!({ "to": "remove" }))).unwrap();
    w.git("s", &["rm", "-q", "package.json"]);
    std::fs::write(w.p("s/index.html"), "hi").unwrap();
    w.git("s", &["add", "-A"]);
    w.git("s", &["commit", "-q", "-m", "files alone"]);
    w.git("s", &["push", "-q", "origin", "main"]);
    let files = json!({ "to": "setUp", "name": "quiz", "output": "." });
    assert!(w.site("quiz", Some(files)).unwrap_err().contains("delete it"));
    assert_eq!(w.site("quiz", None).unwrap()["site"], Value::Null);
}

// a site in a folder is found where the top one has none, and built there; a
// package of a workspace is installed from the lock the workspace keeps
fn in_a_folder(w: &World) {
    let files: [(&str, &[u8]); 6] = [
        ("package.json", br#"{"workspaces":["apps/*"],"scripts":{"build":"turbo run build"}}"#),
        ("package-lock.json", b"{}"),
        ("apps/web/package.json", PACKAGE),
        ("docs/index.html", b"hello"),
        ("tools/run.sh", b"true"),
        (".hidden/index.html", b"no"),
    ];
    w.git("m", &["init", "-q", "-b", "main"]);
    for (name, bytes) in files {
        std::fs::create_dir_all(w.p("m").join(name).parent().unwrap()).unwrap();
        std::fs::write(w.p("m").join(name), bytes).unwrap();
    }
    w.git("m", &["add", "-A"]);
    w.git("m", &["commit", "-q", "-m", "all"]);
    w.git("m", &["remote", "add", "origin", "commonty://ann/many"]);
    w.git("m", &["push", "-q", "origin", "main"]);
    let v = w.site("many", None).unwrap();
    assert_eq!((&v["plan"]["folder"], &v["plan"]["framework"], &v["plan"]["install"]), (&json!("apps/web"), &json!("Vite"), &json!("npm ci")));
    let folders: Vec<_> = v["plans"].as_array().unwrap().iter().map(|p| p["folder"].as_str().unwrap()).collect();
    assert_eq!(folders, ["apps/web", "docs", ""]);
    let set_up = |folder: &str| Some(json!({ "to": "setUp", "name": "many", "build": "npm run build", "folder": folder, "output": "dist" }));
    assert!(w.site("many", set_up("nowhere")).unwrap_err().contains("no folder nowhere"));
    w.site("many", set_up("/apps/web/")).unwrap();
    w.git("m", &["pull", "-q", "origin", "main"]);
    let file = std::fs::read_to_string(w.p("m").join(commonty_git::siteapp::FILE)).unwrap();
    assert!(file.contains("working-directory: \"apps/web\"") && file.contains("path: \"apps/web/dist\""), "{file}");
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
        let built = sites::Built { commit: &commit, branch: "main", pull: None, turn, now: turn, at_home: true, after: Default::default(), again: false };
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
    // the bell says what is live, and that the last build was not deployed
    let heard = || {
        let mut c = fresh_client();
        let mut local = commonty_git::app::Local::new(&w.p("appgit"), "ann");
        local.sites = Some("sites.example".into());
        let all = commonty_git::notify::list(&mut c, &local, 100);
        all["items"].as_array().unwrap().iter().filter(|i| i["by"] == "Site").map(|i| (i["what"].as_str().unwrap().to_string(), i["time"].as_u64().unwrap())).collect::<Vec<_>>()
    };
    assert_eq!(heard(), [("site not deployed".to_string(), 4_000), ("site live".to_string(), 2_000)]);
    sent("e", 5_000);
    kept("good", "e", siteapp::FILE, "success", 5_001, &[], &"a line of it\n".repeat(40_000));
    let v = seen(w);
    assert_eq!((&v["failed"], &runs(&v)[0]), (&Value::Null, &json!("good")), "a later build that worked ends it");
    assert_eq!(heard(), [("site live".to_string(), 5_000)]);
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
    let seen = || {
        let mut c = open(&w.p("laptop")).unwrap();
        c.sync().unwrap();
        local.run(&mut c, serde_json::from_value(json!({ "do": "site", "repo": "My_Blog" })).unwrap()).unwrap()["site"]["building"].clone()
    };
    assert_eq!(seen(), Value::Null);
    let push = |text: &str| {
        std::fs::write(w.p("a/word.txt"), text).unwrap();
        w.git("a", &["add", "word.txt"]);
        w.git("a", &["commit", "-q", "-m", text]);
        w.git("a", &["push", "-q", "origin", "HEAD:main"]);
        String::from_utf8(std::process::Command::new("git").arg("-C").arg(w.p("a")).args(["rev-parse", "HEAD"]).output().unwrap().stdout).unwrap().trim().to_string()
    };
    let older = push("older");

    let queue = dispatch::Queue::at(&local.dir);
    let text = std::fs::read(w.p("a").join(siteapp::FILE)).unwrap();
    let of = Repo { owner: "ann".into(), name: "My_Blog".into(), default_branch: "main".into(), public: false };
    let begin = |commit: &str, pull: Option<u64>| {
        let event = Event::push(&of, "refs/heads/main", &"0".repeat(40), commit, false, "ann", None, vec![]);
        let d = dispatch::Dispatch {
            once: None,
            repo: &of, settings: &Default::default(), account_mode: dispatch::SecretMode::Broker, who: Who { writer: true, approved: false },
            allowance_left: false, now: 10, actions: None, pull: pull.map(|number| dispatch::PullSource { number, fork: None }),
        };
        let (specs, wrong) = dispatch::dispatch(&d, &[(siteapp::FILE.into(), text.clone())], &event, &queue).unwrap();
        assert!(wrong.is_empty(), "{wrong:?}");
        specs.into_iter().next().unwrap()
    };
    begin(&older, Some(3));
    assert_eq!(seen(), Value::Null, "a pull request's build is not the site's");
    let one = begin(&older, None);
    let said = |commit: &str, summary: &str| json!({ "commit": commit, "summary": summary, "waits": true, "workflow": ".commonty/workflows/site.yml" });
    assert_eq!(seen(), said(&older, "older"));
    // of all that wait, the newest push's, in whatever order they lie; one of
    // a push that is no more in the branch is nobody's
    begin(&"8".repeat(40), None);
    for n in 1..=4 {
        let text = format!("newer {n}");
        let newer = push(&text);
        let two = begin(&newer, None);
        assert_eq!(seen(), said(&newer, &text));
        queue.take(&two.job).unwrap();
        queue.runs().report(&two, Conclusion::Success, Default::default(), &queue, 20).unwrap();
    }
    assert_eq!(seen(), said(&older, "older"));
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

    // built again when it is asked for: not beside a build that goes on, and
    // also what was built already
    let again = || local.run(&mut fresh(), serde_json::from_value(json!({ "do": "site", "repo": "My_Blog", "change": { "to": "build" } })).unwrap());
    assert!(again().unwrap_err().contains("going on"));
    let job = queue.list().into_iter().next().unwrap();
    queue.take(&job.job).unwrap();
    queue.runs().report(&job, commonty_ci_workflow::graph::Conclusion::Success, Default::default(), &queue, now()).unwrap();
    assert_eq!(again().unwrap()["site"]["building"], json!({ "commit": tip.trim(), "summary": "a build", "waits": true, "workflow": siteapp::FILE }));
    queue.take(&queue.list()[0].job).unwrap();
    push(&own);
}

// a site says how often it is built without a push, in its own workflow; a
// build that changed nothing is not one more to go back to
fn built_again(w: &World) {
    use commonty_git::{repo::Fresh, siteapp};
    let every = |e: &str| w.site("My_Blog", Some(json!({ "to": "again", "every": e })));
    let file = || {
        w.git("a", &["pull", "-q", "origin", "main"]);
        std::fs::read_to_string(w.p("a").join(siteapp::FILE)).unwrap()
    };
    let own = file();
    assert_eq!(w.site("My_Blog", None).unwrap()["site"]["again"], "never");
    assert_eq!(every("hour").unwrap()["site"]["again"], "hour");
    assert!(file().contains("  schedule:\n    - cron: '"));
    assert_eq!(every("never").unwrap()["site"]["again"], "never");
    assert_eq!(file(), own);
    // lines the member wrote are left to them
    let mine = own.replace("on:\n", "on:\n  schedule:\n    - cron: '7 * * * *'\n");
    std::fs::write(w.p("a").join(siteapp::FILE), &mine).unwrap();
    w.git("a", &["commit", "-q", "-am", "mine"]);
    w.git("a", &["push", "-q", "origin", "main"]);
    assert_eq!(w.site("My_Blog", None).unwrap()["site"]["again"], "own");
    assert!(every("day").unwrap_err().contains("a schedule of its own"));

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
        let built = sites::Built { commit: &"e".repeat(40), branch: "main", pull: None, turn, now: turn, at_home: true, after: Default::default(), again: true };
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
