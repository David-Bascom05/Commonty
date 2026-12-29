// A public repository with its records ordered by the users service (git.md,
// Public and private), stock git on two devices of one owner and two boxes
// (directories): with one box away a public push goes to the other, and the
// box catches up when a device next looks; going private while a box is
// away, a device that reaches only that box writes nothing in the clear; the
// controller's placement decides which box a push must reach. Its own test
// binary: the order is the process's (commonty_git::order::set).
use commonty_agent::client::Client as Agent;
use commonty_agent::proto::{Request, Service};
use commonty_git_testing::{MemoryOrder, TestAgent};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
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
    fn fails(&self, device: &str, cwd: &Path, prog: &str, args: &[&str]) -> String {
        let o = self.run(device, cwd, prog, args);
        assert!(!o.status.success(), "{prog} {args:?} should have failed");
        String::from_utf8_lossy(&o.stderr).into_owned()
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

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

// a real pack of a commit no signed tip of the repository reaches
fn stray_pack(w: &World) -> Vec<u8> {
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "stray"]);
    w.commit("laptop", "stray", "other.txt", b"from elsewhere\n");
    let objects = w.git("laptop", "stray", &["rev-list", "--objects", "--all"]);
    let ids: String = objects.lines().map(|l| format!("{}\n", l.split(' ').next().unwrap())).collect();
    let mut child = Command::new("git")
        .args(["pack-objects", "--stdout"])
        .current_dir(w.p("stray"))
        .env("PATH", &w.path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(ids.as_bytes()).unwrap();
    let o = child.wait_with_output().unwrap();
    assert!(o.status.success());
    o.stdout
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

#[test]
fn one_box_away_stops_no_public_push_and_going_private_still_holds() {
    let order = Arc::new(MemoryOrder::default());
    let w = World::new();
    std::fs::create_dir_all(w.p("home")).unwrap();
    first_device(&w, "laptop");
    joined_device(&w, "desktop", "laptop");
    let owner = commonty_git_testing::open(&w.p("laptop")).unwrap().owner();
    commonty_git::order::set(&owner, Some(order.clone()));
    let url = "commonty://ann/garden";

    // made, and made public, with both boxes there: its records ordered
    w.ok("laptop", w.tmp.path(), "git", &["init", "-q", "-b", "main", "a"]);
    w.commit("laptop", "a", "README.md", b"# Garden\n");
    w.git("laptop", "a", &["remote", "add", "origin", url]);
    w.git("laptop", "a", &["push", "-q", "origin", "main"]);
    w.ask("laptop", Request::GitPublic { repo: "garden".into() }).unwrap();
    w.ok("desktop", w.tmp.path(), "git", &["clone", "-q", url, "b"]);

    // box2 away: the push goes to box1, which serves it; nothing waits on box2
    w.away("box2");
    let beans = noise(48 * 1024, 5);
    let pushed = w.commit("desktop", "b", "beans.bin", &beans);
    w.git("desktop", "b", &["push", "-q", "origin", "main"]);
    assert!(holds(&w, "box1", &beans[1000..1064]));
    assert!(!holds(&w, "box2", &beans[1000..1064]));
    w.ok("laptop", w.tmp.path(), "git", &["clone", "-q", url, "c"]);
    assert_eq!(w.git("laptop", "c", &["rev-parse", "HEAD"]).trim(), pushed);

    // a box's own files beside it: a made-up record and pack, and a whole
    // pack of objects no signed tip reaches, each named by its hash
    let pubdir = |b: &str| w.p(b).join("git/pub/garden");
    let junk = b"not a record".to_vec();
    let junk_id = hex(blake3::hash(&junk).as_bytes());
    std::fs::write(pubdir("box1").join("tips").join(&junk_id), &junk).unwrap();
    std::fs::write(pubdir("box1").join("packs").join(format!("{junk_id}.1.0.{junk_id}")), &junk).unwrap();
    // a box that sends more than the set it lists: one part claimed, the
    // bytes past a part's most, named by their own hash
    let big = noise(16 * 1024 * 1024 + 1, 3);
    let big_id = hex(blake3::hash(&big).as_bytes());
    std::fs::write(pubdir("box1").join("packs").join(format!("{big_id}.1.0.{big_id}")), &big).unwrap();
    let stray = stray_pack(&w);
    let stray_id = hex(blake3::hash(&stray).as_bytes());
    std::fs::write(pubdir("box1").join("packs").join(format!("{stray_id}.1.0.{stray_id}")), &stray).unwrap();

    // box2 back: the next look carries the push over to it, and only what
    // the signed records reach
    w.back("box2");
    assert!(w.repair("laptop", "garden") > 0);
    assert!(holds(&w, "box2", &beans[1000..1064]));
    assert!(!pubdir("box2").join("tips").join(&junk_id).exists());
    let box2_packs: Vec<String> = std::fs::read_dir(pubdir("box2").join("packs")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(!box2_packs.iter().any(|n| n.starts_with(&junk_id) || n.starts_with(&stray_id) || n.starts_with(&big_id)), "{box2_packs:?}");
    assert_eq!(w.repair("laptop", "garden"), 0, "nothing left to carry");

    // the controller places public Git on box2 alone, and box2 is away: a
    // push reaching only box1 is not served by anyone, so it is refused
    *order.placed.lock().unwrap() = Some(vec!["box2".into()]);
    w.away("box2");
    w.commit("desktop", "b", "peas.txt", b"peas\n");
    let unserved = w.fails("desktop", &w.p("b"), "git", &["push", "origin", "main"]);
    assert!(unserved.contains("no box that serves public repositories took it"), "{unserved}");
    w.back("box2");
    w.git("desktop", "b", &["push", "-q", "origin", "main"]);
    // a name the controller gives that is no box this device knows says nothing
    *order.placed.lock().unwrap() = Some(vec!["elsewhere".into()]);
    w.away("box2");
    w.commit("desktop", "b", "corn.txt", b"corn\n");
    w.git("desktop", "b", &["push", "-q", "origin", "main"]);
    w.back("box2");
    *order.placed.lock().unwrap() = None;

    // going private while box2 is away, which may hold what no other box has:
    // only when told to go on without it; ordered first, then box1 cleaned
    w.git("desktop", "b", &["pull", "-q", "--no-rebase", "origin", "main"]);
    w.away("box2");
    let said = w.ask("laptop", Request::GitPrivate { repo: "garden".into(), lose_missing: false }).unwrap_err();
    assert!(said.contains("nothing was changed") && said.contains("1 of your boxes does not answer"), "{said}");
    assert!(holds(&w, "box1", &beans[1000..1064]));
    w.ask("laptop", Request::GitPrivate { repo: "garden".into(), lose_missing: true }).unwrap();
    // the users service ordered the private record: box1 purged the public
    // copy at once, retained versions too; box2, away, still holds it
    assert!(!holds(&w, "box1", &beans[1000..1064]));
    assert!(holds(&w, "box2", &beans[1000..1064]));
    // box2 back with its public copy, box1 away: the desktop sees only the
    // public copy, yet the users service says private, so nothing goes out
    w.back("box2");
    w.away("box1");
    let secret = noise(48 * 1024, 9);
    w.commit("desktop", "b", "secret.bin", &secret);
    let refused = w.fails("desktop", &w.p("b"), "git", &["push", "origin", "main"]);
    assert!(refused.contains("private now") || refused.contains("has not seen the repository's newest record"), "{refused}");
    assert!(!holds(&w, "box1", &secret[1000..1064]) && !holds(&w, "box2", &secret[1000..1064]));
    // nor does a look carry anything over while it is private
    w.back("box1");
    assert_eq!(w.repair("desktop", "garden"), 0);
    assert!(!holds(&w, "box2", &secret[1000..1064]));
    // the laptop's next request purges box2 too: the purge stayed written
    // down until every box took it
    assert!(holds(&w, "box2", &beans[1000..1064]));
    w.git("laptop", "a", &["fetch", "-q", "origin"]);
    assert!(!holds(&w, "box1", &beans[1000..1064]) && !holds(&w, "box2", &beans[1000..1064]));
    assert!(std::fs::read_dir(w.p("laptop/git-purges")).map_or(true, |d| d.flatten().all(|e| e.path().is_dir())));

    // the users service away: nothing is written in the clear, and going
    // public waits for it
    order.away.store(true, std::sync::atomic::Ordering::SeqCst);
    let waits = w.ask("laptop", Request::GitPublic { repo: "garden".into() }).unwrap_err();
    assert!(waits.contains("users service"), "{waits}");
    order.away.store(false, std::sync::atomic::Ordering::SeqCst);

    // public again, and in the app, whose way to the users service was taken
    // away by a lock: nothing goes out in the clear by the rules of before
    // the ordering, though every box answers and the last record says public
    w.ask("laptop", Request::GitPublic { repo: "garden".into() }).unwrap();
    commonty_git::order::expect();
    commonty_git::order::forget(0);
    assert!(!commonty_git::order::is_set(&owner));
    let late = noise(48 * 1024, 11);
    w.commit("desktop", "b", "late.bin", &late);
    let refused = w.fails("desktop", &w.p("b"), "git", &["push", "origin", "main"]);
    assert!(refused.contains(commonty_git::order::NOT_THERE), "{refused}");
    assert!(!holds(&w, "box1", &late[1000..1064]) && !holds(&w, "box2", &late[1000..1064]));
    // the next sitting has it again: the same push goes. The old sitting's
    // forget, come late, takes nothing from it
    commonty_git::order::set_for(&owner, order.clone(), || Some(1));
    commonty_git::order::forget(0);
    w.git("desktop", "b", &["push", "-q", "origin", "main"]);
    assert!(holds(&w, "box1", &late[1000..1064]));
    // one that comes after its own sitting is over is not put in
    commonty_git::order::forget(1);
    commonty_git::order::set_for(&owner, order.clone(), || None);
    assert!(!commonty_git::order::is_set(&owner));
}
