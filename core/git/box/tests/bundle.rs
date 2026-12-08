// A public job's source bundled by the box (docs/design/ci.md, Carrying a
// public job): see the test below.
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

struct World {
    tmp: tempfile::TempDir,
    path: String,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut path = std::env::var("PATH").unwrap_or_default();
        if let Some(b) = option_env!("CARGO_BIN_EXE_commonty-git-box") {
            path = format!("{}:{path}", Path::new(b).parent().unwrap().display());
        }
        std::fs::create_dir_all(tmp.path().join("home")).unwrap();
        std::fs::create_dir_all(tmp.path().join("anon")).unwrap();
        World { tmp, path }
    }
    fn p(&self, s: &str) -> PathBuf {
        self.tmp.path().join(s)
    }
    // a device, or "anon": someone with stock git and git-lfs and no account
    fn run(&self, device: &str, cwd: &Path, args: &[&str]) -> Output {
        println!("{device}: {args:?}");
        let home = if device == "anon" { self.p("anon") } else { self.p("home") };
        let mut c = Command::new(args[0]);
        c.args(&args[1..])
            .current_dir(cwd)
            .env_clear()
            .env("PATH", &self.path)
            .env("HOME", home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "Ann")
            .env("GIT_AUTHOR_EMAIL", "ann@example.org")
            .env("GIT_COMMITTER_NAME", "Ann")
            .env("GIT_COMMITTER_EMAIL", "ann@example.org");
        if device != "anon" {
            c.env("COMMONTY_AGENT", commonty_git_testing::agent_for(&self.p(device), "ann"));
        }
        c.output().unwrap()
    }
    fn ok(&self, device: &str, cwd: &Path, args: &[&str]) -> String {
        let o = self.run(device, cwd, args);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "{args:?} failed: {err}");
        String::from_utf8_lossy(&o.stdout).into_owned() + &err
    }
}

fn place_of(path: &Path) -> u64 {
    let p = std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned();
    u64::from_le_bytes(blake3::hash(p.as_bytes()).as_bytes()[..8].try_into().unwrap())
}

fn devices(w: &World) -> [u8; 32] {
    let (mut c, _) = Client::init(&w.p("laptop"), "laptop").unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
    let owner = c.owner();
    drop(c);
    let b1 = w.p("box1");
    let store: Arc<dyn PieceStore> = Arc::new(DirStore::open(&b1).unwrap());
    let rec = BoxRec {
        place: place_of(&b1),
        path: std::fs::canonicalize(&b1).unwrap().to_string_lossy().into_owned(),
        region: "r0".into(),
        home: "h0".into(),
        name: "box1".into(),
    };
    let code = request_join(&w.p("desktop"), "desktop", store.clone(), &rec).unwrap();
    Client::open(&w.p("laptop")).unwrap().approve(&code).unwrap();
    let (mut c, _) = finish_join(&w.p("desktop"), store).unwrap();
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
    Client::open(&w.p("laptop")).unwrap().sync().unwrap();
    owner
}


fn rev(w: &World, a: &Path, spec: &str) -> String {
    w.ok("laptop", a, &["git", "rev-parse", spec]).lines().next().unwrap().trim().to_string()
}

// The box bundles only a commit reachable from a signed tip of a public
// repository in the space; the bundle holds it, and a clone of it checks out
#[test]
fn a_public_job_source_is_bundled_from_signed_tips_only() {
    let w = World::new();
    let owner = devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "# Tool\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    let one = rev(&w, &a, "HEAD");
    std::fs::write(a.join("b.txt"), "two\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "two"]);
    let two = rev(&w, &a, "HEAD");
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/tool", "main"]);
    let bundle = |name: &str, commit: &str| -> Result<PathBuf, String> {
        let work = w.p(&format!("work-{name}"));
        std::fs::create_dir_all(&work).unwrap();
        let out = w.p(&format!("{name}.bundle"));
        commonty_git_box::bundle::bundle(&w.p("box1"), &owner, "tool", commit, &work, &out).map(|()| out)
    };
    // private: nothing is bundled
    assert!(bundle("private", &two).is_err());
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "tool"]).unwrap();
    // the tip, and a commit it reaches
    for (n, c) in [("tip", &two), ("older", &one)] {
        let out = bundle(n, c).unwrap();
        let clone = w.p(&format!("clone-{n}"));
        w.ok("anon", w.tmp.path(), &["git", "init", "-q", clone.to_str().unwrap()]);
        w.ok("anon", &clone, &["git", "fetch", "-q", out.to_str().unwrap(), c]);
        w.ok("anon", &clone, &["git", "checkout", "-q", "--detach", c]);
        assert_eq!(rev(&w, &clone, "HEAD"), *c);
    }
    // a commit never pushed, and a commit the signed tips no longer reach
    std::fs::write(a.join("c.txt"), "three\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "three"]);
    let three = rev(&w, &a, "HEAD");
    assert!(bundle("unpushed", &three).is_err());
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/tool", "main"]);
    w.ok("laptop", &a, &["git", "push", "-q", "--force", "commonty://ann/tool", &format!("{one}:refs/heads/main")]);
    let e = bundle("unreachable", &three).unwrap_err();
    assert!(e.contains("not reachable") || e.contains("not in"), "{e}");
    assert!(bundle("still", &one).is_ok());
    // the device's own check before a public job leaves it: public now, the
    // commit on a tip now
    let sendable = |commit: &str| -> bool {
        let mut c = Client::open(&w.p("laptop")).unwrap();
        let local = commonty_git::app::Local::new(&w.p("mirrors"), "ann");
        commonty_git::dispatch::sendable(&mut c, &local, "tool", commit).unwrap()
    };
    assert!(sendable(&one));
    assert!(!sendable(&three));
    assert!(!sendable(&"0".repeat(40)));
    // gone private after the job was queued: neither sent nor bundled
    commonty_git_testing::command(&w.p("laptop"), "ann", &["private", "tool"]).unwrap();
    assert!(!sendable(&one));
    assert!(bundle("now-private", &one).is_err());
    // not a commit or a name
    assert!(bundle("bad", "zz").is_err());
    assert!(commonty_git_box::bundle::bundle(&w.p("box1"), &owner, "../x", &one, &w.p("w"), &w.p("o")).is_err());
}
