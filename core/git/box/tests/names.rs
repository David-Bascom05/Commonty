// Repository names work GitHub's way (docs/design/git.md, Decided): shown as
// typed, one owner's names unique without case, and a name in any case
// finds its repository, on the device, through git and on a box.
use commonty_git::app::{Action, Local};
use commonty_git_box::names::File as NameFile;
use commonty_git_box::scan::{Scanner, Shared};
use commonty_storage::client::Client;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

fn git(cwd: &Path, home: &Path, storage: &Path, args: &[&str]) -> (bool, String) {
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
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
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

#[test]
fn a_name_in_any_case_is_one_repository() {
    let t = tempfile::TempDir::new().unwrap();
    let p = |s: &str| -> PathBuf { t.path().join(s) };
    std::fs::create_dir_all(p("home")).unwrap();
    let storage = p("laptop");
    let (mut c, _) = Client::init(&storage, "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();
    let ann = c.owner();
    let app = Local::new(&p("app-git"), "ann");
    let card = app.run(&mut c, Action::Create { repo: "MyApp".into(), description: String::new(), public: false }).unwrap();
    assert_eq!(card["name"], "MyApp", "shown as typed");
    // no second repository whose name differs by case alone
    for other in ["myapp", "MYAPP"] {
        let e = app.run(&mut c, Action::Create { repo: other.into(), description: String::new(), public: false }).unwrap_err();
        assert!(e.contains("MyApp is there already"), "{e}");
    }
    // found in any case, shown as typed
    let v = app.run(&mut c, Action::Repo { repo: "myapp".into() }).unwrap();
    assert_eq!(v["name"], "MyApp");
    assert_eq!(v["cloneUrl"], "commonty://ann/MyApp");
    drop(c);

    // git pushes to it in any case, and it is one repository
    let g = |cwd: &Path, args: &[&str]| {
        let (ok, out) = git(cwd, &p("home"), &storage, args);
        assert!(ok, "git {args:?}: {out}");
        out
    };
    g(t.path(), &["init", "-q", "-b", "main", "w"]);
    let w = p("w");
    std::fs::write(w.join("README.md"), "# Mine\n").unwrap();
    g(&w, &["add", "-A"]);
    g(&w, &["commit", "-q", "-m", "First"]);
    g(&w, &["push", "-q", "commonty://ann/myapp", "main"]);
    std::fs::write(w.join("TWO.md"), "two\n").unwrap();
    g(&w, &["add", "-A"]);
    g(&w, &["commit", "-q", "-m", "Second"]);
    g(&w, &["push", "-q", "commonty://ann/MYAPP.GIT", "main"]);
    let mut c = Client::open(&storage).unwrap();
    let v = app.run(&mut c, Action::Repo { repo: "MyApp".into() }).unwrap();
    assert_eq!(v["name"], "MyApp");
    assert_eq!(v["branches"], 1);
    let log = app.run(&mut c, Action::Commits { repo: "mYaPp".into(), reference: None, path: None, limit: Some(5), after: None }).unwrap();
    assert_eq!(log["commits"].as_array().unwrap().len(), 2, "{log}");
    let list = app.run(&mut c, Action::Repos).unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");

    // a new case is a rename that keeps everything where it is
    let v = app.run(&mut c, Action::Rename { repo: "myapp".into(), to: "myApp".into(), lose_missing: false }).unwrap();
    assert_eq!(v["name"], "myApp");
    assert_eq!(app.run(&mut c, Action::Commits { repo: "MyApp".into(), reference: None, path: None, limit: Some(5), after: None }).unwrap()["commits"].as_array().unwrap().len(), 2);
    // and a rename to another repository's name in another case is refused
    app.run(&mut c, Action::Create { repo: "Other".into(), description: String::new(), public: false }).unwrap();
    let e = app.run(&mut c, Action::Rename { repo: "other".into(), to: "MYAPP".into(), lose_missing: false }).unwrap_err();
    assert!(e.contains("myApp is there already"), "{e}");

    // public: the box serves it under any case, shown as typed
    commonty_git_testing::command(&storage, "ann", &["public", "MyApp"]).unwrap();
    let names = p("names");
    std::fs::write(&names, format!("ann {}\n", commonty_git::record::hex(&ann))).unwrap();
    let shared = Arc::new(Shared::new(&p("state"), "https://git.example.org"));
    let mut s = Scanner::new(&p("box"), shared.clone(), Box::new(NameFile::new(names))).unwrap();
    s.scan();
    let url = serve(shared);
    for asked in ["myApp", "MYAPP", "myapp"] {
        let mut r = ureq::get(&format!("{url}/api/v1/repos/ann/{asked}")).call().unwrap();
        let v: serde_json::Value = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
        assert_eq!(v["name"], "myApp", "{asked}");
        assert_eq!(v["cloneUrl"], "https://git.example.org/ann/myApp.git");
    }
    // and git clones it over HTTP in any case
    for asked in ["MYAPP.git", "myapp"] {
        let dest = format!("c-{asked}");
        g(t.path(), &["clone", "-q", &format!("{url}/ann/{asked}"), &dest]);
        assert!(p(&dest).join("TWO.md").exists(), "{asked}");
    }
}
