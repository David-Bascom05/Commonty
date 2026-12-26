// Importing from GitHub (docs/design/git.md, Importing from GitHub), from a
// stand-in: a folder of bare repositories for its git, a small server for
// its API. Run twice and more: what is new is added, what GitHub changed is
// taken, what was changed here is left.
use commonty_git::app::Local;
use commonty_git::import::{look, repository, Lend, Past, Progress, Source, Step};
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

fn git(cwd: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "octo")
        .env("GIT_AUTHOR_EMAIL", "octo@example.org")
        .env("GIT_COMMITTER_NAME", "octo")
        .env("GIT_COMMITTER_EMAIL", "octo@example.org")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn commit(work: &Path, file: &str, text: &str) -> String {
    std::fs::write(work.join(file), text).unwrap();
    git(work, &["add", "-A"]);
    git(work, &["commit", "-q", "-m", file]);
    git(work, &["rev-parse", "HEAD"])
}

struct Numbers(ed25519_dalek::SigningKey, Mutex<u64>);

impl commonty_git::talk::Counter for Numbers {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        use ed25519_dalek::Signer;
        let mut g = self.1.lock().unwrap();
        *g += 1;
        Ok((*g, self.0.sign(&commonty_git_core::collab::number_message(rid, *g, subject)).to_bytes()))
    }
}

// the API's answers by path (the query left off), changed between runs, and
// the Authorization header of each request
#[derive(Default)]
struct Api {
    answers: Mutex<BTreeMap<String, Vec<u8>>>,
    auth: Mutex<Vec<String>>,
    asked: Mutex<Vec<String>>,
    // answers before the next one: a status and its headers
    first: Mutex<Vec<(u16, &'static str)>>,
}

impl Api {
    fn set(&self, path: &str, v: Value) {
        self.answers.lock().unwrap().insert(format!("/repos/octo/garden{path}"), v.to_string().into_bytes());
    }
}

fn serve(api: Arc<Api>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut first = String::new();
            let _ = r.read_line(&mut first);
            let mut line = String::new();
            while r.read_line(&mut line).is_ok_and(|n| n > 2) {
                if line.to_ascii_lowercase().starts_with("authorization:") {
                    api.auth.lock().unwrap().push(line[14..].trim().to_string());
                }
                line.clear();
            }
            let whole = first.split(' ').nth(1).unwrap_or("").to_string();
            let path = whole.split('?').next().unwrap_or("").to_string();
            api.asked.lock().unwrap().push(whole.clone());
            let refused = api.first.lock().unwrap().pop();
            let (status, mut head, body) = match (refused, api.answers.lock().unwrap().get(&path)) {
                (Some((status, head)), _) => (status, head.to_string(), b"{}".to_vec()),
                (None, Some(b)) => (200, String::new(), b.clone()),
                (None, None) => (404, String::new(), b"{}".to_vec()),
            };
            // GitHub gives a page of one, and says in Link which is the last
            let body = match serde_json::from_slice::<Value>(&body) {
                Ok(Value::Array(a)) if whole.contains("per_page=1&") && a.len() > 1 => {
                    head = format!("Link: <https://api.github.com/x?per_page=1&page=2>; rel=\"next\", <https://api.github.com/x?per_page=1&page={}>; rel=\"last\"\r\n", a.len());
                    json!([a[0]]).to_string().into_bytes()
                }
                _ => body,
            };
            let mut s = r.into_inner();
            let _ = write!(s, "HTTP/1.1 {status} X\r\n{head}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(&body);
        }
    });
    format!("http://{addr}")
}

struct World {
    tmp: tempfile::TempDir,
    api: Arc<Api>,
    local: Local,
    c: Client,
    past: Past,
    said: Vec<Progress>,
}

// the client, lent a step at a time; GitHub is asked only while it is not
struct Steps<'a> {
    c: RefCell<&'a mut Client>,
    // how many steps are left before the app locks
    left: Cell<u64>,
}

impl Lend for Steps<'_> {
    fn read(&self, f: Step) -> Result<(), String> {
        self.change(f)
    }
    fn change(&self, f: Step) -> Result<(), String> {
        if !self.stands() {
            return Err("locked".into());
        }
        self.left.set(self.left.get() - 1);
        let mut c = self.c.try_borrow_mut().expect("the client is held by a step already");
        f(&mut **c)
    }
    fn stands(&self) -> bool {
        self.left.get() > 0
    }
}

impl World {
    fn p(&self, s: &str) -> PathBuf {
        self.tmp.path().join(s)
    }
    fn import(&mut self, repo: Option<&str>, public: bool) -> Result<Value, String> {
        self.import_for(u64::MAX, repo, public)
    }
    // ended by a lock after so many steps
    fn import_for(&mut self, steps: u64, repo: Option<&str>, public: bool) -> Result<Value, String> {
        let said = RefCell::new(Vec::new());
        let lend = Steps { c: RefCell::new(&mut self.c), left: Cell::new(steps) };
        let made = Cell::new(false);
        let r = repository(&lend, &self.local, SOURCE, repo.unwrap_or("garden"), public, &mut self.past, &|p| made.set(p.made), &|p| said.borrow_mut().push(p));
        self.said = said.into_inner();
        r.map(|r| serde_json::to_value(r).unwrap())
    }
    fn run(&mut self, a: Value) -> Value {
        self.local.run(&mut self.c, serde_json::from_value(a).unwrap()).unwrap()
    }
    fn thread(&mut self, n: u64) -> Value {
        self.run(json!({ "do": "issue", "repo": "garden", "number": n }))
    }
    fn refs(&mut self) -> BTreeMap<String, String> {
        let owner = self.c.owner();
        let signers = self.c.signers();
        let (_, public) = commonty_git::repo::locate(&mut self.c, "garden");
        let l = commonty_git::repo::Loaded::load(commonty_git::repo::area(&mut self.c, "garden", public).as_mut(), &owner, "garden", &signers);
        l.listing().into_iter().collect()
    }
}

const SOURCE: Source = Source { owner: "octo", repo: "garden", token: Some("sekrit") };

fn texts(t: &Value) -> Vec<String> {
    t["comments"].as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_github_repository_is_imported_and_brought_up_to_date() {
    let tmp = tempfile::TempDir::new().unwrap();
    let p = |s: &str| tmp.path().join(s);
    let (mut c, _) = Client::init(&p("ann"), "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();

    // "GitHub": main, a tag, an open pull request from a branch of its own,
    // one from a fork, and one merged by squash whose branch is gone
    git(tmp.path(), &["init", "-q", "-b", "main", "work"]);
    let work = p("work");
    let one = commit(&work, "README.md", "# Garden\n");
    git(&work, &["tag", "v1"]);
    git(&work, &["checkout", "-q", "-b", "beds"]);
    let beds = commit(&work, "beds.md", "beds\n");
    git(&work, &["checkout", "-q", "-b", "fork", "main"]);
    let forked = commit(&work, "fork.md", "fork\n");
    git(&work, &["checkout", "-q", "-b", "gone", "main"]);
    let gone = commit(&work, "gone.md", "gone\n");
    git(&work, &["checkout", "-q", "main"]);
    std::fs::write(work.join("gone.md"), "gone\n").unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-q", "-m", "squashed (#4)"]);
    let squashed = git(&work, &["rev-parse", "HEAD"]);
    std::fs::create_dir_all(p("gh/octo")).unwrap();
    let up = p("gh/octo/garden.git");
    git(tmp.path(), &["init", "-q", "--bare", "-b", "main", "gh/octo/garden.git"]);
    let url = up.to_string_lossy().into_owned();
    git(&work, &["push", "-q", &url, "main", "beds", "v1", "fork:refs/pull/3/head", "gone:refs/pull/4/head", "beds:refs/pull/2/head"]);

    let api = Arc::new(Api::default());
    let repo = |full: &str| json!({ "full_name": full });
    let pr = |n: u64, state: &str, branch: &str, sha: &str, from: &str| json!({
        "number": n, "state": state, "draft": false, "merged_at": null, "merge_commit_sha": null,
        "head": { "ref": branch, "sha": sha, "repo": repo(from) },
        "base": { "ref": "main", "sha": one, "repo": repo("octo/garden") },
    });
    let mut merged = pr(4, "closed", "gone", &gone, "octo/garden");
    merged["merged_at"] = json!("2026-01-05T00:00:00Z");
    merged["merge_commit_sha"] = json!(squashed);
    api.set("", json!({ "private": true, "default_branch": "main" }));
    let issue = |n: u64, title: &str, body: &str, state: &str, pull: bool| {
        let mut v = json!({ "number": n, "title": title, "body": body, "state": state, "user": { "login": "octocat" }, "created_at": "2026-01-02T03:04:05Z", "labels": [] });
        if pull {
            v["pull_request"] = json!({});
        }
        v
    };
    let mut first = issue(1, "Water the beds", "@ann please, every day", "open", false);
    first["labels"] = json!([{ "name": "chore" }]);
    // 5 is missing on GitHub (deleted): #6 keeps its number
    let issues = vec![first.clone(), issue(2, "Beds", "new beds", "open", true), issue(3, "From a fork", "", "open", true), issue(4, "Gone", "squashed", "closed", true), issue(6, "Later", "", "closed", false)];
    api.set("/issues", json!(issues));
    api.set("/pulls", json!([pr(2, "open", "beds", &beds, "octo/garden"), pr(3, "open", "patch", &forked, "someone/garden"), merged]));
    api.set("/labels", json!([{ "name": "chore", "color": "00ff00", "description": "routine" }]));
    let comment = |id: u64, n: u64, body: &str| json!({ "id": id, "body": body, "issue_url": format!("https://api.github.com/repos/octo/garden/issues/{n}"), "user": { "login": "hubber" }, "created_at": "2026-01-03T00:00:00Z" });
    api.set("/issues/comments", json!([comment(11, 1, "I watered them")]));
    let line = |id: u64, reply: Option<u64>, body: &str| json!({ "id": id, "in_reply_to_id": reply, "body": body, "pull_request_url": "https://api.github.com/repos/octo/garden/pulls/2", "path": "beds.md", "line": 1, "side": "RIGHT", "user": { "login": "hubber" }, "created_at": "2026-01-03T00:00:00Z" });
    api.set("/pulls/comments", json!([line(21, None, "which beds?"), line(22, Some(21), "the north ones")]));
    api.set("/pulls/2/reviews", json!([{ "id": 31, "state": "APPROVED", "body": "", "user": { "login": "hubber" }, "submitted_at": "2026-01-04T00:00:00Z" }]));
    api.set("/pulls/3/reviews", json!([]));
    api.set("/pulls/4/reviews", json!([]));
    api.set("/releases", json!([{ "tag_name": "v1", "name": "First", "body": "the first", "draft": false, "prerelease": false, "author": { "login": "octocat" }, "published_at": "2026-01-06T00:00:00Z",
        "assets": [{ "id": 41, "name": "seeds.txt", "size": 5, "url": "http://elsewhere.invalid/seeds.txt" }] }]));
    api.answers.lock().unwrap().insert("/repos/octo/garden/releases/assets/41".into(), b"seeds".to_vec());

    let names_key = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
    let numbers = Arc::new(Numbers(names_key.clone(), Mutex::new(0)));
    let local = Local::new(&p("ann-git"), "ann")
        .with_github(&format!("file://{}", p("gh").display()), &serve(api.clone()))
        .with_counter(numbers.clone(), Some(names_key.verifying_key().to_bytes()));
    let mut w = World { tmp, api, local, c, past: Past::default(), said: Vec::new() };
    let api = w.api.clone();

    // seen before anything is brought, by the last page GitHub names
    api.set("/branches", json!([{}, {}]));
    api.set("/tags", json!([{}]));
    let seen = serde_json::to_value(look(&w.local, SOURCE).unwrap()).unwrap();
    assert_eq!(seen, json!({ "from": "octo/garden", "description": "", "private": true, "size": 0, "branches": 2, "tags": 1, "issues": 2, "pulls": 3, "releases": 1 }));
    let none = look(&w.local, Source { owner: "octo", repo: "nothing", token: None }).unwrap_err();
    assert!(none.contains("needs a token"), "{none}");

    // a private repository is never made public
    let e = w.import(None, true).unwrap_err();
    assert!(e.contains("not public"), "{e}");
    assert!(commonty_git::repo::locate(&mut w.c, "garden").0.is_none());

    let r = w.import(None, false).unwrap();
    assert_eq!((r["public"].clone(), r["issues"].clone(), r["pulls"].clone(), r["releases"].clone()), (json!(false), json!(2), json!(3), json!(1)), "{r}");
    assert_eq!(r["comments"], 4, "{r}");
    assert_eq!(r["kept"], json!([]), "{r}");
    // the token went to the API, and is in nothing kept
    assert!(api.auth.lock().unwrap().iter().all(|a| a == "Bearer sekrit") && !api.auth.lock().unwrap().is_empty());
    assert!(!r.to_string().contains("sekrit"));

    let refs = w.refs();
    assert_eq!(refs.get("refs/heads/main"), Some(&squashed), "{refs:?}");
    assert_eq!(refs.get("refs/heads/beds"), Some(&beds));
    assert_eq!(refs.get("refs/heads/pull/3"), Some(&forked));
    assert_eq!(refs.get("refs/tags/v1"), Some(&one));
    assert_eq!(refs.get("refs/tags/github-pull/4"), Some(&gone));

    let t = w.thread(1);
    assert_eq!(t["title"], "Water the beds", "{t}");
    let body = t["body"].as_str().unwrap();
    assert!(body.contains("Imported from https://github.com/octo/garden/issues/1 · by octocat · 2026-01-02"), "{body}");
    // nobody here is mentioned by what GitHub's people wrote
    assert!(!commonty_git::notify::mentions(body, "ann"), "{body}");
    assert!(texts(&t).len() == 1 && texts(&t)[0].starts_with("I watered them"), "{t}");
    assert_eq!(t["labels"], json!(["chore"]), "{t}");
    let t = w.thread(2);
    let all = texts(&t).join("|");
    assert!(all.contains("which beds?") && all.contains("the north ones"), "{t}");
    // an approval on GitHub is no approval here
    assert!(t["reviews"].as_array().unwrap().iter().all(|r| r["verdict"] != "approve"), "{t}");
    assert!(t.to_string().contains("Approved on GitHub."), "{t}");
    assert_eq!(w.thread(3)["title"], "From a fork");
    assert!(w.thread(4).to_string().contains("merged"), "{}", w.thread(4));
    assert_eq!(w.thread(5)["title"], "Nothing on GitHub at #5");
    assert_eq!(w.thread(6)["title"], "Later");
    let rel = commonty_git::releases::list(&mut w.c, "garden").unwrap();
    assert_eq!((rel[0].tag.as_str(), rel[0].assets[0].name.as_str()), ("v1", "seeds.txt"));
    assert_eq!(rel[0].created, 1_767_657_600);

    // again, nothing changed: nothing written
    let r = w.import(None, false).unwrap();
    for k in ["issues", "pulls", "comments", "releases", "updated", "refs"] {
        assert_eq!(r[k], 0, "{k}: {r}");
    }

    // the app locked at every third step of it: each run ends there, the next
    // goes on, and nothing is here twice
    let (mut steps, garden) = (1, std::mem::take(&mut w.past));
    while let Err(e) = w.import_for(steps, Some("halted"), false) {
        assert_eq!(e, "locked");
        steps += 3;
    }
    assert!(steps > 10);
    w.past = garden;
    let titles = |w: &mut World, repo: &str| {
        let mut all = Vec::new();
        for n in 1..60 {
            let t = w.local.run(&mut w.c, serde_json::from_value(json!({ "do": "issue", "repo": repo, "number": n })).unwrap());
            all.extend(t.ok().filter(|t| !t["title"].as_str().unwrap().starts_with("Nothing on")).map(|t| (t["title"].as_str().unwrap().to_string(), texts(&t).len())));
        }
        all
    };
    assert_eq!(titles(&mut w, "halted"), titles(&mut w, "garden"));

    // changed here: a title, a comment, and main moved
    w.run(json!({ "do": "setIssue", "repo": "garden", "number": 1, "field": "title", "value": "Water them at dusk" }));
    let comment_id = w.thread(1)["comments"][0]["id"].as_str().unwrap().to_string();
    w.run(json!({ "do": "setIssue", "repo": "garden", "number": 1, "field": "edit", "key": comment_id, "value": "I watered them twice" }));
    let remote = w.p("clone");
    let bare = w.local.bare("garden");
    git(w.tmp.path(), &["clone", "-q", &bare.to_string_lossy(), "clone"]);
    git(&remote, &["checkout", "-q", "main"]);

    // changed on GitHub: those same, a new comment, an issue closed, the pull
    // request's branch moved
    let mut changed = issues.clone();
    changed[0]["title"] = json!("Water the beds daily");
    changed[0]["body"] = json!("every day, early");
    changed[1]["state"] = json!("closed");
    api.set("/issues", json!(changed));
    api.set("/issues/comments", json!([comment(11, 1, "I watered them again"), comment(12, 1, "done")]));
    let work = w.p("work");
    git(&work, &["checkout", "-q", "beds"]);
    let beds2 = commit(&work, "beds.md", "more beds\n");
    git(&work, &["push", "-q", &url, "beds", "beds:refs/pull/2/head"]);
    api.set("/pulls", json!([pr(2, "open", "beds", &beds2, "octo/garden"), pr(3, "open", "patch", &forked, "someone/garden")]));

    let r = w.import(None, false).unwrap();
    assert_eq!((r["issues"].clone(), r["comments"].clone()), (json!(0), json!(1)), "{r}");
    let kept = r["kept"].to_string();
    assert!(kept.contains("#1: its title was changed here") && kept.contains("issuecomment-11: changed here"), "{r}");
    let t = w.thread(1);
    assert_eq!(t["title"], "Water them at dusk", "{t}");
    assert!(t["body"].as_str().unwrap().starts_with("every day, early"), "{t}");
    // (two runs in one second: their comments are in no particular order)
    let said = texts(&t);
    assert!(said.len() == 2 && said.contains(&"I watered them twice".to_string()) && said.iter().any(|s| s.starts_with("done")), "{t}");
    assert!(w.thread(2).to_string().contains(&beds2));
    assert_eq!(w.refs().get("refs/heads/beds"), Some(&beds2));

    // another repository's work is not written into
    w.past = Past::default();
    w.run(json!({ "do": "create", "repo": "other" }));
    git(w.tmp.path(), &["init", "-q", "-b", "main", "mine"]);
    commit(&w.p("mine"), "a", "a\n");
    let mine = Git { dir: w.p("mine") };
    mine.push(&mut w, "other");
    let e = w.import(Some("other"), false).unwrap_err();
    assert!(e.contains("holds other work"), "{e}");

    // nor a private repository into one that is public here
    w.run(json!({ "do": "create", "repo": "open", "public": true }));
    let e = w.import(Some("open"), false).unwrap_err();
    assert!(e.contains("public here and private on GitHub"), "{e}");

    // GitHub's limit is waited for, and said; the client is with nobody
    api.first.lock().unwrap().push((429, "Retry-After: 1\r\n"));
    w.import(None, false).unwrap();
    assert!(w.said.iter().any(|p| p.waits.is_some()), "{:?}", w.said);

    // deleted here since, it is not made again by itself
    w.past.made = true;
    w.run(json!({ "do": "delete", "repo": "garden" }));
    let e = w.import(None, false).unwrap_err();
    assert!(e.contains("was deleted here"), "{e}");
    assert!(!format!("{:?}", w.past).contains("sekrit"));
}

// pushes a made-up repository's main into one of the member's own
struct Git {
    dir: PathBuf,
}

impl Git {
    fn push(&self, w: &mut World, repo: &str) {
        self.push_to(w, repo, "refs/heads/main")
    }

    fn push_to(&self, w: &mut World, repo: &str, dst: &str) {
        let git = commonty_git::gitcli::Git::at(&self.dir.join(".git"));
        let head = git_out(&self.dir);
        let fresh = commonty_git::repo::Fresh::sync(&mut w.c, 0);
        let update = commonty_git::repo::Update { src: Some(head), dst: dst.into(), force: false };
        let kept = w.p("kept-other");
        let (answers, _) = commonty_git::repo::push(&mut w.c, &git, repo, "ann", &[update], &BTreeMap::new(), &fresh, &kept, &|_, _| false);
        assert!(answers.iter().all(|(_, a)| a.is_ok()), "{answers:?}");
    }
}

fn git_out(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}
