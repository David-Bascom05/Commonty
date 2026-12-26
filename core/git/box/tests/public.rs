// What a visitor with no account gets from git.commonty.org beside the code
// (docs/design/git-public.md), from a made-up public repository: ann's, with
// an issue, a pull request from bob's fork, and a release. Read as anyone
// reads it: plain HTTP and stock git.
use commonty_git::app::{Action, Local};
use commonty_git::record::hex;
use commonty_git_box::names::File as NameFile;
use commonty_git_box::scan::{Scanner, Shared};
use commonty_storage::client::Client;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

struct Numbers(ed25519_dalek::SigningKey, std::sync::Mutex<u64>);

impl commonty_git::talk::Counter for Numbers {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        use ed25519_dalek::Signer;
        let mut g = self.1.lock().unwrap();
        *g += 1;
        Ok((*g, self.0.sign(&commonty_git_core::collab::number_message(rid, *g, subject)).to_bytes()))
    }
}

struct NamesMap(std::collections::BTreeMap<String, [u8; 32]>);

impl commonty_git::collabapp::Names for NamesMap {
    fn key_of(&self, username: &str) -> Option<[u8; 32]> {
        self.0.get(username).copied()
    }
    fn name_of(&self, key: &[u8; 32]) -> Option<String> {
        self.0.iter().find(|(_, k)| *k == key).map(|(n, _)| n.clone())
    }
}

// a one-pixel PNG
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDATx\x9cc\xf8\xff\xff\xff\x7f\0\t\xfb\x03\xfd\x05CE\xca\0\0\0\0IEND\xaeB`\x82";
const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"40\"><script>alert(1)</script><circle cx=\"20\" cy=\"20\" r=\"18\" fill=\"#1d5c42\"/></svg>";
const ABOUT: &str = "Tides & \"harbours\" </title><script>alert(1)</script>";

struct World {
    tmp: tempfile::TempDir,
    url: String,
    scanner: Scanner,
    ann: Local,
    bob: Local,
    names: Arc<NamesMap>,
    numbers: Arc<Numbers>,
    nk: [u8; 32],
}

impl World {
    fn p(&self, s: &str) -> PathBuf {
        self.tmp.path().join(s)
    }
    fn client(&self, who: &str) -> Client {
        Client::open(&self.p(who)).unwrap()
    }
    // git as a member's device runs it, or as anyone with none of ours
    fn git(&self, who: &str, cwd: &Path, args: &[&str]) -> (bool, String) {
        git(self.tmp.path(), who, cwd, args)
    }
    fn ok(&self, who: &str, cwd: &Path, args: &[&str]) -> String {
        let (ok, out) = self.git(who, cwd, args);
        assert!(ok, "{who}: git {args:?}: {out}");
        out
    }
    fn get(&self, path: &str) -> Got {
        get(&format!("{}{path}", self.url))
    }
    fn json_hex(&self, path: &str) -> String {
        hex(&self.get(path).body)
    }
    fn json(&self, path: &str) -> Value {
        let g = self.get(path);
        assert_eq!(g.code, 200, "{path}: {}", g.text());
        serde_json::from_slice(&g.body).unwrap()
    }
}

struct Got {
    code: u16,
    headers: std::collections::BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Got {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    fn h(&self, k: &str) -> &str {
        self.headers.get(k).map(String::as_str).unwrap_or("")
    }
}

fn get(url: &str) -> Got {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).build().into();
    let mut r = agent.get(url).call().unwrap_or_else(|e| panic!("{url}: {e}"));
    Got {
        code: r.status().as_u16(),
        headers: r.headers().iter().map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string())).collect(),
        body: r.body_mut().with_config().limit(1 << 30).read_to_vec().unwrap(),
    }
}

fn git(top: &Path, who: &str, cwd: &Path, args: &[&str]) -> (bool, String) {
    let mut path = std::env::var("PATH").unwrap_or_default();
    if let Some(b) = option_env!("CARGO_BIN_EXE_commonty-git-box") {
        path = format!("{}:{path}", Path::new(b).parent().unwrap().display());
    }
    let mut c = Command::new("git");
    c.args(args)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", path)
        .env("HOME", top.join("home"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", who)
        .env("GIT_AUTHOR_EMAIL", format!("{who}@example.org"))
        .env("GIT_COMMITTER_NAME", who)
        .env("GIT_COMMITTER_EMAIL", format!("{who}@example.org"));
    if who != "anon" {
        c.env("COMMONTY_AGENT", commonty_git_testing::agent_for(&top.join(who), who));
    }
    let o = c.output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
}

// the site's files: the real ones when COMMONTY_GIT_SITE names them, else a
// page of the same shape
fn site(top: &Path) -> PathBuf {
    if let Some(s) = std::env::var_os("COMMONTY_GIT_SITE") {
        return s.into();
    }
    let s = top.join("site-files");
    std::fs::create_dir_all(s.join("site")).unwrap();
    std::fs::create_dir_all(s.join("kit")).unwrap();
    std::fs::write(s.join("site/git.html"), "<!doctype html>\n<head>\n  <title>Git</title>\n  <script type=\"module\" src=\"/_/site/git.js\"></script>\n</head>\n").unwrap();
    std::fs::write(s.join("site/git.js"), "import { el } from \"../kit/dom.js\";\n").unwrap();
    std::fs::write(s.join("kit/dom.js"), "export const el = 1;\n").unwrap();
    s
}

fn world() -> World {
    let tmp = tempfile::TempDir::new().unwrap();
    let top = tmp.path().to_path_buf();
    let p = |s: &str| top.join(s);
    std::fs::create_dir_all(p("home")).unwrap();
    let (mut c, _) = Client::init(&p("ann"), "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();
    let ann = c.owner();
    let (mut bc, _) = Client::init(&p("bob"), "phone").unwrap();
    let space = p("box").join("o").join(hex(&bc.owner()));
    std::fs::create_dir_all(&space).unwrap();
    bc.add_box(&space, "r", "h", "box").unwrap();
    bc.sync().unwrap();
    let bob = bc.owner();
    drop(bc);

    let names_key = ed25519_dalek::SigningKey::from_bytes(&[50; 32]);
    let nk = names_key.verifying_key().to_bytes();
    std::fs::write(p("names"), format!("ann {}\nbob {}\nnames-key: {}\n", hex(&ann), hex(&bob), hex(&nk))).unwrap();

    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let shared = Arc::new(Shared::new(&p("state"), &url).with_site(Some(site(&top))).unwrap());
    let mut scanner = Scanner::new(&p("box"), shared.clone(), Box::new(NameFile::new(p("names")))).unwrap();
    l.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        tokio::runtime::Runtime::new().unwrap().block_on(async move {
            let l = tokio::net::TcpListener::from_std(l).unwrap();
            axum::serve(l, commonty_git_box::http::router(shared)).await.unwrap();
        })
    });
    let numbers = Arc::new(Numbers(names_key, std::sync::Mutex::new(0)));
    let log = Arc::new(NamesMap([("ann".to_string(), ann), ("bob".to_string(), bob)].into()));
    let app = |who: &str| Local::new(&p(&format!("{who}-git")), who).with_site(&url).with_names(log.clone()).with_counter(numbers.clone(), Some(nk));
    let (ann_app, bob_app) = (app("ann"), app("bob"));

    // ann's repository: a picture, two commits, a branch, a tag
    let g = |who: &str, cwd: &Path, args: &[&str]| {
        let (ok, out) = git(&top, who, cwd, args);
        assert!(ok, "{who}: git {args:?}: {out}");
    };
    g("ann", &top, &["init", "-q", "-b", "main", "w"]);
    let w = p("w");
    std::fs::create_dir_all(w.join("src")).unwrap();
    std::fs::write(w.join("README.md"), "# Tide clock\n\nTurns once a tide.\n\n![A clock](clock.svg)\n![A dot](dot.png)\n").unwrap();
    std::fs::write(w.join("clock.svg"), SVG).unwrap();
    std::fs::write(w.join("dot.png"), PNG).unwrap();
    std::fs::write(w.join("page.html"), "<script>alert(1)</script>\n").unwrap();
    std::fs::write(w.join("src/tide.txt"), "one\ntwo\nthree\n").unwrap();
    g("ann", &w, &["add", "-A"]);
    g("ann", &w, &["commit", "-q", "-m", "First"]);
    std::fs::write(w.join("src/tide.txt"), "one\n2\nthree\n").unwrap();
    g("ann", &w, &["commit", "-q", "-am", "Count <properly>"]);
    g("ann", &w, &["branch", "next/moon"]);
    g("ann", &w, &["tag", "v1.0"]);
    g("ann", &w, &["push", "-q", "commonty://ann/tide-clock", "main", "next/moon", "v1.0"]);
    // and one that stays private
    g("ann", &w, &["push", "-q", "commonty://ann/diary", "main"]);
    commonty_git_testing::command(&p("ann"), "ann", &["public", "tide-clock"]).unwrap();
    let mut c = Client::open(&p("ann")).unwrap();
    ann_app
        .run(&mut c, Action::Describe { repo: "tide-clock".into(), description: Some(ABOUT.into()), topics: Some(vec!["electronics".into(), "tides".into()]), default_branch: None })
        .unwrap();
    let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
    std::fs::write(p("tide.bin"), b"a release's file").unwrap();
    let asset = commonty_git::releases::upload(&mut c, "tide-clock", "tide.bin", &p("tide.bin")).unwrap();
    commonty_git::releases::publish(
        &mut c,
        "tide-clock",
        commonty_git::releases::New { tag: "v1.0".into(), name: "First tide".into(), notes: "It *turns*.".into(), draft: false, prerelease: false, assets: vec![asset], now: 1_700_000_000 },
        &fresh,
    )
    .unwrap();
    let opened = ann_app.run(&mut c, Action::NewIssue { owner: None, repo: "tide-clock".into(), title: "Slack water <b>".into(), body: "It stops for ten minutes.".into() }).unwrap();
    assert_eq!(opened["number"], 1);
    drop(c);
    scanner.scan();

    // bob, a member who is not in the repository: a comment, a fork, a pull request
    let mut bc = Client::open(&p("bob")).unwrap();
    bob_app.run(&mut bc, Action::Comment { owner: Some("ann".into()), repo: "tide-clock".into(), number: 1, text: "Here too".into() }).unwrap();
    bob_app.run(&mut bc, Action::Fork { owner: "ann".into(), repo: "tide-clock".into(), name: None }).unwrap();
    drop(bc);
    g("bob", &top, &["clone", "-q", &format!("{url}/ann/tide-clock.git"), "b"]);
    let b = p("b");
    g("bob", &b, &["checkout", "-q", "-b", "moon"]);
    std::fs::write(b.join("moon.txt"), "full\n").unwrap();
    g("bob", &b, &["add", "-A"]);
    g("bob", &b, &["commit", "-q", "-m", "Add the moon"]);
    g("bob", &b, &["push", "-q", "commonty://bob/tide-clock", "moon"]);
    scanner.scan();
    // the base moves on meanwhile: the pull request shows only its own change
    std::fs::write(w.join("later.txt"), "later\n").unwrap();
    g("ann", &w, &["add", "-A"]);
    g("ann", &w, &["commit", "-q", "-m", "Later"]);
    g("ann", &w, &["push", "-q", "commonty://ann/tide-clock", "main"]);
    scanner.scan();
    let mut bc = Client::open(&p("bob")).unwrap();
    let opened = bob_app
        .run(&mut bc, Action::NewForkPull { repo: "tide-clock".into(), title: "Draw the moon".into(), body: "Spring tides.".into(), base: "main".into(), head: "moon".into(), draft: false })
        .unwrap();
    assert_eq!(opened["number"], 2);
    drop(bc);
    scanner.scan();
    let mut c = Client::open(&p("ann")).unwrap();
    ann_app.run(&mut c, Action::Review { owner: None, repo: "tide-clock".into(), number: 2, verdict: "approve".into(), text: "Lovely".into() }).unwrap();
    drop(c);
    scanner.scan();
    World { tmp, url, scanner, ann: ann_app, bob: bob_app, names: log, numbers, nk }
}

// From the front page alone, by what each answer names: to a clone with
// stock git, a diff, a conversation, a release's file, an archive
#[test]
fn a_visitor_reaches_everything_from_the_front_page() {
    let w = world();
    let home = w.json("/api/v1/home");
    assert_eq!(home["total"], 2, "{home}");
    let names: Vec<String> = home["recent"].as_array().unwrap().iter().map(|c| format!("{}/{}", c["owner"].as_str().unwrap(), c["name"].as_str().unwrap())).collect();
    assert!(names.contains(&"ann/tide-clock".to_string()) && names.contains(&"bob/tide-clock".to_string()), "{home}");
    assert!(!home.to_string().contains("diary"));
    assert!(home["topics"].as_array().unwrap().iter().any(|t| t["name"] == "tides"));
    assert!(home["members"].as_array().unwrap().iter().any(|m| m["name"] == "ann" && m["repos"] == 1));

    let r = "/api/v1/repos/ann/tide-clock";
    let card = w.json(r);
    assert_eq!((&card["openIssues"], &card["openPulls"], &card["takes"]), (&1.into(), &1.into(), &"members".into()), "{card}");
    w.ok("anon", w.tmp.path(), &["clone", "-q", card["cloneUrl"].as_str().unwrap(), "cloned"]);
    assert!(w.p("cloned/later.txt").exists());

    // the issue and its conversation, under the names the names log gives
    let list = w.json(&format!("{r}/issues?kind=issue&state=open"));
    assert_eq!(list["items"][0]["title"], "Slack water <b>");
    let one = w.json(&format!("{r}/issues/1"));
    assert_eq!((&one["author"], &one["body"]), (&"ann".into(), &"It stops for ten minutes.".into()), "{one}");
    assert_eq!((&one["comments"][0]["author"], &one["comments"][0]["text"]), (&"bob".into(), &"Here too".into()));

    // the pull request, its review, and what it changes alone
    let pulls = w.json(&format!("{r}/issues?kind=pull&state=open"));
    assert_eq!(pulls["items"][0]["headRepo"], "bob/tide-clock");
    let pull = w.json(&format!("{r}/issues/2"));
    assert_eq!((&pull["reviews"][0]["verdict"], &pull["checks"]), (&"approve".into(), &serde_json::json!([])), "{pull}");
    let diff = w.json(&format!("{r}/issues/2/diff"));
    assert_eq!(diff["gone"], false, "{diff}");
    assert_eq!(diff["commits"].as_array().unwrap().len(), 1);
    assert_eq!(diff["commits"][0]["summary"], "Add the moon");
    let files: Vec<&str> = diff["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(files, ["moon.txt"], "the base's own changes are not the pull request's");
    assert_eq!(w.get(&format!("{r}/issues/1/diff")).code, 404);
    assert_eq!(w.get(&format!("{r}/issues/99")).code, 404);

    // a release's file
    let rel = w.json(&format!("{r}/releases"));
    assert_eq!(get(rel["releases"][0]["assets"][0]["url"].as_str().unwrap()).body, b"a release's file");

    // who wrote each line, and who wrote it all, without their addresses
    let blame = w.json(&format!("{r}/blame?path=src/tide.txt"));
    assert_eq!(blame["lines"], serde_json::json!(["one", "2", "three"]));
    let runs: Vec<(u64, &str)> = blame["runs"].as_array().unwrap().iter().map(|x| (x["start"].as_u64().unwrap(), x["summary"].as_str().unwrap())).collect();
    assert_eq!(runs, [(1, "First"), (2, "Count <properly>"), (3, "First")]);
    let who = w.json(&format!("{r}/contributors"));
    assert_eq!((&who["total"], &who["contributors"][0]["name"], &who["contributors"][0]["commits"]), (&1.into(), &"ann".into(), &3.into()), "{who}");
    assert_eq!(who["days"].as_array().unwrap().iter().map(|d| d[1].as_u64().unwrap()).sum::<u64>(), 3, "{who}");
    assert!(!who.to_string().contains("@example.org"));

    // archives of a branch (with a slash), a tag and a commit
    for (what, folder) in [("next/moon.tar.gz", "tide-clock-next-moon"), ("v1.0.tar.gz", "tide-clock-v1.0")] {
        let a = w.get(&format!("/ann/tide-clock/archive/{what}"));
        assert_eq!((a.code, a.h("cache-control")), (200, "no-store"), "{what}");
        assert_eq!(a.h("content-disposition"), format!("attachment; filename=\"{folder}.tar.gz\""));
        std::fs::write(w.p("a.tar.gz"), &a.body).unwrap();
        let o = Command::new("tar").args(["-tzf"]).arg(w.p("a.tar.gz")).output().unwrap();
        assert!(String::from_utf8_lossy(&o.stdout).contains(&format!("{folder}/src/tide.txt")), "{what}: {o:?}");
    }
    let id = blame["commit"].as_str().unwrap();
    let z = w.get(&format!("/ann/tide-clock/archive/{id}.zip"));
    assert!(z.code == 200 && z.body.starts_with(b"PK"));
    assert_eq!(w.get("/ann/tide-clock/archive/nope.zip").code, 404);
    assert_eq!(w.get("/ann/tide-clock/archive/--output=x.zip").code, 400);
    assert_eq!(w.get("/ann/tide-clock/archive/main.rar").code, 404);
}

// The whole history without every old file: contents come as they are asked
// for. A filter that would have the box walk every tree is refused
#[test]
fn a_clone_may_leave_old_contents_behind() {
    let w = world();
    let url = format!("{}/ann/tide-clock.git", w.url);
    let top = w.tmp.path();
    w.ok("anon", top, &["clone", "-q", "--no-checkout", "--filter=blob:none", &url, "thin"]);
    let count = |dir: &str| w.ok("anon", &w.p(dir), &["rev-list", "--objects", "--all", "--missing=print"]).lines().filter(|l| l.starts_with('?')).count();
    assert!(count("thin") > 0, "it came with every file");
    w.ok("anon", &w.p("thin"), &["checkout", "-q", "main"]);
    assert_eq!(std::fs::read_to_string(w.p("thin/src/tide.txt")).unwrap(), "one\n2\nthree\n");
    assert!(w.ok("anon", &w.p("thin"), &["show", "HEAD~2:src/tide.txt"]).contains("two"));
    let (ok, said) = w.git("anon", top, &["clone", "-q", "--filter=tree:0", &url, "none"]);
    assert!(!ok, "{said}");
    // the newest commit alone
    w.ok("anon", top, &["clone", "-q", "--depth", "1", &url, "one"]);
    assert_eq!(w.ok("anon", &w.p("one"), &["rev-list", "--count", "HEAD"]).trim(), "1");
}

fn star(w: &World, who: &str, owner: &str, on: Option<bool>) -> Value {
    let app = if who == "ann" { &w.ann } else { &w.bob };
    app.run(&mut w.client(who), Action::Star { owner: Some(owner.into()), repo: "tide-clock".into(), on }).unwrap()
}

// A star given in the app is counted on the page, in search and on the front
// page, listed on its giver's page unless they hide that, and gone at once
// when taken back
#[test]
fn stars_are_given_counted_hidden_and_taken_back() {
    let mut w = world();
    let r = "/api/v1/repos/ann/tide-clock";
    let of = |v: &Value| v.as_array().unwrap().iter().map(|c| format!("{}/{}", c["owner"].as_str().unwrap(), c["name"].as_str().unwrap())).collect::<Vec<_>>();
    assert_eq!(w.json(r)["stars"], 0);
    let given = star(&w, "bob", "ann", Some(true));
    // his own copy counts at once; the site has not read it yet, and it says so
    assert_eq!((&given["stars"], &given["starred"], &given["seen"]), (&1.into(), &true.into(), &false.into()), "{given}");
    // again, and from another device that saw nothing: still one
    star(&w, "bob", "ann", Some(true));
    star(&w, "ann", "ann", Some(true));
    w.scanner.scan();
    let asked = star(&w, "bob", "ann", None);
    assert_eq!((&asked["stars"], &asked["starred"], &asked["seen"], &asked["whole"]), (&2.into(), &true.into(), &true.into(), &true.into()), "{asked}");
    assert_eq!(w.json(r)["stars"], 2);
    assert_eq!(star(&w, "ann", "ann", None)["stars"], 2);
    let home = w.json("/api/v1/home");
    assert_eq!(of(&home["starred"]), ["ann/tide-clock"], "{home}");
    let found = w.json("/api/v1/search/repos?q=tide&sort=stars");
    assert_eq!((&found["hits"][0]["owner"], &found["hits"][0]["stars"]), (&"ann".into(), &2.into()), "{found}");
    assert_eq!(of(&w.json("/api/v1/users/bob/stars")), ["ann/tide-clock"]);
    // an app from before stars never fetches them among the conversations
    assert_eq!(w.json(&format!("{r}/stars"))["batches"].as_array().unwrap().len(), 2);
    let talk = w.json(&format!("{r}/talk"));
    let stars = w.json(&format!("{r}/stars")).to_string();
    assert!(talk["batches"].as_array().unwrap().iter().all(|b| !stars.contains(&w.json_hex(&format!("{r}/talk/{}", b.as_str().unwrap())))));

    // his list hidden: the count stays, his page says nothing
    let kept = w.bob.run(&mut w.client("bob"), Action::Stars { show: Some(false), tell: None }).unwrap();
    assert_eq!((&kept["shown"], &kept["repos"][0]["owner"], &kept["left"]), (&false.into(), &"ann".into(), &1.into()), "{kept}");
    // the star given before follows by itself, once the site answers
    let away = Local::new(&w.p("bob-git"), "bob").with_site("http://127.0.0.1:1").with_names(w.names.clone());
    assert_eq!(commonty_git::stars::left(&away).unwrap(), [("ann".to_string(), "tide-clock".to_string())]);
    commonty_git::stars::go_on(&mut w.client("bob"), &away, "ann", "tide-clock").unwrap_err();
    assert_eq!(commonty_git::stars::left(&w.bob).unwrap().len(), 1);
    commonty_git::stars::go_on(&mut w.client("bob"), &w.bob, "ann", "tide-clock").unwrap();
    assert!(commonty_git::stars::left(&w.bob).unwrap().is_empty());
    w.scanner.scan();
    assert_eq!(w.json(r)["stars"], 2);
    assert!(of(&w.json("/api/v1/users/bob/stars")).is_empty());

    // ann hears of it only once she asks to
    let heard = |w: &World| {
        let n = w.ann.run(&mut w.client("ann"), Action::Notifications { most: None }).unwrap();
        n["items"].as_array().unwrap().iter().filter(|i| i["what"] == "starred").map(|i| i["by"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert!(heard(&w).is_empty());
    w.ann.run(&mut w.client("ann"), Action::Stars { show: None, tell: Some(true) }).unwrap();
    assert_eq!(heard(&w), ["bob"]);

    let back = star(&w, "bob", "ann", Some(false));
    assert_eq!((&back["stars"], &back["starred"]), (&1.into(), &false.into()), "{back}");
    w.scanner.scan();
    assert_eq!(w.json(r)["stars"], 1);
    assert_eq!(w.bob.run(&mut w.client("bob"), Action::Stars { show: None, tell: None }).unwrap()["repos"], serde_json::json!([]));
}

// What a box may try: a star nobody gave, one given for another repository,
// one mixed with other records; and one it leaves out, which its giver sees
#[test]
fn a_star_nobody_gave_never_counts_and_one_left_out_is_noticed() {
    use commonty_git_core::collab::{Body, Field, Set};
    let mut w = world();
    star(&w, "bob", "ann", Some(true));
    w.scanner.scan();
    let (ann, bob) = (w.client("ann").owner(), w.client("bob").owner());
    let served = w.json("/api/v1/repos/ann/tide-clock/stars");
    let real = commonty_git::repo::locate(&mut w.client("ann"), "tide-clock").0.unwrap().1.rid.unwrap();
    let body = |seq| Body::Set(Set { thread: 0, field: Field::Star, key: vec![], seq, value: vec![1] });
    let bk = w.client("bob").device_key();
    let seal = |rid: &[u8; 16], who: &[u8; 32], recs: &[Body]| commonty_git::talk::seal(rid, who, false, bk.as_ref(), 1, None, recs).unwrap();
    let space = w.p("box").join("o").join(hex(&bob)).join(commonty_git::talk::theirs(&ann, "tide-clock")).join("talk");
    let put = |b: &[u8]| std::fs::write(space.join(hex(&commonty_git::record::id_of(b))), b).unwrap();
    // in ann's name but signed by bob, for another repository's id, and mixed
    let bad = [seal(&real, &ann, &[body(1)]), seal(&[9; 16], &bob, &[body(2)]), seal(&real, &bob, &[body(2), Body::Comment { thread: 1, text: b"x".to_vec() }])];
    bad.iter().for_each(|b| put(b));
    w.scanner.scan();
    assert_eq!(w.json("/api/v1/repos/ann/tide-clock")["stars"], 1);
    assert_eq!(w.json("/api/v1/repos/ann/tide-clock/issues/1")["comments"].as_array().unwrap().len(), 1);

    // a box that serves what it likes: a stand-in site answering for ann's
    // repository, with those batches among the stars, then with none at all
    let accounts = served["accounts"].clone();
    let with = |b: &[&[u8]]| serde_json::json!({ "total": 99, "batches": b.iter().map(|b| hex(b)).collect::<Vec<_>>(), "accounts": accounts, "more": false });
    let good = served["batches"][0].as_str().unwrap();
    let mut lies = with(&[&bad[0], &bad[1], &bad[2]]);
    lies["batches"].as_array_mut().unwrap().push(good.into());
    for (answer, count, seen) in [(lies, 1, true), (with(&[]), 1, false)] {
        let app = Local::new(&w.p("bob-git2"), "bob").with_site(&stand_in(&w.url, answer)).with_names(w.names.clone()).with_counter(w.numbers.clone(), Some(w.nk));
        let v = app.run(&mut w.client("bob"), Action::Star { owner: Some("ann".into()), repo: "tide-clock".into(), on: None }).unwrap();
        assert_eq!((&v["stars"], &v["seen"], &v["starred"]), (&count.into(), &seen.into(), &true.into()), "{v}");
    }
}

// An account proves itself: a site may make up as many as it likes. Only
// those the names log knows are counted, whichever answer they came in
#[test]
fn stars_of_accounts_nobody_has_never_count() {
    use commonty_git_core::collab::{Body, Field, Set};
    let mut w = world();
    star(&w, "bob", "ann", Some(true));
    w.scanner.scan();
    let mut answer = w.json("/api/v1/repos/ann/tide-clock/stars");
    let rid = commonty_git::repo::locate(&mut w.client("ann"), "tide-clock").0.unwrap().1.rid.unwrap();
    for i in 0..3 {
        let who = format!("made-up{i}");
        let (mut c, _) = Client::init(&w.p(&who), "phone").unwrap();
        let space = w.p(&format!("{who}-box"));
        std::fs::create_dir_all(&space).unwrap();
        c.add_box(&space, "r", "h", "box").unwrap();
        c.sync().unwrap();
        let rec = Body::Set(Set { thread: 0, field: Field::Star, key: vec![], seq: 1, value: vec![1] });
        let b = commonty_git::talk::seal(&rid, &c.owner(), false, c.device_key().as_ref(), 1, None, &[rec]).unwrap();
        let account = std::fs::read(space.join(commonty_storage::account::ACCOUNT)).unwrap();
        answer["accounts"][hex(&c.owner())] = hex(&account).into();
        answer["batches"].as_array_mut().unwrap().push(hex(&b).into());
        // and a box that holds such an account's space counts it no more
        let there = w.p("box").join("o").join(hex(&c.owner()));
        let talk = there.join(commonty_git::talk::theirs(&w.client("ann").owner(), "tide-clock")).join("talk");
        std::fs::create_dir_all(&talk).unwrap();
        std::fs::write(there.join(commonty_storage::account::ACCOUNT), &account).unwrap();
        std::fs::write(talk.join(hex(&commonty_git::record::id_of(&b))), &b).unwrap();
    }
    let site = stand_in(&w.url, answer);
    let of = |names: Arc<NamesMap>| {
        let app = Local::new(&w.p("bob-git3"), "bob").with_site(&site).with_names(names).with_counter(w.numbers.clone(), Some(w.nk));
        app.run(&mut w.client("bob"), Action::Star { owner: Some("ann".into()), repo: "tide-clock".into(), on: None }).unwrap()
    };
    assert_eq!(of(w.names.clone())["stars"], 1);
    w.scanner.scan();
    assert_eq!(w.json("/api/v1/repos/ann/tide-clock")["stars"], 1);
}

// One member's records never crowd out the others': a batch of many is not
// taken, and of a star changed again and again only the newest is served
#[test]
fn a_member_has_one_small_star_whatever_they_write() {
    use commonty_git_core::collab::{Body, Field, Set};
    let mut w = world();
    star(&w, "ann", "ann", Some(true));
    let (ann, bob) = (w.client("ann").owner(), w.client("bob").owner());
    let rid = commonty_git::repo::locate(&mut w.client("ann"), "tide-clock").0.unwrap().1.rid.unwrap();
    let rec = |seq, v| Body::Set(Set { thread: 0, field: Field::Star, key: vec![], seq, value: vec![v] });
    let bk = w.client("bob").device_key();
    let space = w.p("box").join("o").join(hex(&bob)).join(commonty_git::talk::theirs(&ann, "tide-clock")).join("talk");
    std::fs::create_dir_all(&space).unwrap();
    let put = |time, recs: &[Body]| {
        let b = commonty_git::talk::seal(&rid, &bob, false, bk.as_ref(), time, None, recs).unwrap();
        std::fs::write(space.join(hex(&commonty_git::record::id_of(&b))), &b).unwrap();
        hex(&b)
    };
    // well formed, signed, and as full as a batch may be
    for t in 0..10 {
        put(t, &(1..=100).cycle().take(1000).map(|n| rec(n, 1)).collect::<Vec<_>>());
    }
    let ones: Vec<String> = (1..=30).map(|n| put(100 + n, &[rec(n, 1 + (n % 2) as u8)])).collect();
    let newest = &ones[29];
    // as many looks as it takes to see every batch, and one more
    for _ in 0..3 {
        w.scanner.scan();
    }
    let v = w.json("/api/v1/repos/ann/tide-clock/stars");
    let batches: Vec<&str> = v["batches"].as_array().unwrap().iter().map(|b| b.as_str().unwrap()).collect();
    assert_eq!((batches.len(), batches.contains(&newest.as_str()), &v["total"]), (2, true, &2.into()), "{}", v.to_string().len());
    // taken back, the older ones do not come up again
    put(200, &[rec(31, 0)]);
    w.scanner.scan();
    w.scanner.scan();
    assert_eq!(w.json("/api/v1/repos/ann/tide-clock")["stars"], 1);
}

// A page ends at so many bytes too, every member's star is in one of them,
// and one whose account alone would fill a page is in none
#[test]
fn pages_of_stars_fit_what_an_app_reads() {
    use commonty_git_box::talk::{Talk, MOST_STARS_ANSWER};
    let key = |i: usize| -> [u8; 32] { *blake3::hash(&i.to_le_bytes()).as_bytes() };
    let mut accounts = std::collections::BTreeMap::new();
    let mut stars = Vec::new();
    for i in 0..500 {
        let len = if i == 7 { MOST_STARS_ANSWER } else if i % 50 == 0 { 100_000 } else { 400 };
        accounts.insert(hex(&key(i)), vec![0; len]);
        stars.push((hex(&key(i)), key(i)));
    }
    let t = Talk { stars: Arc::new(stars), accounts: Arc::new(accounts), ..Default::default() };
    let (mut seen, mut page) = (std::collections::BTreeSet::new(), 1);
    loop {
        let (l, more) = t.stars_page(page);
        assert!(!l.is_empty() && l.len() <= commonty_git::stars::PAGE);
        let size: usize = l.iter().map(|(_, k)| 2 * (commonty_git_box::talk::MOST_STAR + t.accounts[&hex(k)].len()) + 80).sum();
        assert!(size < commonty_git::collabapp::MOST_ANSWER, "{size}");
        seen.extend(l.iter().map(|s| s.1));
        if !more {
            break;
        }
        page += 1;
    }
    assert_eq!((seen.len(), seen.contains(&key(7))), (499, false));
    assert!(t.stars_page(page + 1).0.is_empty() && t.stars_page(usize::MAX).0.is_empty());
}

// The stars are among the work one visitor may ask for at once
#[test]
fn stars_wait_for_a_visitor_s_other_work() {
    let w = world();
    let d = w.p("w");
    let big: Vec<u8> = (0..1_500_000u64).flat_map(|i| *blake3::hash(&i.to_le_bytes()).as_bytes()).collect();
    std::fs::write(d.join("big.bin"), big).unwrap();
    w.ok("ann", &d, &["add", "-A"]);
    w.ok("ann", &d, &["commit", "-q", "-m", "Large"]);
    w.ok("ann", &d, &["push", "-q", "commonty://ann/tide-clock", "main"]);
    let mut w = w;
    w.scanner.scan();
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let ask = |path: &str, who: &str| agent.get(format!("{}/{path}", w.url)).header("cf-connecting-ip", who).call().unwrap();
    let stars = |who: &str| ask("api/v1/repos/ann/tide-clock/stars", who).status().as_u16();
    assert_eq!(stars("203.0.113.1"), 200);
    // two archives begun and not read
    let held = [ask("ann/tide-clock/archive/main.zip", "203.0.113.1"), ask("ann/tide-clock/archive/main.zip", "203.0.113.1")];
    assert!(held.iter().all(|h| h.status() == 200), "{held:?}");
    assert_eq!((stars("203.0.113.1"), stars("203.0.113.2")), (503, 200));
    drop(held);
}

// Only the site's own word that a repository is not there ends a wait for
// it: not a page of something in between, nor a fault with that number in it
#[test]
fn only_the_site_says_a_repository_is_gone() {
    let mut w = world();
    star(&w, "bob", "ann", Some(true));
    w.scanner.scan();
    w.bob.run(&mut w.client("bob"), Action::Stars { show: Some(false), tell: None }).unwrap();
    let go = |site: &str| {
        let app = Local::new(&w.p("bob-git"), "bob").with_site(site).with_names(w.names.clone()).with_counter(w.numbers.clone(), Some(w.nk));
        let r = commonty_git::stars::go_on(&mut w.client("bob"), &app, "ann", "tide-clock");
        (r.is_ok(), commonty_git::stars::left(&app).unwrap().len())
    };
    let none = "{\"error\":\"no such public repository\"}";
    assert_eq!(go(&says(true, 404, "<h1>404 Not Found</h1>")), (false, 1));
    assert_eq!(go(&says(true, 500, "{\"error\":\"404\"}")), (false, 1));
    // a box before its first look knows of no repository
    assert_eq!(go(&says(false, 404, none)), (false, 1));
    assert_eq!(go(&says(true, 404, none)), (true, 0));
}

fn says(ready: bool, code: u16, body: &'static str) -> String {
    let health = move || async move { axum::Json(serde_json::json!({ "ready": ready })) };
    serve_app(axum::Router::new().route("/api/v1/health", axum::routing::get(health)).fallback(move || async move { (axum::http::StatusCode::from_u16(code).unwrap(), body) }))
}

fn serve_app(app: axum::Router) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    l.set_nonblocking(true).unwrap();
    std::thread::spawn(move || tokio::runtime::Runtime::new().unwrap().block_on(async move {
        axum::serve(tokio::net::TcpListener::from_std(l).unwrap(), app).await.unwrap();
    }));
    url
}

fn cards(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|c| format!("{}/{}", c["owner"].as_str().unwrap(), c["name"].as_str().unwrap())).collect()
}

impl World {
    // what a visitor reads on bob's page, after the box looked again
    fn bobs_page(&mut self) -> Vec<String> {
        self.scanner.scan();
        cards(&self.json("/api/v1/users/bob/stars"))
    }

    // ann gives `repo` a new name, and the site keeps the stars it had: under
    // the new name, as their writers signed them
    fn renamed(&mut self, repo: &str, to: &str) {
        self.ann.run(&mut self.client("ann"), Action::Rename { repo: repo.into(), to: to.into() }).unwrap();
        let kept = self.p("state/kept/o").join(hex(&self.names.0["ann"])).join("git/pub");
        std::fs::create_dir_all(kept.join(to).join("talk")).unwrap();
        for f in std::fs::read_dir(kept.join(repo).join("talk")).unwrap() {
            let f = f.unwrap();
            std::fs::copy(f.path(), kept.join(to).join("talk").join(f.file_name())).unwrap();
        }
    }

    fn bob_stars(&self, repo: &str, on: Option<bool>) -> Value {
        self.bob.run(&mut self.client("bob"), Action::Star { owner: Some("ann".into()), repo: repo.into(), on }).unwrap()
    }

    fn bob_hides(&self) {
        assert_eq!(self.bob.run(&mut self.client("bob"), Action::Stars { show: Some(false), tell: None }).unwrap()["shown"], false);
    }

    // one round of what the app does behind the window once the list is hidden
    fn follow(&self, app: &Local) {
        commonty_git::stars::also(app, &commonty_git::stars::shown(app).unwrap()).unwrap();
        for (o, r) in commonty_git::stars::left(app).unwrap() {
            commonty_git::stars::go_on(&mut self.client("bob"), app, &o, &r).unwrap();
        }
    }

    // bob's own list, in his app
    fn bobs_list(&self) -> Vec<String> {
        cards(&self.bob.run(&mut self.client("bob"), Action::Stars { show: None, tell: None }).unwrap()["repos"])
    }
}

// A starred repository gets a new name, and the site shows the star there: a
// list hidden after that is hidden there too, and the member's own list says
// the new name
#[test]
fn a_hidden_list_hides_stars_under_a_new_name_too() {
    let mut w = world();
    star(&w, "bob", "ann", Some(true));
    assert_eq!(w.bobs_page(), ["ann/tide-clock"]);
    w.renamed("tide-clock", "tide-hour");
    assert_eq!(w.bobs_page(), ["ann/tide-hour"]);
    w.bob_hides();
    w.follow(&w.bob);
    assert_eq!(w.bobs_page(), [""; 0]);
    // the count stays, and it is still his
    assert_eq!(w.json("/api/v1/repos/ann/tide-hour")["stars"], 1);
    assert_eq!(w.bob_stars("tide-hour", None)["starred"], true);
    assert_eq!(w.bobs_list(), ["ann/tide-hour"]);
}

// Taken back under the new name, it is gone from the page and from the
// member's own list, whose entry had the old one. The site leaves the star
// out of what it serves: the app still knows how often it changed, and does
// not begin again at the first change, which no box would take for newer
#[test]
fn a_star_is_taken_back_under_a_new_name() {
    let mut w = world();
    star(&w, "bob", "ann", Some(true));
    w.scanner.scan();
    w.renamed("tide-clock", "tide-hour");
    assert_eq!(w.bobs_page(), ["ann/tide-hour"]);
    let silent = Local::new(&w.p("bob-git"), "bob").with_site(&stand_in(&w.url, serde_json::json!({ "total": 0, "batches": [], "accounts": {}, "more": false }))).with_names(w.names.clone());
    let back = silent.run(&mut w.client("bob"), Action::Star { owner: Some("ann".into()), repo: "tide-hour".into(), on: Some(false) }).unwrap();
    assert_eq!(back["starred"], false, "{back}");
    assert_eq!(w.bobs_page(), [""; 0]);
    assert_eq!(w.json("/api/v1/repos/ann/tide-hour")["stars"], 0);
    assert_eq!(w.bobs_list(), [""; 0]);
}

// Another repository of ann's takes the old name, and bob stars it too. What
// cannot be read of his stars may be that one: his list keeps it
#[test]
fn a_star_that_cannot_be_read_stays_in_the_list() {
    let mut w = world();
    star(&w, "bob", "ann", Some(true));
    w.scanner.scan();
    w.renamed("tide-clock", "tide-hour");
    let talk = w.p("box/o").join(hex(&w.names.0["bob"])).join("git/talk").join(hex(&w.names.0["ann"])).join("tide-clock/talk");
    let there = || std::fs::read_dir(&talk).unwrap().map(|f| f.unwrap().path()).collect::<std::collections::BTreeSet<_>>();
    let first = there();
    w.ann.run(&mut w.client("ann"), Action::Create { repo: "tide-clock".into(), description: String::new(), public: true }).unwrap();
    w.scanner.scan();
    w.bob_stars("tide-clock", Some(true));
    let second: Vec<_> = there().difference(&first).cloned().collect();
    assert_eq!(second.len(), 1);
    std::fs::write(&second[0], b"harmed").unwrap();
    w.bob_stars("tide-hour", Some(false));
    assert_eq!(w.bobs_list(), ["ann/tide-clock"]);
}

// Private while the list was hidden, and public again: the site knew nothing
// of it when it was asked, and is asked again
#[test]
fn a_star_on_a_repository_private_for_a_while_is_hidden_when_it_is_back() {
    let mut w = world();
    star(&w, "bob", "ann", Some(true));
    assert_eq!(w.bobs_page(), ["ann/tide-clock"]);
    let see = |w: &mut World, public: bool| {
        w.ann.run(&mut w.client("ann"), Action::Visibility { repo: "tide-clock".into(), public }).unwrap();
        w.scanner.scan();
    };
    see(&mut w, false);
    w.bob_hides();
    w.follow(&w.bob);
    assert!(commonty_git::stars::left(&w.bob).unwrap().is_empty());
    see(&mut w, true);
    w.follow(&w.bob);
    assert_eq!(w.bobs_page(), [""; 0]);
}

// The site names only so many of a member's stars at once: it is asked again
// until it shows none
#[test]
fn a_hidden_list_is_hidden_past_what_the_site_names_at_once() {
    let mut w = world();
    w.ann.run(&mut w.client("ann"), Action::Visibility { repo: "diary".into(), public: true }).unwrap();
    w.ann.run(&mut w.client("ann"), Action::Star { owner: None, repo: "diary".into(), on: Some(true) }).unwrap();
    w.scanner.scan();
    for r in ["tide-clock", "diary"] {
        w.bob_stars(r, Some(true));
    }
    w.scanner.scan();
    w.renamed("tide-clock", "tide-hour");
    w.renamed("diary", "notes");
    assert_eq!(w.bobs_page().len(), 2);
    let short = Local::new(&w.p("bob-git"), "bob").with_site(&only_first(&w.url)).with_names(w.names.clone()).with_counter(w.numbers.clone(), Some(w.nk));
    w.bob_hides();
    w.follow(&short);
    assert_eq!(w.bobs_page().len(), 1);
    w.follow(&short);
    assert_eq!(w.bobs_page(), [""; 0]);
}

// the real box, but naming one repository of a member's stars at most
fn only_first(real: &str) -> String {
    let real = real.to_string();
    serve_app(axum::Router::new().fallback(move |r: axum::extract::Request| {
        let real = real.clone();
        async move {
            tokio::task::spawn_blocking(move || {
                use axum::response::IntoResponse;
                let g = get(&format!("{real}{}", r.uri()));
                let body = if r.uri().path() == "/api/v1/users/bob/stars" {
                    let all: Vec<Value> = serde_json::from_slice(&g.body).unwrap();
                    serde_json::to_vec(&all[..all.len().min(1)]).unwrap()
                } else {
                    g.body
                };
                (axum::http::StatusCode::from_u16(g.code).unwrap(), body).into_response()
            })
            .await
            .unwrap()
        }
    }))
}

// the real box, but for a repository's stars: `answer`
fn stand_in(real: &str, answer: Value) -> String {
    use axum::{extract::Request, response::IntoResponse};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    l.set_nonblocking(true).unwrap();
    let real = real.to_string();
    std::thread::spawn(move || {
        tokio::runtime::Runtime::new().unwrap().block_on(async move {
            let l = tokio::net::TcpListener::from_std(l).unwrap();
            let app = axum::Router::new().fallback(move |r: Request| {
                let (real, answer) = (real.clone(), answer.clone());
                async move {
                    if r.uri().path().ends_with("/stars") {
                        return answer.to_string().into_response();
                    }
                    let at = format!("{real}{}", r.uri());
                    tokio::task::spawn_blocking(move || get(&at).body).await.unwrap().into_response()
                }
            });
            axum::serve(l, app).await.unwrap();
        })
    });
    url
}

// Each address has its own title and preview, with all a member wrote kept
// as text; feeds, robots and the sitemap name what is public
#[test]
fn pages_say_what_they_are_and_nothing_written_becomes_markup() {
    let w = world();
    let page = |path: &str| {
        let g = w.get(path);
        (g.code, g.text())
    };
    let (code, html) = page("/ann/tide-clock");
    assert_eq!(code, 200);
    assert!(html.contains("<title>ann/tide-clock: Tides &amp; &quot;harbours&quot; &lt;/title&gt;&lt;script&gt;"), "{html}");
    assert!(!html.contains("<script>alert"), "{html}");
    assert!(html.contains("<meta property=\"og:description\" content=\"Tides &amp; &quot;"));
    assert!(html.contains("href=\"/ann/tide-clock/releases.atom\""));
    let (_, html) = page("/ann/tide-clock/issues/1");
    assert!(html.contains("<title>Slack water &lt;b&gt; · issue #1 in ann/tide-clock · Commonty Git</title>"), "{html}");
    assert!(html.contains("content=\"It stops for ten minutes.\""));
    let (_, html) = page("/ann/tide-clock/pull/2");
    assert!(html.contains("Draw the moon · pull request #2"));
    assert!(page("/ann").1.contains("<title>ann · Commonty Git</title>"));
    assert!(page("/").1.contains("<title>Commonty Git: public repositories</title>"));
    assert!(page("/search?q=%3Cscript%3E").1.contains("noindex"));

    // a clone address opened in a browser is the repository's page, and
    // never a way to another site
    let g = w.get("/ann/tide-clock.git");
    assert_eq!((g.code, g.h("location")), (302, "/ann/tide-clock"));
    for bad in ["//evil.example/x.git", "/%5Cevil.example/x.git", "/a%0d%0ab/x.git", "/ann/a/b.git"] {
        let g = w.get(bad);
        assert_eq!((g.code, g.h("location")), (404, ""), "{bad}");
    }

    let feed = w.get("/ann/tide-clock/commits.atom");
    assert!(feed.h("content-type").starts_with("application/atom+xml"));
    assert!(feed.text().contains("<title>Count &lt;properly&gt;</title>"), "{}", feed.text());
    assert_eq!(feed.text().matches("<entry>").count(), 3);
    let feed = w.get("/ann/tide-clock/releases.atom").text();
    assert!(feed.contains("<title>First tide</title>") && feed.contains("<updated>2023-11-14T22:13:20Z</updated>"), "{feed}");
    assert!(w.get("/robots.txt").text().contains(&format!("Sitemap: {}/sitemap.xml", w.url)));
    let map = w.get("/sitemap.xml").text();
    assert!(map.contains(&format!("<loc>{}/ann/tide-clock</loc>", w.url)) && !map.contains("diary"), "{map}");
}

// The page's files are kept for good under an address that holds their hash,
// and by no one under another
#[test]
fn the_pages_files_are_kept_by_their_hash() {
    let w = world();
    let html = w.get("/").text();
    let src = html.split("src=\"").nth(1).and_then(|s| s.split('"').next()).unwrap().to_string();
    assert!(src.starts_with("/_/v-") && src.ends_with("/site/git.js"), "{src}");
    assert!(html.contains("rel=\"modulepreload\"") && html.contains("/kit/dom.js\""), "{html}");
    let g = w.get(&src);
    assert_eq!((g.code, g.h("cache-control")), (200, "public, max-age=31536000, immutable"));
    for other in ["/_/site/git.js", "/_/v-0000000000000000/site/git.js"] {
        let g = w.get(other);
        assert_eq!((g.code, g.h("cache-control")), (200, "no-cache"), "{other}");
    }
    for bad in ["/_/v-x/../../names", "/_/v-x/%2e%2e/%2e%2e/names", "/_/v-x//etc/passwd"] {
        assert_eq!(w.get(bad).code, 404, "{bad}");
    }
    assert!(w.get("/").h("content-security-policy").contains("script-src 'self'"));
    let sent = w.get("/").headers;
    assert!(!sent.keys().any(|name| name.contains("cookie")), "{sent:?}");
}

// Nothing of a repository runs on this origin: pictures and raw files are
// downloads in a sandbox, and what is not a picture is not sent as one
#[test]
fn a_repositorys_files_run_nothing_here() {
    let w = world();
    let r = "/api/v1/repos/ann/tide-clock";
    for (path, kind) in [("clock.svg", "image/svg+xml"), ("dot.png", "image/png")] {
        let g = w.get(&format!("{r}/image?path={path}"));
        assert_eq!((g.code, g.h("content-type"), g.h("content-disposition")), (200, kind, "attachment"), "{path}");
        assert_eq!(g.h("content-security-policy"), "sandbox; default-src 'none'");
        assert_eq!((g.h("x-content-type-options"), g.h("cache-control")), ("nosniff", "no-store"));
    }
    assert_eq!(w.get(&format!("{r}/image?path=page.html")).code, 415);
    let g = w.get(&format!("{r}/raw?path=page.html"));
    assert_eq!((g.h("content-type"), g.h("content-security-policy")), ("text/plain; charset=utf-8", "sandbox; default-src 'none'"));
}

// Whoever pushes over HTTPS is told where pushing is done, in git's own
// output, in the same words for a repository that is not there
#[test]
fn a_push_over_https_is_told_where_to_go() {
    let w = world();
    let say = |name: &str| {
        let (ok, out) = w.git("anon", &w.p("w"), &["push", &format!("{}/{name}.git", w.url), "main"]);
        assert!(!ok);
        out.replace(name, "NAME")
    };
    let there = say("ann/tide-clock");
    assert!(there.contains("remote: This address is for cloning and fetching only."), "{there}");
    assert!(there.contains("commonty://NAME") && there.contains("fork it in the Commonty app"), "{there}");
    assert_eq!(there, say("ann/diary"));
    assert_eq!(there, say("nobody/nothing"));
}

// A commit no branch or tag reaches any more (a secret taken back) is not in
// an archive, a blame, a picture or a pull request's diff
#[test]
fn what_nothing_reaches_is_not_read_by_its_id() {
    let mut w = world();
    let old = w.ok("bob", &w.p("b"), &["rev-parse", "HEAD"]).trim().to_string();
    let r = "/api/v1/repos/bob/tide-clock";
    assert_eq!(w.get(&format!("/bob/tide-clock/archive/{old}.zip")).code, 200);
    w.ok("bob", &w.p("b"), &["push", "-q", "commonty://bob/tide-clock", ":moon"]);
    w.scanner.scan();
    for path in [
        format!("/bob/tide-clock/archive/{old}.zip"),
        format!("{r}/blame?ref={old}&path=moon.txt"),
        format!("{r}/image?ref={old}&path=dot.png"),
        format!("{r}/commit/{old}"),
        // nor by the original's name
        format!("/ann/tide-clock/archive/{old}.zip"),
    ] {
        assert_eq!(w.get(&path).code, 404, "{path}");
    }
    let d = w.json("/api/v1/repos/ann/tide-clock/issues/2/diff");
    assert_eq!((&d["gone"], d["files"].as_array().unwrap().len()), (&true.into(), 0), "{d}");
}

// A repository gone private is nowhere, and its addresses answer as those of
// one that never was
#[test]
fn a_repository_gone_private_leaves_no_trace() {
    let mut w = world();
    let mut c = w.client("ann");
    w.ann.run(&mut c, Action::Visibility { repo: "tide-clock".into(), public: false }).unwrap();
    drop(c);
    w.scanner.scan();
    for path in ["/api/v1/home", "/sitemap.xml", "/api/v1/search/repos?q=", "/api/v1/users/ann/repos", "/"] {
        let t = w.get(path).text();
        assert!(!t.contains("ann/tide-clock") && !t.contains("\"ann\""), "{path}: {t}");
    }
    for rest in ["", "/issues/1", "/pull/2", "/commits.atom", "/releases.atom", "/archive/main.zip", "/blob/README.md", "/info/refs?service=git-upload-pack"] {
        let (was, never) = (w.get(&format!("/ann/tide-clock{rest}")), w.get(&format!("/ann/never-was{rest}")));
        assert_eq!((was.code, was.text()), (never.code, never.text()), "{rest}");
        assert_eq!(was.code, 404, "{rest}");
    }
    // nor does ann, with nothing public left
    assert_eq!(w.get("/ann").code, 404);
    for rest in ["", "/issues", "/issues/1", "/issues/2/diff", "/blame?path=README.md", "/contributors", "/image?path=dot.png"] {
        assert_eq!(w.get(&format!("/api/v1/repos/ann/tide-clock{rest}")).code, 404, "{rest}");
    }
}

// An issue whose number the counter never gave (signed by its writer, but
// with a ticket of their own making) is not shown
#[test]
fn a_number_nobody_gave_is_not_shown() {
    use commonty_git::talk::{self, Place};
    use commonty_git_core::collab::{Body, Kind};
    let mut w = world();
    let mut c = w.client("bob");
    let list = w.json("/api/v1/repos/ann/tide-clock/talk");
    let bytes = |s: &str| -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect() };
    let rid: [u8; 16] = bytes(list["rid"].as_str().unwrap()).try_into().unwrap();
    let ann: [u8; 32] = bytes(list["owner"].as_str().unwrap()).try_into().unwrap();
    let mine = Numbers(ed25519_dalek::SigningKey::from_bytes(&[51; 32]), std::sync::Mutex::new(6));
    let me = c.owner();
    let open = talk::numbered(&mine, &rid, &me, Kind::Issue, "Number seven", "Made up", None).unwrap();
    let b = talk::seal(&rid, &me, false, c.device_key().as_ref(), 20, None, &[Body::Open(open)]).unwrap();
    talk::store(&mut c, "tide-clock", &Place::Theirs { owner: ann }, &b).unwrap();
    drop(c);
    w.scanner.scan();
    assert_eq!(w.get("/api/v1/repos/ann/tide-clock/issues/7").code, 404);
    assert_eq!(w.get("/ann/tide-clock/issues/7").code, 404);
    assert!(!w.json("/api/v1/repos/ann/tide-clock/issues").to_string().contains("Number seven"));
    // one the counter numbered is
    let mut c = w.client("bob");
    let n = w.bob.run(&mut c, Action::NewIssue { owner: Some("ann".into()), repo: "tide-clock".into(), title: "A real one".into(), body: String::new() }).unwrap()["number"].as_u64().unwrap();
    drop(c);
    w.scanner.scan();
    assert_eq!(w.json(&format!("/api/v1/repos/ann/tide-clock/issues/{n}"))["title"], "A real one");
}

// What the owner hid, a comment or a whole issue, is sent to no visitor, nor
// written into the page's preview
#[test]
fn what_the_owner_hid_is_not_sent() {
    use commonty_git::talk::{self, Place};
    use commonty_git_core::collab::{Body, Field, Set};
    let mut w = world();
    let at = "/api/v1/repos/ann/tide-clock/issues/1";
    let before = w.json(at);
    assert_eq!((&before["body"], &before["comments"][0]["text"]), (&"It stops for ten minutes.".into(), &"Here too".into()));
    assert!(w.get("/ann/tide-clock/issues/1").text().contains("It stops for ten minutes."));
    let mut c = w.client("ann");
    let key = before["comments"][0]["id"].as_str().unwrap().to_string();
    w.ann.run(&mut c, Action::SetIssue { owner: None, repo: "tide-clock".into(), number: 1, field: "hide".into(), key, value: String::new() }).unwrap();
    let list = w.json("/api/v1/repos/ann/tide-clock/talk");
    let rid: [u8; 16] = (0..16).map(|i| u8::from_str_radix(&list["rid"].as_str().unwrap()[2 * i..2 * i + 2], 16).unwrap()).collect::<Vec<_>>().try_into().unwrap();
    let hide = Body::Set(Set { thread: 1, field: Field::Hidden, key: vec![], seq: 1, value: vec![1] });
    let b = talk::seal(&rid, &c.owner(), true, c.device_key().as_ref(), 30, None, &[hide]).unwrap();
    talk::store(&mut c, "tide-clock", &Place::Own { public: true }, &b).unwrap();
    drop(c);
    w.scanner.scan();
    let after = w.json(at);
    assert_eq!((&after["body"], &after["comments"][0]["text"], &after["comments"][0]["hidden"]), (&"".into(), &"".into(), &1.into()), "{after}");
    assert!(!w.get("/ann/tide-clock/issues/1").text().contains("It stops for ten minutes."));
}

// The same world kept up to look at in a browser, with the real page:
//   COMMONTY_GIT_SITE=$(nix build .#git-site --print-out-paths) \
//     cargo test -p commonty-git-box --test public -- --ignored --nocapture
#[test]
#[ignore = "a preview, kept up until stopped"]
fn preview() {
    let w = world();
    println!("PREVIEW {}", w.url);
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}
