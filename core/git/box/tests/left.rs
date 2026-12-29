// What a box serves of a repository, and what other people's apps count of it,
// when the device that made it leaves its account (docs/design/storage.md,
// What a device that left had signed).
use commonty_git::record::hex;
use commonty_git::{left_out, left_public, repo, storage::Storage, talk};
use commonty_git_box::names::File as NameFile;
use commonty_git_box::scan::{Scanner, Shared};
use commonty_git_core::collab::{Body, Field, Kind, Set};
use commonty_storage::boxes::DirStore;
use commonty_storage::client::{finish_join, request_join, Client};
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

// an account with a laptop and a phone, its space on the box
fn two(at: &Path, space: &dyn Fn(&[u8; 32]) -> PathBuf) -> (Client, Client) {
    let (mut laptop, _) = Client::init(&at.join("laptop"), "laptop").unwrap();
    let space = &space(&laptop.owner());
    std::fs::create_dir_all(space).unwrap();
    laptop.add_box(space, "r", "h", "box").unwrap();
    laptop.sync().unwrap();
    let rec = laptop.cat.boxes[0].clone();
    let store = || Arc::new(DirStore::open(space).unwrap());
    let code = request_join(&at.join("phone"), "phone", store(), &rec).unwrap();
    laptop.approve(&code).unwrap();
    let (mut phone, _) = finish_join(&at.join("phone"), store()).unwrap();
    phone.add_box(space, "r", "h", "box").unwrap();
    phone.sync().unwrap();
    laptop.sync().unwrap();
    (laptop, phone)
}

// what the app does behind a sync, once the phone is taken off
fn leaves(laptop: &mut Client) {
    laptop.revoke("phone").unwrap();
    laptop.sync().unwrap();
}
fn written_down(laptop: &mut Client) {
    let waiting = laptop.left_waiting("git").unwrap();
    let judged = left_out::judge(&*laptop, &waiting, &|_| false);
    assert!(judged.iter().all(|j| j.ask.is_empty()));
    left_out::write_down(laptop, &judged).unwrap();
}

#[test]
fn a_public_repository_and_its_comments_stay_when_their_devices_leave() {
    let t = tempfile::TempDir::new().unwrap();
    let p = |s: &str| -> PathBuf { t.path().join(s) };
    std::fs::create_dir_all(p("home")).unwrap();
    let (mut ann, phone) = two(&p("ann"), &|_| p("box"));
    let a = ann.owner();
    drop(phone);
    let storage = p("ann/phone");
    let sh = |cwd: &Path, args: &[&str]| {
        let (ok, out) = run(cwd, &p("home"), &storage, "git", args);
        assert!(ok, "{args:?}: {out}");
    };
    sh(t.path(), &["init", "-q", "-b", "main", "w"]);
    std::fs::write(p("w/README.md"), "# Demo\n").unwrap();
    sh(&p("w"), &["add", "-A"]);
    sh(&p("w"), &["commit", "-q", "-m", "First"]);
    sh(&p("w"), &["push", "-q", "commonty://ann/demo", "main"]);
    commonty_git_testing::command(&storage, "ann", &["public", "demo"]).unwrap();
    let mut phone = Client::open(&storage).unwrap();
    let fresh = repo::Fresh::sync(&mut phone, 0);
    let rid = talk::ensure_rid(&mut phone, "demo", &fresh).unwrap();
    let names_key = ed25519_dalek::SigningKey::from_bytes(&[50; 32]);
    let counter = Counter(names_key, std::cell::Cell::new(0));
    let issue = talk::numbered(&counter, &rid, &a, Kind::Issue, "Which beans", "", None).unwrap();
    let key = phone.device_key();
    let b = talk::seal(&rid, &a, true, key.as_ref(), 10, None, &[Body::Open(issue)]).unwrap();
    talk::store(&mut phone, "demo", &talk::Place::Own { public: true }, &b).unwrap();
    phone.sync().unwrap();

    // bob's phone comments and gives a star
    let (mut bob, mut bobs) = two(&p("bob"), &|k| p("box/o").join(hex(k)));
    let (me, bk) = (bob.owner(), bobs.device_key());
    let star = Body::Set(Set { thread: 0, field: Field::Star, key: vec![], seq: 1, value: vec![1] });
    for r in [Body::Comment { thread: 1, text: b"Runner beans".to_vec() }, star] {
        let b = talk::seal(&rid, &me, false, bk.as_ref(), 11, None, &[r]).unwrap();
        talk::store(&mut bobs, "demo", &talk::Place::Theirs { owner: a }, &b).unwrap();
    }

    let names = p("names");
    std::fs::write(&names, format!("ann {}\nbob {}\n", hex(&a), hex(&me))).unwrap();
    let shared = Arc::new(Shared::new(&p("state"), "https://git.example.org"));
    let mut s = Scanner::new(&p("box"), shared.clone(), Box::new(NameFile::new(names.clone()))).unwrap();
    s.scan();
    let site = serve(shared.clone());
    let url = format!("{site}/api/v1/repos/ann/demo");
    // what another person's app counts of it, every batch checked again
    let read = || {
        let l = talk::fetch_with_owner(&site, "ann", "demo", &a).unwrap();
        let good = l.iter().filter(|(b, s)| talk::open(b, &rid, &a, &|_| s.clone()).is_ok()).count();
        let tips = json(&format!("{url}/tips"));
        let stars = json(&format!("{url}/stars"));
        (good, tips["tips"].as_array().unwrap().len(), stars["batches"].as_array().unwrap().len())
    };
    assert_eq!(read(), (2, 1, 1));
    assert_eq!(json(&format!("{url}/talk"))["left"], serde_json::json!([]), "nobody left");

    // both phones leave. Until the lines are in the clear a box counts
    // nothing of theirs; then everything is as it was
    leaves(&mut ann);
    leaves(&mut bob);
    s.scan();
    assert_eq!(get(&url).0, 404);
    written_down(&mut ann);
    written_down(&mut bob);
    assert!(left_public::publish(&ann).unwrap() > 0 && left_public::publish(&bob).unwrap() > 0);
    assert_eq!((left_public::publish(&ann).unwrap(), left_public::publish(&bob).unwrap()), (0, 0), "nothing is said twice");
    s.scan();
    assert_eq!(read(), (2, 1, 1));
    // a box that starts anew too
    let other = Arc::new(Shared::new(&p("state2"), "https://git.example.org"));
    Scanner::new(&p("box"), other.clone(), Box::new(NameFile::new(names))).unwrap().scan();
    assert_eq!(get(&format!("{}/api/v1/repos/ann/demo", serve(other))).0, 200);

    // what the phone's key signs from now on counts nowhere, a line neither
    let late = talk::seal(&rid, &a, true, key.as_ref(), 9, None, &[Body::Comment { thread: 1, text: b"late".to_vec() }]).unwrap();
    let id = commonty_git::record::id_of(&late);
    let line = commonty_storage::left::Line::sign(a, key.public(), 1, &[id].into(), key.as_ref()).unwrap().encode();
    let base = p("box/git/pub/demo");
    std::fs::write(base.join("talk").join(hex(&id)), &late).unwrap();
    std::fs::write(base.join("left").join(hex(&commonty_git::record::id_of(&line))), &line).unwrap();
    s.scan();
    assert_eq!(read(), (2, 1, 1));

    // gone private, no line stays in the clear
    let signers = Storage::signers(&ann);
    assert_eq!(left_public::lines(&DirStore::open(&p("box")).unwrap(), "git/pub/demo/", &signers).len(), 1);
    let fresh = repo::Fresh::sync(&mut ann, 0);
    repo::move_to(&mut ann, "demo", false, &fresh).unwrap();
    assert_eq!(left_public::publish(&ann).unwrap(), 0);
    assert_eq!(left_public::names(&DirStore::open(&p("box")).unwrap(), "git/pub/demo/"), Vec::<String>::new());
}

fn get(url: &str) -> (u16, String) {
    match ureq::get(url).call() {
        Ok(mut r) => (r.status().as_u16(), r.body_mut().read_to_string().unwrap()),
        Err(ureq::Error::StatusCode(c)) => (c, String::new()),
        Err(e) => panic!("{url}: {e}"),
    }
}

