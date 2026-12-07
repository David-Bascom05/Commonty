// Issues and comments a box takes in and serves (talk.rs).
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


struct Counter(ed25519_dalek::SigningKey, std::cell::Cell<u64>);

impl commonty_git::talk::Counter for Counter {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        use ed25519_dalek::Signer;
        self.1.set(self.1.get() + 1);
        Ok((self.1.get(), self.0.sign(&commonty_git_core::collab::number_message(rid, self.1.get(), subject)).to_bytes()))
    }
}

fn bytes(url: &str) -> Vec<u8> {
    let mut r = ureq::get(url).call().unwrap();
    r.body_mut().read_to_vec().unwrap()
}

// Issues and comments on a public repository: the owner's from their space,
// another member's from theirs; a box takes them only as signed by their
// writer's device and as the repository's rules allow, and serves them for
// readers to check again
#[test]
fn a_box_takes_issues_and_comments_as_the_rules_allow() {
    use commonty_git::talk::{self, Place};
    use commonty_git_core::collab::{Body, Field, Kind, Set};
    let t = tempfile::TempDir::new().unwrap();
    let p = |s: &str| -> PathBuf { t.path().join(s) };
    std::fs::create_dir_all(p("home")).unwrap();
    let storage = p("laptop");
    let (mut c, _) = Client::init(&storage, "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();
    let ann = c.owner();
    drop(c);
    let sh = |cwd: &Path, prog: &str, args: &[&str]| {
        let (ok, out) = run(cwd, &p("home"), &storage, prog, args);
        assert!(ok, "{prog} {args:?}: {out}");
        out
    };
    sh(t.path(), "git", &["init", "-q", "-b", "main", "w"]);
    let w = p("w");
    std::fs::write(w.join("README.md"), "# Demo\n").unwrap();
    sh(&w, "git", &["add", "-A"]);
    sh(&w, "git", &["commit", "-q", "-m", "First"]);
    sh(&w, "git", &["remote", "add", "origin", "commonty://ann/demo"]);
    sh(&w, "git", &["push", "-q", "origin", "main"]);
    commonty_git_testing::command(&storage, "ann", &["public", "demo"]).unwrap();

    let names_key = ed25519_dalek::SigningKey::from_bytes(&[50; 32]);
    let counter = Counter(names_key.clone(), std::cell::Cell::new(0));
    let mut c = Client::open(&storage).unwrap();
    let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
    let rid = talk::ensure_rid(&mut c, "demo", &fresh).unwrap();
    assert_eq!(talk::ensure_rid(&mut c, "demo", &fresh).unwrap(), rid, "made once");
    let issue = talk::numbered(&counter, &rid, &ann, Kind::Issue, "Crash on start", "It crashes.", None).unwrap();
    let dk = c.device_key();
    let b = talk::seal(&rid, &ann, true, dk.as_ref(), 10, None, &[Body::Open(issue)]).unwrap();
    talk::store(&mut c, "demo", &Place::Own { public: true }, &b).unwrap();

    // bob, another member, on the same box
    // a directory box is one owner's; another's space on it is o/<their key>/
    let (mut bc, _) = Client::init(&p("bob"), "phone").unwrap();
    let bob_space = p("box").join("o").join(hex(&bc.owner()));
    std::fs::create_dir_all(&bob_space).unwrap();
    bc.add_box(&bob_space, "r", "h", "box").unwrap();
    bc.sync().unwrap();
    let bob = bc.owner();
    let bk = bc.device_key();
    let comment = |text: &str| Body::Comment { thread: 1, text: text.as_bytes().to_vec() };
    let b1 = talk::seal(&rid, &bob, false, bk.as_ref(), 11, None, &[comment("Me too")]).unwrap();
    talk::store(&mut bc, "demo", &Place::Theirs { owner: ann }, &b1).unwrap();
    // a batch in bob's space claiming to be ann's is not taken
    let forged = talk::seal(&rid, &ann, false, bk.as_ref(), 11, None, &[comment("I am ann")]).unwrap();
    talk::store(&mut bc, "demo", &Place::Theirs { owner: ann }, &forged).unwrap();

    let names = p("names");
    std::fs::write(&names, format!("ann {}\nbob {}\n", hex(&ann), hex(&bob))).unwrap();
    let shared = Arc::new(Shared::new(&p("state"), "https://git.example.org"));
    let mut s = Scanner::new(&p("box"), shared.clone(), Box::new(NameFile::new(names.clone()))).unwrap();
    s.scan();
    let url = serve(shared.clone());
    let list = json(&format!("{url}/api/v1/repos/ann/demo/talk"));
    assert_eq!(list["rid"], hex(&rid));
    let ids: Vec<String> = serde_json::from_value(list["batches"].clone()).unwrap();
    assert_eq!(ids.len(), 2, "{list}");
    assert!(ids.contains(&hex(&id_of(&b))) && ids.contains(&hex(&id_of(&b1))));

    // a reader checks everything again, from the box's answers alone
    let account = |k: &[u8; 32]| -> commonty_storage::keys::Signers {
        let raw = bytes(&format!("{url}/api/v1/repos/ann/demo/account/{}", hex(k)));
        commonty_storage::account::Account::decode(&raw).unwrap().signers()
    };
    let mut recs = Vec::new();
    for id in &ids {
        let raw = bytes(&format!("{url}/api/v1/repos/ann/demo/talk/{id}"));
        let o = talk::open(&raw, &rid, &ann, &account).unwrap();
        recs.extend(talk::recs(&o, &rid, &raw, Some(&names_key.verifying_key().to_bytes()), None));
    }
    let acc = commonty_git_core::collab::Access { public: true, rungs: vec![(ann, commonty_git_core::collab::Rung::Owner)], ..Default::default() };
    let f = commonty_git_core::collab::fold(&acc, &recs);
    assert_eq!(f.threads.len(), 1);
    assert_eq!(f.threads[0].comments.len(), 1);
    assert_eq!(f.threads[0].comments[0].author, bob);

    // ann blocks bob: his next comment is not taken, the first stays
    let block = Body::Set(Set { thread: 0, field: Field::Block, key: bob.to_vec(), seq: 1, value: vec![1] });
    let b2 = talk::seal(&rid, &ann, true, dk.as_ref(), 12, None, &[block]).unwrap();
    talk::store(&mut c, "demo", &Place::Own { public: true }, &b2).unwrap();
    let b3 = talk::seal(&rid, &bob, false, bk.as_ref(), 13, None, &[comment("still here")]).unwrap();
    talk::store(&mut bc, "demo", &Place::Theirs { owner: ann }, &b3).unwrap();
    s.scan();
    let ids: Vec<String> = serde_json::from_value(json(&format!("{url}/api/v1/repos/ann/demo/talk"))["batches"].clone()).unwrap();
    assert_eq!(ids.len(), 3);
    assert!(!ids.contains(&hex(&id_of(&b3))));
    assert!(ids.contains(&hex(&id_of(&b1))));
    assert_eq!(get(&format!("{url}/api/v1/repos/ann/demo/talk/{}", hex(&id_of(&b3)))).0, 404);

    // another member, and their space on the box
    let member = |name: &str| {
        let (mut mc, _) = Client::init(&p(name), "laptop").unwrap();
        let space = p("box").join("o").join(hex(&mc.owner()));
        std::fs::create_dir_all(&space).unwrap();
        mc.add_box(&space, "r", "h", "box").unwrap();
        mc.sync().unwrap();
        (mc, space)
    };
    let (mut cc, carl_space) = member("carl");
    let (mut dc, _) = member("dave");
    let (carl, dave) = (cc.owner(), dc.owner());
    std::fs::write(&names, format!("ann {}\nbob {}\ncarl {}\ndave {}\n", hex(&ann), hex(&bob), hex(&carl), hex(&dave))).unwrap();
    // carl copies dave's batch into his own space first: his copy is
    // refused as not his, and dave's own is taken all the same
    let dk2 = dc.device_key();
    let b4 = talk::seal(&rid, &dave, false, dk2.as_ref(), 14, None, &[comment("from dave")]).unwrap();
    let theirs = format!("git/talk/{}/demo/talk/{}", hex(&ann), hex(&id_of(&b4)));
    std::fs::create_dir_all(carl_space.join(&theirs).parent().unwrap()).unwrap();
    std::fs::write(carl_space.join(&theirs), &b4).unwrap();
    s.scan();
    talk::store(&mut dc, "demo", &Place::Theirs { owner: ann }, &b4).unwrap();
    s.scan();
    let ids: Vec<String> = serde_json::from_value(json(&format!("{url}/api/v1/repos/ann/demo/talk"))["batches"].clone()).unwrap();
    assert!(ids.contains(&hex(&id_of(&b4))), "dave's own copy was blocked by carl's");
    let _ = &mut cc;

    // a flood from carl: 120 batches named by their hash that are not batches.
    // Each pass looks at 50 at most; each is looked at once, and a real one
    // behind them is taken once its turn comes
    let dir = carl_space.join(format!("git/talk/{}/demo/talk", hex(&ann)));
    for i in 0..120u32 {
        let junk = format!("junk {i}").into_bytes();
        std::fs::write(dir.join(hex(&id_of(&junk))), &junk).unwrap();
    }
    let ck = cc.device_key();
    let real = talk::seal(&rid, &carl, false, ck.as_ref(), 15, None, &[comment("from carl")]).unwrap();
    talk::store(&mut cc, "demo", &Place::Theirs { owner: ann }, &real).unwrap();
    let marks = || walk(&p("state/kept")).iter().filter(|f| f.contains("talk-bad") && f.contains(&hex(&carl))).count();
    s.scan();
    assert!(marks() <= 51, "{} looked at in one pass", marks());
    for _ in 0..3 {
        s.scan();
    }
    assert_eq!(marks(), 121, "the junk, and carl's copy of dave's batch");
    let ids: Vec<String> = serde_json::from_value(json(&format!("{url}/api/v1/repos/ann/demo/talk"))["batches"].clone()).unwrap();
    assert!(ids.contains(&hex(&id_of(&real))));

    // a bigger flood: notes stop at MOST_MARKS, and go when the junk does
    for i in 0..1500u32 {
        let junk = format!("more junk {i}").into_bytes();
        std::fs::write(dir.join(hex(&id_of(&junk))), &junk).unwrap();
    }
    for _ in 0..40 {
        s.scan();
    }
    assert_eq!(marks(), commonty_git_box::talk::MOST_MARKS);
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let b = std::fs::read(e.path()).unwrap();
        if b.starts_with(b"junk") || b.starts_with(b"more junk") {
            std::fs::remove_file(e.path()).unwrap();
        }
    }
    s.scan();
    assert_eq!(marks(), 1, "only carl's copy of dave's batch is still there");

    // ann deletes bob's first comment: the box stops serving its batch
    use commonty_git_core::collab::{key_of, Ref};
    let at = Ref { batch: id_of(&b1)[..16].try_into().unwrap(), index: 0 };
    let del = Body::Set(Set { thread: 1, field: Field::Hidden, key: key_of(&at), seq: 1, value: vec![2] });
    let b5 = talk::seal(&rid, &ann, true, dk.as_ref(), 16, None, &[del]).unwrap();
    talk::store(&mut c, "demo", &Place::Own { public: true }, &b5).unwrap();
    s.scan();
    let ids: Vec<String> = serde_json::from_value(json(&format!("{url}/api/v1/repos/ann/demo/talk"))["batches"].clone()).unwrap();
    assert!(!ids.contains(&hex(&id_of(&b1))));
    s.scan();
    let ids: Vec<String> = serde_json::from_value(json(&format!("{url}/api/v1/repos/ann/demo/talk"))["batches"].clone()).unwrap();
    assert!(!ids.contains(&hex(&id_of(&b1))), "taken again from bob's space");
}

fn walk(d: &Path) -> Vec<String> {
    let mut out = vec![];
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p.display().to_string());
        }
    }
    out
}

