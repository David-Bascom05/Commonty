//! A git world of its own, for the walk and the end-to-end git test: a
//! device's storage with two boxes that are folders, the app's copies beside
//! it (`commonty_git::app`, as the window's `git` command uses it), and stock
//! git pushing through `git-remote-commonty`, answered for the world's
//! device by `commonty-test-agent` (both must be on PATH; the agent holds
//! the world's keys in files, as no member's device does)
use commonty_git::app::Action;
use commonty_storage::client::Client;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct World {
    pub root: PathBuf,
    pub username: String,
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
            let mut s = commonty_git::device::Settings::read(&storage);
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

    pub fn storage(&self) -> PathBuf {
        self.root.join("storage")
    }

    /// One action, as the window's command answers it
    pub fn run(&self, action: Action) -> Result<Value, String> {
        let mut c = Client::open(&self.storage()).map_err(|e| format!("storage: {e}"))?;
        if crate::git::wants_sync(&action) {
            let _ = c.sync();
        }
        crate::git::local(&self.root.join("git"), &self.username).run(&mut c, action)
    }

    fn stock_git(&self, dir: &Path, args: &[&str]) -> Result<(), String> {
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
}
