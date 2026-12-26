// A device publishes a repository to a box (a directory) with stock git and
// its agent (commonty_git_testing, as the app answers); the box serves it: cloned over smart HTTP, read through the
// API, found by search. A tip taken away, an older one put back, or one no
// device of the owner signed changes nothing served; a name that is not the
// owner's is not served; going private stops it and removes the box's copy.
use commonty_git::record::{hex, id_of, TipRecord};
use commonty_git_box::names::File as NameFile;
use commonty_git_box::scan::{Scanner, Shared};
use commonty_storage::client::Client;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

fn run(cwd: &Path, home: &Path, storage: &Path, prog: &str, args: &[&str]) -> (bool, String) {
    let mut path = std::env::var("PATH").unwrap_or_default();
    if let Some(b) = option_env!("CARGO_BIN_EXE_commonty-git-box") {
        path = format!("{}:{path}", Path::new(b).parent().unwrap().display());
    }
    let o = Command::new(prog)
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
    let text = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    (o.status.success(), text)
}

fn get(url: &str) -> (u16, String) {
    match ureq::get(url).call() {
        Ok(mut r) => (r.status().as_u16(), r.body_mut().read_to_string().unwrap()),
        Err(ureq::Error::StatusCode(c)) => (c, String::new()),
        Err(e) => panic!("{url}: {e}"),
    }
}

fn json(url: &str) -> serde_json::Value {
    let (c, b) = get(url);
    assert_eq!(c, 200, "{url}");
    serde_json::from_str(&b).unwrap()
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
fn a_public_repository_served_from_signed_tips_only() {
    let t = tempfile::TempDir::new().unwrap();
    let p = |s: &str| -> PathBuf { t.path().join(s) };
    std::fs::create_dir_all(p("home")).unwrap();
    let storage = p("laptop");
    let (mut c, _) = Client::init(&storage, "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();
    let owner = c.owner();
    drop(c);
    let sh = |cwd: &Path, prog: &str, args: &[&str]| {
        let (ok, out) = run(cwd, &p("home"), &storage, prog, args);
        assert!(ok, "{prog} {args:?}: {out}");
        out
    };
    sh(t.path(), "git", &["init", "-q", "-b", "main", "w"]);
    let w = p("w");
    std::fs::write(w.join("README.md"), "# Demo\n\nSigned tips only.\n").unwrap();
    std::fs::create_dir_all(w.join("src")).unwrap();
    std::fs::write(w.join("src/tips.rs"), "pub fn winner_of_records() {}\n").unwrap();
    sh(&w, "git", &["add", "-A"]);
    sh(&w, "git", &["commit", "-q", "-m", "First"]);
    sh(&w, "git", &["remote", "add", "origin", "commonty://ann/demo"]);
    sh(&w, "git", &["push", "-q", "origin", "main"]);
    commonty_git_testing::command(&storage, "ann", &["describe", "demo", "--description", "A demo of signed tips", "--topics", "git"]).unwrap();
    commonty_git_testing::command(&storage, "ann", &["public", "demo"]).unwrap();

    // the box: names from a file, which first gives "ann" to someone else
    let names = p("names");
    std::fs::write(&names, format!("ann {}\n", "11".repeat(32))).unwrap();
    std::fs::create_dir_all(p("site/site")).unwrap();
    std::fs::create_dir_all(p("site/kit")).unwrap();
    std::fs::write(p("site/site/git.html"), "<!doctype html><p>the page</p>").unwrap();
    std::fs::write(p("site/kit/a.js"), "export {}").unwrap();
    let shared = Arc::new(Shared::new(&p("state"), "https://git.example.org").with_site(Some(p("site"))).unwrap());
    let mut s = Scanner::new(&p("box"), shared.clone(), Box::new(NameFile::new(names.clone()))).unwrap();
    s.scan();
    assert!(shared.entry("ann", "demo").is_none(), "served under a name that is not the owner's");
    std::fs::write(&names, format!("ann {}\n", hex(&owner))).unwrap();
    s.scan();
    let url = serve(shared.clone());

    // someone else's records claiming ann's name, in their own space: a
    // repository record saying private, and one saying public; neither
    // takes down or replaces what ann serves
    let thief = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
    let tkey = thief.verifying_key().to_bytes();
    let tdir = p("box/o").join(hex(&tkey)).join("git/pub/demo/meta");
    std::fs::create_dir_all(&tdir).unwrap();
    for (seq, public) in [(50, false), (51, true)] {
        let mut m = commonty_git::record::Meta::new(tkey, "demo", "ann");
        m.seq = seq;
        m.public = public;
        let b = m.sign(&thief).encode();
        std::fs::write(tdir.join(hex(&id_of(&b))), &b).unwrap();
        s.scan();
        let e = shared.entry("ann", "demo").expect("ann's repository was taken down");
        assert_eq!(e.owner, owner);
        assert_eq!(json(&format!("{url}/api/v1/search/repos?q=signed"))["total"], 1);
    }

    // the same store laid out as a network box keeps it, o/<owner>/
    let net = p("netbox");
    std::fs::create_dir_all(net.join("o").join(hex(&owner))).unwrap();
    std::fs::copy(p("box/commonty-box"), net.join("commonty-box")).unwrap();
    std::fs::copy(p("box/account"), net.join("o").join(hex(&owner)).join("account")).unwrap();
    sh(t.path(), "cp", &["-r", p("box/git").to_str().unwrap(), net.join("o").join(hex(&owner)).to_str().unwrap()]);
    let shared2 = Arc::new(Shared::new(&p("state2"), "https://git.example.org"));
    Scanner::new(&net, shared2.clone(), Box::new(NameFile::new(names.clone()))).unwrap().scan();
    assert!(shared2.entry("ann", "demo").is_some());

    // cloned over smart HTTP by stock git, with no account
    sh(t.path(), "git", &["clone", "-q", &format!("{url}/ann/demo.git"), "c1"]);
    assert!(std::fs::read_to_string(p("c1/src/tips.rs")).unwrap().contains("winner_of_records"));
    let first = sh(&p("c1"), "git", &["rev-parse", "HEAD"]).trim().to_string();
    // and never pushed to
    std::fs::write(p("c1/x"), "x").unwrap();
    sh(&p("c1"), "git", &["add", "-A"]);
    sh(&p("c1"), "git", &["commit", "-q", "-m", "x"]);
    let (ok, _) = run(&p("c1"), &p("home"), &storage, "git", &["push", "origin", "main"]);
    assert!(!ok);

    // the API
    let card = json(&format!("{url}/api/v1/repos/ann/demo"));
    assert_eq!(card["description"], "A demo of signed tips");
    assert_eq!(card["defaultBranch"], "main");
    assert_eq!(card["cloneUrl"], "https://git.example.org/ann/demo.git");
    let tree = json(&format!("{url}/api/v1/repos/ann/demo/tree?path="));
    assert_eq!(tree["entries"][0]["name"], "src");
    let blob = json(&format!("{url}/api/v1/repos/ann/demo/blob?path=src/tips.rs"));
    assert_eq!(blob["language"], "rust");
    let readme = json(&format!("{url}/api/v1/repos/ann/demo/readme"));
    assert!(readme["text"].as_str().unwrap().starts_with("# Demo"));
    let log = json(&format!("{url}/api/v1/repos/ann/demo/commits"));
    assert_eq!(log["commits"][0]["id"], first.as_str());
    let diff = json(&format!("{url}/api/v1/repos/ann/demo/commit/{first}"));
    assert_eq!(diff["files"].as_array().unwrap().len(), 2);
    let branches = json(&format!("{url}/api/v1/repos/ann/demo/branches"));
    assert_eq!(branches[0]["name"], "main");
    assert_eq!(json(&format!("{url}/api/v1/users/ann/repos"))[0]["name"], "demo");
    assert_eq!(get(&format!("{url}/api/v1/repos/ann/nope")).0, 404);
    assert_eq!(get(&format!("{url}/api/v1/repos/ann/demo/blob?path=../../etc/passwd")).0, 400);
    let raw = ureq::get(&format!("{url}/api/v1/repos/ann/demo/raw?path=README.md")).call().unwrap();
    assert_eq!(raw.headers()["content-security-policy"], "sandbox; default-src 'none'");
    assert_eq!(raw.headers()["cache-control"], "no-store");
    assert!(raw.headers()["content-type"].to_str().unwrap().starts_with("text/plain"));

    let last = json(&format!("{url}/api/v1/repos/ann/demo/last?path="));
    assert_eq!(last["src"]["id"], first.as_str());
    let paths = json(&format!("{url}/api/v1/repos/ann/demo/paths"));
    assert_eq!(paths, serde_json::json!(["README.md", "src/tips.rs"]));
    assert_eq!(card["language"], "rust");
    assert_eq!(card["commits"], 1);

    // the site: every other address is the page, its files under /_/
    let page = ureq::get(&format!("{url}/ann/demo/tree/src")).call().unwrap();
    assert!(page.headers()["content-security-policy"].to_str().unwrap().starts_with("default-src 'self'"));
    assert_eq!(get(&format!("{url}/ann/demo/tree/src")).1, "<!doctype html><p>the page</p>");
    let js = ureq::get(&format!("{url}/_/kit/a.js")).call().unwrap();
    assert!(js.headers()["content-type"].to_str().unwrap().starts_with("text/javascript"));
    assert_eq!(get(&format!("{url}/_/..%2F..%2Fstate/x")).0, 404);
    assert_eq!(get(&format!("{url}/_/nope.js")).0, 404);

    // search
    let hits = json(&format!("{url}/api/v1/search/repos?q=signed"));
    assert_eq!(hits["total"], 1);
    assert_eq!(hits["facets"]["languages"]["rust"], 1);
    assert_eq!(json(&format!("{url}/api/v1/search/repos?q="))["total"], 1);
    assert_eq!(hits["hits"][0]["name"], "demo");
    let code = json(&format!("{url}/api/v1/search/code?q=winner"));
    assert_eq!(code["hits"][0]["path"], "src/tips.rs");
    assert_eq!(json(&format!("{url}/api/v1/search/code?q=winner&owner=bob"))["total"], 0);

    // a second push
    std::fs::write(w.join("src/tips.rs"), "pub fn winner_of_records() { /* two */ }\n").unwrap();
    sh(&w, "git", &["commit", "-q", "-am", "Second"]);
    sh(&w, "git", &["push", "-q", "origin", "main"]);
    let second = sh(&w, "git", &["rev-parse", "HEAD"]).trim().to_string();
    s.scan();
    let served_tip = || sh(t.path(), "git", &["ls-remote", &format!("{url}/ann/demo.git"), "refs/heads/main"]);
    assert!(served_tip().starts_with(&second));

    // the newest record taken away from the store: the box still serves it
    let tips = p("box/git/pub/demo/tips");
    let newest = std::fs::read_dir(&tips)
        .unwrap()
        .flatten()
        .find(|e| {
            TipRecord::decode(&std::fs::read(e.path()).unwrap()).unwrap().target.as_deref() == Some(second.as_str())
        })
        .unwrap()
        .path();
    let bytes = std::fs::read(&newest).unwrap();
    std::fs::rename(&newest, p("withheld")).unwrap();
    s.scan();
    assert!(served_tip().starts_with(&second), "rolled back to an older tip");

    // a record no device of the owner signed, higher than any: not served
    let mut forged = TipRecord::decode(&bytes).unwrap();
    forged.seq += 10;
    forged.target = Some(first.clone());
    let forged = forged.sign(&ed25519_dalek::SigningKey::from_bytes(&[42; 32]));
    let fb = forged.encode();
    std::fs::write(tips.join(hex(&id_of(&fb))), &fb).unwrap();
    s.scan();
    assert!(served_tip().starts_with(&second), "served an unsigned tip");

    // a force-push back to the first commit: the second is served by id
    // no more, through the API or git
    std::fs::rename(p("withheld"), &newest).unwrap();
    sh(&w, "git", &["push", "-q", "--force", "origin", &format!("{first}:refs/heads/main")]);
    s.scan();
    assert!(served_tip().starts_with(&first));
    assert_eq!(get(&format!("{url}/api/v1/repos/ann/demo/commit/{second}")).0, 404);
    assert_eq!(get(&format!("{url}/api/v1/repos/ann/demo/tree?ref={second}")).0, 404);
    assert_eq!(get(&format!("{url}/api/v1/repos/ann/demo/commit/{first}")).0, 200);
    sh(t.path(), "git", &["init", "-q", "--bare", "probe.git"]);
    let (ok, _) = run(&p("probe.git"), &p("home"), &storage, "git", &["fetch", &format!("{url}/ann/demo.git"), &second]);
    assert!(!ok, "fetched a commit no tip reaches");

    // going private: the box stops and its own copy goes, and search forgets it
    commonty_git_testing::command(&storage, "ann", &["private", "demo"]).unwrap();
    s.scan();
    assert!(shared.entry("ann", "demo").is_none());
    assert_eq!(get(&format!("{url}/api/v1/repos/ann/demo")).0, 404);
    assert!(!p("state/repos").join(hex(&owner)).join("demo.git").exists());
    assert_eq!(json(&format!("{url}/api/v1/search/repos?q=signed"))["total"], 0);
}
