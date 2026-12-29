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

// a run's archive: what each artifact left, in a folder of its name
fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut t = tar::Builder::new(Vec::new());
    for (name, bytes) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(bytes.len() as u64);
        h.set_mode(0o644);
        t.append_data(&mut h, name, *bytes).unwrap();
    }
    t.into_inner().unwrap()
}

// a box that serves sites, as the member's device reaches it
struct Serves {
    sites: commonty_sites::serve::Sites,
    chunks: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
    given: std::sync::Mutex<std::collections::HashMap<String, commonty_sites::record::Signed>>,
}

impl commonty_sites::host::Host for Serves {
    fn give(&self, _: &str, d: &commonty_sites::record::Signed, bundle: &Path) -> Result<(), String> {
        use commonty_buckets::public::Chunks;
        let b = commonty_sites::bundle::Bundle::open(bundle).map_err(|e| e.to_string())?;
        let v: commonty_sites::record::Deployment = serde_json::from_slice(&d.bytes).unwrap();
        for c in v.files.values().chain(v.gzip.values()).flat_map(|f| &f.chunks) {
            self.chunks.lock().unwrap().insert(c.hash.clone(), b.chunk(c).ok_or("short")?);
        }
        self.given.lock().unwrap().insert(d.id(), d.clone());
        Ok(())
    }
    fn show(&self, site: &str, live: &commonty_sites::record::Signed) -> Result<commonty_sites::host::Told, String> {
        use commonty_sites::{host::Told, serve::Taken};
        Ok(match self.sites.switch(site, live, &mut |id| self.given.lock().unwrap().get(id).cloned()) {
            Taken::Yes => Told::Yes,
            Taken::Missing(d) => Told::Missing(d),
            Taken::No => Told::No,
        })
    }
}

impl commonty_buckets::public::Chunks for Serves {
    fn chunk(&self, c: &commonty_buckets::public::Chunk) -> Option<Vec<u8>> {
        self.chunks.lock().unwrap().get(&c.hash).cloned()
    }
}

impl Serves {
    fn get(&self, host: &str, path: &str) -> (u16, String) {
        use commonty_buckets::public::{checked, Body, Request};
        let a = self.sites.serve(&Request { method: "GET", host, path, query: "", headers: &[], address: [127, 0, 0, 1].into() });
        let bytes = match a.body {
            Body::Bytes(b) => b,
            Body::Chunks(all) => all.iter().flat_map(|(c, from, to)| checked(self, c, *from, *to).unwrap()).collect(),
        };
        (a.status, String::from_utf8(bytes).unwrap())
    }
}

// A repository's site (docs/design/sites.md): a run's files kept as a
// deployment and served by whoever is told, from either device; builds that
// end late, a rollback, a preview, a refused file; what nobody can go back to
// leaves the boxes, and a repository made private or renamed keeps its site.
#[test]
fn sites_in_storage() {
    use commonty_git::sites::{self, Built};
    use commonty_sites::{record::RECENT, rules::Rules, way::TUNNEL};
    const HOST: &str = "blog--ann.sites.example";
    let w = World::new();
    let owner = devices(&w);
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    std::fs::write(a.join("README.md"), "# Blog\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "one"]);
    w.ok("laptop", &a, &["git", "push", "-q", "commonty://ann/blog", "main"]);
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "blog"]).unwrap();

    let deploy = |c: &mut Client, turn: u64, branch: &str, pull: Option<u32>, files: &[(&str, &[u8])]| {
        let f = fresh(c);
        let built = Built { commit: &"c".repeat(40), branch, pull, turn, now: 1_000 + turn, at_home: true, after: Default::default(), again: false };
        sites::deploy(c, "blog", &built, &mut &archive(files)[..], TUNNEL, &f)
    };
    let page = |text: &'static str| [("commonty-site/index.html", text.as_bytes()), ("logs/x.txt", b"not the site's")];

    let mut c = Client::open(&w.p("laptop")).unwrap();
    assert_eq!(deploy(&mut c, 1, "main", None, &page("one")), Ok(None), "no site is set up");
    let f = fresh(&mut c);
    assert!(sites::set_up(&mut c, "blog", "pr-1--blog--ann", "main", Rules::default(), None, &f).is_err());
    sites::set_up(&mut c, "blog", "blog--ann", "main", Rules::default(), None, &f).unwrap();
    let first = deploy(&mut c, 1, "main", None, &page("the first page of all")).unwrap().unwrap();
    assert_eq!(first.files, 1);
    assert_eq!(deploy(&mut c, 1, "main", None, &page("read twice")).unwrap().unwrap(), first);
    assert_eq!(deploy(&mut c, 2, "topic", None, &page("a branch")), Ok(None));

    // refused whole, with the file and the reason: what was live stays
    let film = deploy(&mut c, 3, "main", None, &[("commonty-site/index.html", b"x"), ("commonty-site/film.mp4", b"x")]).unwrap_err();
    assert!(film.contains("film.mp4") && film.contains("link to it"), "{film}");
    assert!(deploy(&mut c, 3, "main", None, &[("commonty-site/a.txt", b"x")]).unwrap_err().contains("index.html"));
    // nor what a box of someone else's gave back; a run there that left no site is no fault
    let f = fresh(&mut c);
    let mut away = |files: &[(&str, &[u8])]| sites::deploy(&mut c, "blog", &Built { commit: &"c".repeat(40), branch: "main", pull: None, turn: 4, now: 1_004, at_home: false, after: Default::default(), again: false }, &mut &archive(files)[..], TUNNEL, &f);
    assert!(away(&page("changed on the way")).unwrap_err().contains("someone else's box"));
    assert_eq!(away(&[("logs/x.txt", b"x")]), Ok(None));

    // nor what a job at home made of files a box of someone else's gave it
    let f = fresh(&mut c);
    let after = Built { commit: &"c".repeat(40), branch: "main", pull: None, turn: 4, now: 1_004, at_home: true, after: ["build".to_string()].into(), again: false };
    let said = sites::deploy(&mut c, "blog", &after, &mut &archive(&page("changed on the way"))[..], TUNNEL, &f).unwrap_err();
    assert!(said.contains("the job build before it ran on someone else's box"), "{said}");

    // the other device tells the box, which lacks everything
    let key = |c: &Client| c.device_key().public();
    let keys = vec![key(&c), key(&Client::open(&w.p("desktop")).unwrap())];
    let host = Serves { sites: commonty_sites::serve::Sites::new("sites.example"), chunks: Default::default(), given: Default::default() };
    host.sites.add("blog--ann", owner, keys);
    let mut d = Client::open(&w.p("desktop")).unwrap();
    d.sync().unwrap();
    sites::tell(&mut d, "blog", &host).unwrap();
    assert_eq!(host.get(HOST, "/"), (200, "the first page of all".into()));
    assert_eq!(host.get(HOST, "/x.txt").0, 404);

    // the site as a visitor gets it, held against what was signed
    let answers = |status: &'static str, body: &'static str| {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for s in l.incoming() {
                use std::io::{Read, Write};
                let mut s = s.unwrap();
                let _ = s.read(&mut [0; 4096]);
                let _ = write!(s, "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\nlocation: /x\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });
        at
    };
    // two boxes behind one address by turns, the first of which lies
    let turns = |second: &'static str| {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for (n, s) in l.incoming().enumerate() {
                use std::io::{Read, Write};
                let (mut s, (by, body)) = (s.unwrap(), if n % 2 == 0 { ("b1", "a lie") } else { ("b2", second) });
                let _ = s.read(&mut [0; 4096]);
                let _ = write!(s, "HTTP/1.1 200 OK\r\ncommonty-box: {by}\r\ncommonty-door: b2\r\ncommonty-box: b2\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });
        at
    };
    let laid = |d: &mut Client, at: &str| sites::check(d, "blog", at, 0, None, TUNNEL).unwrap().unwrap().by;
    assert_eq!(laid(&mut d, &turns("the first page of all")), ["b1"]);
    assert!(laid(&mut d, &turns("another lie")).is_empty(), "nobody is right: the way there may change it");
    assert!(laid(&mut d, &answers("200 OK", "a lie, by nobody named")).is_empty());
    // one box in ten changes one file: another box's word finds it
    let rarely = |lie: u64| {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for (n, s) in l.incoming().enumerate() {
                use std::io::{Read, Write};
                let (mut s, (by, body)) = (s.unwrap(), if n as u64 % 10 == lie { ("b1", "a lie") } else { ("b2", "the first page of all") });
                let _ = s.read(&mut [0; 4096]);
                let _ = write!(s, "HTTP/1.1 200 OK\r\ncommonty-box: {by}\r\ncommonty-door: b2\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });
        at
    };
    let told = |d: &mut Client, file: Option<&str>| sites::check(d, "blog", &rarely(7), 0, file, TUNNEL).unwrap().map(|w| w.by);
    assert_eq!(told(&mut d, None), None);
    assert_eq!(told(&mut d, Some("not-there.js")), None, "a box's word alone is nothing");
    assert_eq!(told(&mut d, Some("index.html")), Some(vec!["b1".to_string()]));
    let out = |c: &mut Client| sites::now(c, "blog").unwrap().unwrap().site.out;
    let f = fresh(&mut c);
    sites::take_out(&mut c, "blog", &[[7; 32]], &f).unwrap();
    let f = fresh(&mut c);
    sites::take_out(&mut c, "blog", &[[7; 32], [8; 32]], &f).unwrap();
    d.sync().unwrap();
    assert_eq!(out(&mut d).into_iter().collect::<Vec<_>>(), [[7; 32], [8; 32]], "the member's other devices know");
    let f = fresh(&mut d);
    sites::let_back(&mut d, "blog", &f).unwrap();
    assert!(out(&mut d).is_empty());
    c.sync().unwrap();

    let mut check = |at: &str| sites::check(&mut d, "blog", at, 0, None, TUNNEL).unwrap().map(|w| w.path);
    assert_eq!(check(&answers("200 OK", "the first page of all")), None);
    assert_eq!(check(&answers("200 OK", "the first page of alL")).as_deref(), Some("/"));
    assert_eq!(check(&answers("302 Found", "")).as_deref(), Some("/"), "sent elsewhere");
    assert_eq!(check(&answers("404 Not Found", "nothing")), None, "a box not told yet");
    assert_eq!(check("http://127.0.0.1:1"), None, "nobody there");
    // deployed on another device since this one looked
    deploy(&mut c, 2, "main", None, &page("the second")).unwrap();
    assert_eq!(check(&answers("200 OK", "the second")), None);

    // a server only where the site is set up with one, started as the member
    // said, and never without the other half
    let served = [("commonty-site-server/server.tar.gz", &b"packed"[..]), ("commonty-site/a.css", b"a{}")];
    assert!(deploy(&mut c, 2, "main", Some(9), &served).unwrap_err().contains("files alone"));
    let f = fresh(&mut c);
    let start = commonty_sites::record::Start { folder: String::new(), command: "npm start".into() };
    sites::serve_with(&mut c, "blog", Some(start), &f).unwrap();
    assert!(deploy(&mut c, 2, "main", Some(9), &page("no server")).unwrap_err().contains("left no server"));
    let kept = deploy(&mut c, 2, "main", Some(9), &served).unwrap().unwrap();
    assert_eq!((kept.files, kept.bytes), (1, 9));
    let f = fresh(&mut c);
    sites::close(&mut c, "blog", 9, &f).unwrap();
    sites::serve_with(&mut c, "blog", None, &f).unwrap();

    // the built folder's own rules go with its deployment
    let ruled = [("commonty-site/index.html", &b"the third"[..]), ("commonty-site/_redirects", b"/old /new\n"), ("commonty-site/_headers", b"/*\n  X-One: 1\n")];
    assert_eq!(deploy(&mut c, 2, "main", Some(3), &ruled).unwrap().unwrap().files, 1);
    let bad = deploy(&mut c, 3, "main", None, &[ruled[0], ("commonty-site/_headers", b"/*\n  Set-Cookie: a=b\n")]).unwrap_err();
    assert!(bad.contains("_headers, line 2"), "{bad}");
    let f = fresh(&mut c);
    sites::close(&mut c, "blog", 3, &f).unwrap();

    // two devices each keep a build, the older one last: the newer is live
    deploy(&mut d, 5, "main", None, &page("five")).unwrap();
    c.sync().unwrap();
    deploy(&mut c, 4, "main", None, &page("four")).unwrap();
    deploy(&mut c, 6, "topic", Some(7), &page("proposed")).unwrap();
    sites::tell(&mut c, "blog", &host).unwrap();
    assert_eq!(host.get(HOST, "/").1, "five");
    assert_eq!(host.get("pr-7--blog--ann.sites.example", "/").0, 404, "only for members until opened");
    assert!(!host.chunks.lock().unwrap().values().any(|b| b == b"proposed"), "the box is not even given it");
    // the member opens it on either device, and nothing of it stays there
    let id = sites::now(&mut c, "blog").unwrap().unwrap().deployments.iter().find(|d| d.pull == Some(7)).unwrap().id.clone();
    d.sync().unwrap();
    let (list, bundle) = sites::one(&mut d, "blog", &id).unwrap();
    let chunks = &list.files["index.html"].chunks;
    assert_eq!(commonty_buckets::public::Chunks::chunk(&bundle, &chunks[0]).unwrap(), b"proposed");
    assert_eq!(std::fs::read_dir(w.p("desktop").join("site-tmp")).unwrap().count(), 0);
    assert!(sites::one(&mut d, "blog", &"0".repeat(64)).is_err());
    let f = fresh(&mut c);
    sites::open_previews(&mut c, "blog", true, &f).unwrap();
    sites::tell(&mut c, "blog", &host).unwrap();
    assert_eq!(host.get("pr-7--blog--ann.sites.example", "/").1, "proposed");

    // back, and pushes wait
    let f = fresh(&mut c);
    sites::put_live(&mut c, "blog", &first.id, true, &f).unwrap();
    deploy(&mut c, 8, "main", None, &page("eight")).unwrap();
    sites::tell(&mut c, "blog", &host).unwrap();
    assert_eq!(host.get(HOST, "/").1, "the first page of all");
    let f = fresh(&mut c);
    assert!(sites::forget(&mut c, "blog", &first.id, &f).unwrap_err().contains("live"));

    // put live again without holding: the next push ends it; what is past
    // the kept ones leaves the boxes, files and all
    assert!(boxes_hold(&w, b"the first page of all"));
    let f = fresh(&mut c);
    let at = sites::put_live(&mut c, "blog", &first.id, false, &f).unwrap();
    assert_eq!(at.live.production.as_ref(), Some(&first.id));
    for turn in 9..9 + RECENT as u64 {
        deploy(&mut c, turn, "main", None, &page("a later page")).unwrap();
    }
    let at = sites::now(&mut c, "blog").unwrap().unwrap();
    assert_eq!((at.live.recent.len(), at.deployments.len()), (RECENT, RECENT + 1), "and the preview");
    assert!(!boxes_hold(&w, b"the first page of all"));
    let f = fresh(&mut c);
    sites::close(&mut c, "blog", 7, &f).unwrap();
    assert!(!boxes_hold(&w, b"proposed"));

    // private, then renamed: the site is still there, its files encrypted
    drop((c, d));
    commonty_git_testing::command(&w.p("laptop"), "ann", &["private", "blog"]).unwrap();
    assert!(!boxes_hold(&w, b"a later page"));
    let mut c = Client::open(&w.p("laptop")).unwrap();
    let f = fresh(&mut c);
    commonty_git::repo::rename(&mut c, "blog", "journal", &f).unwrap();
    sites::tell(&mut c, "journal", &host).unwrap();
    assert_eq!(host.get(HOST, "/").1, "a later page");
    assert_eq!(host.get("pr-7--blog--ann.sites.example", "/").0, 404);
    // a box that was never told anything gets all it needs
    let new = Serves { sites: commonty_sites::serve::Sites::new("sites.example"), chunks: Default::default(), given: Default::default() };
    new.sites.add("blog--ann", owner, vec![key(&c)]);
    sites::tell(&mut c, "journal", &new).unwrap();
    assert_eq!(new.get(HOST, "/").1, "a later page");

    // and on a real box's store, from which its own program serves it
    use commonty_sites_box::{given::OnBox, shown::Shown};
    use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
    let store: std::sync::Arc<dyn PieceStore> = std::sync::Arc::new(DirStore::create(&w.p("home")).unwrap());
    let space = Scoped::new(store.clone(), &owner);
    let account = c.store(c.cat.boxes[0].place).unwrap().get(commonty_storage::account::ACCOUNT).unwrap();
    space.put(commonty_storage::account::ACCOUNT, &account).unwrap();
    let on = OnBox(std::sync::Arc::new(space));
    for _ in 0..2 {
        sites::tell(&mut c, "journal", &on).unwrap();
    }
    let shown = Shown::new(store, "sites.example", vec![], None);
    shown.look(&[("ann".into(), owner)]);
    let a = shown.sites.serve(&commonty_buckets::public::Request { method: "GET", host: HOST, path: "/", query: "", headers: &[], address: [127, 0, 0, 1].into() });
    assert_eq!(a.status, 200);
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
