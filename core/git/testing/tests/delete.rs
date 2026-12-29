// Deleting a public repository (git.md, Public and private): stock git, two
// devices of one owner and two boxes (directories), its records ordered by
// the users service.
use commonty_agent::client::Client as Agent;
use commonty_agent::proto::{Request, Service};
use commonty_git_testing::{MemoryOrder, TestAgent};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client, Listed};
use commonty_git::storage::Storage;
use commonty_storage::keys::{DeviceKey, Key, Signers};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use tempfile::TempDir;

struct World {
    tmp: TempDir,
    path: String,
    agents: std::cell::RefCell<std::collections::BTreeMap<String, TestAgent>>,
}

fn bin_dir() -> Option<PathBuf> {
    option_env!("CARGO_BIN_EXE_commonty-test-agent").map(|p| Path::new(p).parent().unwrap().to_path_buf())
}

impl World {
    fn new() -> World {
        let tmp = TempDir::new().unwrap();
        let mut path = std::env::var("PATH").unwrap_or_default();
        if let Some(b) = bin_dir() {
            path = std::env::join_paths(std::iter::once(b).chain(std::env::split_paths(&path))).unwrap().to_string_lossy().into_owned();
        }
        World { tmp, path, agents: Default::default() }
    }
    fn agent(&self, device: &str) -> PathBuf {
        let mut agents = self.agents.borrow_mut();
        if !agents.contains_key(device) {
            let address = self.p("agents").join(device).join("agent.sock");
            agents.insert(device.to_string(), TestAgent::start(&self.p(device), "ann", &address).unwrap());
        }
        agents[device].address.clone()
    }
    fn ask(&self, device: &str, req: Request) -> Result<serde_json::Value, String> {
        Agent::connect_at(&self.agent(device), Service::Git, false)?.0.call(&req)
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
    fn git(&self, device: &str, repo: &str, args: &[&str]) -> String {
        self.ok(device, &self.p(repo), "git", args)
    }
    fn commit(&self, device: &str, repo: &str, file: &str, text: &[u8]) -> String {
        std::fs::write(self.p(repo).join(file), text).unwrap();
        self.git(device, repo, &["add", "-A"]);
        self.git(device, repo, &["commit", "-q", "-m", file]);
        self.git(device, repo, &["rev-parse", "HEAD"]).trim().to_string()
    }
    fn away(&self, b: &str) {
        std::fs::rename(self.p(b), self.p(&format!("{b}.away"))).unwrap();
    }
    fn back(&self, b: &str) {
        std::fs::rename(self.p(&format!("{b}.away")), self.p(b)).unwrap();
    }
    // what a device's next fresh look does for a public repository: the
    // boxes that missed a push caught up
    fn repair(&self, device: &str, repo: &str) -> usize {
        let mut c = commonty_git_testing::open(&self.p(device)).unwrap();
        c.sync().unwrap();
        let seen = commonty_git::device::Settings::seen(&self.p(device).join("agent-git"), repo).unwrap();
        let fresh = commonty_git::repo::Fresh::with(commonty_git::repo::reached_all(&c), seen, commonty_git::order::get(&c.owner()));
        let bare = self.p(device).join("agent-git/repos").join(format!("{repo}.git"));
        commonty_git::repo::repair_public(&mut c, repo, &fresh, &bare).unwrap()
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
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

// whether the box's directory (or its set-aside copy) holds `needle`
fn holds(w: &World, b: &str, needle: &[u8]) -> bool {
    let mut all = Vec::new();
    for d in [b.to_string(), format!("{b}.away")] {
        files(&w.p(&d), &mut all);
    }
    all.iter().any(|f| std::fs::read(f).unwrap_or_default().windows(needle.len()).any(|x| x == needle))
}

fn place_of(path: &Path) -> u64 {
    let p = std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned();
    u64::from_le_bytes(blake3::hash(p.as_bytes()).as_bytes()[..8].try_into().unwrap())
}

fn first_device(w: &World, name: &str) {
    let (mut c, _) = Client::init(&w.p(name), name).unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
}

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
    Client::open(&w.p(by)).unwrap().approve(&code).unwrap();
    let (mut c, _) = finish_join(&w.p(name), store).unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
    Client::open(&w.p(by)).unwrap().sync().unwrap();
}

// a garden made public, on both boxes
fn garden(w: &World, order: &Arc<MemoryOrder>) -> Vec<u8> {
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(w, "laptop");
    joined_device(w, "desktop", "laptop");
    let owner = commonty_git_testing::open(&w.p("laptop")).unwrap().owner();
    commonty_git::order::set(&owner, Some(order.clone()));
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    let beans = noise(48 * 1024, 5);
    w.commit("laptop", "a", "beans.bin", &beans);
    w.git("laptop", "a", &["remote", "add", "origin", URL]);
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    w.ask("laptop", Request::GitPublic { repo: "garden".into() }).unwrap();
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", URL, "b"]);
    assert!(holds(w, "box1", &beans[1000..1064]) && holds(w, "box2", &beans[1000..1064]));
    beans[1000..1064].to_vec()
}

const URL: &str = "commonty://ann/garden";

fn listed(w: &World, device: &str) -> String {
    w.ask(device, Request::GitRepos).unwrap().to_string()
}

#[test]
fn a_box_away_at_the_delete_removes_the_repository_when_it_is_back() {
    let order = Arc::new(MemoryOrder::default());
    let w = World::new();
    let needle = garden(&w, &order);

    w.away("box2");
    let answer = w.ask("laptop", Request::GitDelete { repo: "garden".into() }).unwrap();
    assert_eq!((answer["waiting"].as_u64(), answer["boxes"].as_u64()), (Some(1), Some(2)), "{answer}");
    assert!(!holds(&w, "box1", &needle));
    assert!(!listed(&w, "laptop").contains("garden"));

    // back with its public copy: neither device takes it for a repository
    // or copies it anywhere
    w.back("box2");
    assert!(holds(&w, "box2", &needle));
    w.agents.borrow_mut().clear();
    let mut c = commonty_git_testing::open(&w.p("desktop")).unwrap();
    c.sync().unwrap();
    assert!(commonty_git::repo::list(&mut c).is_empty());
    drop(c);
    assert_eq!(w.repair("desktop", "garden"), 0);
    assert!(!holds(&w, "box1", &needle));

    // the other device, started anew, finishes it
    assert!(!listed(&w, "desktop").contains("garden"));
    assert!(!holds(&w, "box2", &needle) && !holds(&w, "box1", &needle));
    let mut c = commonty_git_testing::open(&w.p("desktop")).unwrap();
    c.sync().unwrap();
    assert!(c.list().iter().any(|l| l.path == "git/.deleted/garden/gone-16777216"), "every box confirmed");
}

#[test]
fn a_repository_of_a_deleted_name_is_not_touched_by_the_delete_still_waiting() {
    let order = Arc::new(MemoryOrder::default());
    let w = World::new();
    let needle = garden(&w, &order);
    w.away("box2");
    w.ask("laptop", Request::GitDelete { repo: "garden".into() }).unwrap();

    // made again and public while box2 is still away
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "n"]);
    let peas = noise(48 * 1024, 7);
    let head = w.commit("laptop", "n", "peas.bin", &peas);
    w.git("laptop", "n", &["remote", "add", "origin", URL]);
    w.git("laptop", "n", &["push", "-q", "origin", "main"]);
    w.ask("laptop", Request::GitPublic { repo: "garden".into() }).unwrap();

    w.back("box2");
    assert!(listed(&w, "laptop").contains("garden"));
    assert!(!holds(&w, "box2", &needle) && !holds(&w, "box1", &needle));
    assert!(holds(&w, "box1", &peas[1000..1064]));
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", URL, "c"]);
    assert_eq!(w.git("desktop", "c", &["rev-parse", "HEAD"]).trim(), head);
    assert_eq!(w.git("desktop", "c", &["rev-list", "--count", "HEAD"]).trim(), "1");
}

// the owner's device, stopping at its nth write to storage and after, or
// unable to read what it lists of the orders (its boxes away), or sending
// nothing of its storage yet
struct Stops {
    c: Client,
    left: usize,
    blind: bool,
    slow: bool,
}

impl Stops {
    fn step(&mut self) -> Result<(), String> {
        self.left = self.left.checked_sub(1).ok_or("stopped")?;
        Ok(())
    }
}

impl Storage for Stops {
    fn owner(&self) -> Key { self.c.owner() }
    fn signers(&self) -> Signers { self.c.signers() }
    fn device_key(&self) -> Arc<dyn DeviceKey> { self.c.device_key() }
    fn dir(&self) -> &Path { self.c.dir() }
    fn boxes(&self) -> &[BoxRec] { Storage::boxes(&self.c) }
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> { self.c.store(place) }
    fn list(&self) -> Vec<Listed> { self.c.list() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        if self.blind && name.starts_with("git/.deleted/") {
            return Err("no box answers".into());
        }
        Storage::get(&self.c, name)
    }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        self.step()?;
        Storage::put(&mut self.c, name, data)
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        self.step()?;
        Storage::delete(&mut self.c, name)
    }
    fn sync(&mut self) -> Result<(), String> { if self.slow { Ok(()) } else { Storage::sync(&mut self.c) } }
    fn put_reader(&mut self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        self.step()?;
        Storage::put_reader(&mut self.c, name, r)
    }
    fn reader(&self, name: &str) -> Result<Box<dyn std::io::Read + '_>, String> { Storage::reader(&self.c, name) }
    fn on_boxes(&self, prefix: &str) -> bool { self.c.on_boxes(prefix) }
}

// a private garden with one commit, known to two devices
fn private_garden(w: &World) {
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(w, "laptop");
    joined_device(w, "desktop", "laptop");
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    w.commit("laptop", "a", "README.md", b"# Garden\n");
    w.git("laptop", "a", &["remote", "add", "origin", URL]);
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
}

fn synced(w: &World, device: &str) -> Client {
    let mut c = commonty_git_testing::open(&w.p(device)).unwrap();
    c.sync().unwrap();
    c
}

#[test]
fn an_order_that_cannot_be_read_still_counts() {
    let order = Arc::new(MemoryOrder::default());
    let w = World::new();
    garden(&w, &order);
    w.away("box2");
    w.ask("laptop", Request::GitDelete { repo: "garden".into() }).unwrap();
    w.back("box2");
    let mut s = Stops { c: synced(&w, "desktop"), left: usize::MAX, blind: true, slow: false };
    assert!(commonty_git::repo::list(&mut s).is_empty());
}

#[test]
fn a_box_that_has_not_removed_the_old_one_takes_nothing_of_the_new() {
    let order = Arc::new(MemoryOrder::default());
    let w = World::new();
    garden(&w, &order);
    w.away("box2");
    w.ask("laptop", Request::GitDelete { repo: "garden".into() }).unwrap();
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "n"]);
    let peas = noise(48 * 1024, 7);
    let head = w.commit("laptop", "n", "peas.bin", &peas);
    w.git("laptop", "n", &["remote", "add", "origin", URL]);
    w.git("laptop", "n", &["push", "-q", "origin", "main"]);
    w.ask("laptop", Request::GitPublic { repo: "garden".into() }).unwrap();
    // box2 back, and written to before anything has cleaned it
    w.back("box2");
    w.repair("laptop", "garden");
    assert!(!holds(&w, "box2", &peas[1000..1064]));
    // cleaned with box1 away, then pushed to it alone, and box1 back
    w.away("box1");
    listed(&w, "laptop");
    w.back("box1");
    listed(&w, "laptop");
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", URL, "c"]);
    assert_eq!(w.git("desktop", "c", &["rev-parse", "HEAD"]).trim(), head);
}

#[test]
fn a_delete_stopped_after_any_write_is_finished_later() {
    for left in 0.. {
        let w = World::new();
        private_garden(&w);
        let mut s = Stops { c: synced(&w, "laptop"), left, blind: false, slow: false };
        let done = commonty_git::repo::delete(&mut s, "garden").is_ok();
        let complete = s.left > 0;
        let mut c = s.c;
        if !done {
            // nothing written: the repository is as it was
            assert!(c.list().iter().any(|l| l.path.starts_with("git/garden/tips/")), "failed after removing files, at {left}");
            assert_eq!(commonty_git::repo::list(&mut c).len(), 1, "unlisted but failed, at {left}");
            continue;
        }
        commonty_git::repo::finish_deletes(&mut c);
        let rest: Vec<String> = c.list().into_iter().map(|l| l.path).filter(|p| p.starts_with("git/garden/")).collect();
        assert!(rest.is_empty(), "left at {left}: {rest:?}");
        assert!(commonty_git::repo::list(&mut c).is_empty());
        if complete {
            break;
        }
    }
}

#[test]
fn changes_made_offline_before_a_delete_do_not_bring_it_back() {
    let w = World::new();
    private_garden(&w);
    drop(synced(&w, "desktop"));
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", URL, "b"]);
    // the desktop, offline, changes it twice; the laptop, not knowing, deletes
    w.ask("desktop", Request::GitDescribe { repo: "garden".into(), description: Some("zero".into()), topics: None, default_branch: None }).unwrap();
    w.away("box1");
    w.away("box2");
    for text in ["one", "two"] {
        w.ask("desktop", Request::GitDescribe { repo: "garden".into(), description: Some(text.into()), topics: None, default_branch: None }).unwrap();
    }
    w.back("box1");
    w.back("box2");
    w.ask("laptop", Request::GitDelete { repo: "garden".into() }).unwrap();
    drop(synced(&w, "desktop"));
    drop(synced(&w, "laptop"));
    for device in ["laptop", "desktop"] {
        assert!(!listed(&w, device).contains("garden"), "{device}");
    }
}

// what a device saved offline, not knowing of the delete, may be its only copy
#[test]
fn a_push_saved_offline_before_a_delete_is_kept_aside() {
    let w = World::new();
    private_garden(&w);
    drop(synced(&w, "desktop"));
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", URL, "b"]);
    w.ask("laptop", Request::GitDelete { repo: "garden".into() }).unwrap();
    // the desktop, offline, saves a push
    w.away("box1");
    w.away("box2");
    w.commit("desktop", "b", "beans.txt", b"beans\n");
    let out = w.run("desktop", &w.tmp.path().join("b"), "git", &["push", "-q", "origin", "main"]);
    let (saved, said) = (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned());
    w.back("box1");
    w.back("box2");
    let mut c = synced(&w, "desktop");
    let tips = |c: &Client| c.list().into_iter().filter(|l| l.path.starts_with("git/garden/tips/")).count();
    let before = tips(&c);
    println!("offline push saved: {saved} {said}; tips {before}");
    commonty_git::repo::finish_deletes(&mut c);
    assert!(commonty_git::repo::list(&mut c).is_empty());
    assert_eq!(tips(&c), 0);
    let left = c.list().into_iter().filter(|l| l.path.starts_with("git/.deleted/garden/left-") && l.path.contains("/tips/")).count();
    assert_eq!(left, before);
    assert!(!saved || before > 0);
}

// a second repository, `name`, pushed and made public
fn other(w: &World, name: &str, file: &[u8]) -> String {
    let url = format!("commonty://ann/{name}");
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "n"]);
    let head = w.commit("laptop", "n", "peas.bin", file);
    w.git("laptop", "n", &["remote", "add", "origin", &url]);
    w.git("laptop", "n", &["push", "-q", "origin", "main"]);
    w.ask("laptop", Request::GitPublic { repo: name.into() }).unwrap();
    head
}

#[test]
fn a_rename_to_a_name_still_being_deleted_keeps_the_two_apart() {
    let order = Arc::new(MemoryOrder::default());
    let w = World::new();
    let needle = garden(&w, &order);
    let peas = noise(48 * 1024, 7);
    other(&w, "beans", &peas);
    w.away("box2");
    w.ask("laptop", Request::GitDelete { repo: "garden".into() }).unwrap();
    let mut c = synced(&w, "laptop");
    let seen = commonty_git::device::Settings::seen(&w.p("laptop").join("agent-git"), "beans").unwrap();
    let fresh = commonty_git::repo::Fresh::sync(&mut c, seen);
    // box2 may hold what no other box has: only when told to go on without it
    assert!(commonty_git::repo::rename(&mut c, "beans", "garden", &fresh).unwrap_err().contains("nothing was changed"));
    commonty_git::repo::rename_with(&mut c, "beans", "garden", &fresh, true).unwrap();
    drop(c);

    let more = noise(48 * 1024, 11);
    let head = w.commit("laptop", "n", "more.bin", &more);
    w.git("laptop", "n", &["remote", "set-url", "origin", URL]);
    w.git("laptop", "n", &["push", "-q", "origin", "main"]);

    // box2 back, and written to before anything has cleaned it
    w.back("box2");
    w.repair("laptop", "garden");
    assert!(!holds(&w, "box2", &more[1000..1064]));
    // then both deletes finish: garden's old files and beans'
    assert!(listed(&w, "laptop").contains("garden"));
    for gone in [&needle[..], &peas[1000..1064]] {
        assert!(!holds(&w, "box2", gone));
    }
    assert!(!holds(&w, "box1", &needle));
    assert!(holds(&w, "box1", &peas[1000..1064]) && holds(&w, "box1", &more[1000..1064]));
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", URL, "c"]);
    assert_eq!(w.git("desktop", "c", &["rev-parse", "HEAD"]).trim(), head);
}

#[test]
fn a_second_delete_while_the_first_still_waits_removes_both() {
    let order = Arc::new(MemoryOrder::default());
    let w = World::new();
    let needle = garden(&w, &order);
    w.away("box2");
    w.ask("laptop", Request::GitDelete { repo: "garden".into() }).unwrap();
    let peas = noise(48 * 1024, 7);
    other(&w, "garden", &peas);
    let done = w.ask("laptop", Request::GitDelete { repo: "garden".into() }).unwrap();
    assert_eq!(done["waiting"], 1, "{done}");
    assert!(!holds(&w, "box1", &peas[1000..1064]));

    w.back("box2");
    for device in ["desktop", "laptop"] {
        assert!(!listed(&w, device).contains("garden"), "{device}");
    }
    for b in ["box1", "box2"] {
        assert!(!holds(&w, b, &needle) && !holds(&w, b, &peas[1000..1064]), "{b}");
    }
    let c = synced(&w, "laptop");
    assert!(c.list().iter().any(|l| l.path == "git/.deleted/garden/gone-33554432"), "every box confirmed");
}

// numbers for issues as the users service gives them, one after another; the
// laptop's key stands in for the names key
struct Numbers(Arc<dyn DeviceKey>, PathBuf);

impl commonty_git::talk::Counter for Numbers {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        let n = std::fs::read_to_string(&self.1).map_or(0, |t| t.parse().unwrap()) + 1;
        std::fs::write(&self.1, n.to_string()).unwrap();
        Ok((n, self.0.sign(&commonty_git::talk::number_message(rid, n, subject))))
    }
}

// what the app does on the laptop, its boxes as they are
fn does(w: &World, action: serde_json::Value) -> Result<serde_json::Value, String> {
    let mut c = commonty_git_testing::open(&w.p("laptop")).unwrap();
    let key = c.device_key();
    let names = key.public();
    let action = serde_json::from_value(action).unwrap();
    commonty_git::app::Local::new(&w.p("laptop/app-git"), "ann").with_counter(Arc::new(Numbers(key, w.p("numbers"))), Some(names)).run(&mut c, action)
}

fn titles(w: &World) -> Vec<String> {
    let all = does(w, serde_json::json!({ "do": "issues", "repo": "garden", "kind": "issue" })).unwrap();
    let mut t: Vec<String> = all["items"].as_array().unwrap().iter().map(|i| i["title"].as_str().unwrap().to_string()).collect();
    t.sort();
    t
}

// the batches of comments a box holds
fn talk(w: &World, b: &str) -> Vec<PathBuf> {
    let mut all = Vec::new();
    files(&w.p(b), &mut all);
    all.retain(|f| f.parent().is_some_and(|d| d.ends_with("pub/garden/talk")));
    all
}

fn say(w: &World, title: &str) {
    does(w, serde_json::json!({ "do": "newIssue", "repo": "garden", "title": title, "body": "" })).unwrap();
}

fn private(w: &World, without: bool) -> Result<serde_json::Value, String> {
    does(w, serde_json::json!({ "do": "visibility", "repo": "garden", "public": false, "loseMissing": without }))
}

/// A comment one box alone holds is not left behind while that box is away
#[test]
fn going_private_waits_for_the_box_that_has_a_comment() {
    let Some(_) = bin_dir() else { return };
    let w = World::new();
    garden(&w, &Arc::new(MemoryOrder::default()));
    say(&w, "Which beans");
    w.away("box1");
    say(&w, "Which peas");
    w.back("box1");
    assert_eq!((talk(&w, "box1").len(), talk(&w, "box2").len()), (1, 2));
    w.away("box2");
    for change in [private(&w, false), does(&w, serde_json::json!({ "do": "rename", "repo": "garden", "to": "orchard" }))] {
        let e = change.unwrap_err();
        assert!(e.contains(commonty_git::talk::WITHOUT) && e.contains("1 of your boxes"), "{e}");
    }
    // nothing changed: it is public, and takes a push
    w.commit("laptop", "a", "peas.txt", b"peas");
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    w.back("box2");
    private(&w, false).unwrap();
    assert_eq!(titles(&w), ["Which beans", "Which peas"]);
}

/// A box that was away gets the comments it missed
#[test]
fn a_box_that_was_away_is_given_the_comments_too() {
    let Some(_) = bin_dir() else { return };
    let w = World::new();
    garden(&w, &Arc::new(MemoryOrder::default()));
    say(&w, "Which beans");
    w.away("box1");
    say(&w, "Which peas");
    w.back("box1");
    // one that is not its owner's is not carried
    let one = talk(&w, "box2").remove(0);
    let made = b"not signed by anyone";
    std::fs::write(one.with_file_name(blake3::hash(made).to_hex().to_string()), made).unwrap();
    assert_eq!(w.repair("laptop", "garden"), 1);
    assert_eq!(talk(&w, "box1").len(), 2);
    // and one box alone is then enough
    w.away("box2");
    private(&w, true).unwrap();
    assert_eq!(titles(&w), ["Which beans", "Which peas"]);
}

/// What a box lists and cannot give stops it once, and only until its owner
/// goes on without it
#[test]
fn a_comment_no_box_gives_back_does_not_keep_a_repository_public() {
    let Some(_) = bin_dir() else { return };
    let w = World::new();
    garden(&w, &Arc::new(MemoryOrder::default()));
    say(&w, "Which beans");
    std::fs::write(talk(&w, "box2")[0].with_file_name("ab".repeat(32)), b"damaged").unwrap();
    let e = private(&w, false).unwrap_err();
    assert!(e.contains(commonty_git::talk::WITHOUT) && e.contains("1 of the comments"), "{e}");
    w.commit("laptop", "a", "peas.txt", b"peas");
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    assert!(private(&w, false).is_err());
    private(&w, true).unwrap();
    assert_eq!(titles(&w), ["Which beans"]);
}

/// While one device still sends what it made private, no device clears the
/// public copy; once all of it is there, the next look does
#[test]
fn another_device_waits_until_everything_is_moved() {
    use commonty_git::repo::{self, Fresh};
    let order = Arc::new(MemoryOrder::default());
    let w = World::new();
    let needle = garden(&w, &order);
    let both = |w: &World| holds(w, "box1", &needle) && holds(w, "box2", &needle);
    let mut s = Stops { c: synced(&w, "laptop"), left: usize::MAX, blind: false, slow: true };
    let fresh = |c: &dyn Storage| Fresh::with(true, 0, commonty_git::order::get(&c.owner()));
    let f = fresh(&s);
    repo::move_to(&mut s, "garden", false, &f).unwrap();
    assert!(both(&w), "it stays while its device still sends");
    let look = || {
        let mut c = synced(&w, "desktop");
        let (m, public) = repo::locate(&mut c, "garden");
        assert!(!public, "it reads as private");
        let f = fresh(&c);
        repo::clean_public(&mut c, "garden", &m.unwrap().1, &f).unwrap();
        repo::retry_purges(&mut c, &|_| Ok(0));
        repo::list(&mut c).len()
    };
    look();
    assert!(both(&w), "it stays at another device's look");
    s.slow = false;
    s.sync().unwrap();
    drop(s);
    assert_eq!(look(), 1);
    assert!(!holds(&w, "box1", &needle) && !holds(&w, "box2", &needle));
    w.agents.borrow_mut().clear();
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", URL, "again"]);
    assert_eq!(w.git("desktop", "again", &["rev-parse", "HEAD"]), w.git("laptop", "a", &["rev-parse", "HEAD"]));
}

/// A purge written down for a repository with a dot in its name, or called
/// like the folder of the others, is found again
#[test]
fn a_purge_waits_under_any_name() {
    use commonty_git::repo;
    for name in ["my.garden", "history"] {
        let order = Arc::new(MemoryOrder::default());
        let w = World::new();
        garden(&w, &order);
        let peas = noise(48 * 1024, 7);
        w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "n"]);
        w.commit("laptop", "n", "peas.bin", &peas);
        w.git("laptop", "n", &["remote", "add", "origin", &format!("commonty://ann/{name}")]);
        w.git("laptop", "n", &["push", "-q", "origin", "main"]);
        w.ask("laptop", Request::GitPublic { repo: name.into() }).unwrap();
        w.away("box2");
        // its owner goes on without the box that is away
        w.ask("laptop", Request::GitPrivate { repo: name.into(), lose_missing: true }).unwrap();
        w.back("box2");
        assert!(holds(&w, "box2", &peas[1000..1064]));
        repo::retry_purges(&mut synced(&w, "laptop"), &|_| Ok(0));
        assert!(!holds(&w, "box2", &peas[1000..1064]), "{name}");
    }
}

/// What is changed on one device while another still sends what it made
/// private: shown as made, nothing of the public copy goes for it, and it is
/// written once the rest is there
#[test]
fn a_change_waits_for_what_another_device_sends() {
    use commonty_git::repo::{self, Fresh};
    use serde_json::json;
    let changes = [
        json!({ "do": "describe", "repo": "garden", "description": "Beans" }),
        json!({ "do": "describe", "repo": "garden", "topics": ["beans"] }),
        json!({ "do": "rename", "repo": "garden", "to": "Garden" }),
        json!({ "do": "rename", "repo": "garden", "to": "orchard" }),
        json!({ "do": "visibility", "repo": "garden", "public": true }),
    ];
    for change in changes {
        let order = Arc::new(MemoryOrder::default());
        let w = World::new();
        let needle = garden(&w, &order);
        let both = |w: &World| holds(w, "box1", &needle) && holds(w, "box2", &needle);
        let tip = w.git("laptop", "a", &["rev-parse", "HEAD"]);
        let mut s = Stops { c: synced(&w, "laptop"), left: usize::MAX, blind: false, slow: true };
        let f = Fresh::with(true, 0, commonty_git::order::get(&s.owner()));
        repo::move_to(&mut s, "garden", false, &f).unwrap();

        let local = commonty_git::app::Local::new(&w.p("desktop/app-git"), "ann");
        let run = |c: &mut Client, a: &serde_json::Value| local.run(c, serde_json::from_value(a.clone()).unwrap());
        let mut c = synced(&w, "desktop");
        let made = run(&mut c, &change).unwrap();
        match &change {
            a if a["to"] == "orchard" => assert_eq!((&made["name"], &made["coming"]["name"]), (&json!("garden"), &json!("orchard"))),
            a if a["to"] == "Garden" => assert_eq!(made["coming"]["name"], "Garden"),
            a if a["public"] == true => assert_eq!((&made["public"], &made["coming"]["public"]), (&json!(false), &json!(true))),
            a => assert!(made["description"] == a["description"] || made["topics"] == a["topics"], "{made}"),
        }
        local.tidy(&mut c, "garden").unwrap();
        drop(c);
        // the device that sends looks too, and one that starts anew
        repo::retry_purges(&mut s, &|_| Ok(0));
        let mut c = synced(&w, "desktop");
        local.tidy(&mut c, "garden").unwrap();
        assert!(both(&w), "it stays: {change}");
        assert_eq!(repo::list(&mut c).iter().map(|m| m.repo.clone()).collect::<Vec<_>>(), ["garden"]);
        drop(c);

        s.slow = false;
        s.sync().unwrap();
        drop(s);
        let mut c = synced(&w, "desktop");
        local.order_all(&mut c).unwrap();
        let name = change["to"].as_str().unwrap_or("garden");
        let card = run(&mut c, &json!({ "do": "repo", "repo": name })).unwrap();
        assert_eq!((card["name"].as_str(), &card["coming"]), (Some(name), &serde_json::Value::Null), "{card}");
        for k in ["description", "topics", "public"] {
            assert!(change.get(k).is_none_or(|v| card[k] == *v), "{k}: {card}");
        }
        drop(c);
        // whole on every device under the name it has now
        w.agents.borrow_mut().clear();
        for d in ["laptop", "desktop"] {
            let to = format!("again-{d}");
            w.ok(d, w.tmp.path(), "git", &["clone", "-q", &format!("commonty://ann/{name}"), &to]);
            assert_eq!(w.git(d, &to, &["rev-parse", "HEAD"]), tip, "{change}");
        }
    }
}

/// A record another device's app wrote on top before the rest came stands
/// for no files either
#[test]
fn a_record_written_too_early_clears_nothing() {
    use commonty_git::repo::{self, Fresh};
    let order = Arc::new(MemoryOrder::default());
    let w = World::new();
    let needle = garden(&w, &order);
    let mut s = Stops { c: synced(&w, "laptop"), left: usize::MAX, blind: false, slow: true };
    let f = Fresh::with(true, 0, commonty_git::order::get(&s.owner()));
    repo::move_to(&mut s, "garden", false, &f).unwrap();
    let mut c = synced(&w, "desktop");
    let (_, mut m) = repo::locate(&mut c, "garden").0.unwrap();
    m.description = "Beans".into();
    m.seq += 1;
    let f = Fresh::with(true, 0, commonty_git::order::get(&c.owner()));
    let b = f.record(&c, m).unwrap().encode();
    let id = blake3::hash(&b).to_hex().to_string();
    let mut a = repo::area(&mut c, "garden", false);
    a.put_all(None, &[(format!("meta/{id}"), b)]).unwrap();
    a.done().unwrap();
    drop(a);
    let local = commonty_git::app::Local::new(&w.p("desktop/app-git"), "ann");
    local.tidy(&mut c, "garden").unwrap();
    assert!(holds(&w, "box1", &needle) && holds(&w, "box2", &needle));
    s.slow = false;
    s.sync().unwrap();
    c.sync().unwrap();
    local.tidy(&mut c, "garden").unwrap();
    assert!(!holds(&w, "box1", &needle) && !holds(&w, "box2", &needle));
}

/// A name that waited while the repository's rules were still on their way
/// stays when one of them needs others, and says why
#[test]
fn a_waiting_name_meets_the_rules_that_come() {
    use commonty_git::repo::{self, Fresh};
    use serde_json::json;
    let order = Arc::new(MemoryOrder::default());
    let w = World::new();
    garden(&w, &order);
    say(&w, "Which beans");
    does(&w, json!({ "do": "rulesetSave", "repo": "garden", "set": { "name": "main", "tags": false, "enforcement": "active", "include": ["~DEFAULT_BRANCH"], "exclude": [],
        "rules": [{ "type": "checks", "names": ["test"], "strict": false, "elsewhere": false }], "bypass": [] } })).unwrap();
    let mut s = Stops { c: synced(&w, "laptop"), left: usize::MAX, blind: false, slow: true };
    let f = Fresh::with(true, 0, commonty_git::order::get(&s.owner()));
    repo::move_to(&mut s, "garden", false, &f).unwrap();
    let local = commonty_git::app::Local::new(&w.p("desktop/app-git"), "ann");
    let run = |a: serde_json::Value| local.run(&mut synced(&w, "desktop"), serde_json::from_value(a).unwrap()).unwrap();
    assert_eq!(run(json!({ "do": "rename", "repo": "garden", "to": "orchard" }))["coming"]["name"], "orchard");
    s.slow = false;
    s.sync().unwrap();
    drop(s);
    local.order_all(&mut synced(&w, "desktop")).unwrap();
    let card = run(json!({ "do": "repo", "repo": "garden" }));
    assert_eq!(card["coming"]["name"], "orchard");
    assert!(card["coming"]["said"].as_str().unwrap().contains("keeps its name"), "{card}");
    // its own name again: nothing waits
    assert_eq!(run(json!({ "do": "rename", "repo": "garden", "to": "garden" }))["coming"], serde_json::Value::Null);
}

// How a change that waits on the desktop comes to be taken back
#[derive(Clone, Copy, Debug, PartialEq)]
enum Taken { Waiting, Arrived, Failed, Restarted }

/// What is taken back while it waits never happens, whatever came between:
/// no public file is written, and no other name
#[test]
fn what_is_taken_back_while_it_waits_never_happens() {
    use commonty_git::repo::{self, Fresh};
    use serde_json::json;
    let public = |on: bool| json!({ "do": "visibility", "repo": "garden", "public": on });
    let name = |to: &str| json!({ "do": "rename", "repo": "garden", "to": to });
    for (asked, back) in [(public(true), public(false)), (name("orchard"), name("garden"))] {
        for taken in [Taken::Waiting, Taken::Arrived, Taken::Failed, Taken::Restarted] {
            for program in [false, true] {
                // programs give no new names
                if program && asked["do"] == "rename" {
                    continue;
                }
                let case = format!("{asked} {taken:?}, by a program: {program}");
                let order = Arc::new(MemoryOrder::default());
                let w = World::new();
                let needle = garden(&w, &order);
                let held = |w: &World| holds(w, "box1", &needle) || holds(w, "box2", &needle);
                let mut s = Stops { c: synced(&w, "laptop"), left: usize::MAX, blind: false, slow: true };
                let f = Fresh::with(true, 0, commonty_git::order::get(&s.owner()));
                repo::move_to(&mut s, "garden", false, &f).unwrap();
                w.agents.borrow_mut().clear();
                // the app keeps what waits in its folder, a program's agent in its own
                let new = || commonty_git::app::Local::new(&w.p("desktop").join(if program { "agent-git" } else { "app-git" }), "ann");
                let mut local = new();
                let run = |local: &commonty_git::app::Local, a: &serde_json::Value| match program {
                    true if a["public"] == true => w.ask("desktop", Request::GitPublic { repo: "garden".into() }),
                    true => w.ask("desktop", Request::GitPrivate { repo: "garden".into(), lose_missing: false }),
                    false => local.run(&mut synced(&w, "desktop"), serde_json::from_value(a.clone()).unwrap()),
                };
                let made = run(&local, &asked).unwrap();
                assert!(made["coming"]["public"] == true || made["coming"]["name"] == "orchard", "{case}: {made}");
                let arrive = |s: &mut Stops| {
                    s.slow = false;
                    s.sync().unwrap();
                    repo::retry_purges(s, &|_| Ok(0));
                    assert!(!held(&w), "{case}: nothing public is left");
                };
                let look = |local: &commonty_git::app::Local| local.tidy(&mut synced(&w, "desktop"), "garden").unwrap();
                if taken != Taken::Waiting {
                    arrive(&mut s);
                }
                if taken == Taken::Failed {
                    order.away.store(true, std::sync::atomic::Ordering::SeqCst);
                    look(&local);
                    order.away.store(false, std::sync::atomic::Ordering::SeqCst);
                    let file = w.p("desktop").join(if program { "agent-git" } else { "app-git" }).join("later.json");
                    let waits: serde_json::Value = commonty_storage::kept::read_twice(&file, |b| serde_json::from_slice(b).ok()).unwrap().unwrap();
                    assert!(waits["garden"]["said"].is_string(), "{case}: tried and failed: {waits}");
                }
                if taken == Taken::Restarted {
                    w.agents.borrow_mut().clear();
                    local = new();
                }
                let ordered = || order.ordered.lock().unwrap().iter().filter(|p| **p).count();
                let before = ordered();
                let now = run(&local, &back).unwrap();
                assert_eq!((&now["public"], now["coming"].is_null() || now["coming"] == json!({ "public": false, "name": null })), (&json!(false), true), "{case}: {now}");
                if taken == Taken::Waiting {
                    arrive(&mut s);
                }
                look(&local);
                w.ask("desktop", Request::GitRepos).unwrap();
                look(&local);
                assert_eq!(ordered(), before, "{case}: it was public");
                assert!(!held(&w), "{case}: a public file");
                let mut c = synced(&w, "desktop");
                assert_eq!(repo::list(&mut c).iter().map(|m| (m.repo.clone(), m.public)).collect::<Vec<_>>(), [("garden".to_string(), false)], "{case}");
                assert!(repo::locate(&mut c, "orchard").0.is_none(), "{case}");
            }
        }
    }
}

/// Going public that waited for more than a day is asked again, with what was
/// added since, and not done by itself
#[test]
fn going_public_is_asked_again_after_a_day() {
    use commonty_git::repo::{self, Fresh};
    use serde_json::json;
    for hours in [23, 25] {
        let order = Arc::new(MemoryOrder::default());
        let w = World::new();
        garden(&w, &order);
        let mut s = Stops { c: synced(&w, "laptop"), left: usize::MAX, blind: false, slow: true };
        let f = Fresh::with(true, 0, commonty_git::order::get(&s.owner()));
        repo::move_to(&mut s, "garden", false, &f).unwrap();
        let local = commonty_git::app::Local::new(&w.p("desktop/app-git"), "ann");
        let run = |a: serde_json::Value| local.run(&mut synced(&w, "desktop"), serde_json::from_value(a).unwrap()).unwrap();
        run(json!({ "do": "visibility", "repo": "garden", "public": true }));
        // as if asked so many hours ago
        let file = w.p("desktop/app-git/later.json");
        let mut waits: serde_json::Value = commonty_storage::kept::read_twice(&file, |b| serde_json::from_slice(b).ok()).unwrap().unwrap();
        let asked = waits["garden"]["asked"].as_u64().unwrap();
        waits["garden"]["asked"] = json!(asked - hours * 3600);
        commonty_storage::kept::write_twice(&file, &serde_json::to_vec(&waits).unwrap()).unwrap();
        s.slow = false;
        s.sync().unwrap();
        drop(s);
        w.agents.borrow_mut().clear();
        for text in ["peas", "leeks"] {
            w.commit("laptop", "a", text, text.as_bytes());
        }
        w.git("laptop", "a", &["push", "-q", "origin", "main"]);
        for _ in 0..2 {
            local.tidy(&mut synced(&w, "desktop"), "garden").unwrap();
            let card = run(json!({ "do": "repo", "repo": "garden" }));
            if hours == 23 {
                assert_eq!((&card["public"], &card["coming"]), (&json!(true), &serde_json::Value::Null));
            } else {
                assert_eq!((&card["public"], &card["coming"]["again"], &card["coming"]["commits"]), (&json!(false), &json!(true), &json!(2)), "{card}");
            }
        }
        if hours == 25 {
            let card = run(json!({ "do": "visibility", "repo": "garden", "public": true }));
            assert_eq!((&card["public"], &card["coming"]), (&json!(true), &serde_json::Value::Null), "a yes is a yes");
        }
    }
}
