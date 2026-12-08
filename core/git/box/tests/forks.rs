// Forks (docs/design/git.md, Forks): another member's public repository
// forked under one's own name, its record naming the original as the names
// log gives its owner, its branches the original's as they were, and served
// by the box as a fork of it.
use commonty_git::app::{Action, Local};
use commonty_git_box::names::File as NameFile;
use commonty_git_box::scan::{Scanner, Shared};
use commonty_storage::client::Client;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

fn git(cwd: &Path, home: &Path, storage: &Path, user: &str, args: &[&str]) -> String {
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
        .env("GIT_AUTHOR_NAME", user)
        .env("GIT_AUTHOR_EMAIL", format!("{user}@example.org"))
        .env("GIT_COMMITTER_NAME", user)
        .env("GIT_COMMITTER_EMAIL", format!("{user}@example.org"))
        .env("COMMONTY_AGENT", commonty_git_testing::agent_for(storage, user))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "git {args:?}: {text}");
    text
}

fn serve(shared: Arc<Shared>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    l.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let l = tokio::net::TcpListener::from_std(l).unwrap();
            axum::serve(l, commonty_git_box::http::router(shared)).await.unwrap();
        });
    });
    format!("http://{addr}")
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

fn json(url: &str) -> serde_json::Value {
    let mut r = ureq::get(url).call().unwrap_or_else(|e| panic!("{url}: {e}"));
    serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap()
}

#[test]
fn a_public_repository_is_forked_and_served_as_a_fork() {
    let t = tempfile::TempDir::new().unwrap();
    let p = |s: &str| -> PathBuf { t.path().join(s) };
    std::fs::create_dir_all(p("home")).unwrap();
    // ann's public Garden on the box
    let ann_storage = p("ann");
    let (mut c, _) = Client::init(&ann_storage, "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();
    let ann = c.owner();
    drop(c);
    let g = |cwd: &Path, args: &[&str]| git(cwd, &p("home"), &ann_storage, "ann", args);
    g(t.path(), &["init", "-q", "-b", "main", "w"]);
    let w = p("w");
    std::fs::write(w.join("README.md"), "# Garden\n").unwrap();
    g(&w, &["add", "-A"]);
    g(&w, &["commit", "-q", "-m", "First"]);
    std::fs::write(w.join("beds.md"), "three beds\n").unwrap();
    g(&w, &["add", "-A"]);
    g(&w, &["commit", "-q", "-m", "Beds"]);
    g(&w, &["branch", "winter"]);
    g(&w, &["push", "-q", "commonty://ann/Garden", "main", "winter"]);
    commonty_git_testing::command(&ann_storage, "ann", &["public", "Garden"]).unwrap();
    // and a private one, never forked
    g(&w, &["push", "-q", "commonty://ann/diary", "main"]);

    // bob, another member, with his own space on the box
    let (mut bc, _) = Client::init(&p("bob"), "phone").unwrap();
    let bob_space = p("box").join("o").join(commonty_git::record::hex(&bc.owner()));
    std::fs::create_dir_all(&bob_space).unwrap();
    bc.add_box(&bob_space, "r", "h", "box").unwrap();
    bc.sync().unwrap();
    let bob = bc.owner();

    let names = p("names");
    std::fs::write(&names, format!("ann {}\nbob {}\n", commonty_git::record::hex(&ann), commonty_git::record::hex(&bob))).unwrap();
    let shared = Arc::new(Shared::new(&p("state"), "https://git.example.org"));
    let mut s = Scanner::new(&p("box"), shared.clone(), Box::new(NameFile::new(names))).unwrap();
    s.scan();
    let url = serve(shared);

    let log = Arc::new(NamesMap([("ann".to_string(), ann), ("bob".to_string(), bob)].into()));
    let app = Local::new(&p("bob-git"), "bob").with_site(&url).with_names(log);
    let card = app.run(&mut bc, Action::Fork { owner: "ann".into(), repo: "garden".into(), name: None }).unwrap();
    assert_eq!(card["name"], "Garden", "{card}");
    assert_eq!(card["forkOf"], "ann/Garden");
    assert_eq!(card["public"], true);
    assert_eq!(card["branches"], 2);
    let log_of = |a: &Local, c: &mut Client, repo: &str| -> Vec<String> {
        a.run(c, Action::Commits { repo: repo.into(), reference: None, path: None, limit: Some(10), after: None }).unwrap()["commits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["summary"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(log_of(&app, &mut bc, "Garden"), ["Beds", "First"]);

    // refused: his own, again under a name he has, a private one, a stranger
    let e = app.run(&mut bc, Action::Fork { owner: "bob".into(), repo: "Garden".into(), name: None }).unwrap_err();
    assert!(e.contains("another member"), "{e}");
    let e = app.run(&mut bc, Action::Fork { owner: "ann".into(), repo: "Garden".into(), name: None }).unwrap_err();
    assert!(e.contains("there already"), "{e}");
    assert!(app.run(&mut bc, Action::Fork { owner: "ann".into(), repo: "diary".into(), name: Some("d".into()) }).is_err());
    let e = app.run(&mut bc, Action::Fork { owner: "carl".into(), repo: "Garden".into(), name: Some("g2".into()) }).unwrap_err();
    assert!(e.contains("not a member"), "{e}");
    // under another name, a second fork
    let other = app.run(&mut bc, Action::Fork { owner: "ann".into(), repo: "Garden".into(), name: Some("plots".into()) }).unwrap();
    assert_eq!(other["forkOf"], "ann/Garden");
    drop(bc);

    // the box serves bob's fork as one, and git clones it
    s.scan();
    let v = json(&format!("{url}/api/v1/repos/bob/garden"));
    assert_eq!(v["name"], "Garden", "{v}");
    assert_eq!(v["forkOf"], "ann/Garden");
    git(t.path(), &p("home"), &ann_storage, "ann", &["clone", "-q", &format!("{url}/bob/Garden.git"), "bobs"]);
    assert!(p("bobs").join("beds.md").exists());
}
