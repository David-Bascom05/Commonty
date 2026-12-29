// Stock git against commonty:// with two devices of one owner and two boxes
// (directories): push, clone on the second device, a push that is not a
// fast-forward refused, a force-push, two devices pushing while apart, the
// box holding ciphertext only, going public and back, a rollback refused, a
// file over the limit refused. Each device answers git through its own
// agent (commonty_git_testing), as the app does; git-remote-commonty must
// be on PATH (`cargo build -p commonty-git`).
use commonty_agent::client::Client as Agent;
use commonty_agent::proto::{Request, Service};
use commonty_git_testing::TestAgent;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use std::sync::Arc;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

struct World {
    tmp: TempDir,
    path: String,
    agents: std::cell::RefCell<std::collections::BTreeMap<String, TestAgent>>,
}

// the target folder, where cargo builds git-remote-commonty beside this: on
// PATH here as well, or the agent, which knows git's helpers by where they
// are, takes it for a program of its own and asks about it
fn bin_dir() -> Option<PathBuf> {
    option_env!("CARGO_BIN_EXE_commonty-test-agent").map(|p| Path::new(p).parent().unwrap().to_path_buf())
}

impl World {
    fn new() -> World {
        let tmp = TempDir::new().unwrap();
        let mut path = std::env::var("PATH").unwrap_or_default();
        if let Some(b) = bin_dir() {
            path = std::env::join_paths(std::iter::once(b).chain(std::env::split_paths(&path)))
                .unwrap()
                .to_string_lossy()
                .into_owned();
        }
        World { tmp, path, agents: Default::default() }
    }
    // the device's agent, as its app would answer
    fn agent(&self, device: &str) -> PathBuf {
        let mut agents = self.agents.borrow_mut();
        if !agents.contains_key(device) {
            let address = self.p("agents").join(device).join("agent.sock");
            agents.insert(device.to_string(), TestAgent::start(&self.p(device), "ann", &address).unwrap());
        }
        agents[device].address.clone()
    }
    // what `commonty git …` asks
    fn ask(&self, device: &str, req: Request) -> Result<serde_json::Value, String> {
        let mut a = Agent::connect_at(&self.agent(device), Service::Git, false)?.0;
        a.call(&req)
    }
    fn p(&self, s: &str) -> PathBuf {
        self.tmp.path().join(s)
    }
    fn run(&self, device: &str, cwd: &Path, prog: &str, args: &[&str]) -> Output {
        println!("{device}: {prog} {args:?}");
        Command::new(prog)
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", &self.path)
            .env("HOME", self.p("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // Git's own background maintenance (detached after a fetch since
            // 2.5x) repacks while the test runs fsck: run it in the foreground
            .env("GIT_CONFIG_COUNT", "2")
            .env("GIT_CONFIG_KEY_0", "gc.autoDetach")
            .env("GIT_CONFIG_VALUE_0", "false")
            .env("GIT_CONFIG_KEY_1", "maintenance.autoDetach")
            .env("GIT_CONFIG_VALUE_1", "false")
            .env("GIT_AUTHOR_NAME", "Ann")
            .env("GIT_AUTHOR_EMAIL", "ann@example.org")
            .env("GIT_COMMITTER_NAME", "Ann")
            .env("GIT_COMMITTER_EMAIL", "ann@example.org")
            .env("COMMONTY_AGENT", self.agent(device))
            .output()
            .unwrap()
    }
    fn ok(&self, device: &str, cwd: &Path, prog: &str, args: &[&str]) -> String {
        let o = self.run(device, cwd, prog, args);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "{prog} {args:?} failed: {err}\n{}", String::from_utf8_lossy(&o.stdout));
        String::from_utf8_lossy(&o.stdout).into_owned() + &err
    }
    fn fails(&self, device: &str, cwd: &Path, prog: &str, args: &[&str]) -> String {
        let o = self.run(device, cwd, prog, args);
        assert!(!o.status.success(), "{prog} {args:?} should have failed");
        String::from_utf8_lossy(&o.stderr).into_owned()
    }
    fn git(&self, device: &str, repo: &str, args: &[&str]) -> String {
        self.ok(device, &self.p(repo), "git", args)
    }
    fn fetch_released_keeps(&self, repo: &str) {
        for entry in std::fs::read_dir(self.p(repo).join(".git/objects/pack")).unwrap() {
            let file = entry.unwrap().path();
            assert_ne!(file.extension().and_then(|s| s.to_str()), Some("keep"),
                "Git must release the helper's fetch keep: {}", file.display());
        }
    }
    fn commit(&self, device: &str, repo: &str, file: &str, text: &[u8]) -> String {
        std::fs::write(self.p(repo).join(file), text).unwrap();
        self.git(device, repo, &["add", "-A"]);
        self.git(device, repo, &["commit", "-q", "-m", file]);
        self.git(device, repo, &["rev-parse", "HEAD"]).trim().to_string()
    }
}

// bytes no compressor shrinks: a pack keeps them as they are
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed | 1;
    (0..len)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s as u8
        })
        .collect()
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

// whether any file under the boxes holds `needle`
fn boxes_hold(w: &World, needle: &[u8]) -> bool {
    let mut all = Vec::new();
    // a box set aside (away) holds what it held
    for b in ["box1", "box2", "box1.away", "box2.away"] {
        if w.p(b).is_dir() {
            files(&w.p(b), &mut all);
        }
    }
    all.iter().any(|f| {
        let bytes = std::fs::read(f).unwrap_or_default();
        bytes.windows(needle.len()).any(|x| x == needle)
    })
}

// whether one box (or a box set aside) holds `needle`
fn box_holds(w: &World, b: &str, needle: &[u8]) -> bool {
    let mut all = Vec::new();
    files(&w.p(b), &mut all);
    all.iter().any(|f| std::fs::read(f).unwrap_or_default().windows(needle.len()).any(|x| x == needle))
}

fn place_of(path: &Path) -> u64 {
    let p = std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned();
    u64::from_le_bytes(blake3::hash(p.as_bytes()).as_bytes()[..8].try_into().unwrap())
}

// the first device, which makes the account
fn first_device(w: &World, name: &str) {
    let (mut c, _) = Client::init(&w.p(name), name).unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
}

// a second device, approved by the first with a one-time code
fn joined_device(w: &World, name: &str, by: &str) {
    let b1 = w.p("box1");
    let store: Arc<dyn PieceStore> = Arc::new(DirStore::open(&b1).unwrap());
    let rec = BoxRec {
        place: place_of(&b1),
        path: std::fs::canonicalize(&b1).unwrap().to_string_lossy().into_owned(),
        region: "r0".into(),
        home: "h0".into(),
        name: "box1".into(),
    };
    let code = request_join(&w.p(name), name, store.clone(), &rec).unwrap();
    {
        let mut a = Client::open(&w.p(by)).unwrap();
        a.approve(&code).unwrap();
    }
    let (mut c, _) = finish_join(&w.p(name), store).unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
    // the first device learns of it
    Client::open(&w.p(by)).unwrap().sync().unwrap();
}

// The helper receives all available packs, even when Git installs only one
// branch. GC can discard other objects afterwards: remembered remote names
// must never prevent a later fetch from restoring them.
#[test]
fn fetch_recovers_cached_objects_pruned_before_their_refs_exist() {
    let w = World::new();
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(&w, "laptop");
    let url = "commonty://ann/cache-retry";
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    w.commit("laptop", "a", "main.txt", b"main branch\n");
    w.git("laptop", "a", &["remote", "add", "origin", url]);
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    w.git("laptop", "a", &["checkout", "-q", "-b", "later"]);
    let later = w.commit("laptop", "a", "later.txt", b"fetched after pruning\n");
    w.git("laptop", "a", &["push", "-q", "origin", "later"]);
    w.ok("laptop", w.tmp.path(), "git", &[
        "clone", "-q", "--single-branch", "--branch", "main", "--no-tags", url, "b",
    ]);
    w.fetch_released_keeps("b");
    w.git("laptop", "b", &["cat-file", "-e", &later]);
    w.git("laptop", "b", &["reflog", "expire", "--expire=now", "--all"]);
    w.git("laptop", "b", &["gc", "--prune=now"]);
    w.fails("laptop", &w.p("b"), "git", &["cat-file", "-e", &later]);
    w.git("laptop", "b", &["fetch", "-q", "origin", "refs/heads/later:refs/remotes/origin/later"]);
    w.fetch_released_keeps("b");
    w.git("laptop", "b", &["fsck", "--full"]);
    assert!(w.git("laptop", "b", &["show", "refs/remotes/origin/later:later.txt"])
        .contains("fetched after pruning"));
}

// a clone of a name that is no repository of the member's says so and leaves
// nothing behind; a push to a new name still makes it, and one made in the
// app with nothing in it is cloned empty
#[test]
fn only_a_repository_that_is_there_is_cloned() {
    let w = World::new();
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(&w, "laptop");
    let said = w.fails("laptop", w.tmp.path(), "git", &["clone", "commonty://ann/gardn", "b"]);
    assert!(said.contains("gardn: no such repository"), "{said}");
    assert!(!w.p("b").exists());
    assert_eq!(w.ask("laptop", Request::GitRepos).unwrap(), serde_json::json!([]));
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    w.commit("laptop", "a", "a.txt", b"beans\n");
    w.git("laptop", "a", &["remote", "add", "origin", "commonty://ann/garden"]);
    assert!(w.fails("laptop", &w.p("a"), "git", &["fetch", "origin"]).contains("garden: no such repository"));
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    w.ok("laptop", w.tmp.path(), "git", &["clone", "-q", "commonty://ann/garden", "c"]);
    assert_eq!(std::fs::read(w.p("c/a.txt")).unwrap(), b"beans\n");
    let page = commonty_git::app::Local::new(&w.p("laptop/agent-git"), "ann");
    let mut c = commonty_git_testing::open(&w.p("laptop")).unwrap();
    page.run(&mut c, commonty_git::app::Action::Create { repo: "empty".into(), description: String::new(), public: false }).unwrap();
    drop(c);
    w.ok("laptop", w.tmp.path(), "git", &["clone", "-q", "commonty://ann/empty", "d"]);
    assert!(w.p("d/.git").is_dir());
}

// A program waits for a change and asks again only then (git.md, Programs)
#[test]
fn a_waiting_program_is_woken_by_a_push() {
    let w = World::new();
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(&w, "laptop");
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    w.commit("laptop", "a", "main.txt", b"main branch\n");
    let at = w.ask("laptop", Request::GitWait { since: None, seconds: 60 }).unwrap();
    assert_eq!(at["changed"], false);
    let since = at["at"].as_u64();
    let address = w.agent("laptop");
    // as a program does: look, and if it is not there yet, wait and look again
    let program = std::thread::spawn(move || {
        let ask = |req: Request| Agent::connect_at(&address, Service::Git, false).unwrap().0.call(&req);
        let mut since = since;
        loop {
            if let Ok(listed) = ask(Request::GitList { repo: "waited".into() }) {
                if listed["refs"].as_array().is_some_and(|r| !r.is_empty()) {
                    return since;
                }
            }
            let woken = ask(Request::GitWait { since, seconds: 600 }).unwrap();
            assert_eq!(woken["changed"], true);
            assert!(woken["at"].as_u64() > since);
            since = woken["at"].as_u64();
        }
    });
    w.git("laptop", "a", &["push", "-q", "commonty://ann/waited", "main"]);
    program.join().unwrap();
    assert!(w.ask("laptop", Request::GitWait { since, seconds: 0 }).is_err());
}

// A made-up repository as large as a big project's: 2,600 files and 48 MB in
// the newest tree, one of them 6 MB, 1,700 commits, 40 branches and 50 tags
// (git.md, A GitHub project's needs)
fn history() -> Vec<u8> {
    let mut out = Vec::new();
    let commit = |out: &mut Vec<u8>, n: usize, files: &[(String, Vec<u8>)]| {
        let message = format!("change {n}");
        write!(out, "commit refs/heads/main\nmark :{n}\ncommitter Ann <ann@example.org> {} +0000\ndata {}\n{message}\n", 1_700_000_000 + n, message.len()).unwrap();
        for (path, bytes) in files {
            write!(out, "M 100644 inline {path}\ndata {}\n", bytes.len()).unwrap();
            out.extend_from_slice(bytes);
            out.push(b'\n');
        }
    };
    let mut first: Vec<(String, Vec<u8>)> = (0..2599).map(|i| (format!("part{}/unit{}/file{i}", i % 12, i % 140), noise(16_000, i as u64 * 2 + 3))).collect();
    first.push(("assets/large".into(), noise(6 << 20, 9)));
    commit(&mut out, 1, &first);
    for n in 2..=1700 {
        commit(&mut out, n, &[(format!("part{}/notes", n % 12), format!("note {n}\n").into_bytes())]);
    }
    for b in 1..40 {
        write!(out, "reset refs/heads/topic/{b}\nfrom :{}\n\n", b * 40).unwrap();
    }
    for t in 1..=50 {
        write!(out, "reset refs/tags/app-v0.{t}\nfrom :{}\n\n", t * 30).unwrap();
    }
    out
}

#[test]
fn a_repository_the_size_of_a_large_project_goes_across_whole() {
    let started = std::time::Instant::now();
    let w = World::new();
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(&w, "laptop");
    joined_device(&w, "desktop", "laptop");
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    let mut import = Command::new("git")
        .args(["fast-import", "--quiet"])
        .current_dir(w.p("a"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", w.p("home"))
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    import.stdin.take().unwrap().write_all(&history()).unwrap();
    assert!(import.wait().unwrap().success());
    let url = "commonty://ann/large";
    w.git("laptop", "a", &["push", "-q", url, "--all"]);
    w.git("laptop", "a", &["push", "-q", url, "--tags"]);
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", "--mirror", url, "b.git"]);
    let refs = |device: &str, dir: &str| w.git(device, dir, &["for-each-ref", "--format=%(objectname) %(refname)", "refs/heads", "refs/tags"]);
    assert_eq!(refs("laptop", "a"), refs("desktop", "b.git"));
    assert_eq!(refs("desktop", "b.git").lines().count(), 90);
    assert_eq!(w.git("desktop", "b.git", &["rev-list", "--count", "main"]).trim(), "1700");
    assert_eq!(w.git("desktop", "b.git", &["ls-tree", "-r", "--name-only", "main"]).lines().count(), 2612);
    w.git("desktop", "b.git", &["fsck", "--full"]);
    println!("took {:?}", started.elapsed());
}

#[test]
fn stock_git_end_to_end() {
    let w = World::new();
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(&w, "laptop");
    joined_device(&w, "desktop", "laptop");
    let url = "commonty://ann/demo";

    // the first push makes the repository, private
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    let secret = noise(64 * 1024, 7);
    w.commit("laptop", "a", "noise.bin", &secret);
    let first = w.commit("laptop", "a", "README.md", b"# Demo\nPLAINTEXT-MARKER-4471\n");
    w.git("laptop", "a", &["remote", "add", "origin", url]);
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);

    // the boxes hold none of it in the clear
    assert!(!boxes_hold(&w, &secret[1000..1064]));
    assert!(!boxes_hold(&w, b"PLAINTEXT-MARKER-4471"));

    // the second device clones it
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", url, "b"]);
    w.fetch_released_keeps("b");
    assert_eq!(std::fs::read(w.p("b/noise.bin")).unwrap(), secret);
    assert_eq!(w.git("desktop", "b", &["rev-parse", "HEAD"]).trim(), first);

    // it pushes; the first device, not having fetched, is refused as git refuses
    let theirs = w.commit("desktop", "b", "b.txt", b"from the desktop\n");
    w.git("desktop", "b", &["push", "-q", "origin", "main"]);
    let mine = w.commit("laptop", "a", "a.txt", b"from the laptop\n");
    let refused = w.fails("laptop", &w.p("a"), "git", &["push", "origin", "main"]);
    assert!(refused.contains("rejected"), "{refused}");
    // after a fetch it is still not a fast-forward
    w.git("laptop", "a", &["fetch", "-q", "origin"]);
    assert_eq!(w.git("laptop", "a", &["rev-parse", "origin/main"]).trim(), theirs);
    let refused = w.fails("laptop", &w.p("a"), "git", &["push", "origin", "main"]);
    assert!(refused.contains("non-fast-forward") || refused.contains("rejected"), "{refused}");

    // forced, on purpose: asked, naming the branch and what it replaces;
    // said no to, nothing moves
    w.agents.borrow()["laptop"].deny(true);
    let no = w.fails("laptop", &w.p("a"), "git", &["push", "--force", "origin", "main"]);
    assert!(no.contains("a force-push that was not allowed"), "{no}");
    assert!(w.git("laptop", "a", &["ls-remote", "origin"]).contains(&format!("{theirs}\trefs/heads/main")), "nothing moves");
    w.agents.borrow()["laptop"].deny(false);
    w.git("laptop", "a", &["push", "-q", "--force", "origin", "main"]);
    let asked: Vec<String> = w.agents.borrow()["laptop"].asked().into_iter().filter(|a| a.contains("force")).collect();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked.iter().all(|a| a == &format!("{} wants to force-push main in demo, replacing 1 commit", program())), "{asked:?}");
    w.git("desktop", "b", &["fetch", "-q", "origin"]);
    assert_eq!(w.git("desktop", "b", &["rev-parse", "origin/main"]).trim(), mine);
    w.git("desktop", "b", &["reset", "-q", "--hard", "origin/main"]);

    // deleting a branch with a push is asked too: said no to, it stays
    w.git("laptop", "a", &["push", "-q", "origin", "main:gone"]);
    w.agents.borrow()["laptop"].deny(true);
    let kept = w.fails("laptop", &w.p("a"), "git", &["push", "origin", ":gone"]);
    assert!(kept.contains("a delete that was not allowed"), "{kept}");
    assert!(w.git("laptop", "a", &["ls-remote", "origin"]).contains("refs/heads/gone"));
    w.agents.borrow()["laptop"].deny(false);
    w.git("laptop", "a", &["push", "-q", "origin", ":gone"]);
    assert!(!w.git("laptop", "a", &["ls-remote", "origin"]).contains("refs/heads/gone"));
    let asked = w.agents.borrow()["laptop"].asked();
    assert_eq!(asked.iter().filter(|a| a.ends_with("wants to delete gone in demo")).count(), 2, "{asked:?}");


    // both devices push while the boxes are away: both pushes are kept
    for b in ["box1", "box2"] {
        std::fs::rename(w.p(b), w.p(&format!("{b}.away"))).unwrap();
    }
    let la = w.commit("laptop", "a", "apart-a.txt", b"apart a\n");
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    let de = w.commit("desktop", "b", "apart-b.txt", b"apart b\n");
    w.git("desktop", "b", &["push", "-q", "origin", "main"]);
    for b in ["box1", "box2"] {
        std::fs::rename(w.p(&format!("{b}.away")), w.p(b)).unwrap();
    }
    w.git("desktop", "b", &["fetch", "-q", "origin"]);
    w.git("laptop", "a", &["fetch", "-q", "origin"]);
    let remote = w.git("laptop", "a", &["ls-remote", "origin"]);
    let conflict = remote
        .lines()
        .find(|l| l.contains("refs/heads/main-conflict-"))
        .unwrap_or_else(|| panic!("no conflict branch: {remote}"))
        .to_string();
    let tips: Vec<&str> = remote.lines().filter(|l| l.contains("refs/heads/main")).map(|l| &l[..40]).collect();
    assert!(tips.contains(&la.as_str()) && tips.contains(&de.as_str()), "{remote}");
    // a merge of both settles it
    let name = conflict.split('\t').nth(1).unwrap().trim_start_matches("refs/heads/").to_string();
    w.git("laptop", "a", &["merge", "-q", "--no-edit", "origin/main", &format!("origin/{name}")]);
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    let remote = w.git("laptop", "a", &["ls-remote", "origin"]);
    assert!(!remote.contains("-conflict-"), "{remote}");

    // going public puts it on the boxes in the clear, on purpose
    let described = Request::GitDescribe {
        repo: "demo".into(),
        description: Some("A demo".into()),
        topics: Some(vec!["rust".into(), "git".into()]),
        default_branch: None,
    };
    w.ask("laptop", described).unwrap();
    w.ask("laptop", Request::GitPublic { repo: "demo".into() }).unwrap();
    let asked = w.agents.borrow()["laptop"].asked();
    assert_eq!(asked.last(), Some(&format!("{} wants to make demo public, readable by anyone", program())), "going public is asked");
    assert!(boxes_hold(&w, &secret[1000..1064]), "the public copy holds the files");
    w.git("desktop", "b", &["fsck", "--full"]);
    w.git("desktop", "b", &["pull", "-q", "--no-rebase", "origin", "main"]);
    w.fetch_released_keeps("b");
    w.git("desktop", "b", &["fsck", "--full"]);
    let pubpush = w.commit("desktop", "b", "public.txt", b"in public\n");
    w.git("desktop", "b", &["push", "-q", "origin", "main"]);
    let list = w.ask("laptop", Request::GitRepos).unwrap();
    assert_eq!(list[0]["name"], "demo", "{list}");
    assert_eq!((list[0]["public"].as_bool(), list[0]["description"].as_str()), (Some(true), Some("A demo")));
    assert_eq!(list[0]["topics"], serde_json::json!(["rust", "git"]));

    // a box that loses the newest record cannot take a device back
    w.git("laptop", "a", &["fetch", "-q", "origin"]);
    let tips_dir = |b: &str| w.p(b).join("git/pub/demo/tips");
    let newest = {
        let mut found = None;
        for e in std::fs::read_dir(tips_dir("box1")).unwrap().flatten() {
            let b = std::fs::read(e.path()).unwrap();
            let r = commonty_git::record::TipRecord::decode(&b).unwrap();
            if r.target.as_deref() == Some(pubpush.as_str()) {
                found = Some(e.file_name());
            }
        }
        found.unwrap()
    };
    for b in ["box1", "box2"] {
        std::fs::rename(tips_dir(b).join(&newest), w.p(&format!("{b}.withheld"))).unwrap();
    }
    // the device kept what it saw: the newest tip stands
    w.git("laptop", "a", &["fetch", "-q", "origin"]);
    assert_eq!(w.git("laptop", "a", &["rev-parse", "origin/main"]).trim(), pubpush);
    // without its own copies, it refuses the older answer outright
    let state = w.p("laptop/agent-git/kept/demo");
    std::fs::rename(state.join("records"), w.p("records.aside")).unwrap();
    let back = w.fails("laptop", &w.p("a"), "git", &["fetch", "origin"]);
    assert!(back.contains("went back"), "{back}");
    // the refused fetch began a new folder of its own: set aside, the old one back
    std::fs::rename(state.join("records"), w.p("records.refused")).unwrap();
    std::fs::rename(w.p("records.aside"), state.join("records")).unwrap();
    for b in ["box1", "box2"] {
        std::fs::rename(w.p(&format!("{b}.withheld")), tips_dir(b).join(&newest)).unwrap();
    }
    w.git("laptop", "a", &["fetch", "-q", "origin"]);
    assert_eq!(w.git("laptop", "a", &["rev-parse", "origin/main"]).trim(), pubpush);

    // back to private while one box is away: the box that missed it still
    // holds the public copy, and a device that reaches only that box
    // writes nothing in the clear
    w.git("desktop", "b", &["fetch", "-q", "origin"]);
    std::fs::rename(w.p("box2"), w.p("box2.away")).unwrap();
    // it may hold what no other box has: only when told to go on without it
    let said = w.ask("laptop", Request::GitPrivate { repo: "demo".into(), lose_missing: false }).unwrap_err();
    assert!(said.contains("nothing was changed") && said.contains("1 of your boxes does not answer"), "{said}");
    w.ask("laptop", Request::GitPrivate { repo: "demo".into(), lose_missing: true }).unwrap();
    // no users service orders records here, and not every box answered: no
    // word that the private record is current, so the purge is written down
    // and waits (ordered.rs has the service, and box1 purging at once)
    assert!(box_holds(&w, "box2.away", &secret[1000..1064]));
    assert!(std::fs::read_dir(w.p("laptop/git-purges")).unwrap().flatten().any(|e| e.path().is_file()));
    std::fs::rename(w.p("box2.away"), w.p("box2")).unwrap();
    std::fs::rename(w.p("box1"), w.p("box1.away")).unwrap();
    let later = noise(64 * 1024, 11);
    w.commit("desktop", "b", "later.bin", &later);
    let stale = w.fails("desktop", &w.p("b"), "git", &["push", "origin", "main"]);
    assert!(stale.contains("every box answering"), "{stale}");
    assert!(!boxes_hold(&w, &later[1000..1064]));
    std::fs::rename(w.p("box1.away"), w.p("box1")).unwrap();
    // tried by a device that has seen a newer record than the purge's: it
    // waits, written down, and box2 keeps the copy
    let mut c = Client::open(&w.p("laptop")).unwrap();
    commonty_git::repo::retry_purges(&mut c, &|_| Ok(1 << 40));
    drop(c);
    assert!(box_holds(&w, "box2", &secret[1000..1064]));
    assert!(std::fs::read_dir(w.p("laptop/git-purges")).unwrap().flatten().any(|e| e.path().is_file()));
    // back, the box that was away purges on the laptop's next request: the
    // purge was written down until every box took it
    w.git("laptop", "a", &["fetch", "-q", "origin"]);
    assert!(!boxes_hold(&w, &secret[1000..1064]));
    assert!(std::fs::read_dir(w.p("laptop/git-purges")).map_or(true, |d| d.flatten().all(|e| e.path().is_dir())));
    // now private everywhere, the push goes, encrypted
    w.git("desktop", "b", &["push", "-q", "origin", "main"]);
    assert!(!boxes_hold(&w, &later[1000..1064]));
    w.git("desktop", "b", &["reset", "-q", "--hard", "HEAD~1"]);
    w.git("desktop", "b", &["push", "-q", "--force", "origin", "main"]);
    assert!(!w.p("box1/git/pub/demo/packs").exists() || std::fs::read_dir(w.p("box1/git/pub/demo/packs")).unwrap().next().is_none());
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", url, "c"]);
    assert_eq!(w.git("desktop", "c", &["rev-parse", "HEAD"]).trim(), pubpush);

    // public once more, then private, cut short between the encrypted write
    // and the purge: no box takes the purge, as if the device stopped there.
    // The repository reads, private; the public copy is kept, not purged,
    // until the next run purges it
    w.ask("laptop", Request::GitPublic { repo: "demo".into() }).unwrap();
    assert!(boxes_hold(&w, &secret[1000..1064]));
    for b in ["box1", "box2"] {
        let journal = w.p(&format!("{b}/.retained-v1/purging"));
        let _ = std::fs::remove_dir(&journal);
        std::fs::write(journal, b"in the way").unwrap();
    }
    w.ask("laptop", Request::GitPrivate { repo: "demo".into(), lose_missing: false }).unwrap();
    // what a box keeps of the deleted public files waits for the purge; with
    // home-loss protection off a box keeps nothing of a deleted file
    assert_eq!(boxes_hold(&w, &secret[1000..1064]), commonty_storage::protection::ON);
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", url, "d"]);
    assert_eq!(w.git("desktop", "d", &["rev-parse", "HEAD"]).trim(), pubpush);
    for b in ["box1", "box2"] {
        std::fs::remove_file(w.p(&format!("{b}/.retained-v1/purging"))).unwrap();
    }
    w.ask("laptop", Request::GitPrivate { repo: "demo".into(), lose_missing: false }).unwrap();
    assert!(!boxes_hold(&w, &secret[1000..1064]));

    // public again, then private while box2 is away: box2's purge is left
    // written down on the laptop. The desktop makes it public again before
    // the laptop tries it once more: that older purge is dropped, and box2,
    // and box1, keep the public copy the repository lives in now
    w.ask("laptop", Request::GitPublic { repo: "demo".into() }).unwrap();
    std::fs::rename(w.p("box2"), w.p("box2.away")).unwrap();
    // it may hold what no other box has: only when told to go on without it
    let said = w.ask("laptop", Request::GitPrivate { repo: "demo".into(), lose_missing: false }).unwrap_err();
    assert!(said.contains("nothing was changed") && said.contains("1 of your boxes does not answer"), "{said}");
    w.ask("laptop", Request::GitPrivate { repo: "demo".into(), lose_missing: true }).unwrap();
    std::fs::rename(w.p("box2.away"), w.p("box2")).unwrap();
    assert!(std::fs::read_dir(w.p("laptop/git-purges")).unwrap().flatten().any(|e| e.path().is_file()));
    w.git("desktop", "d", &["fetch", "-q", "origin"]);
    w.ask("desktop", Request::GitPublic { repo: "demo".into() }).unwrap();
    w.git("laptop", "a", &["fetch", "-q", "origin"]);
    assert!(box_holds(&w, "box1", &secret[1000..1064]));
    assert!(box_holds(&w, "box2", &secret[1000..1064]));
    assert!(std::fs::read_dir(w.p("laptop/git-purges")).unwrap().flatten().all(|e| e.path().is_dir()));
    // private again, every box answering: purged everywhere
    w.ask("laptop", Request::GitPrivate { repo: "demo".into(), lose_missing: false }).unwrap();
    assert!(!boxes_hold(&w, &secret[1000..1064]));
    assert!(std::fs::read_dir(w.p("laptop/git-purges")).unwrap().flatten().all(|e| e.path().is_dir()));
    // a history purge written down for a repository with no record here
    // stays written down; one for a repository confirmed private since goes
    // (its whole public copy was purged instead)
    let h = "0".repeat(64);
    let pending = |repo: &str| format!(r#"{{"repo":"{repo}","seq":0,"done":[],"history":true,"drops":[["lfs/x.1.0.{h}","{h}"]]}}"#);
    let dir = w.p("laptop/git-purges/history");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ghost-1"), pending("ghost")).unwrap();
    std::fs::write(dir.join("demo-1"), pending("demo")).unwrap();
    w.git("laptop", "a", &["fetch", "-q", "origin"]);
    let held = || -> Vec<String> { std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect() };
    assert!(held().iter().any(|n| n.starts_with("ghost-")), "{:?}", held());
    assert!(!held().iter().any(|n| n.starts_with("demo-")), "{:?}", held());
    for n in held() {
        std::fs::remove_file(dir.join(n)).unwrap();
    }

    // a file over the limit is refused, by name
    w.git("laptop", "a", &["pull", "-q", "--no-rebase", "origin", "main"]);
    w.commit("laptop", "a", "big.bin", &noise(101 * 1000 * 1000, 3));
    let big = w.fails("laptop", &w.p("a"), "git", &["push", "origin", "main"]);
    assert!(big.contains("big.bin is 101 MB"), "{big}");

    // what is not on the list never reaches the app
    let mut a = Agent::connect_at(&w.agent("laptop"), Service::Git, false).unwrap().0;
    assert!(a.call(&Request::FilesList { prefix: None }).unwrap_err().contains("for Git"));

    // someone else's address is not this device's to push to
    let other = w.fails("laptop", &w.p("a"), "git", &["ls-remote", "commonty://bob/demo"]);
    assert!(other.contains("git.commonty.org/bob/demo.git"), "{other}");

    // the app's side: the member's own repositories, private, read and searched on the device
    use commonty_git::app::{Action, Local};
    let local = Local::new(&w.p("appgit"), "ann");
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let act = |j: &str| -> Action { serde_json::from_str(j).unwrap() };
    let repos = local.run(&mut c, act(r#"{"do":"repos"}"#)).unwrap();
    assert_eq!(repos[0]["name"], "demo");
    assert_eq!(repos[0]["public"], false);
    let tree = local.run(&mut c, act(r#"{"do":"tree","repo":"demo"}"#)).unwrap();
    assert!(tree["entries"].as_array().unwrap().iter().any(|e| e["name"] == "README.md"));
    let readme = local.run(&mut c, act(r#"{"do":"readme","repo":"demo"}"#)).unwrap();
    assert!(readme["text"].as_str().unwrap().contains("PLAINTEXT-MARKER-4471"));
    let hits = local.run(&mut c, act(r#"{"do":"searchCode","q":"marker"}"#)).unwrap();
    assert_eq!(hits["hits"][0]["path"], "README.md");
    let found = local.run(&mut c, act(r#"{"do":"search","q":"demo"}"#)).unwrap();
    assert_eq!(found["total"], 1);
    let branches = local.run(&mut c, act(r#"{"do":"branches","repo":"demo"}"#)).unwrap();
    assert_eq!(branches[0]["name"], "main");
    let paths = local.run(&mut c, act(r#"{"do":"paths","repo":"demo"}"#)).unwrap();
    assert!(paths.as_array().unwrap().iter().any(|p| p == "README.md"));
    let last = local.run(&mut c, act(r#"{"do":"last","repo":"demo"}"#)).unwrap();
    assert!(last["README.md"]["id"].is_string());
    // a branch made and deleted from the app, signed like a push
    let b = local.run(&mut c, act(r#"{"do":"newBranch","repo":"demo","name":"topic","from":"main"}"#)).unwrap();
    assert_eq!(b["name"], "topic");
    let remote = w.git("laptop", "a", &["ls-remote", "origin"]);
    assert!(remote.contains("refs/heads/topic"), "{remote}");
    // Git's agent opened the folder since: only the newest opening writes in it
    let mut c = Client::open(&w.p("laptop")).unwrap();
    assert!(local.run(&mut c, act(r#"{"do":"deleteBranch","repo":"demo","name":"main"}"#)).is_err());
    local.run(&mut c, act(r#"{"do":"deleteBranch","repo":"demo","name":"topic"}"#)).unwrap();
    assert!(!w.git("laptop", "a", &["ls-remote", "origin"]).contains("refs/heads/topic"));
    let mut c = Client::open(&w.p("laptop")).unwrap();
    // made empty, renamed, deleted
    let made = local.run(&mut c, act(r#"{"do":"create","repo":"empty","description":"Nothing yet"}"#)).unwrap();
    assert_eq!(made["description"], "Nothing yet");
    assert!(local.run(&mut c, act(r#"{"do":"create","repo":"demo"}"#)).is_err());
    let moved = local.run(&mut c, act(r#"{"do":"rename","repo":"demo","to":"demo2"}"#)).unwrap();
    assert_eq!(moved["name"], "demo2");
    let tree = local.run(&mut c, act(r#"{"do":"tree","repo":"demo2"}"#)).unwrap();
    assert!(tree["entries"].as_array().unwrap().iter().any(|e| e["name"] == "README.md"));
    local.run(&mut c, act(r#"{"do":"delete","repo":"empty"}"#)).unwrap();
    let names: Vec<String> = local
        .run(&mut c, act(r#"{"do":"repos"}"#))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, vec!["demo2"]);
    // the site's reads only
    assert!(local.run(&mut c, act(r#"{"do":"public","path":"../../etc"}"#)).is_err());
}

// the name the agent gives the test's own process, as the kernel names it
fn program() -> String {
    commonty_agent::peer::program(std::process::id()).unwrap().label()
}

// nobody there to ask is a no to that step alone: the push's other refs go on
#[test]
fn a_delete_nobody_answered_about_stays_and_the_rest_is_pushed() {
    let w = World::new();
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(&w, "laptop");
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    w.commit("laptop", "a", "main.txt", b"one\n");
    w.git("laptop", "a", &["remote", "add", "origin", "commonty://ann/away"]);
    w.git("laptop", "a", &["push", "-q", "origin", "main", "main:gone"]);
    w.agents.borrow()["laptop"].away(true);
    let kept = w.fails("laptop", &w.p("a"), "git", &["push", "origin", ":gone", "main:beside"]);
    assert!(kept.contains("a delete that was not allowed"), "{kept}");
    let there = w.git("laptop", "a", &["ls-remote", "origin"]);
    assert!(there.contains("refs/heads/gone") && there.contains("refs/heads/beside"), "{there}");
}

#[test]
fn canceled_confirmation_aborts_ordinary_refs_in_the_same_push() {
    use commonty_agent::proto::{Request, Update};
    use std::collections::BTreeMap;
    let w = World::new();
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(&w, "laptop");
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    let tip = w.commit("laptop", "a", "main.txt", b"keep this ref\n");
    w.git("laptop", "a", &["remote", "add", "origin", "commonty://ann/cancel"]);
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    let req = Request::GitPush {
        repo: "cancel".into(), size: 0,
        updates: vec![
            Update { src: None, dst: "refs/heads/main".into(), force: false },
            Update { src: Some(tip.clone()), dst: "refs/heads/ordinary".into(), force: false },
        ],
        listed: BTreeMap::from([("refs/heads/main".into(), tip.clone())]),
    };
    let mut asked = 0;
    let with = |f: &mut dyn FnMut(&mut dyn commonty_git::storage::Storage)| {
        let mut c = commonty_git_testing::open(&w.p("laptop"))?;
        f(&mut c);
        Ok(())
    };
    let result = commonty_git::serve::handle(&with,
        &commonty_git::app::Local::new(&w.p("laptop/agent-git"), "ann"), req, None,
        &mut |_| { asked += 1; Err("authorization ended".into()) });
    assert_eq!(asked, 1);
    assert!(matches!(result, Err(ref why) if why == "authorization ended"));
    let after = w.ask("laptop", Request::GitList { repo: "cancel".into() }).unwrap();
    let refs = after["refs"].as_array().unwrap();
    assert_eq!(refs.len(), 1, "the ordinary update must not run after cancellation");
    assert_eq!(refs[0], serde_json::json!([tip, "refs/heads/main"]));
}

// a workflow file that does not read is in the list `commonty git runs` and
// the repository's page show, with why, and gone once a push mends it
#[test]
fn a_mistake_in_a_workflow_is_in_the_run_list_until_it_is_mended() {
    let w = World::new();
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(&w, "laptop");
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    std::fs::create_dir_all(w.p("a/.commonty/workflows")).unwrap();
    let wrong = w.commit("laptop", "a", ".commonty/workflows/ci.yml", b"on: push\njobs:\n  test: [\n");
    w.git("laptop", "a", &["remote", "add", "origin", "commonty://ann/runs"]);
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    let runs = || w.ask("laptop", Request::GitRuns { repo: "runs".into() }).unwrap();
    let listed = runs();
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    assert_eq!((&listed[0]["conclusion"], &listed[0]["workflow"], &listed[0]["commit"]), (&"invalid".into(), &".commonty/workflows/ci.yml".into(), &wrong.into()));
    assert!(listed[0]["why"].as_str().is_some_and(|y| y.len() > 5), "{listed}");
    let page = commonty_git::app::Local::new(&w.p("laptop/agent-git"), "ann");
    let mut c = commonty_git_testing::open(&w.p("laptop")).unwrap();
    assert_eq!(page.run(&mut c, commonty_git::app::Action::Runs { repo: "runs".into() }).unwrap(), listed, "the page has the same");
    drop(c);
    w.commit("laptop", "a", ".commonty/workflows/ci.yml", b"on: pull_request\njobs: {test: {runs-on: nixos, steps: [{run: make}]}}\n");
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    assert_eq!(runs(), serde_json::json!([]));
}

// A program stopped in a wait leaves none of the app's connections held
#[test]
fn a_stopped_wait_frees_its_connection() {
    use commonty_agent::{frame, ipc, proto};
    let w = World::new();
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(&w, "laptop");
    let since = w.ask("laptop", Request::GitWait { since: None, seconds: 60 }).unwrap()["at"].as_u64();
    let address = w.agent("laptop");
    // more than the app holds at once, each gone while it waits
    for _ in 0..40 {
        let mut s = ipc::connect(&address).unwrap();
        let hello = proto::Hello { version: proto::VERSION, service: Service::Git, interactive: false };
        frame::write_json(&mut s, &hello).unwrap();
        let hello = frame::read_answer(&mut s).unwrap();
        assert!(matches!(hello, proto::Answer::Ok(_)), "{hello:?}");
        frame::write_json(&mut s, &Request::GitWait { since, seconds: 600 }).unwrap();
        drop(s);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    std::thread::sleep(std::time::Duration::from_secs(1));
    w.ask("laptop", Request::GitRepos).unwrap();
}
