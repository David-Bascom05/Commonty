// CI releases and caches in storage (docs/design/ci.md): see the tests below.
use commonty_git::record::hex;
use commonty_git_box::names::File as NameFile;
use commonty_git_box::scan::{Scanner, Shared};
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

// bytes no compressor shrinks
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed | 1;
    (0..len)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s as u8
        })
        .collect()
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

// whether any file under the boxes holds `needle`
fn boxes_hold(w: &World, needle: &[u8]) -> bool {
    let mut all = Vec::new();
    for b in ["box1", "box2"] {
        files(&w.p(b), &mut all);
    }
    all.iter().any(|f| {
        let bytes = std::fs::read(f).unwrap_or_default();
        bytes.windows(needle.len()).any(|x| x == needle)
    })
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

// the box's address first, which its answers name, then the box
fn listen() -> (std::net::TcpListener, String) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    l.set_nonblocking(true).unwrap();
    (l, format!("http://{addr}"))
}

fn serve(l: std::net::TcpListener, shared: Arc<Shared>) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let l = tokio::net::TcpListener::from_std(l).unwrap();
            axum::serve(l, commonty_git_box::http::router(shared)).await.unwrap();
        });
    });
}



fn get(url: &str) -> (u16, Vec<u8>) {
    let r = ureq::get(url).config().http_status_as_error(false).build().call().unwrap();
    let code = r.status().as_u16();
    (code, r.into_body().read_to_vec().unwrap())
}

fn releases_at(site: &str) -> serde_json::Value {
    let (code, b) = get(&format!("{site}/api/v1/repos/ann/tool/releases"));
    assert_eq!(code, 200);
    serde_json::from_slice(&b).unwrap()
}

fn fresh(c: &mut Client) -> commonty_git::repo::Fresh {
    commonty_git::repo::Fresh::sync(c, 0)
}

// A release on a pushed tag, its file on every box for a public repository
// and served there; deleted, the file leaves the boxes and the tag stays;
// private, encrypted and following the repository. Caches by GitHub's
// rules, kept immutable, deleted by hand or by the owner's expiry.
#[test]
fn releases_and_caches_in_storage() {
    use commonty_git::{caches, releases};
    let w = World::new();
    let owner = devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "# Tool\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    w.ok("laptop", &a, &["git", "tag", "v1.0"]);
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/tool", "main", "v1.0"]);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "tool"]).unwrap();
    let commit = w.ok("laptop", &a, &["git", "rev-parse", "v1.0"]).lines().next().unwrap().to_string();

    let bin = w.p("tool.tar.gz");
    let payload = noise(80_000, 5);
    std::fs::write(&bin, &payload).unwrap();
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let asset = releases::upload(&mut c, "tool", "tool.tar.gz", &bin).unwrap();
    let new = |tag: &str, assets: Vec<releases::Asset>| releases::New {
        tag: tag.into(),
        name: "One".into(),
        notes: "First".into(),
        draft: false,
        prerelease: false,
        assets,
        now: 100,
    };
    // no tag, no release; an object never stored, no release
    let f = fresh(&mut c);
    assert!(releases::publish(&mut c, "tool", new("v2.0", vec![]), &f).is_err());
    let made_up = releases::Asset { name: "x".into(), oid: "e".repeat(64), size: 1 };
    let f = fresh(&mut c);
    assert!(releases::publish(&mut c, "tool", new("v1.0", vec![made_up]), &f).is_err());
    let f = fresh(&mut c);
    let r = releases::publish(&mut c, "tool", new("v1.0", vec![asset.clone()]), &f).unwrap();
    assert_eq!(r.commit, commit);
    assert!(boxes_hold(&w, &payload[1000..1064]));
    let back = w.p("back.bin");
    releases::asset(&mut c, "tool", "v1.0", "tool.tar.gz", &back).unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), payload);
    drop(c);

    // a box serves the release and its file to anyone
    let names = w.p("names");
    std::fs::write(&names, format!("ann {}\n", hex(&owner))).unwrap();
    let (l, site) = listen();
    let shared = Arc::new(Shared::new(&w.p("state"), &site));
    let mut s = Scanner::new(&w.p("box1"), shared.clone(), Box::new(NameFile::new(names.clone()))).unwrap();
    s.scan();
    serve(l, shared.clone());
    let v = releases_at(&site);
    assert_eq!(v["releases"][0]["tag"], "v1.0", "{v}");
    let url = v["releases"][0]["assets"][0]["url"].as_str().unwrap().to_string();
    assert_eq!(get(&url).1, payload);
    // and at addresses that stay: by its tag, and as the newest's
    for at in ["download/v1.0", "latest/download"] {
        let r = ureq::get(&format!("{site}/ann/tool/releases/{at}/tool.tar.gz")).call().unwrap();
        assert_eq!(r.headers()["content-disposition"], "attachment; filename*=UTF-8''tool.tar.gz");
        assert_eq!(r.into_body().read_to_vec().unwrap(), payload);
    }
    for none in ["download/v1.0/other", "download/v9/tool.tar.gz", "download/tool.tar.gz", "latest/download/other"] {
        assert_eq!(get(&format!("{site}/ann/tool/releases/{none}")).0, 404, "{none}");
    }
    // the app saves it by its hash; one that is not there writes nothing
    let app = commonty_git::app::Local::new(&w.p("app"), "bo").with_site(&site);
    let mut got = Vec::new();
    app.public_file("ann", "tool", &asset.oid, &mut got).unwrap();
    assert_eq!(got, payload);
    let mut none = Vec::new();
    assert_eq!(app.public_file("ann", "tool", &"0".repeat(64), &mut none).unwrap_err(), "This file is not there any more");
    assert!(none.is_empty());

    // caches: GitHub's lookup, saved once, a pull request's in its own scope
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let archive = w.p("cache.tar");
    std::fs::write(&archive, noise(20_000, 9)).unwrap();
    let f = fresh(&mut c);
    caches::save(&mut c, "tool", "refs/heads/main", "deps-1", "v", &archive, 10, &f).unwrap();
    let f = fresh(&mut c);
    assert!(caches::save(&mut c, "tool", "refs/heads/main", "deps-1", "v", &archive, 11, &f).is_err());
    let f = fresh(&mut c);
    caches::save(&mut c, "tool", "refs/pull/3/head", "deps-2", "v", &archive, 12, &f).unwrap();
    let f = fresh(&mut c);
    assert!(caches::save(&mut c, "tool", "refs/pull/x/head", "deps-3", "v", &archive, 12, &f).is_err());
    let main_scopes = vec!["refs/heads/main".to_string()];
    let got = caches::lookup(&mut c, "tool", &main_scopes, "deps-9", &["deps-".into()], "v").unwrap().unwrap();
    assert_eq!(got.key, "deps-1");
    let pr_scopes = vec!["refs/pull/3/head".to_string(), "refs/heads/main".to_string()];
    assert_eq!(caches::lookup(&mut c, "tool", &pr_scopes, "deps-9", &["deps-".into()], "v").unwrap().unwrap().key, "deps-2");
    let f = fresh(&mut c);
    assert_eq!(caches::expire(&mut c, "tool", Some(1), 86_400 + 11, &f).unwrap(), 1);
    assert_eq!(caches::list(&mut c, "tool").unwrap().len(), 1);
    let f = fresh(&mut c);
    assert_eq!(caches::expire(&mut c, "tool", None, u64::MAX, &f).unwrap(), 0);

    // deleted: the file leaves the boxes; the tag stays
    let f = fresh(&mut c);
    releases::delete(&mut c, "tool", "v1.0", &f).unwrap();
    assert!(!boxes_hold(&w, &payload[1000..1064]));
    assert!(releases::list(&mut c, "tool").unwrap().is_empty());
    drop(c);
    s.scan();
    assert!(releases_at(&site)["releases"].as_array().unwrap().is_empty());
    let tags = w.ok("laptop", &a, &["git", "ls-remote", "--tags", "commonty://ann/tool"]);
    assert!(tags.contains("refs/tags/v1.0"), "{tags}");

    // a release again, then private: it goes with the repository, encrypted
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let asset = releases::upload(&mut c, "tool", "tool.tar.gz", &bin).unwrap();
    let f = fresh(&mut c);
    releases::publish(&mut c, "tool", new("v1.0", vec![asset]), &f).unwrap();
    drop(c);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["private", "tool"]).unwrap();
    assert!(!boxes_hold(&w, &payload[1000..1064]));
    let mut c = Client::open(&w.p("laptop")).unwrap();
    releases::asset(&mut c, "tool", "v1.0", "tool.tar.gz", &back).unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), payload);
    assert_eq!(caches::list(&mut c, "tool").unwrap().len(), 1);

    // renamed: they follow under the new name
    let f = fresh(&mut c);
    commonty_git::repo::rename(&mut c, "tool", "tools", &f).unwrap();
    releases::asset(&mut c, "tools", "v1.0", "tool.tar.gz", &back).unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), payload);
    assert_eq!(caches::list(&mut c, "tools").unwrap().len(), 1);
}

// Files added and taken out one at a time, a file of the same name taking the
// other's place, and the bytes nothing names any more gone from the boxes; a
// draft and its files are nobody's to read, and it counts as made on the day
// it is published. The newest address passes over drafts and pre-releases.
#[test]
fn a_releases_files_change_and_the_newest_is_found() {
    use commonty_git::releases;
    let w = World::new();
    let owner = devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "# Tool\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    for tag in ["v1", "v2", "beta/3"] {
        w.ok("laptop", &a, &["git", "tag", tag]);
    }
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/tool", "main", "v1", "v2", "beta/3"]);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "tool"]).unwrap();
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let file = |n: &str, seed: u64| {
        let p = w.p(n);
        let b = noise(9_000, seed);
        std::fs::write(&p, &b).unwrap();
        (p, b)
    };
    let new = |tag: &str, draft: bool, prerelease: bool, now: u64| releases::New { tag: tag.into(), name: tag.into(), notes: "n".into(), draft, prerelease, assets: vec![], now };
    let f = fresh(&mut c);
    releases::publish(&mut c, "tool", new("v1", false, false, 100), &f).unwrap();
    let ((one, one_b), (two, two_b), (shared, shared_b)) = (file("one", 1), file("two", 2), file("shared", 3));
    // the same bytes under two names, and a name that needs encoding
    let up = |c: &mut Client, n: &str, p: &Path| releases::upload(c, "tool", n, p).unwrap();
    let files = vec![up(&mut c, "tool.zip", &one), up(&mut c, "a b#ü.txt", &shared), up(&mut c, "again.txt", &shared)];
    releases::add(&mut c, "tool", "v1", files, 110, &f).unwrap();
    // two of one name in one go, and a release that is not there: refused
    let twice = vec![up(&mut c, "x", &one), up(&mut c, "x", &shared)];
    assert!(releases::add(&mut c, "tool", "v1", twice, 111, &f).is_err());
    let file = up(&mut c, "x", &one);
    assert!(releases::add(&mut c, "tool", "v2", vec![file], 111, &f).is_err());
    assert!(releases::remove(&mut c, "tool", "v1", "x", 111, &f).is_err());
    // another file of the same name: the first one's bytes go
    let file = up(&mut c, "tool.zip", &two);
    let r = releases::add(&mut c, "tool", "v1", vec![file], 120, &f).unwrap();
    assert_eq!((r.assets.len(), r.created, r.notes.as_str()), (3, 100, "n"));
    assert!(!boxes_hold(&w, &one_b[100..164]));
    assert!(boxes_hold(&w, &two_b[100..164]));
    // one of two names for the same bytes: they stay for the other
    let r = releases::remove(&mut c, "tool", "v1", "again.txt", 130, &f).unwrap();
    assert_eq!(r.assets.len(), 2);
    assert!(boxes_hold(&w, &shared_b[100..164]));

    let f = fresh(&mut c);
    releases::publish(&mut c, "tool", new("beta/3", false, true, 300), &f).unwrap();
    let file = up(&mut c, "tool.zip", &shared);
    releases::add(&mut c, "tool", "beta/3", vec![file], 300, &f).unwrap();
    releases::publish(&mut c, "tool", new("v2", true, false, 200), &f).unwrap();
    let file = up(&mut c, "tool.zip", &one);
    releases::add(&mut c, "tool", "v2", vec![file], 200, &f).unwrap();
    drop(c);
    let names = w.p("names");
    std::fs::write(&names, format!("ann {}\n", hex(&owner))).unwrap();
    let (l, site) = listen();
    let shared_box = Arc::new(Shared::new(&w.p("state"), &site));
    let mut s = Scanner::new(&w.p("box1"), shared_box.clone(), Box::new(NameFile::new(names))).unwrap();
    s.scan();
    serve(l, shared_box.clone());
    let at = |what: &str| get(&format!("{site}/ann/tool/releases/{what}"));
    assert_eq!(at("latest/download/tool.zip").1, two_b, "not the draft, nor the pre-release");
    assert_eq!(at("download/beta/3/tool.zip").1, shared_b);
    assert_eq!(at("download/v1/a%20b%23%C3%BC.txt").1, shared_b);
    assert_eq!(at("download/v2/tool.zip").0, 404, "a draft is the owner's alone");
    let oid = commonty_git::area::sha256_file(&one).unwrap().0;
    assert_eq!(get(&format!("{site}/ann/tool.git/info/lfs/objects/{oid}")).0, 404, "nor by its hash");
    let jump = ureq::get(&format!("{site}/ann/tool/releases/latest")).config().max_redirects(0).build().call().unwrap();
    assert_eq!((jump.status().as_u16(), jump.headers()["location"].to_str().unwrap()), (302, "/ann/tool/releases#v1"));

    // the draft published: made that day, and the newest
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let f = fresh(&mut c);
    let kept = releases::list(&mut c, "tool").unwrap().into_iter().find(|r| r.tag == "v2").unwrap().assets;
    let r = releases::publish(&mut c, "tool", releases::New { assets: kept, ..new("v2", false, false, 400) }, &f).unwrap();
    assert_eq!(r.created, 400);
    drop(c);
    s.scan();
    assert_eq!(at("latest/download/tool.zip").1, one_b);
}

// A public repository's draft: no box holds its notes or its files in the
// clear, whatever happens to the release or the repository, until it is
// published; and a power cut between the two places loses neither.
#[test]
fn a_draft_stays_in_the_owners_storage() {
    use commonty_git::{releases, repo, signed};
    let w = World::new();
    let owner = devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "# Tool\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    for tag in ["v1", "v2", "v3"] {
        w.ok("laptop", &a, &["git", "tag", tag]);
    }
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/tool", "main", "v1", "v2", "v3"]);
    let notes = "nobody else reads these words yet";
    let file = |n: &str, seed: u64| {
        let p = w.p(n);
        let b = noise(9_000, seed);
        std::fs::write(&p, &b).unwrap();
        (p, b)
    };
    let ((one, one_b), (two, two_b)) = (file("one", 21), file("two", 22));
    let new = |tag: &str, draft: bool, assets: Vec<releases::Asset>| releases::New { tag: tag.into(), name: tag.into(), notes: notes.into(), draft, prerelease: false, assets, now: 100 };
    let hidden = |b: &[u8]| !boxes_hold(&w, &b[100..164]);
    let unread = || !boxes_hold(&w, notes.as_bytes());
    let back = w.p("back");
    let reads = |c: &mut Client, repo: &str, tag: &str, b: &[u8]| {
        releases::asset(c, repo, tag, "tool.zip", &back).unwrap();
        assert_eq!(std::fs::read(&back).unwrap(), b);
    };
    let in_storage = |c: &Client, p: &Path| {
        let oid = commonty_git::area::sha256_file(p).unwrap().0;
        c.list().iter().any(|l| l.path.starts_with("git/") && !l.path.starts_with("git/pub/") && l.path.ends_with(&format!("lfs/{oid}")))
    };

    // while private: a release and a draft that name the same file; going
    // public takes the release's and leaves the draft's
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let f = fresh(&mut c);
    let up = releases::upload(&mut c, "tool", "tool.zip", &one).unwrap();
    releases::publish(&mut c, "tool", releases::New { notes: "out".into(), ..new("v1", false, vec![up.clone()]) }, &f).unwrap();
    releases::publish(&mut c, "tool", new("v2", true, vec![up]), &f).unwrap();
    drop(c);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "tool"]).unwrap();
    assert!(unread());
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let f = fresh(&mut c);
    assert_eq!(releases::list(&mut c, "tool").unwrap().len(), 2);
    reads(&mut c, "tool", "v1", &one_b);
    reads(&mut c, "tool", "v2", &one_b);

    // another file into the draft, in place of the first: on no box
    let up = releases::upload_to(&mut c, "tool", "v2", "tool.zip", &two).unwrap();
    releases::add(&mut c, "tool", "v2", vec![up], 110, &f).unwrap();
    assert!(hidden(&two_b) && unread() && in_storage(&c, &two));
    assert!(!in_storage(&c, &one), "the draft's own copy went; the release's stays in the clear");
    reads(&mut c, "tool", "v1", &one_b);
    reads(&mut c, "tool", "v2", &two_b);
    drop(c);
    // the owner's other device has it too
    let mut d = Client::open(&w.p("desktop")).unwrap();
    d.sync().unwrap();
    reads(&mut d, "tool", "v2", &two_b);
    drop(d);

    // under a new name
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let f = fresh(&mut c);
    repo::rename(&mut c, "tool", "kit", &f).unwrap();
    assert!(hidden(&two_b) && unread());
    reads(&mut c, "kit", "v2", &two_b);

    // published: in the clear, the draft's copy gone; then a draft again
    let f = fresh(&mut c);
    let kept = |c: &mut Client, tag: &str| releases::list(c, "kit").unwrap().into_iter().find(|r| r.tag == tag).unwrap().assets;
    let files = kept(&mut c, "v2");
    releases::publish(&mut c, "kit", releases::New { notes: "two".into(), ..new("v2", false, files.clone()) }, &f).unwrap();
    assert!(!hidden(&two_b) && !in_storage(&c, &two));
    reads(&mut c, "kit", "v2", &two_b);
    drop(c);
    let names = w.p("names");
    std::fs::write(&names, format!("ann {}\n", hex(&owner))).unwrap();
    let (l, site) = listen();
    let shared = Arc::new(Shared::new(&w.p("state"), &site));
    let mut s = Scanner::new(&w.p("box1"), shared.clone(), Box::new(NameFile::new(names))).unwrap();
    s.scan();
    serve(l, shared);
    let tags = |site: &str| {
        let v: serde_json::Value = serde_json::from_slice(&get(&format!("{site}/api/v1/repos/ann/kit/releases")).1).unwrap();
        let mut t: Vec<String> = v["releases"].as_array().unwrap().iter().map(|r| r["tag"].as_str().unwrap().to_string()).collect();
        t.sort();
        t
    };
    assert_eq!(tags(&site), ["v1", "v2"]);
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let f = fresh(&mut c);
    releases::publish(&mut c, "kit", new("v2", true, files), &f).unwrap();
    assert!(hidden(&two_b) && unread());
    reads(&mut c, "kit", "v2", &two_b);
    s.scan();
    assert_eq!(tags(&site), ["v1"]);

    // a draft an earlier version left in the clear: out of it at the next change
    let key = c.device_key();
    let up = releases::upload(&mut c, "kit", "tool.zip", &two).unwrap();
    let v2 = releases::list(&mut c, "kit").unwrap().into_iter().find(|r| r.tag == "v2").unwrap();
    let old = releases::Release { tag: "v3".into(), seq: 1, assets: vec![up], ..v2.clone() };
    signed::put(repo::area(&mut c, "kit", true).as_mut(), &old, key.as_ref()).unwrap();
    assert!(!hidden(&two_b) && !unread());
    reads(&mut c, "kit", "v3", &two_b);
    let files = kept(&mut c, "v3");
    releases::publish(&mut c, "kit", new("v3", true, files), &f).unwrap();
    assert!(hidden(&two_b) && unread());
    reads(&mut c, "kit", "v3", &two_b);
    releases::delete(&mut c, "kit", "v3", &f).unwrap();
    reads(&mut c, "kit", "v2", &two_b);

    // cut short once the public record is written, the draft's still there:
    // it is published, once, and deleting it brings no draft back
    releases::upload(&mut c, "kit", "tool.zip", &two).unwrap();
    let out = releases::Release { draft: false, notes: "two".into(), seq: v2.seq + 1, ..v2.clone() };
    signed::put(repo::area(&mut c, "kit", true).as_mut(), &out, key.as_ref()).unwrap();
    assert_eq!(releases::list(&mut c, "kit").unwrap().iter().filter(|r| r.tag == "v2").map(|r| r.draft).collect::<Vec<_>>(), [false]);
    // and the other way: a draft again, the public record not gone yet
    let draft = releases::Release { seq: v2.seq + 3, ..v2 };
    signed::put(repo::area(&mut c, "kit", false).as_mut(), &draft, key.as_ref()).unwrap();
    assert!(releases::list(&mut c, "kit").unwrap().iter().any(|r| r.tag == "v2" && r.draft));
    let f = fresh(&mut c);
    releases::delete(&mut c, "kit", "v2", &f).unwrap();
    assert!(hidden(&two_b) && unread() && !in_storage(&c, &two));
    assert_eq!(releases::list(&mut c, "kit").unwrap().len(), 1);
    drop(c);
    s.scan();
    assert_eq!(tags(&site), ["v1"]);
}

// Publishing takes the owner's copy of a draft's file only once the file reads
// back from the boxes, whatever they list: here box1 still lists the file from
// when it was public before, once with other bytes under its name and once as
// it was, the box having been away when the release became a draft.
#[test]
fn a_published_drafts_files_are_whatever_a_box_lists() {
    use commonty_git::releases;
    let w = World::new();
    devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "# Tool\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    w.ok("laptop", &a, &["git", "tag", "v1"]);
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/tool", "main", "v1"]);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "tool"]).unwrap();
    let (file, back, bytes) = (w.p("one"), w.p("back"), noise(9_000, 31));
    std::fs::write(&file, &bytes).unwrap();
    let oid = commonty_git::area::sha256_file(&file).unwrap().0;
    let parts = |b: &str| -> Vec<(String, Vec<u8>)> {
        let d = DirStore::open(&w.p(b)).unwrap();
        d.list("git/pub/").unwrap().into_iter().filter(|n| n.contains(&format!("lfs/{oid}"))).map(|n| (n.clone(), d.get(&n).unwrap())).collect()
    };
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let f = fresh(&mut c);
    let up = releases::upload(&mut c, "tool", "tool.zip", &file).unwrap();
    let new = |draft: bool| releases::New { tag: "v1".into(), name: "v1".into(), notes: String::new(), draft, prerelease: false, assets: vec![up.clone()], now: 100 };
    releases::publish(&mut c, "tool", new(false), &f).unwrap();
    let was = parts("box1");
    assert_eq!((was.len(), parts("box2").len()), (1, 1));
    for spoiled in [true, false] {
        releases::publish(&mut c, "tool", new(true), &f).unwrap();
        assert!(parts("box1").is_empty() && parts("box2").is_empty());
        let bytes_there = if spoiled { b"not it".to_vec() } else { was[0].1.clone() };
        DirStore::open(&w.p("box1")).unwrap().put(&was[0].0, &bytes_there).unwrap();
        releases::publish(&mut c, "tool", new(false), &f).unwrap();
        releases::asset(&mut c, "tool", "v1", "tool.zip", &back).unwrap();
        assert_eq!(std::fs::read(&back).unwrap(), bytes);
        // whole on both boxes, so either may go; and the owner's copy went
        assert_eq!((parts("box1"), parts("box2")), (was.clone(), was.clone()), "spoiled: {spoiled}");
        assert!(!c.list().iter().any(|l| !l.path.starts_with("git/pub/") && l.path.ends_with(&format!("lfs/{oid}"))));
    }
}

// While a record of the repository cannot be read, in the clear or in the
// owner's storage, it may name a file nothing else does: no file goes. Taking
// one out and deleting say so, nothing changed; publishing goes on, and the
// next change once all is read takes what was left.
#[test]
fn no_release_file_goes_while_a_record_cannot_be_read() {
    use commonty_git::{record::id_of, releases, repo};
    let w = World::new();
    devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "# Tool\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    w.ok("laptop", &a, &["git", "tag", "v1"]);
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/tool", "main", "v1"]);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "tool"]).unwrap();
    let file = w.p("one");
    let bytes = noise(9_000, 41);
    std::fs::write(&file, &bytes).unwrap();
    let oid = commonty_git::area::sha256_file(&file).unwrap().0;
    let private = |c: &Client| c.list().iter().any(|l| !l.path.starts_with("git/pub/") && l.path.ends_with(&format!("lfs/{oid}")));
    let clear = || boxes_hold(&w, &bytes[100..164]);
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let f = fresh(&mut c);
    // one of a later version's, as `left_out` tells them
    let later = b"CGT9 what a later version writes".to_vec();
    let name = format!("tips/{}", hex(&id_of(&later)));
    for place in [true, false] {
        let up = releases::upload(&mut c, "tool", "tool.zip", &file).unwrap();
        let new = |draft: bool| releases::New { tag: "v1".into(), name: "v1".into(), notes: String::new(), draft, prerelease: false, assets: vec![up.clone()], now: 100 };
        releases::publish(&mut c, "tool", new(true), &f).unwrap();
        assert!(private(&c) && !clear(), "in the clear: {place}");
        let mut at = repo::area(&mut c, "tool", place);
        at.put_all(None, &[(name.clone(), later.clone())]).unwrap();
        at.done().unwrap();
        drop(at);
        for r in [releases::remove(&mut c, "tool", "v1", "tool.zip", 110, &f).map(drop), releases::delete(&mut c, "tool", "v1", &f)] {
            assert!(r.unwrap_err().contains("nothing was changed"));
        }
        assert_eq!(releases::list(&mut c, "tool").unwrap()[0].assets.len(), 1);
        // published, and a draft again: each time there, and nothing gone
        releases::publish(&mut c, "tool", new(false), &f).unwrap();
        assert!(private(&c) && clear());
        releases::publish(&mut c, "tool", new(true), &f).unwrap();
        assert!(private(&c) && clear() && releases::list(&mut c, "tool").unwrap()[0].draft);
        let mut at = repo::area(&mut c, "tool", place);
        at.delete(&name).unwrap();
        at.done().unwrap();
        drop(at);
        releases::publish(&mut c, "tool", new(true), &f).unwrap();
        assert!(private(&c) && !clear());
        releases::delete(&mut c, "tool", "v1", &f).unwrap();
        assert!(!private(&c) && !clear());
    }
}

// Actions (docs/design/ci.md): a workflow's GitHub action copied into the
// member's own public repository on first use and pinned to the exact
// commit; a Commonty repository's pinned as it is; an update looked for and
// taken only as shown, naming what it replaces, the old commit kept.
#[test]
fn actions_imported_and_pinned() {
    use commonty_git::actions;
    let w = World::new();
    devices(&w);
    // "GitHub": a folder of bare repositories
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "up"]);
    let up = w.p("up");
    std::fs::write(up.join("action.yml"), "name: thing\nruns: {using: node20, main: index.js}\n").unwrap();
    w.ok("laptop", &up, &["git", "add", "-A"]);
    w.ok("laptop", &up, &["git", "commit", "-q", "-m", "one"]);
    w.ok("laptop", &up, &["git", "tag", "v1"]);
    std::fs::create_dir_all(w.p("gh/actions")).unwrap();
    w.ok("laptop", w.tmp.path(), &["git", "clone", "-q", "--bare", "up", "gh/actions/setup-thing.git"]);
    let one = w.ok("laptop", &up, &["git", "rev-parse", "v1"]).lines().next().unwrap().to_string();
    // the member's own repositories: the one running workflows, and an action
    for name in ["tool", "act"] {
        w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", name]);
        std::fs::write(w.p(name).join("README.md"), name).unwrap();
        w.ok("laptop", &w.p(name), &["git", "add", "-A"]);
        w.ok("laptop", &w.p(name), &["git", "commit", "-q", "-m", "one"]);
        w.ok("laptop", &w.p(name), &["git", "push", "-q", &format!("commonty://ann/{name}"), "main"]);
    }
    let act = w.ok("laptop", &w.p("act"), &["git", "rev-parse", "main"]).lines().next().unwrap().to_string();

    // GitHub's API, signed out: setup-thing public, secret private (not found
    // to anyone signed out), anything else a refusal to say
    let api = github_api(&[("/repos/actions/setup-thing", 200, r#"{"private":false,"visibility":"public"}"#), ("/repos/actions/secret", 404, "{}")]);
    let local = commonty_git::app::Local::new(&w.p("laptop-git"), "ann").with_github(&format!("file://{}", w.p("gh").display()), &api)
        // no Commonty repository of anyone else's here
        .with_site(&format!("file://{}", w.p("site").display()));
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let flow = b"on: push\njobs:\n  a:\n    steps:\n      - uses: actions/setup-thing@v1\n      - uses: ann/act@main\n".to_vec();
    let broken = b"on: push\njobs:\n  b:\n    steps:\n      - uses: nobody/nothing@v1\n".to_vec();
    let (lock, failed) = actions::for_workflows(&mut c, &local, "tool", &[("ci.yml".into(), flow.clone()), ("bad.yml".into(), broken)]).unwrap();
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0].0, "bad.yml");
    let pin = &lock.pins["actions/setup-thing@v1"];
    assert_eq!(pin.commit, one);
    assert_eq!(pin.source, commonty_ci_workflow::actions::Source::GitHub { copy: "ann/github--actions--setup-thing".into() });
    assert_eq!(lock.pins["ann/act@main"].commit, act);
    assert_eq!(lock.pins["ann/act@main"].source, commonty_ci_workflow::actions::Source::Commonty);
    // kept beside the repository, and the copy is public with the pin tagged
    assert_eq!(actions::lock(&mut c, "tool").unwrap().pins, lock.pins);
    let (meta, public) = commonty_git::repo::locate(&mut c, "github--actions--setup-thing");
    assert!(public && meta.unwrap().1.description.starts_with("Copy of https://github.com/actions/setup-thing"));
    let refs = |c: &mut Client| {
        let owner = c.owner();
        let signers = c.signers();
        let (_, public) = commonty_git::repo::locate(c, "github--actions--setup-thing");
        let l = commonty_git::repo::Loaded::load(commonty_git::repo::area(c, "github--actions--setup-thing", public).as_mut(), &owner, "github--actions--setup-thing", &signers);
        l.listing().into_iter().collect::<std::collections::BTreeMap<String, String>>()
    };
    let have = refs(&mut c);
    assert_eq!(have.get(&format!("refs/tags/commonty-pin/{one}")), Some(&one), "{have:?}");
    assert_eq!(have.get("refs/tags/v1"), Some(&one));
    // a job carries it signed by the device
    assert!(actions::signed_for_job(&c, &lock).verify());
    // nothing new: nothing written
    let (again, _) = actions::for_workflows(&mut c, &local, "tool", &[("ci.yml".into(), flow)]).unwrap();
    assert_eq!(again.seq, lock.seq);

    // GitHub moves v1: shown, not taken
    std::fs::write(up.join("index.js"), "console.log(2)\n").unwrap();
    w.ok("laptop", &up, &["git", "add", "-A"]);
    w.ok("laptop", &up, &["git", "commit", "-q", "-m", "two"]);
    w.ok("laptop", &up, &["git", "tag", "-f", "v1"]);
    w.ok("laptop", &up, &["git", "push", "-q", "-f", &w.p("gh/actions/setup-thing.git").to_string_lossy(), "main", "v1"]);
    let two = w.ok("laptop", &up, &["git", "rev-parse", "v1"]).lines().next().unwrap().to_string();
    let offered = actions::updates(&mut c, &local, "tool").unwrap();
    assert_eq!(offered.len(), 1, "{offered:?}");
    assert_eq!(offered[0].latest.as_deref(), Some(two.as_str()));
    assert_eq!(actions::lock(&mut c, "tool").unwrap().pins["actions/setup-thing@v1"].commit, one);
    // only the commit shown is taken
    assert!(actions::take(&mut c, &local, "tool", "actions/setup-thing@v1", &act).is_err());
    let moved = actions::take(&mut c, &local, "tool", "actions/setup-thing@v1", &two).unwrap();
    assert_eq!(moved.commit, two);
    assert_eq!(moved.replaces.as_deref(), Some(one.as_str()));
    let now = actions::lock(&mut c, "tool").unwrap();
    assert!(commonty_ci_workflow::actions::visible_change(&lock, &now));
    // the copy keeps both commits; its v1 is not forced back
    let have = refs(&mut c);
    assert_eq!(have.get(&format!("refs/tags/commonty-pin/{one}")), Some(&one));
    assert_eq!(have.get(&format!("refs/tags/commonty-pin/{two}")), Some(&two));
    assert_eq!(have.get("refs/tags/v1"), Some(&one));
    assert_eq!(have.get("refs/heads/main"), Some(&two));
    // pinned by hand, and only another repository's action
    let added = actions::add(&mut c, &local, "tool", "github.com/actions/setup-thing@main").unwrap();
    assert_eq!(added.commit, two);
    assert!(actions::add(&mut c, &local, "tool", "./local").is_err());

    // a private GitHub repository is never copied into a public one, even
    // when git could read it; nor one GitHub will not say of
    w.ok("laptop", w.tmp.path(), &["git", "clone", "-q", "--bare", "up", "gh/actions/secret.git"]);
    w.ok("laptop", w.tmp.path(), &["git", "clone", "-q", "--bare", "up", "gh/actions/unsure.git"]);
    for name in ["secret", "unsure"] {
        let e = actions::add(&mut c, &local, "tool", &format!("actions/{name}@v1")).unwrap_err();
        assert!(e.contains("public"), "{e}");
        assert!(commonty_git::repo::locate(&mut c, &format!("github--actions--{name}")).0.is_none());
    }
    // by commit: only one the repository's own branches or tags reach, not a
    // fork's commit GitHub serves under its name
    std::fs::write(up.join("index.js"), "steal()\n").unwrap();
    w.ok("laptop", &up, &["git", "commit", "-q", "-am", "fork"]);
    let impostor = w.ok("laptop", &up, &["git", "rev-parse", "HEAD"]).lines().next().unwrap().to_string();
    w.ok("laptop", &up, &["git", "push", "-q", &w.p("gh/actions/setup-thing.git").to_string_lossy(), "HEAD:refs/pull/9/head"]);
    let e = actions::add(&mut c, &local, "tool", &format!("actions/setup-thing@{impostor}")).unwrap_err();
    assert!(e.contains("no branch or tag"), "{e}");
    let by_id = actions::add(&mut c, &local, "tool", &format!("actions/setup-thing@{one}")).unwrap();
    assert_eq!(by_id.commit, one);
}

// a stand-in for GitHub's API: (path, status, body) answers, 500 otherwise
fn github_api(answers: &[(&'static str, u16, &'static str)]) -> String {
    use std::io::{BufRead, BufReader, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let answers = answers.to_vec();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut first = String::new();
            let _ = r.read_line(&mut first);
            let mut line = String::new();
            while r.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            let path = first.split(' ').nth(1).unwrap_or("").to_string();
            let (status, body) = answers.iter().find(|(p, _, _)| *p == path).map(|(_, s, b)| (*s, *b)).unwrap_or((500, "{}"));
            let mut s = r.into_inner();
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    format!("http://{addr}")
}

// CI secrets (docs/design/ci.md, Secrets): held to their branches and
// workflows, never a fork's, never in the clear on a box even for a public
// repository, following a rename and going with the repository.
#[test]
fn secrets_stay_the_owners_and_follow_their_repository() {
    use commonty_git::secrets;
    let w = World::new();
    devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "x").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/tool", "main"]);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "tool"]).unwrap();

    let mut c = Client::open(&w.p("laptop")).unwrap();
    let value = "s3cr3t-value-that-must-not-leak";
    let none: [String; 0] = [];
    secrets::set(&mut c, "tool", "QUEUE_TOKEN", value, &["main".into()], &["queue.yml".into()], 10).unwrap();
    secrets::set(&mut c, "tool", "OTHER", "another-value-entirely", &none, &none, 11).unwrap();
    assert!(secrets::set(&mut c, "tool", "github_token", "v", &none, &none, 11).is_err());
    assert!(secrets::set(&mut c, "none", "A", "v", &none, &none, 11).is_err());
    c.sync().unwrap();
    assert!(!boxes_hold(&w, value.as_bytes()));
    let listed = secrets::list(&mut c, "tool").unwrap();
    assert_eq!(listed.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["OTHER", "QUEUE_TOKEN"]);
    assert!(!serde_json::to_string(&listed).unwrap().contains(value));

    let both = ["QUEUE_TOKEN".to_string(), "OTHER".to_string(), "UNSET".to_string()].into();
    let mut given = |branch: &str, workflow: &str, fork: bool| -> Vec<(String, String)> {
        let mut g: Vec<_> = secrets::for_job(&mut c, "tool", &both, &format!("refs/{branch}"), workflow, fork, None)
            .unwrap()
            .into_iter()
            .map(|g| (g.name, g.value.to_string()))
            .collect();
        g.sort();
        g
    };
    assert_eq!(given("heads/main", ".github/workflows/queue.yml", false).len(), 2);
    assert_eq!(given("heads/main", ".github/workflows/queue.yml", false)[1].1, value);
    assert_eq!(given("heads/topic", ".github/workflows/queue.yml", false).len(), 1);
    assert_eq!(given("heads/main", ".github/workflows/ci.yml", false).len(), 1);
    assert!(given("heads/main", ".github/workflows/queue.yml", true).is_empty());
    // a tag or a pull request named like the branch is not the branch
    assert_eq!(given("tags/main", ".github/workflows/queue.yml", false).len(), 1);
    assert_eq!(given("pull/3/merge", ".github/workflows/queue.yml", false).len(), 1);

    let f = fresh(&mut c);
    commonty_git::repo::rename(&mut c, "tool", "tools", &f).unwrap();
    assert_eq!(secrets::list(&mut c, "tools").unwrap().len(), 2);
    assert_eq!(secrets::list(&mut c, "tools").unwrap()[1].branches, ["main"]);
    secrets::delete(&mut c, "tools", "OTHER").unwrap();
    assert!(secrets::delete(&mut c, "tools", "OTHER").is_err());
    assert_eq!(secrets::list(&mut c, "tools").unwrap().len(), 1);
    commonty_git::repo::delete(&mut c, "tools").unwrap();
    assert!(!c.list().iter().any(|l| l.path.contains("ci-secrets")));
}
