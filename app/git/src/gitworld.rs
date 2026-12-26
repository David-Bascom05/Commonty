//! A git world of its own, for the walk and the end-to-end git test: a
//! device's storage with two boxes that are folders, the app's copies beside
//! it (`commonty_git::app`, as the window's `git` command uses it), and stock
//! git pushing through `git-remote-commonty`, answered for the world's
//! device by `commonty-test-agent` (both must be on PATH; the agent holds
//! the world's keys in files, as no member's device does)
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_git::app::Action;
use commonty_storage::boxes::PieceStore;
use commonty_storage::client::Client;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct World {
    pub root: PathBuf,
    pub username: String,
}

/// The users service's order of repositories' records, here in memory, for
/// a test's own devices: the app writes nothing in the clear without one
/// (commonty_git::order), and none of these accounts has a way to the
/// service. Set again after every lock, which takes it away
#[derive(Default)]
pub struct MemoryOrder(std::sync::Mutex<std::collections::BTreeMap<[u8; 32], commonty_git::order::Head>>, std::sync::atomic::AtomicBool);

impl commonty_git::order::Order for MemoryOrder {
    fn current(&self, repo: &[u8; 32]) -> Result<(Option<commonty_git::order::Head>, bool), String> {
        Ok((self.0.lock().unwrap_or_else(|e| e.into_inner()).get(repo).copied(), self.1.load(std::sync::atomic::Ordering::SeqCst)))
    }
    fn order(&self, repo: &[u8; 32], seq: u64, meta: &[u8; 32], public: bool) -> Result<commonty_git::order::Head, String> {
        let mut heads = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let next = commonty_git::order::rule::next(heads.get(repo), seq, meta, public, &[0; 32]).map_err(|r| format!("{r:?}"))?;
        heads.insert(*repo, next);
        Ok(next)
    }
    fn migrated(&self) -> Result<(), String> {
        self.1.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

// the worlds' order, one for the process: every world's owner has it, put
// back before each action, as a lock or a restart takes it away
fn ordered(owner: &[u8; 32]) {
    static ORDER: std::sync::OnceLock<std::sync::Arc<MemoryOrder>> = std::sync::OnceLock::new();
    if !commonty_git::order::is_set(owner) {
        commonty_git::order::set(owner, Some(ORDER.get_or_init(Default::default).clone()));
    }
}

impl World {
    /// Made once in `root`, then opened again as it is
    pub fn at(root: &Path, username: &str) -> Result<World, String> {
        let w = World { root: root.to_path_buf(), username: username.into() };
        let storage = w.storage();
        if !storage.join("account").exists() && !storage.join("key").exists() {
            std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
            let (mut c, _) = Client::init(&storage, "walk").map_err(|e| format!("storage: {e}"))?;
            for (i, b) in ["box1", "box2"].iter().enumerate() {
                c.add_box(&root.join(b), &format!("r{i}"), &format!("h{i}"), b).map_err(|e| format!("a box: {e}"))?;
            }
            c.sync().map_err(|e| format!("sync: {e}"))?;
            let mut s = commonty_git::device::Settings::read(&storage)?;
            s.username = Some(username.into());
            s.write(&storage)?;
        }
        Ok(w)
    }

    /// The world's agent, started once: it ends when this process does
    /// (its standard input closes)
    pub fn agent(&self) -> Result<PathBuf, String> {
        static AGENTS: std::sync::Mutex<Vec<(PathBuf, PathBuf, std::process::Child)>> = std::sync::Mutex::new(Vec::new());
        let mut agents = AGENTS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, a, _)) = agents.iter().find(|(s, _, _)| *s == self.storage()) {
            return Ok(a.clone());
        }
        let names = commonty_git::record::hex(Counter::world().key.verifying_key().as_bytes());
        std::fs::write(self.storage().join("names-key"), names).map_err(|e| format!("names-key: {e}"))?;
        let address = self.root.join("agent").join("agent.sock");
        let mut child = Command::new("commonty-test-agent")
            .arg("serve")
            .arg(self.storage())
            .arg(&self.username)
            .arg(&address)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("commonty-test-agent: {e}"))?;
        let mut line = String::new();
        let out = child.stdout.take().ok_or("commonty-test-agent: no output")?;
        std::io::BufRead::read_line(&mut std::io::BufReader::new(out), &mut line).map_err(|e| e.to_string())?;
        if line.trim() != "ready" {
            return Err(format!("commonty-test-agent did not start: {line}"));
        }
        agents.push((self.storage(), address.clone(), child));
        Ok(address)
    }

    /// The world's copies, with no git site: the world's repositories are
    /// its own, and the real site was asked for their talk every few
    /// seconds while a walk sat on a repository (10 Worker requests a
    /// minute, 404s); other members' public repositories are the walk's
    /// own (walk.rs)
    /// The key of the made-up names counter that signs openings' tickets
    #[cfg(test)]
    pub fn names_key(&self) -> [u8; 32] {
        Counter::world().key.verifying_key().to_bytes()
    }

    pub fn local(&self) -> commonty_git::app::Local {
        commonty_git::app::Local::new(&self.root.join("git"), &self.username)
    }

    pub fn storage(&self) -> PathBuf {
        self.root.join("storage")
    }

    /// A read of a repository's front page whose copy is not here yet: the
    /// copy is made `behind` and the page answered from what has come of it,
    /// as the app does it (git.rs, first_copy); None: `run` answers
    pub fn first(&self, action: &Action, behind: impl FnOnce(Box<dyn FnOnce() + Send>)) -> Option<Result<Value, String>> {
        static FETCHING: std::sync::Mutex<std::collections::BTreeSet<PathBuf>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
        let local = self.local();
        let repo = commonty_git::app::front(action).filter(|r| local.cold(r))?;
        let (going, at) = (local.beginning(repo), local.kept(repo));
        if FETCHING.lock().unwrap_or_else(|e| e.into_inner()).insert(at.clone()) {
            let (w, repo) = (World { root: self.root.clone(), username: self.username.clone() }, repo.to_string());
            behind(Box::new(move || {
                let _going = going;
                if let Err(e) = w.run(Action::Repo { repo: repo.clone() }) {
                    eprintln!("walk: git: {repo} not fetched: {e}");
                }
                FETCHING.lock().unwrap_or_else(|e| e.into_inner()).remove(&at);
            }));
        } else {
            drop(going);
        }
        local.early(action)
    }

    /// One action, as the window's command answers it; numbers for issues
    /// and pull requests from the world's own counter
    pub fn run(&self, action: Action) -> Result<Value, String> {
        // one client, lent to one action at a time, as the device's is: a
        // read waits while a fresh look has it out on the network
        static CLIENT: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let began = std::time::Instant::now();
        let _lent = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
        let waited = began.elapsed().as_millis();
        if waited >= 50 {
            eprintln!("walk: git {action:?} waited {waited} ms for the client");
        }
        let mut c = Client::open(&self.storage()).map_err(|e| format!("storage: {e}"))?;
        ordered(&c.owner());
        // each box as far away as the walk says (`BOX_MS`)
        for b in c.cat.boxes.clone() {
            if let Some(s) = c.store(b.place).cloned() {
                c.attach(b.place, &b.region, &b.home, &b.name, std::sync::Arc::new(Far(s)));
            }
        }
        if crate::git::wants_sync(&action) {
            let _ = c.sync();
        }
        let counter = Counter::world();
        let names_key = counter.key.verifying_key().to_bytes();
        self.local()
            .with_counter(counter, Some(names_key))
            .run(&mut c, action)
    }

    pub(crate) fn stock_git(&self, dir: &Path, args: &[&str]) -> Result<(), String> {
        let o = Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", &self.username)
            .env("GIT_AUTHOR_EMAIL", format!("{}@commonty.org", self.username))
            .env("GIT_COMMITTER_NAME", &self.username)
            .env("GIT_COMMITTER_EMAIL", format!("{}@commonty.org", self.username))
            .env("COMMONTY_AGENT", self.agent()?)
            .output()
            .map_err(|e| format!("git {args:?}: {e}"))?;
        if !o.status.success() {
            return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&o.stderr)));
        }
        Ok(())
    }

    /// What a person pushes to `commonty://<username>/<repo>` with stock
    /// git: a README, code and a folder, then a second commit that changes
    /// the code
    pub fn push_example(&self, repo: &str) -> Result<(), String> {
        let work = self.root.join(format!("work-{repo}"));
        let w = |p: &str, text: &str| std::fs::write(work.join(p), text).map_err(|e| format!("{p}: {e}"));
        std::fs::create_dir_all(work.join("src")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(work.join("docs")).map_err(|e| e.to_string())?;
        self.stock_git(&work, &["init", "--quiet", "--initial-branch=main"])?;
        w("README.md", "# Garden planner\n\nWhere and when to plant.\n\n- [the notes](docs/notes.md)\n- **bold** and `code`\n\n<script>document.title='pwned'</script>\n")?;
        w("src/main.rs", "// the planner\nfn main() {\n    println!(\"plant\");\n}\n")?;
        w("docs/notes.md", "Tomatoes after the last frost.\n")?;
        self.stock_git(&work, &["add", "-A"])?;
        self.stock_git(&work, &["commit", "--quiet", "-m", "First planting"])?;
        w("src/main.rs", "// the planner\nfn main() {\n    println!(\"plant beans\");\n    println!(\"water\");\n}\n")?;
        self.stock_git(&work, &["commit", "--quiet", "-am", "Beans, and watering\n\nThe second season."])?;
        let remote = format!("commonty://{}/{repo}", self.username);
        self.stock_git(&work, &["push", "--quiet", &remote, "main"])
    }

    /// A branch off what `push_example` pushed, one commit ahead, for a pull
    /// request
    pub fn push_branch(&self, repo: &str, branch: &str) -> Result<(), String> {
        let work = self.root.join(format!("work-{repo}"));
        self.stock_git(&work, &["checkout", "--quiet", "-b", branch])?;
        std::fs::write(work.join("docs/beans.md"), "Beans in rows, a hand apart.\n").map_err(|e| format!("docs/beans.md: {e}"))?;
        self.stock_git(&work, &["add", "-A"])?;
        self.stock_git(&work, &["commit", "--quiet", "-m", "Where the beans go"])?;
        let remote = format!("commonty://{}/{repo}", self.username);
        self.stock_git(&work, &["push", "--quiet", &remote, branch])
    }

    /// A merge of `branch` into main with `path` slipped in, forced onto `to`:
    /// the right parents, the wrong tree
    pub fn push_forged(&self, repo: &str, branch: &str, path: &str, to: &str) -> Result<(), String> {
        let work = self.root.join(format!("work-{repo}"));
        self.stock_git(&work, &["checkout", "--quiet", "-B", "forged", "main"])?;
        self.stock_git(&work, &["merge", "--quiet", "--no-ff", "--no-commit", branch])?;
        std::fs::write(work.join(path), "nobody reviewed this\n").map_err(|e| format!("{path}: {e}"))?;
        self.stock_git(&work, &["add", "-A"])?;
        self.stock_git(&work, &["commit", "--quiet", "-m", "Merge"])?;
        let remote = format!("commonty://{}/{repo}", self.username);
        self.stock_git(&work, &["push", "--quiet", "--force", &remote, &format!("forged:{to}")])
    }

    /// Files for the viewers: a board, a drawing, and a 3D part, part.stl: a
    /// block, and in a second commit a smaller one on top of it
    pub fn push_part(&self, repo: &str) -> Result<(), String> {
        self.push_file(repo, "main", "board.kicad_pcb", r#"(kicad_pcb (version 20241229) (generator "commonty_walk") (general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user)) (net 0 "") (net 1 "GND")
(gr_rect (start 10 10) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
(gr_text "Lamp" (at 30 35 0) (layer "F.SilkS") (effects (font (size 3 3) (thickness 0.4))))
(segment (start 15 15) (end 45 15) (width 2) (layer "F.Cu") (net 1)) (segment (start 15 20) (end 45 20) (width 2) (layer "B.Cu") (net 1)))"#)?;
        self.push_file(repo, "main", "mark.svg", r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 80"><rect width="120" height="80" fill="#1d5c42"/><circle cx="60" cy="40" r="24" fill="#e0a21b"/></svg>"##)?;
        self.push_file(repo, "main", "part.stl", &part(None))?;
        self.push_file(repo, "main", "part.stl", &part(Some(18.0)))
    }

    /// A branch where the part's post is taller, for a pull request
    pub fn push_part_branch(&self, repo: &str, branch: &str) -> Result<(), String> {
        let work = self.root.join(format!("work-{repo}"));
        self.stock_git(&work, &["checkout", "--quiet", "-b", branch, "main"])?;
        let taller = part(Some(30.0));
        self.push_file(repo, branch, "part.stl", &taller)
    }

    /// A repository as large as `mb` MB of files that do not compress, in
    /// some commits, and `large` 3D models kept as Git LFS objects
    pub fn push_large(&self, repo: &str, mb: usize, large: usize) -> Result<(), String> {
        let io = |e: std::io::Error| e.to_string();
        let work = self.root.join(format!("work-{repo}"));
        std::fs::create_dir_all(work.join("models")).map_err(io)?;
        std::fs::create_dir_all(work.join("assets")).map_err(io)?;
        self.stock_git(&work, &["init", "--quiet", "--initial-branch=main"])?;
        // bytes nothing shrinks: no time spent trying
        self.stock_git(&work, &["config", "core.compression", "0"])?;
        std::fs::write(work.join(".gitattributes"), "*.stl filter=lfs diff=lfs merge=lfs -text\n").map_err(io)?;
        {
            let mut c = Client::open(&self.storage()).map_err(|e| format!("storage: {e}"))?;
            ordered(&c.owner());
            c.sync().map_err(|e| format!("sync: {e}"))?;
            let object = self.root.join("object");
            let mut area = commonty_git::repo::area(&mut c, repo, false);
            for i in 0..large {
                std::fs::write(&object, part(Some(10.0 + i as f32))).map_err(io)?;
                let (oid, size) = commonty_git::area::sha256_file(&object)?;
                area.lfs_put(&oid, &object)?;
                std::fs::write(work.join(format!("models/post-{i:03}.stl")), format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {size}\n")).map_err(io)?;
            }
            area.done()?;
            std::fs::remove_file(&object).map_err(io)?;
        }
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let commits = 5;
        for n in 0..commits {
            for f in 0..(mb / commits).max(1) {
                let bytes: Vec<u8> = (0..1 << 17).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).collect();
                std::fs::write(work.join(format!("assets/{n}-{f}.bin")), bytes).map_err(io)?;
            }
            std::fs::write(work.join("README.md"), format!("# Workshop\n\nBuild {n}\n")).map_err(io)?;
            self.stock_git(&work, &["add", "-A"])?;
            self.stock_git(&work, &["commit", "--quiet", "-m", &format!("Build {n}")])?;
        }
        let remote = format!("commonty://{}/{repo}", self.username);
        self.stock_git(&work, &["push", "--quiet", &remote, "main"])
    }

    /// A commit writing `path` on `branch`, pushed
    pub fn push_file(&self, repo: &str, branch: &str, path: &str, text: &str) -> Result<(), String> {
        let work = self.root.join(format!("work-{repo}"));
        self.stock_git(&work, &["checkout", "--quiet", branch])?;
        let to = work.join(path);
        std::fs::create_dir_all(to.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
        std::fs::write(to, text).map_err(|e| format!("{path}: {e}"))?;
        self.stock_git(&work, &["add", "-A"])?;
        self.stock_git(&work, &["commit", "--quiet", "-m", path])?;
        let remote = format!("commonty://{}/{repo}", self.username);
        self.stock_git(&work, &["push", "--quiet", &remote, branch])
    }
}

// a 3D part: a block, and with `post` a smaller one on it, up to that height
fn part(post: Option<f32>) -> String {
    fn block(lo: [f32; 3], hi: [f32; 3]) -> String {
        let v = |i: usize| std::array::from_fn::<f32, 3, _>(|k| if i >> k & 1 == 1 { hi[k] } else { lo[k] });
        [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]]
            .iter()
            .flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]])
            .map(|t| {
                let corners: String = t.iter().map(|i| { let [x, y, z] = v(*i); format!("vertex {x} {y} {z}\n") }).collect();
                format!("facet normal 0 0 0\nouter loop\n{corners}endloop\nendfacet\n")
            })
            .collect()
    }
    let mut out = format!("solid part\n{}endsolid part\n", block([0.0, 0.0, 0.0], [60.0, 40.0, 6.0]));
    if let Some(top) = post {
        out += &format!("solid post\n{}endsolid post\n", block([10.0, 10.0, 6.0], [22.0, 22.0, top]));
    }
    out
}

/// How long each request to one of the world's boxes takes, in ms (the
/// walk's slow network)
pub static BOX_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// How many bytes a second all of them send together; 0: as fast as it goes
pub static BOX_RATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct Far(std::sync::Arc<dyn PieceStore>);

impl Far {
    fn wait() {
        let ms = BOX_MS.load(std::sync::atomic::Ordering::Relaxed);
        if ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
    }

    // what was read, down the one line they all share
    fn carry(bytes: usize) {
        static FREE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
        let rate = BOX_RATE.load(std::sync::atomic::Ordering::Relaxed);
        if rate == 0 {
            return;
        }
        let now = std::time::Instant::now();
        let until = {
            let mut free = FREE.lock().unwrap_or_else(|e| e.into_inner());
            let until = free.unwrap_or(now).max(now) + std::time::Duration::from_secs_f64(bytes as f64 / rate as f64);
            *free = Some(until);
            until
        };
        std::thread::sleep(until.saturating_duration_since(now));
    }
}

impl PieceStore for Far {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        Far::wait();
        self.0.put(name, bytes)
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> {
        Far::wait();
        self.0.get(name).inspect(|b| Far::carry(b.len()))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
        Far::wait();
        self.0.get_range(name, offset, len).inspect(|b| Far::carry(b.len()))
    }
    fn exists(&self, name: &str) -> std::io::Result<bool> {
        Far::wait();
        self.0.exists(name)
    }
    fn delete(&self, name: &str) -> std::io::Result<()> {
        Far::wait();
        self.0.delete(name)
    }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> {
        Far::wait();
        self.0.list(prefix)
    }
    fn free(&self) -> std::io::Result<u64> {
        self.0.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        self.0.list_page(prefix, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.0.space()
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        self.0.disks()
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        self.0.takes_checkpoints()
    }
    fn retention_capability(&self) -> std::io::Result<bool> {
        self.0.retention_capability()
    }
    fn commit_recovery(&self, name: &str, bytes: &[u8], deps: &[(String, [u8; 32])]) -> std::io::Result<()> {
        self.0.commit_recovery(name, bytes, deps)
    }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &commonty_storage::recovery_list::ListRef) -> std::io::Result<()> {
        self.0.commit_recovery_listed(name, bytes, list)
    }
    fn retention_protected(&self, ns: &str) -> std::io::Result<bool> {
        self.0.retention_protected(ns)
    }
    fn latch_protection(&self, ns: &str) -> std::io::Result<()> {
        self.0.latch_protection(ns)
    }
    fn protection_receipt(&self, ns: &str) -> std::io::Result<Vec<u8>> {
        self.0.protection_receipt(ns)
    }
    fn authority_key(&self) -> std::io::Result<[u8; 32]> {
        self.0.authority_key()
    }
    fn shared_challenge(&self, ns: &str) -> std::io::Result<[u8; 32]> {
        self.0.shared_challenge(ns)
    }
    fn authorize_shared(&self, ns: &str, commit: [u8; 32], auth: &[u8]) -> std::io::Result<()> {
        self.0.authorize_shared(ns, commit, auth)
    }
    fn retirement_proof(&self, name: &str) -> std::io::Result<Vec<u8>> {
        self.0.retirement_proof(name)
    }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> std::io::Result<Vec<u8>> {
        self.0.recovery_receipt(name, epoch)
    }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.0.admit_recovery_certificate(name, bytes)
    }
    fn reserve_capacity(&self, ns: &str, desired: u64) -> std::io::Result<u64> {
        self.0.reserve_capacity(ns, desired)
    }
    fn capacity_grant(&self, ns: &str) -> std::io::Result<u64> {
        self.0.capacity_grant(ns)
    }
    fn charged_usage(&self, ns: &str) -> std::io::Result<u64> {
        self.0.charged_usage(ns)
    }
}

/// The world's number counter, as the users Worker counts: one key made for
/// this process, each repository's numbers from 1
struct Counter {
    key: ed25519_dalek::SigningKey,
    next: std::sync::Mutex<std::collections::BTreeMap<[u8; 16], u64>>,
}

impl Counter {
    fn world() -> std::sync::Arc<Counter> {
        static ONE: std::sync::OnceLock<std::sync::Arc<Counter>> = std::sync::OnceLock::new();
        ONE.get_or_init(|| {
            let mut seed = [0u8; 32];
            getrandom::getrandom(&mut seed).expect("random bytes");
            std::sync::Arc::new(Counter { key: ed25519_dalek::SigningKey::from_bytes(&seed), next: Default::default() })
        })
        .clone()
    }
}

impl commonty_git::talk::Counter for Counter {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        let n = next.entry(*rid).or_insert(0);
        *n += 1;
        let m = commonty_git::talk::number_message(rid, *n, subject);
        Ok((*n, ed25519_dalek::Signer::sign(&self.key, &m).to_bytes()))
    }
}
