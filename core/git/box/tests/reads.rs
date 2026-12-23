// How long the app's pages wait on storage (docs/design/git.md, Pages): a
// device's storage with a far box's delay on every call that leaves the
// device. Once a repository is mirrored, a page's reads answer from the
// copy with no call at all; only the fresh look (`Refresh`) waits on the
// boxes, and the window asks for it behind what it shows.
use commonty_git::app::{Action, Local};
use commonty_git::storage::Storage;
use commonty_storage::boxes::PieceStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{Client, Listed};
use commonty_storage::keys::{DeviceKey, Key, Signers};
use std::cell::Cell;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

// a far box: each call that leaves the device waits, and is counted
struct Far {
    c: Client,
    calls: Cell<u32>,
    wait: Duration,
}

impl Far {
    fn away(&self) {
        self.calls.set(self.calls.get() + 1);
        std::thread::sleep(self.wait);
    }
}

impl Storage for Far {
    fn owner(&self) -> Key { self.c.owner() }
    fn signers(&self) -> Signers { self.c.signers() }
    fn device_key(&self) -> Arc<dyn DeviceKey> { self.c.device_key() }
    fn dir(&self) -> &Path { self.c.dir() }
    fn boxes(&self) -> &[BoxRec] { Storage::boxes(&self.c) }
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> { self.away(); self.c.store(place) }
    fn list(&self) -> Vec<Listed> { self.c.list() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.away(); Storage::get(&self.c, name) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> { self.away(); Storage::put(&mut self.c, name, data) }
    fn delete(&mut self, name: &str) -> Result<(), String> { self.away(); Storage::delete(&mut self.c, name) }
    fn sync(&mut self) -> Result<(), String> {
        // a sync asks every box, more than once
        for _ in 0..5 {
            self.away();
        }
        Storage::sync(&mut self.c)
    }
    fn put_reader(&mut self, name: &str, reader: &mut dyn Read) -> Result<(), String> { self.away(); Storage::put_reader(&mut self.c, name, reader) }
    fn reader(&self, name: &str) -> Result<Box<dyn Read + '_>, String> { self.away(); Storage::reader(&self.c, name) }
}

fn git(cwd: &Path, home: &Path, storage: &Path, args: &[&str]) {
    let mut path = std::env::var("PATH").unwrap_or_default();
    if let Some(b) = option_env!("CARGO_BIN_EXE_commonty-git-box") {
        path = format!("{}:{path}", Path::new(b).parent().unwrap().display());
    }
    let o = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", path)
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Ann")
        .env("GIT_AUTHOR_EMAIL", "ann@example.org")
        .env("GIT_COMMITTER_NAME", "Ann")
        .env("GIT_COMMITTER_EMAIL", "ann@example.org")
        .env("COMMONTY_AGENT", commonty_git_testing::agent_for(storage, "ann"))
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn a_page_reads_from_the_copy_and_never_waits_on_the_boxes() {
    let t = tempfile::TempDir::new().unwrap();
    let p = |s: &str| -> PathBuf { t.path().join(s) };
    std::fs::create_dir_all(p("home")).unwrap();
    let storage = p("laptop");
    let (mut c, _) = Client::init(&storage, "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();
    drop(c);
    let g = |cwd: &Path, args: &[&str]| git(cwd, &p("home"), &storage, args);
    g(t.path(), &["init", "-q", "-b", "main", "w"]);
    let w = p("w");
    std::fs::create_dir_all(w.join("src")).unwrap();
    std::fs::write(w.join("README.md"), "# Demo\n").unwrap();
    std::fs::write(w.join("src/main.rs"), "fn main() {}\n").unwrap();
    g(&w, &["add", "-A"]);
    g(&w, &["commit", "-q", "-m", "First"]);
    g(&w, &["push", "-q", "commonty://ann/demo", "main"]);
    g(&w, &["push", "-q", "commonty://ann/open", "main"]);
    commonty_git_testing::command(&storage, "ann", &["public", "open"]).unwrap();

    let wait = Duration::from_millis(40);
    let mut far = Far { c: Client::open(&storage).unwrap(), calls: Cell::new(0), wait };
    let app = Local::new(&p("app-git"), "ann");
    let timed = |far: &mut Far, a: Action| -> (u32, u128) {
        far.calls.set(0);
        let began = Instant::now();
        app.run(far, a).unwrap();
        (far.calls.get(), began.elapsed().as_millis())
    };
    for repo in ["demo", "open"] {
        let r = || repo.to_string();
        let pages: Vec<(&str, Action)> = vec![
            ("repo", Action::Repo { repo: r() }),
            ("tree", Action::Tree { repo: r(), reference: None, path: None }),
            ("readme", Action::Readme { repo: r(), reference: None }),
            ("commits", Action::Commits { repo: r(), reference: None, path: None, limit: Some(30), after: None }),
            ("last", Action::Last { repo: r(), reference: None, path: None }),
            ("branches", Action::Branches { repo: r() }),
            ("tags", Action::Tags { repo: r() }),
            ("blob", Action::Blob { repo: r(), reference: None, path: "src/main.rs".into() }),
        ];
        // the first look mirrors the repository: storage is read once
        let (cold, ms) = timed(&mut far, Action::Repo { repo: r() });
        eprintln!("{repo}: first look {cold} calls, {ms} ms");
        assert!(cold > 0);
        // every page after it: no call, so nothing to wait for
        for (name, a) in pages {
            let (calls, ms) = timed(&mut far, a);
            eprintln!("{repo}: {name} {calls} calls, {ms} ms");
            assert_eq!(calls, 0, "{repo}: {name} waited on storage");
            assert!(ms < 200, "{repo}: {name} took {ms} ms");
        }
        // the fresh look the window asks for behind them does wait
        let (calls, ms) = timed(&mut far, Action::Refresh { repo: Some(r()) });
        eprintln!("{repo}: refresh {calls} calls, {ms} ms");
        // (the app syncs storage before it, crate::git::wants_sync)
        assert!(calls > 0, "a fresh look reads storage again");
    }
    // the list: read whole once from storage, the only time it may wait
    // (a list drawn from the copies opened so far could miss some), and kept
    // on the device as the last complete list
    let (calls, ms) = timed(&mut far, Action::Repos);
    eprintln!("repos, first read whole: {calls} calls, {ms} ms");
    assert!(calls > 0);
    // every list after it waits on nothing, and is whole: in memory, and
    // after a lock (nothing of Git's in memory) from the kept list
    let names = |far: &mut Far| -> Vec<String> {
        let list = app.run(far, Action::Repos).unwrap();
        let mut n: Vec<String> = list.as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_string()).collect();
        n.sort();
        n
    };
    for locked in [false, true] {
        if locked {
            commonty_git::app::forget_all(u64::MAX);
        }
        let (calls, ms) = timed(&mut far, Action::Repos);
        eprintln!("repos, locked {locked}: {calls} calls, {ms} ms");
        assert_eq!(calls, 0, "locked {locked}: the list waited on storage");
        assert!(ms < 200, "locked {locked}: the list took {ms} ms");
        assert_eq!(names(&mut far), ["demo", "open"], "locked {locked}: the whole list");
    }

    // a push from git (another process) shows after a fresh look, and a read
    // of what the copy lacks brings it up to date by itself
    std::fs::write(w.join("NEW.md"), "new\n").unwrap();
    g(&w, &["add", "-A"]);
    g(&w, &["commit", "-q", "-m", "Second"]);
    g(&w, &["checkout", "-q", "-b", "side"]);
    g(&w, &["push", "-q", "commonty://ann/demo", "main", "side"]);
    // git pushes through the app's own storage client, which then knows it
    far.c = Client::open(&storage).unwrap();
    // the card shows it at once, with no fresh look: the device's own list
    // of the repository's files moved
    let card = app.run(&mut far, Action::Repo { repo: "demo".into() }).unwrap();
    assert_eq!(card["branches"], 2, "{card}");
    let side = app.run(&mut far, Action::Tree { repo: "demo".into(), reference: Some("side".into()), path: None }).unwrap();
    assert!(side.to_string().contains("NEW.md"), "{side}");
    app.run(&mut far, Action::Refresh { repo: Some("demo".into()) }).unwrap();
    let main = app.run(&mut far, Action::Tree { repo: "demo".into(), reference: None, path: None }).unwrap();
    assert!(main.to_string().contains("NEW.md"), "{main}");
}
