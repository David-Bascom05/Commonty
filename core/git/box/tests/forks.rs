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

// A box in front of the real one that changes the signed tips it passes on:
// `which` only, or every one
fn lying_tips(real: String, which: Option<&'static str>) -> String {
    use axum::{body::Bytes, http::{HeaderMap, Method, Uri}, routing::any};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    l.set_nonblocking(true).unwrap();
    // everything passed on as it is (git's own requests included), but the tips
    let answer = Arc::new(move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| -> (u16, Option<String>, Vec<u8>) {
        let path = uri.path().to_string();
        let full = match uri.query() { Some(q) => format!("{real}{path}?{q}"), None => format!("{real}{path}") };
        let ctype = headers.get("content-type").and_then(|v| v.to_str().ok()).map(str::to_string);
        let got = if method == Method::POST {
            let mut r = ureq::post(&full);
            if let Some(c) = &ctype {
                r = r.header("content-type", c);
            }
            r.send(&body[..])
        } else {
            ureq::get(&full).call()
        };
        let (code, out_type, body) = match got {
            Ok(mut r) => {
                let t = r.headers().get("content-type").and_then(|v| v.to_str().ok()).map(str::to_string);
                (r.status().as_u16(), t, r.body_mut().with_config().limit(1 << 30).read_to_vec().unwrap())
            }
            Err(ureq::Error::StatusCode(c)) => (c, None, vec![]),
            Err(_) => (502, None, vec![]),
        };
        if code == 200 && path.ends_with("/tips") {
            let mut v: serde_json::Value = serde_json::from_slice(&body).unwrap();
            for t in v["tips"].as_array_mut().unwrap() {
                let h = t.as_str().unwrap().to_string();
                let raw: Vec<u8> = (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap()).collect();
                let mut rec = commonty_git::record::TipRecord::decode(&raw).unwrap();
                if which.is_none_or(|w| rec.refname == w) {
                    rec.target = Some("0".repeat(40));
                    *t = commonty_git::record::hex(&rec.encode()).into();
                }
            }
            return (200, out_type, serde_json::to_vec(&v).unwrap());
        }
        (code, out_type, body)
    });
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let l = tokio::net::TcpListener::from_std(l).unwrap();
            let app = axum::Router::new().fallback(any(move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
                let answer = answer.clone();
                async move {
                    let (c, t, b) = tokio::task::spawn_blocking(move || answer(method, uri, headers, body)).await.unwrap();
                    let mut r = axum::response::IntoResponse::into_response((axum::http::StatusCode::from_u16(c).unwrap(), Bytes::from(b)));
                    if let Some(t) = t.and_then(|t| t.parse().ok()) {
                        r.headers_mut().insert("content-type", t);
                    }
                    r
                }
            }));
            axum::serve(l, app).await.unwrap();
        });
    });
    format!("http://{addr}")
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

    // a box in front of the real one changes the signed tips it passes on:
    // a branch whose tip does not check out is not taken, and with none
    // that checks out nothing is forked
    let one_bad = lying_tips(url.clone(), Some("refs/heads/winter"));
    let liar = Local::new(&p("bob-git"), "bob").with_site(&one_bad).with_names(Arc::new(NamesMap([("ann".to_string(), ann), ("bob".to_string(), bob)].into())));
    let v = liar.run(&mut bc, Action::Fork { owner: "ann".into(), repo: "Garden".into(), name: Some("lied1".into()) }).unwrap();
    assert_eq!(v["branches"], 1, "the branch whose signed tip was changed was taken: {v}");
    let all_bad = lying_tips(url.clone(), None);
    let liar = Local::new(&p("bob-git"), "bob").with_site(&all_bad).with_names(Arc::new(NamesMap([("ann".to_string(), ann), ("bob".to_string(), bob)].into())));
    let e = liar.run(&mut bc, Action::Fork { owner: "ann".into(), repo: "Garden".into(), name: Some("lied2".into()) }).unwrap_err();
    assert!(e.contains("as its owner signed"), "{e}");

    // records claiming to be forks of what they are not: ann's key under
    // bob's name, and a repository ann does not have
    let fresh = commonty_git::repo::Fresh::sync(&mut bc, 0);
    for (name, username, repo) in [("claim1", "bob", "Garden"), ("claim2", "ann", "nothing")] {
        let from = commonty_git::record::ForkOf { owner: ann, username: username.into(), repo: repo.into() };
        commonty_git::repo::create_fork(&mut bc, name, "bob", "", "main", from, &fresh).unwrap();
    }
    drop(bc);

    // the box serves bob's fork as one, and git clones it
    s.scan();
    let v = json(&format!("{url}/api/v1/repos/bob/garden"));
    assert_eq!(v["name"], "Garden", "{v}");
    assert_eq!(v["forkOf"], "ann/Garden");
    for claim in ["claim1", "claim2"] {
        let v = json(&format!("{url}/api/v1/repos/bob/{claim}"));
        assert!(v.get("forkOf").is_none(), "an unchecked claim was shown: {v}");
    }
    git(t.path(), &p("home"), &ann_storage, "ann", &["clone", "-q", &format!("{url}/bob/Garden.git"), "bobs"]);
    assert!(p("bobs").join("beds.md").exists());
}

struct Numbers(ed25519_dalek::SigningKey, std::sync::Mutex<u64>);

impl commonty_git::talk::Counter for Numbers {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        use ed25519_dalek::Signer;
        let mut g = self.1.lock().unwrap();
        *g += 1;
        Ok((*g, self.0.sign(&commonty_git_core::collab::number_message(rid, *g, subject)).to_bytes()))
    }
}

// A pull request from a fork into its original: opened by the fork's owner
// from a branch of the fork, its revision against the original's base as
// the site serves it; merged by the original's owner, the fork's branch
// fetched from the site
#[test]
fn a_forks_pull_request_is_opened_and_merged_into_the_original() {
    let t = tempfile::TempDir::new().unwrap();
    let p = |s: &str| -> PathBuf { t.path().join(s) };
    std::fs::create_dir_all(p("home")).unwrap();
    let ann_storage = p("ann");
    let (mut c, _) = Client::init(&ann_storage, "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();
    let ann = c.owner();
    drop(c);
    let ga = |cwd: &Path, args: &[&str]| git(cwd, &p("home"), &ann_storage, "ann", args);
    ga(t.path(), &["init", "-q", "-b", "main", "w"]);
    let w = p("w");
    std::fs::write(w.join("README.md"), "# Garden\n").unwrap();
    ga(&w, &["add", "-A"]);
    ga(&w, &["commit", "-q", "-m", "First"]);
    ga(&w, &["push", "-q", "commonty://ann/Garden", "main"]);
    commonty_git_testing::command(&ann_storage, "ann", &["public", "Garden"]).unwrap();
    // the original takes issues and pull requests: it has its id
    {
        let mut c = Client::open(&ann_storage).unwrap();
        let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
        commonty_git::talk::ensure_rid(&mut c, "Garden", &fresh).unwrap();
    }

    let bob_storage = p("bob");
    let (mut bc, _) = Client::init(&bob_storage, "phone").unwrap();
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
    let log = || Arc::new(NamesMap([("ann".to_string(), ann), ("bob".to_string(), bob)].into()));
    let names_key = ed25519_dalek::SigningKey::from_bytes(&[50; 32]);
    let numbers = Arc::new(Numbers(names_key.clone(), std::sync::Mutex::new(0)));
    let nk = Some(names_key.verifying_key().to_bytes());
    let bob_app = Local::new(&p("bob-git"), "bob").with_site(&url).with_names(log()).with_counter(numbers.clone(), nk);
    bob_app.run(&mut bc, Action::Fork { owner: "ann".into(), repo: "Garden".into(), name: None }).unwrap();
    drop(bc);

    // bob's branch, pushed to his fork with git
    let gb = |cwd: &Path, args: &[&str]| git(cwd, &p("home"), &bob_storage, "bob", args);
    gb(t.path(), &["clone", "-q", &format!("{url}/ann/Garden.git"), "b"]);
    let b = p("b");
    gb(&b, &["checkout", "-q", "-b", "tulips"]);
    std::fs::write(b.join("tulips.md"), "in the autumn\n").unwrap();
    gb(&b, &["add", "-A"]);
    gb(&b, &["commit", "-q", "-m", "Tulips"]);
    gb(&b, &["push", "-q", "commonty://bob/Garden", "tulips"]);
    s.scan();

    let mut bc = Client::open(&bob_storage).unwrap();
    let opened = bob_app
        .run(&mut bc, Action::NewForkPull { repo: "Garden".into(), title: "Plant tulips".into(), body: String::new(), base: "main".into(), head: "tulips".into(), draft: false })
        .unwrap();
    assert_eq!(opened["owner"], "ann");
    let n = opened["number"].as_u64().unwrap();
    drop(bc);
    s.scan();

    // ann sees it, ready, and merges it
    let mut ac = Client::open(&ann_storage).unwrap();
    let ann_app = Local::new(&p("ann-git"), "ann").with_site(&url).with_names(log()).with_counter(numbers, nk);
    let v = ann_app.run(&mut ac, Action::Issue { owner: None, repo: "Garden".into(), number: n }).unwrap();
    assert_eq!(v["title"], "Plant tulips", "{v}");
    assert_eq!(v["author"], "bob");
    assert_eq!(v["headRepo"], "bob/Garden");
    assert_eq!(v["merge"]["ready"], true, "{v}");
    ann_app.run(&mut ac, Action::Merge { repo: "Garden".into(), number: n, method: "squash".into() }).unwrap();
    let v = ann_app.run(&mut ac, Action::Issue { owner: None, repo: "Garden".into(), number: n }).unwrap();
    assert_eq!(v["state"], "merged", "{v}");
    let tree = ann_app.run(&mut ac, Action::Tree { repo: "Garden".into(), reference: None, path: None }).unwrap();
    assert!(tree.to_string().contains("tulips.md"), "{tree}");
}
