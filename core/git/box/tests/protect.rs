// Branch protection, enforced twice: the pushing device refuses what the
// rules refuse, and the box serves only tips that pass the rules they name.
use commonty_git::record::{hex, id_of};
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
fn protected_branches_hold_on_the_device_and_on_the_box() {
    use commonty_git::record::TipRecord;
    use commonty_git::talk::{self, Place};
    use commonty_git_core::collab::{Body, Field, Rung, Set};
    use commonty_git_core::protect::{Bypass, Enforcement, Rule, Ruleset, Target, Who, R_NON_FAST_FORWARD};
    let t = tempfile::TempDir::new().unwrap();
    let p = |s: &str| -> PathBuf { t.path().join(s) };
    std::fs::create_dir_all(p("home")).unwrap();
    let storage = p("laptop");
    let (mut c, _) = Client::init(&storage, "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();
    let ann = c.owner();
    drop(c);
    let sh = |cwd: &Path, prog: &str, args: &[&str]| run(cwd, &p("home"), &storage, prog, args);
    let ok = |cwd: &Path, prog: &str, args: &[&str]| {
        let (ok, out) = sh(cwd, prog, args);
        assert!(ok, "{prog} {args:?}: {out}");
        out
    };
    ok(t.path(), "git", &["init", "-q", "-b", "main", "w"]);
    let w = p("w");
    let commit = |n: &str| {
        std::fs::write(w.join("f.txt"), n).unwrap();
        ok(&w, "git", &["add", "-A"]);
        ok(&w, "git", &["commit", "-q", "-m", n]);
        ok(&w, "git", &["rev-parse", "HEAD"]).trim().to_string()
    };
    let first = commit("one");
    ok(&w, "git", &["remote", "add", "origin", "commonty://ann/demo"]);
    ok(&w, "git", &["push", "-q", "origin", "main"]);
    commonty_git_testing::command(&storage, "ann", &["public", "demo"]).unwrap();
    let second = commit("two");
    ok(&w, "git", &["push", "-q", "origin", "main"]);

    // ann protects main: no force-push, no deletion
    let ruleset = |bypass: Vec<Bypass>| Body::Set(Set {
        thread: 0,
        field: Field::Ruleset,
        key: b"main".to_vec(),
        seq: if bypass.is_empty() { 1 } else { 2 },
        value: Ruleset { target: Target::Branch, enforcement: Enforcement::Active, include: vec![b"~DEFAULT_BRANCH".to_vec()], exclude: vec![], rules: vec![Rule::NonFastForward, Rule::Deletion], bypass }.encode(),
    });
    let write = |body: Body| {
        let mut c = Client::open(&storage).unwrap();
        let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
        let rid = talk::ensure_rid(&mut c, "demo", &fresh).unwrap();
        let dk = c.device_key();
        let b = talk::seal(&rid, &ann, true, dk.as_ref(), 10, None, &[body]).unwrap();
        talk::store(&mut c, "demo", &Place::Own { public: true }, &b).unwrap();
    };
    write(ruleset(vec![]));

    // the device refuses a force-push and a deletion, as git shows them
    let (pushed, out) = sh(&w, "git", &["push", "--force", "origin", &format!("{first}:refs/heads/main")]);
    assert!(!pushed && out.contains("protected branch hook declined"), "{out}");
    let (pushed, out) = sh(&w, "git", &["push", "origin", ":refs/heads/main"]);
    assert!(!pushed && out.contains("protected branch"), "{out}");
    // an ordinary push goes, naming the rules it was judged by
    let third = commit("three");
    ok(&w, "git", &["push", "-q", "origin", "main"]);

    let names = p("names");
    std::fs::write(&names, format!("ann {}\n", hex(&ann))).unwrap();
    let shared = Arc::new(Shared::new(&p("state"), "https://git.example.org"));
    let mut s = Scanner::new(&p("box"), shared.clone(), Box::new(NameFile::new(names.clone()))).unwrap();
    s.scan();
    let url = serve(shared.clone());
    let served = || {
        let (_, out) = sh(t.path(), "git", &["ls-remote", &format!("{url}/ann/demo.git"), "refs/heads/main"]);
        out
    };
    assert!(served().starts_with(&third), "{}", served());

    // a modified client: a force-push back, signed by ann's own device, past
    // the rules, with them named or not: the box serves it not
    let tips = p("box/git/pub/demo/tips");
    let (tid, tip) = std::fs::read_dir(&tips)
        .unwrap()
        .flatten()
        .map(|e| std::fs::read(e.path()).unwrap())
        .map(|b| (id_of(&b), TipRecord::decode(&b).unwrap()))
        .find(|(_, r)| r.target.as_deref() == Some(third.as_str()))
        .unwrap();
    assert!(!tip.protection.rules.is_empty(), "the push named its rules");
    let dk = Client::open(&storage).unwrap().device_key();
    for named in [true, false] {
        let mut f = tip.clone();
        f.seq += 1;
        f.prev = Some(tid);
        f.target = Some(first.clone());
        f.force = true;
        if !named {
            f.protection = Default::default();
        }
        let fb = f.sign(dk.as_ref()).encode();
        std::fs::write(tips.join(hex(&id_of(&fb))), &fb).unwrap();
        s.scan();
        assert!(served().starts_with(&third), "served a forced tip past the rules (named {named}): {}", served());
        // ann's own device, reading what the boxes hold, does not take it either
        // when it names the rules it breaks (one naming none is the boxes' to refuse)
        if named {
            let listed = ok(&w, "git", &["ls-remote", "origin", "refs/heads/main"]);
            assert!(listed.starts_with(&third), "{listed}");
        }
    }
    let _ = second;

    // ann lets owners and admins bypass it: her force-push goes, and says so
    write(ruleset(vec![Bypass { who: Who::Rung(Rung::Manage), rule: None, pulls_only: false }]));
    let fourth = commit("four");
    ok(&w, "git", &["push", "-q", "origin", "main"]);
    ok(&w, "git", &["push", "-q", "--force", "origin", &format!("{third}:refs/heads/main")]);
    s.scan();
    assert!(served().starts_with(&third), "{}", served());
    let forced = std::fs::read_dir(&tips)
        .unwrap()
        .flatten()
        .map(|e| TipRecord::decode(&std::fs::read(e.path()).unwrap()).unwrap())
        .find(|r| r.force && r.target.as_deref() == Some(third.as_str()) && r.signer != [0; 32] && !r.protection.bypassed.is_empty())
        .expect("the bypassing push says so");
    assert_eq!(forced.protection.bypassed, vec![("main".to_string(), R_NON_FAST_FORWARD)]);
    let _ = fourth;
}
