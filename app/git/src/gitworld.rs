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

/// Named, as with none a workflow's actions are asked of the live site
const NO_SITE: &str = "https://git.invalid";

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
            .env("COMMONTY_TEST_GIT_SITE", NO_SITE)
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

    /// The world's copies, with a git site nothing answers at: the world's repositories are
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
        commonty_git::app::Local::new(&self.root.join("git"), &self.username).with_site(NO_SITE).with_sites(Some("sites.example".into())).with_shapes(|path, file, beside| commonty_shapes::shapes(path, file, beside, || true))
    }

    pub fn storage(&self) -> PathBuf {
        self.root.join("storage")
    }

    /// The first copies a fresh look left out, one after another
    pub fn copies(&self) {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let Ok(_one) = ONE.try_lock() else { return };
        for repo in self.local().uncopied() {
            if let Err(e) = self.run(Action::Repo { repo: repo.clone() }) {
                eprintln!("walk: git: {repo} not fetched: {e}");
            }
        }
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
        self.run_with(self.local(), action)
    }

    /// The same, with repositories read another way
    pub fn run_with(&self, local: commonty_git::app::Local, action: Action) -> Result<Value, String> {
        // one client, lent to one change or sync at a time, as the device's
        // is. A read has a copy of it and goes beside them (beside.rs)
        static CLIENT: std::sync::RwLock<()> = std::sync::RwLock::new(());
        let began = std::time::Instant::now();
        let changes = crate::git::writes(&action) || crate::git::wants_sync(&action);
        let lent = changes.then(|| CLIENT.write().unwrap_or_else(|e| e.into_inner()));
        let copied = (!changes).then(|| CLIENT.read().unwrap_or_else(|e| e.into_inner()));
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
        drop(copied);
        let _lent = lent.filter(|_| crate::git::writes(&action));
        let counter = Counter::world();
        let names_key = counter.key.verifying_key().to_bytes();
        local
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

    /// A repository as large as `mb` MB of files that do not compress, with
    /// `commits` commits over the last year and `large` 3D models kept as Git
    /// LFS objects
    pub fn push_large(&self, repo: &str, mb: usize, commits: usize, large: usize) -> Result<(), String> {
        use std::io::Write;
        let io = |e: std::io::Error| e.to_string();
        let work = self.root.join(format!("work-{repo}"));
        std::fs::create_dir_all(&work).map_err(io)?;
        self.stock_git(&work, &["init", "--quiet", "--initial-branch=main"])?;
        // bytes nothing shrinks: no time spent trying
        self.stock_git(&work, &["config", "core.compression", "0"])?;
        let mut pointers = Vec::new();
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
                pointers.push(format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {size}\n"));
            }
            area.done()?;
            std::fs::remove_file(&object).map_err(io)?;
        }
        // its history, as `git fast-import` reads it
        let stream = self.root.join("stream");
        let mut out = std::io::BufWriter::new(std::fs::File::create(&stream).map_err(io)?);
        let file = |out: &mut std::io::BufWriter<std::fs::File>, path: &str, bytes: &[u8]| -> std::io::Result<()> {
            write!(out, "M 100644 inline {path}\ndata {}\n", bytes.len())?;
            out.write_all(bytes)?;
            out.write_all(b"\n")
        };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs();
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let (mut assets, mut models) = (0, pointers.iter().enumerate());
        for n in 0..commits {
            let at = now - (commits - 1 - n) as u64 * (300 * 86400 / commits as u64);
            let message = format!("Build {n}");
            (|| {
                write!(out, "commit refs/heads/main\ncommitter {0} <{0}@commonty.org> {at} +0000\ndata {1}\n{message}\n", self.username, message.len())?;
                if n == 0 {
                    file(&mut out, ".gitattributes", b"*.stl filter=lfs diff=lfs merge=lfs -text\n")?;
                    // the folders of a project, before and behind its large ones
                    for (dir, ext, files) in [("app/screens", "js", 250), ("crates/geometry/src", "rs", 200), ("crates/kernel/src", "rs", 300), ("docs", "md", 80), ("tests/shapes", "rs", 170)] {
                        for i in 0..files {
                            let text: String = (0..40 + i % 160).map(|l| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; format!("line {l}: {x:x} of {dir}\n") }).collect();
                            file(&mut out, &format!("{dir}/part{i:03}.{ext}"), text.as_bytes())?;
                        }
                    }
                }
                while assets < mb * (n + 1) / commits {
                    let bytes: Vec<u8> = (0..1 << 17).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).collect();
                    file(&mut out, &format!("assets/{assets}.bin"), &bytes)?;
                    assets += 1;
                }
                for (i, pointer) in models.by_ref().take(large.div_ceil(commits)) {
                    file(&mut out, &format!("models/post-{i:03}.stl"), pointer.as_bytes())?;
                }
                file(&mut out, &format!("src/part{}.rs", n % 200), format!("// made by build {n}\npub const HEIGHT: u32 = {};\n", n * 7 % 1000).as_bytes())?;
                if n + 1 == commits || n % 50 == 0 {
                    file(&mut out, "README.md", format!("# Workshop\n\nBuild {n}\n").as_bytes())?;
                }
                writeln!(out)
            })().map_err(io)?;
        }
        out.flush().map_err(io)?;
        drop(out);
        let done = Command::new("git").current_dir(&work).args(["fast-import", "--quiet"]).stdin(std::fs::File::open(&stream).map_err(io)?).output().map_err(io)?;
        std::fs::remove_file(&stream).map_err(io)?;
        if !done.status.success() {
            return Err(format!("git fast-import: {}", String::from_utf8_lossy(&done.stderr)));
        }
        let remote = format!("commonty://{}/{repo}", self.username);
        self.stock_git(&work, &["push", "--quiet", &remote, "main"])?;
        // on the boxes alone, as one pushed from another device
        let mut c = Client::open(&self.storage()).map_err(|e| format!("storage: {e}"))?;
        ordered(&c.owner());
        c.sync().map_err(|e| format!("sync: {e}"))?;
        if c.reclaim_cache() == 0 {
            return Err("what was pushed is still on this device".into());
        }
        Ok(())
    }

    /// Files for the viewers: a board, a drawing, and a 3D part, part.stl: a
    /// block, and in a second commit a smaller one on top of it
    pub fn push_part(&self, repo: &str) -> Result<(), String> {
        self.push_file(repo, "main", "board.kicad_pcb", BOARD)?;
        self.push_file(repo, "main", "mark.svg", r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 80"><rect width="120" height="80" fill="#1d5c42"/><circle cx="60" cy="40" r="24" fill="#e0a21b"/></svg>"##)?;
        // an assembly of a part beside it, twice, both read from storage
        self.push_file(repo, "main", "plate.fg", "shared t = 4\nsketch s(on: xy) {\n  r = rect(corner: (0, 0), size: (60, 40))\n}\nplate = extrude(s, t)\n")?;
        self.push_file(repo, "main", "stand.fg", "assembly\nbase = part(\"plate.fg\", ground: true)\nlid = part(\"plate.fg\", at: pose(at: (0, 0, 20)))\n")?;
        self.push_file(repo, "main", "damaged.step", "ISO-10303-21;\nHEADER;\n")?;
        self.push_file(repo, "main", "part.stl", &part(None))?;
        self.push_file(repo, "main", "part.stl", &part(Some(18.0)))
    }

    /// For a pull request on what `push_part` pushed: a part as STEP, and on
    /// `branch` a post on top of it and a track more on the board
    pub fn push_taller(&self, repo: &str, branch: &str) -> Result<(), String> {
        let (plate, post) = (([0., 0., 0.], [60., 40., 6.]), ([10., 10., 6.], [22., 22., 18.]));
        self.push_file(repo, "main", "bracket.step", &step_blocks("Bracket", &[plate]))?;
        self.stock_git(&self.root.join(format!("work-{repo}")), &["checkout", "--quiet", "-b", branch])?;
        self.push_file(repo, branch, "bracket.step", &step_blocks("Bracket", &[plate, post]))?;
        let more = r#"(segment (start 15 26) (end 45 26) (width 2) (layer "F.Cu") (net 1)) (segment (start 15 20)"#;
        self.push_file(repo, branch, "board.kicad_pcb", &BOARD.replace("(segment (start 15 20)", more))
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

    /// A workflow pushed to `main` and started, as far as its first failure:
    /// `build` passed, `test (linux)` failed with a long log, and
    /// `test (mac)` and `docs` wait for a box. Its commit
    pub fn push_run(&self, repo: &str) -> Result<String, String> {
        self.push_file(repo, "main", RUN_WORKFLOW, RUN)?;
        let _ = self.run(Action::Refresh { repo: Some(repo.into()) })?;
        let said = self.run(Action::Commits { repo: repo.into(), reference: None, path: None, limit: Some(1), after: None })?;
        let commit = said["commits"][0]["id"].as_str().ok_or("no commit")?.to_string();
        self.run(Action::RunAgain { repo: repo.into(), commit: commit.clone(), workflow: RUN_WORKFLOW.into(), all: true })?;
        self.job_done(repo, "build", true, &step("Build", "success", "make", "Compiling garden\n"))?;
        let lines: String = (1..=900).map(|i| if i == 700 { "row 700: beans are late\n".into() } else { format!("row {i}: ok\n") }).collect();
        let log = step("Set up", "success", "make deps", "Beans fetched\n") + &step("Test", "failure", "make test", &lines);
        self.job_done(repo, "test (linux)", false, &log)?;
        Ok(commit)
    }

    fn running_job(&self) -> Result<Option<commonty_git::dispatch::JobSpec>, String> {
        match std::fs::read(self.root.join("running-job.json")) {
            Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| e.to_string()),
            Err(_) => Ok(None),
        }
    }

    fn take_job(&self, repo: &str, name: &str) -> Result<commonty_git::dispatch::JobSpec, String> {
        let queue = commonty_git::dispatch::Queue::at(&self.root.join("git"));
        let spec = queue.list().into_iter().find(|s| s.repo == repo && s.name.as_deref().unwrap_or(&s.job_name) == name).ok_or_else(|| format!("no queued job {name}"))?;
        queue.take(&spec.job)?;
        Ok(spec)
    }

    /// A queued job of `repo` taken by a box, which goes on with it
    pub fn job_starts(&self, repo: &str, name: &str) -> Result<(), String> {
        let spec = self.take_job(repo, name)?;
        std::fs::write(self.root.join("running-job.json"), serde_json::to_vec(&spec).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }

    /// The log so far of that job, sealed and opened as `follow_site` does
    pub fn follow_job(&self, job: &str) -> Result<Value, String> {
        use commonty_ci_client::private::{open_live_with, seal_live};
        if self.running_job()?.is_none_or(|s| s.job != job) {
            return Ok(serde_json::json!({ "here": false, "text": null, "cut": false }));
        }
        let live = open_live_with(&[7; 32], job, &seal_live(&[7; 32], job, "> Write\ndigging the beds\n", false)?)?;
        Ok(serde_json::json!({ "here": true, "text": live.text, "cut": live.cut }))
    }

    /// A queued job of `repo` done as a box would have: its log and record
    /// stored, and what waited for it queued
    pub fn job_done(&self, repo: &str, name: &str, passed: bool, log: &str) -> Result<(), String> {
        use commonty_ci_workflow::graph::Conclusion;
        let queue = commonty_git::dispatch::Queue::at(&self.root.join("git"));
        let kept = self.root.join("running-job.json");
        let spec = match self.running_job()?.filter(|s| s.repo == repo && s.name.as_deref().unwrap_or(&s.job_name) == name) {
            Some(spec) => {
                std::fs::remove_file(&kept).map_err(|e| e.to_string())?;
                spec
            }
            None => self.take_job(repo, name)?,
        };
        let now = commonty_git::repo::now();
        let path = self.root.join("job.log");
        std::fs::write(&path, log).map_err(|e| e.to_string())?;
        let run = commonty_git::ci::Run {
            run: spec.job[..32].to_string(),
            commit: spec.commit.clone(),
            workflow: spec.workflow.clone(),
            job: name.into(),
            conclusion: if passed { "success" } else { "failure" }.into(),
            started: now.max(spec.queued),
            finished: now.max(spec.queued) + 80,
        };
        let mut c = Client::open(&self.storage()).map_err(|e| format!("storage: {e}"))?;
        let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
        let files = [commonty_git::ci::File { name: "log".into(), kind: commonty_git::record::OutputKind::Log, path }];
        commonty_git::ci::store(&mut c, repo, run, &files, &[], &fresh)?;
        // and its check, signed by the box this device assigned it to
        let (device, runner) = (c.device_key(), ed25519_dalek::SigningKey::from_bytes(&[7; 32]));
        let signed = commonty_ci_workflow::checks::Assignment {
            repository: format!("{}/{repo}", self.username),
            commit: spec.commit.clone(),
            workflow: spec.workflow.clone(),
            name: name.into(),
            run_id: spec.run_id,
            attempt: 1,
            runner: runner.verifying_key().as_bytes().iter().map(|b| format!("{b:02x}")).collect(),
            issued: now,
            assigner: String::new(),
            sig: String::new(),
        }
        .sign_with(device.public(), &|m| device.sign(m))?;
        let conclusion = if passed { commonty_ci_workflow::checks::Conclusion::Success } else { commonty_ci_workflow::checks::Conclusion::Failure };
        let check = commonty_ci_workflow::checks::Check { assignment: signed, event: spec.event.clone(), conclusion, started: now, finished: now + 80, sig: String::new() }.sign(&runner)?;
        commonty_git::checks::store(&mut c, repo, &check, &fresh)?;
        let conclusion = if passed { Conclusion::Success } else { Conclusion::Failure };
        queue.runs().report(&spec, conclusion, Default::default(), &queue, now)?;
        Ok(())
    }
}

/// What the run's job `docs` printed, once it is done
pub const DOCS_LOG: &str = "{\"type\":\"step_finished\",\"step\":\"Write\",\"conclusion\":\"success\",\"duration_ms\":1500,\"output\":\"dug the beds\"}\n";
const RUN_WORKFLOW: &str = ".commonty/workflows/garden.yml";
const RUN: &str = "name: Garden\non: push\njobs:\n  build:\n    runs-on: nixos\n    steps: [{run: make}]\n  test:\n    needs: build\n    strategy:\n      fail-fast: false\n      matrix:\n        os: [linux, mac]\n    runs-on: nixos\n    steps: [{run: make test}]\n  docs:\n    runs-on: nixos\n    steps: [{run: make docs}]\n  deploy:\n    needs: [build, test, docs]\n    runs-on: nixos\n    steps: [{run: make deploy}]\n";

// a step as the box's engine reports it
fn step(name: &str, conclusion: &str, command: &str, said: &str) -> String {
    let code = i32::from(conclusion != "success");
    let output = format!("Exit code: {code}\nCommand: {command}\n\nStandard Output:\n{said}");
    format!("{}\n", serde_json::json!({ "type": "step_finished", "step": name, "conclusion": conclusion, "exit_code": code, "duration_ms": 4200, "command": command, "output": output }))
}

impl World {
    /// The repository has a site, and pull request `pull` from `branch` its
    /// preview, as a passed build leaves one; or, with no branch, no site any
    /// more
    pub fn preview(&self, repo: &str, of: Option<(u32, &str)>) -> Result<(), String> {
        use commonty_git::sites;
        let mut c = Client::open(&self.storage()).map_err(|e| format!("storage: {e}"))?;
        ordered(&c.owner());
        let _ = c.sync();
        let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
        let Some((pull, branch)) = of else { return sites::remove(&mut c, repo, &fresh) };
        let work = self.root.join(format!("work-{repo}"));
        let left = self.root.join("preview.tar");
        self.stock_git(&work, &["archive", "--format=tar", &format!("--prefix={}/", commonty_sites::build::ARTIFACT), &format!("--add-virtual-file={}/index.html:Beans in rows", commonty_sites::build::ARTIFACT), &format!("--output={}", left.display()), &format!("{branch}^{{tree}}")])?;
        let commit = std::fs::read_to_string(work.join(".git/refs/heads").join(branch)).map_err(|e| e.to_string())?;
        sites::set_up(&mut c, repo, &format!("{repo}--{}", self.username), "main", Default::default(), &fresh)?;
        let built = sites::Built { commit: commit.trim(), branch, pull: Some(pull), turn: 1, now: commonty_app_device::device::now(), at_home: true };
        let mut left = std::fs::File::open(&left).map_err(|e| e.to_string())?;
        sites::deploy(&mut c, repo, &built, &mut left, commonty_sites::way::TUNNEL, &fresh)?.ok_or("nothing for the preview")?;
        Ok(())
    }

    // `text` pushed as the repository's front page; the commit
    fn push_page(&self, repo: &str, text: &str) -> Result<String, String> {
        let work = self.root.join(format!("work-{repo}"));
        let remote = format!("commonty://{}/{repo}", self.username);
        self.stock_git(&work, &["checkout", "--quiet", "-B", "site"])?;
        self.stock_git(&work, &["fetch", "--quiet", &remote, "main"])?;
        self.stock_git(&work, &["reset", "--quiet", "--hard", "FETCH_HEAD"])?;
        std::fs::write(work.join("index.html"), text).map_err(|e| format!("index.html: {e}"))?;
        self.stock_git(&work, &["add", "-A"])?;
        self.stock_git(&work, &["commit", "--quiet", "-m", text])?;
        self.stock_git(&work, &["push", "--quiet", &remote, "site:main"])?;
        std::fs::read_to_string(work.join(".git/refs/heads/site")).map(|c| c.trim().into()).map_err(|e| e.to_string())
    }

    /// `text` pushed as the front page, and its build queued, as the device
    /// queues it after a push
    pub fn queue_site(&self, repo: &str, text: &str) -> Result<(), String> {
        use commonty_git::dispatch::{dispatch, workflow_files, Dispatch, Queue};
        let commit = self.push_page(repo, text)?;
        let files = workflow_files(&self.root.join(format!("work-{repo}/.git")), &commit, commonty_ci_workflow::DEFAULT_FOLDER)?;
        let its: Vec<_> = files.into_iter().filter(|(name, _)| name == commonty_git::siteapp::FILE).collect();
        let of = commonty_ci_workflow::event::Repo { owner: self.username.clone(), name: repo.into(), default_branch: "main".into(), public: true };
        let event = commonty_ci_workflow::event::Event::push(&of, "refs/heads/main", &"0".repeat(40), &commit, false, &self.username, None, vec![]);
        let d = Dispatch {
            once: None,
            repo: &of, settings: &Default::default(), account_mode: commonty_git::dispatch::SecretMode::Broker,
            who: commonty_ci_workflow::Who { writer: true, approved: false },
            allowance_left: false, now: commonty_app_device::device::now(), actions: None, pull: None,
        };
        let (specs, wrong) = dispatch(&d, &its, &event, &Queue::at(&self.local().dir))?;
        let one = specs.first().ok_or_else(|| format!("no build was queued: {wrong:?}"))?;
        std::fs::write(self.root.join("site-build.json"), serde_json::to_vec(one).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }

    /// A box takes the build that was queued
    pub fn build_site(&self) -> Result<(), String> {
        let spec = self.site_build()?.ok_or("no build was queued")?;
        commonty_git::dispatch::Queue::at(&self.local().dir).take(&spec.job)?;
        commonty_git::app::tell_moved(&spec.repo);
        Ok(())
    }

    /// The log so far of the build going on, sealed and opened as a box's
    /// guest and the device that sent it do
    pub fn follow_site(&self, commit: &str) -> Result<Value, String> {
        use commonty_ci_client::private::{open_live_with, seal_live};
        let Some(spec) = self.site_build()?.filter(|s| s.commit == commit) else { return Ok(serde_json::json!({ "here": false, "text": null, "cut": false })) };
        let sealed = seal_live(&[7; 32], &spec.job, "> Build\nbuilding the pages\n", false)?;
        let live = open_live_with(&[7; 32], &spec.job, &sealed)?;
        Ok(serde_json::json!({ "here": true, "text": live.text, "cut": live.cut }))
    }

    fn site_build(&self) -> Result<Option<commonty_git::dispatch::JobSpec>, String> {
        let kept = commonty_storage::kept::read(&self.root.join("site-build.json")).map_err(|e| e.to_string())?;
        let Some(b) = kept else { return Ok(None) };
        serde_json::from_slice(&b).map(Some).map_err(|e| e.to_string())
    }

    /// The files a build of the front page leaves, kept as the site's next
    /// deployment, as a passed run's are (ci.rs, deploy_site): of the build
    /// going on, or of `text`, pushed first
    pub fn push_site(&self, repo: &str, text: &str) -> Result<(), String> {
        let work = self.root.join(format!("work-{repo}"));
        let going = self.site_build()?;
        let commit = match &going {
            Some(spec) => spec.commit.clone(),
            None => self.push_page(repo, text)?,
        };
        let left = self.root.join("site.tar");
        let to = format!("--output={}", left.display());
        let folder = format!("--prefix={}/", commonty_sites::build::ARTIFACT);
        self.stock_git(&work, &["archive", "--format=tar", &folder, &to, "HEAD^{tree}"])?;
        let mut c = Client::open(&self.storage()).map_err(|e| format!("storage: {e}"))?;
        ordered(&c.owner());
        let _ = c.sync();
        let turn = commonty_git::sites::now(&mut c, repo)?.map_or(0, |n| n.deployments.len()) as u64 + 1;
        let built = commonty_git::sites::Built { commit: &commit, branch: "main", pull: None, turn, now: commonty_app_device::device::now(), at_home: true };
        let mut left = std::fs::File::open(&left).map_err(|e| e.to_string())?;
        let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
        commonty_git::sites::deploy(&mut c, repo, &built, &mut left, commonty_sites::way::TUNNEL, &fresh)?.ok_or("nothing for the site")?;
        let log = self.root.join("site.log");
        std::fs::write(&log, format!("built: {text}\n")).map_err(|e| e.to_string())?;
        let run = commonty_git::ci::Run {
            run: format!("site-{turn}"),
            commit: commit.clone(),
            workflow: commonty_git::siteapp::FILE.into(),
            job: "build".into(),
            conclusion: "success".into(),
            started: built.now,
            finished: commonty_app_device::device::now(),
        };
        let log = commonty_git::ci::File { name: "log".into(), kind: commonty_git::record::OutputKind::Log, path: log };
        commonty_git::ci::store(&mut c, repo, run, &[log], &[], &fresh)?;
        if let Some(spec) = going {
            let queue = commonty_git::dispatch::Queue::at(&self.local().dir);
            queue.runs().report(&spec, commonty_ci_workflow::graph::Conclusion::Success, Default::default(), &queue, commonty_app_device::device::now())?;
            std::fs::remove_file(self.root.join("site-build.json")).map_err(|e| e.to_string())?;
        }
        self.run(Action::Refresh { repo: Some(repo.into()) }).map(|_| ())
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

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "commonty_walk") (general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user)) (net 0 "") (net 1 "GND")
(gr_rect (start 10 10) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
(gr_text "Lamp" (at 30 35 0) (layer "F.SilkS") (effects (font (size 3 3) (thickness 0.4))))
(segment (start 15 15) (end 45 15) (width 2) (layer "F.Cu") (net 1)) (segment (start 15 20) (end 45 20) (width 2) (layer "B.Cu") (net 1)))"#;

/// A STEP file of one part, `name`, made of blocks, each by two corners
fn step_blocks(name: &str, blocks: &[([f32; 3], [f32; 3])]) -> String {
    let mut lines: Vec<String> = [
        "APPLICATION_CONTEXT('automotive design')",
        "PRODUCT_CONTEXT('',#1,'mechanical')",
        "PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design')",
        "(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))",
        "(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))",
        "(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())",
        "UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-7),#4,'distance_accuracy_value','')",
        "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#7))GLOBAL_UNIT_ASSIGNED_CONTEXT((#4,#5,#6))REPRESENTATION_CONTEXT('',''))",
    ]
    .map(String::from)
    .to_vec();
    let mut add = |line: String| {
        lines.push(line);
        format!("#{}", lines.len())
    };
    let triple = |v: [f32; 3]| v.map(|n| format!("{n:?}")).join(",");
    let mut solids = Vec::new();
    for (lo, hi) in blocks {
        let at = |i: usize| std::array::from_fn::<f32, 3, _>(|k| if i >> k & 1 == 1 { hi[k] } else { lo[k] });
        let points: Vec<String> = (0..8).map(|i| add(format!("CARTESIAN_POINT('',({}))", triple(at(i))))).collect();
        let corners: Vec<String> = points.iter().map(|p| add(format!("VERTEX_POINT('',{p})"))).collect();
        let mut edges = std::collections::BTreeMap::new();
        let mut faces = Vec::new();
        for (ring, out) in [([0, 2, 3, 1], [0., 0., -1.]), ([4, 5, 7, 6], [0., 0., 1.]), ([0, 1, 5, 4], [0., -1., 0.]), ([2, 6, 7, 3], [0., 1., 0.]), ([0, 4, 6, 2], [-1., 0., 0.]), ([1, 3, 7, 5], [1., 0., 0.])] {
            let mut along = String::new();
            let round: Vec<String> = (0..4)
                .map(|k| {
                    let (a, b): (usize, usize) = (ring[k], ring[(k + 1) % 4]);
                    let (from, to) = (a.min(b), a.max(b));
                    let way: [f32; 3] = std::array::from_fn(|k| if (from ^ to) >> k & 1 == 1 { 1. } else { 0. });
                    let edge = edges.entry((from, to)).or_insert_with(|| {
                        let d = add(format!("DIRECTION('',({}))", triple(way)));
                        let v = add(format!("VECTOR('',{d},1.)"));
                        let line = add(format!("LINE('',{},{v})", points[from]));
                        (add(format!("EDGE_CURVE('',{},{},{line},.T.)", corners[from], corners[to])), d)
                    });
                    along.clone_from(&edge.1);
                    add(format!("ORIENTED_EDGE('',*,*,{},.{}.)", edge.0, if a < b { "T" } else { "F" }))
                })
                .collect();
            let ring_ = add(format!("EDGE_LOOP('',({}))", round.join(",")));
            let bound = add(format!("FACE_OUTER_BOUND('',{ring_},.T.)"));
            let normal = add(format!("DIRECTION('',({}))", triple(out)));
            let place = add(format!("AXIS2_PLACEMENT_3D('',{},{normal},{along})", points[ring[0]]));
            let plane = add(format!("PLANE('',{place})"));
            faces.push(add(format!("ADVANCED_FACE('',({bound}),{plane},.T.)")));
        }
        let shell = add(format!("CLOSED_SHELL('',({}))", faces.join(",")));
        solids.push(add(format!("MANIFOLD_SOLID_BREP('{name}',{shell})")));
    }
    let shape = add(format!("ADVANCED_BREP_SHAPE_REPRESENTATION('{name}',({}),#8)", solids.join(",")));
    let product = add(format!("PRODUCT('{name}','{name}','',(#2))"));
    let formed = add(format!("PRODUCT_DEFINITION_FORMATION('','',{product})"));
    let design = add(format!("PRODUCT_DEFINITION('design','',{formed},#3)"));
    let its = add(format!("PRODUCT_DEFINITION_SHAPE('','',{design})"));
    add(format!("SHAPE_DEFINITION_REPRESENTATION({its},{shape})"));
    let data: String = lines.iter().enumerate().map(|(i, l)| format!("#{}={l};\n", i + 1)).collect();
    format!("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('{name}','2026-01-01T00:00:00',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n{data}ENDSEC;\nEND-ISO-10303-21;\n")
}

/// How long each request to one of the world's boxes takes, in ms (the
/// walk's slow network)
pub static BOX_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// How many bytes a second all of them send together; 0: as fast as it goes
pub static BOX_RATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What the world's boxes hold back (the walk's `gitHold`)
pub static BOX_GATE: Gate = Gate::new();

/// Shut, it lets so many bytes of large reads through and holds back what
/// does not fit any more, until it is opened: a copy that is certainly not whole meanwhile
pub struct Gate(std::sync::Mutex<Option<usize>>, std::sync::Condvar);

impl Gate {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Gate {
        Gate(std::sync::Mutex::new(None), std::sync::Condvar::new())
    }
    pub fn shut(&self, after: usize) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(after);
    }
    pub fn open(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.1.notify_all();
    }
    /// A read of `bytes`: records and a sync's own are small and always pass
    pub fn pass(&self, bytes: usize) {
        if bytes < 512 << 10 {
            return;
        }
        let g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = self.1.wait_while(g, |left| left.is_some_and(|l| l < bytes)).unwrap_or_else(|e| e.into_inner());
        if let Some(left) = g.as_mut() {
            *left -= bytes;
        }
    }
}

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
        self.0.get(name).inspect(|b| BOX_GATE.pass(b.len())).inspect(|b| Far::carry(b.len()))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
        Far::wait();
        self.0.get_range(name, offset, len).inspect(|b| BOX_GATE.pass(b.len())).inspect(|b| Far::carry(b.len()))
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
