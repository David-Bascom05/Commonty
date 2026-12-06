// Stock git and stock git-lfs with commonty:// on two devices of one owner
// and two boxes (directories), and a box serving the repository once public.
// A file over git's 100 MB limit goes in as a Git LFS object, private:
// stored encrypted, cloned back on the other device. A pointer whose object
// was never stored is refused at push. Public: the object is on the boxes,
// anyone clones it over HTTP with plain git lfs, and a box's made-up parts
// are refused by hash, on the device and by the box. Private again: no box
// holds it in the clear, and HTTP serves nothing of it. Boxes that list
// parts of an object they do not hold make no write skip it.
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
    fn fails(&self, device: &str, cwd: &Path, args: &[&str]) -> String {
        let o = self.run(device, cwd, args);
        assert!(!o.status.success(), "{args:?} should have failed");
        String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr)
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

fn batch(url: &str, op: &str, oids: &[&str]) -> (u16, serde_json::Value) {
    let objects: Vec<_> = oids.iter().map(|o| serde_json::json!({ "oid": o, "size": 1 })).collect();
    let body = serde_json::json!({ "operation": op, "transfers": ["basic"], "objects": objects }).to_string();
    let r = ureq::post(url)
        .header("Content-Type", "application/vnd.git-lfs+json")
        .config()
        .http_status_as_error(false)
        .build()
        .send(body.as_bytes())
        .unwrap();
    let code = r.status().as_u16();
    let text = r.into_body().read_to_string().unwrap();
    (code, serde_json::from_str(&text).unwrap())
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::Digest;
    hex(&sha2::Sha256::digest(b))
}

#[test]
fn git_lfs_end_to_end() {
    let w = World::new();
    let owner = devices(&w);
    let lfs = |d: &str| w.ok(d, w.tmp.path(), &["git", "lfs", "version"]);
    lfs("laptop");
    // what turning Developer settings on does: git-lfs's filters for the user
    w.ok("laptop", w.tmp.path(), &["git", "lfs", "install", "--skip-repo"]);
    let url = "commonty://ann/big";

    // a file over git's limit, tracked by git-lfs, pushed privately
    w.ok("laptop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "a"]);
    let a = w.p("a");
    w.ok("laptop", &a, &["git", "lfs", "track", "*.bin"]);
    let big = noise(101 * 1000 * 1000 + 7, 5);
    let big_oid = sha256_hex(&big);
    std::fs::write(a.join("big.bin"), &big).unwrap();
    std::fs::write(a.join("README.md"), "# Big\n").unwrap();
    w.ok("laptop", &a, &["git", "add", "-A"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "big"]);
    let pointer = w.ok("laptop", &a, &["git", "cat-file", "blob", "HEAD:big.bin"]);
    assert!(pointer.contains(&format!("oid sha256:{big_oid}")), "{pointer}");
    w.ok("laptop", &a, &["git", "remote", "add", "origin", url]);
    w.ok("laptop", &a, &["git", "push", "-q", "origin", "main"]);
    let cfg = std::fs::read_to_string(a.join(".git/config")).unwrap();
    assert!(cfg.contains("standalonetransferagent = commonty"), "{cfg}");
    // stored encrypted: no box holds any of it in the clear
    assert!(!boxes_hold(&w, &big[50_000_000..50_000_064]));

    // the other device clones it back, the object checked and checked out
    w.ok("desktop", w.tmp.path(), &["git", "clone", "-q", url, "b"]);
    assert!(std::fs::read(w.p("b/big.bin")).unwrap() == big, "the large file did not come back");

    // a pointer whose object was never stored is refused at push, by name
    // (--no-verify: git-lfs's own hook would stop it first)
    let fake = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 12\n",
        sha256_hex(b"not uploaded")
    );
    std::fs::write(a.join("ghost.txt"), &fake).unwrap();
    w.ok("laptop", &a, &["git", "add", "ghost.txt"]);
    w.ok("laptop", &a, &["git", "commit", "-q", "-m", "ghost"]);
    let refused = w.fails("laptop", &a, &["git", "push", "--no-verify", "origin", "main"]);
    assert!(refused.contains("ghost.txt is a Git LFS file whose object"), "{refused}");
    w.ok("laptop", &a, &["git", "reset", "-q", "--hard", "HEAD~1"]);

    // a second, small object from the other device
    let b = w.p("b");
    let small = noise(3000, 9);
    std::fs::write(b.join("small.bin"), &small).unwrap();
    w.ok("desktop", &b, &["git", "add", "-A"]);
    w.ok("desktop", &b, &["git", "commit", "-q", "-m", "small"]);
    w.ok("desktop", &b, &["git", "push", "-q", "origin", "main"]);

    // boxes that list a set of parts for an object they do not hold: going
    // public writes it all the same
    let small_oid = sha256_hex(&small);
    let plant = |oid: &str, junk: &[u8]| {
        for bx in ["box1", "box2"] {
            let d = w.p(bx).join("git/pub/big/lfs");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(format!("{oid}.1.0.{}", hex(blake3::hash(junk).as_bytes()))), junk).unwrap();
        }
    };
    plant(&small_oid, b"not the small file");
    // and a part far longer than the object, named by its own hash: no more
    // than the object's length and a byte is read of it
    {
        let long = noise(20 << 20, 31);
        let d = w.p("box2").join("git/pub/big/lfs");
        std::fs::write(d.join(format!("{small_oid}.1.0.{}", hex(blake3::hash(&long).as_bytes()))), &long).unwrap();
    }
    // and the second box lists twenty more made-up parts for it, each
    // matching its own name: that box's set is refused, the first box's read
    for j in 0..20u8 {
        let junk = vec![j; 100];
        let d = w.p("box2").join("git/pub/big/lfs");
        std::fs::write(d.join(format!("{small_oid}.1.0.{}", hex(blake3::hash(&junk).as_bytes()))), &junk).unwrap();
    }

    // public: the objects go to every box in the clear, and the box serves them
    commonty_git_testing::command(&w.p("laptop"), "ann", &["public", "big"]).unwrap();
    assert!(boxes_hold(&w, &big[50_000_000..50_000_064]));
    let names = w.p("names");
    std::fs::write(&names, format!("ann {}\n", hex(&owner))).unwrap();
    let (l, site) = listen();
    let shared = Arc::new(Shared::new(&w.p("state"), &site));
    let mut s = Scanner::new(&w.p("box1"), shared.clone(), Box::new(NameFile::new(names.clone()))).unwrap();
    s.scan();
    let e = shared.entry("ann", "big").expect("not served");
    assert_eq!(e.lfs.len(), 2, "both objects served");
    assert!(e.lfs[&small_oid].parts.len() == 1 && !e.lfs[&small_oid].parts[0].1.is_empty());
    serve(l, shared.clone());

    // anyone clones it over HTTP with plain git-lfs, no account
    w.ok("anon", &w.p("anon"), &["git", "lfs", "install"]);
    w.ok("anon", w.tmp.path(), &["git", "clone", "-q", &format!("{site}/ann/big.git"), "c"]);
    assert!(std::fs::read(w.p("c/big.bin")).unwrap() == big, "the public large file did not come back");
    assert_eq!(std::fs::read(w.p("c/small.bin")).unwrap(), small);
    // a new object pushed to the public repository while the boxes list a
    // made-up set for it: sent all the same, and served
    let third = noise(5000, 13);
    plant(&sha256_hex(&third), b"not the third file");
    // the second box lists five thousand names for one of its parts: it is
    // refused for that object without reading them, the first box answers
    {
        let d = w.p("box2").join("git/pub/big/lfs");
        let oid = sha256_hex(&third);
        for j in 0..5000u32 {
            std::fs::write(d.join(format!("{oid}.1.0.{}", hex(blake3::hash(&j.to_le_bytes()).as_bytes()))), b"x").unwrap();
        }
    }
    std::fs::write(b.join("third.bin"), &third).unwrap();
    w.ok("desktop", &b, &["git", "pull", "-q", "--no-rebase", "origin", "main"]);
    w.ok("desktop", &b, &["git", "add", "-A"]);
    w.ok("desktop", &b, &["git", "commit", "-q", "-m", "third"]);
    w.ok("desktop", &b, &["git", "push", "-q", "origin", "main"]);
    s.scan();
    w.ok("anon", &w.p("c"), &["git", "pull", "-q", "--no-rebase"]);
    assert_eq!(std::fs::read(w.p("c/third.bin")).unwrap(), third);

    // a box that keeps none of what it is sent blocks no push: one box
    // holding the object is enough
    let lfs2 = w.p("box2").join("git/pub/big/lfs");
    std::fs::rename(&lfs2, w.p("box2-lfs.aside")).unwrap();
    std::fs::write(&lfs2, b"not a folder").unwrap();
    let fourth = noise(4000, 17);
    std::fs::write(b.join("fourth.bin"), &fourth).unwrap();
    w.ok("desktop", &b, &["git", "add", "-A"]);
    w.ok("desktop", &b, &["git", "commit", "-q", "-m", "fourth"]);
    w.ok("desktop", &b, &["git", "push", "-q", "origin", "main"]);
    std::fs::remove_file(&lfs2).unwrap();
    std::fs::rename(w.p("box2-lfs.aside"), &lfs2).unwrap();
    s.scan();
    w.ok("anon", &w.p("c"), &["git", "pull", "-q", "--no-rebase"]);
    assert_eq!(std::fs::read(w.p("c/fourth.bin")).unwrap(), fourth);

    // the batch API: download only, unknown objects not found
    let api = format!("{site}/ann/big.git/info/lfs/objects/batch");
    let (code, v) = batch(&api, "download", &[&big_oid, &sha256_hex(b"elsewhere")]);
    assert_eq!(code, 200, "{v}");
    assert!(v["objects"][0]["actions"]["download"]["href"].as_str().unwrap().ends_with(&big_oid));
    assert_eq!(v["objects"][1]["error"]["code"], 404);
    assert_eq!(batch(&api, "upload", &[&big_oid]).0, 403);
    assert_eq!(batch(&format!("{site}/ann/nope.git/info/lfs/objects/batch"), "download", &[&big_oid]).0, 404);
    let (code, _) = batch(&api, "download", &["../../../etc/passwd"]);
    assert_eq!(code, 200);

    // the boxes' parts of the big object swapped for a set of their own
    // making, each part matching its name: refused by hash on the device,
    // and never served by the box
    let lfs_dir = |bx: &str| w.p(bx).join("git/pub/big/lfs");
    let made_up = noise(1000, 77);
    for bx in ["box1", "box2"] {
        std::fs::create_dir_all(w.p(&format!("{bx}.aside"))).unwrap();
        for f in std::fs::read_dir(lfs_dir(bx)).unwrap().flatten() {
            if f.file_name().to_string_lossy().starts_with(&big_oid) {
                std::fs::rename(f.path(), w.p(&format!("{bx}.aside")).join(f.file_name())).unwrap();
            }
        }
        // as many parts as the object's size needs, each its own hash's
        let total = commonty_git::area::parts_for(big.len() as u64);
        for i in 0..total {
            let part = [&made_up[..], &i.to_le_bytes()[..]].concat();
            let name = format!("{big_oid}.{total}.{i}.{}", hex(blake3::hash(&part).as_bytes()));
            std::fs::write(lfs_dir(bx).join(name), &part).unwrap();
        }
    }
    let tampered = w.fails("desktop", w.tmp.path(), &["git", "clone", "-q", url, "d"]);
    assert!(tampered.contains("refused"), "{tampered}");
    let fresh = Arc::new(Shared::new(&w.p("state3"), &site));
    Scanner::new(&w.p("box1"), fresh.clone(), Box::new(NameFile::new(names.clone()))).unwrap().scan();
    let e = fresh.entry("ann", "big").unwrap();
    assert!(!e.lfs.contains_key(&big_oid), "made-up parts served");
    s.scan();
    let (_, v) = batch(&api, "download", &[&big_oid]);
    assert_eq!(v["objects"][0]["error"]["code"], 404, "{v}");
    for bx in ["box1", "box2"] {
        for f in std::fs::read_dir(lfs_dir(bx)).unwrap().flatten() {
            if f.file_name().to_string_lossy().starts_with(&big_oid) {
                std::fs::remove_file(f.path()).unwrap();
            }
        }
        for f in std::fs::read_dir(w.p(&format!("{bx}.aside"))).unwrap().flatten() {
            std::fs::rename(f.path(), lfs_dir(bx).join(f.file_name())).unwrap();
        }
    }
    s.scan();
    let (_, v) = batch(&api, "download", &[&big_oid]);
    assert!(v["objects"][0]["actions"].is_object(), "{v}");

    // a check cut short by the owner's share of a pass is left for the next
    // pass, not counted against the object
    let tight_state = Arc::new(Shared::new(&w.p("state4"), &site));
    let mut tight = Scanner::new(&w.p("box1"), tight_state.clone(), Box::new(NameFile::new(names.clone()))).unwrap();
    tight.check_bytes = 10 << 20;
    tight.scan();
    let e = tight_state.entry("ann", "big").unwrap();
    assert!(!e.lfs.contains_key(&big_oid) && e.lfs.contains_key(&small_oid));
    tight.check_bytes = commonty_git_box::scan::MOST_CHECK_BYTES;
    tight.scan();
    assert_eq!(tight_state.entry("ann", "big").unwrap().lfs.len(), 4);

    // another repository of the owner naming the same object, with made-up
    // parts for it, scanned first: refused there, still served here
    w.ok("desktop", w.tmp.path(), &["git", "init", "-q", "-b", "main", "aaa"]);
    let aaa = w.p("aaa");
    w.ok("desktop", &aaa, &["git", "lfs", "track", "*.bin"]);
    std::fs::write(aaa.join("small.bin"), &small).unwrap();
    w.ok("desktop", &aaa, &["git", "add", "-A"]);
    w.ok("desktop", &aaa, &["git", "commit", "-q", "-m", "small"]);
    w.ok("desktop", &aaa, &["git", "remote", "add", "origin", "commonty://ann/aaa"]);
    w.ok("desktop", &aaa, &["git", "push", "-q", "origin", "main"]);
    commonty_git_testing::command(&w.p("desktop"), "ann", &["public", "aaa"]).unwrap();
    let junk = noise(small.len(), 99);
    for bx in ["box1", "box2"] {
        let d = w.p(bx).join("git/pub/aaa/lfs");
        for f in std::fs::read_dir(&d).unwrap().flatten() {
            std::fs::remove_file(f.path()).unwrap();
        }
        std::fs::write(d.join(format!("{small_oid}.1.0.{}", hex(blake3::hash(&junk).as_bytes()))), &junk).unwrap();
    }
    let two = Arc::new(Shared::new(&w.p("state5"), &site));
    Scanner::new(&w.p("box1"), two.clone(), Box::new(NameFile::new(names.clone()))).unwrap().scan();
    assert!(two.entry("ann", "aaa").unwrap().lfs.is_empty());
    assert!(two.entry("ann", "big").unwrap().lfs.contains_key(&small_oid));
    // going private with an object no box gives back whole: refused, naming
    // it, the repository still public; with --lose-missing it goes private
    // without it, nothing left in the clear
    let lost = commonty_git_testing::command(&w.p("desktop"), "ann", &["private", "aaa"]).unwrap_err();
    assert!(lost.contains(&small_oid[..12]) && lost.contains("--lose-missing"), "{lost}");
    commonty_git_testing::command(&w.p("desktop"), "ann", &["private", "aaa", "--lose-missing"]).unwrap();
    assert!(!w.p("box1/git/pub/aaa/lfs").exists() || std::fs::read_dir(w.p("box1/git/pub/aaa/lfs")).unwrap().next().is_none());
    Scanner::new(&w.p("box1"), two.clone(), Box::new(NameFile::new(names.clone()))).unwrap().scan();
    assert!(two.entry("ann", "aaa").is_none());

    // sends: a few per client at once, the rest told to come back
    let obj = format!("{site}/ann/big.git/info/lfs/objects/{big_oid}");
    let get_as = |ip: &str| {
        ureq::get(&obj)
            .header("cf-connecting-ip", ip)
            .config()
            .http_status_as_error(false)
            .build()
            .call()
            .unwrap()
    };
    let held: Vec<_> = (0..commonty_git_box::http::MOST_SENDING_CLIENT).map(|_| get_as("192.0.2.1")).collect();
    assert!(held.iter().all(|r| r.status() == 200));
    // kept by no cache in front: going private takes it down everywhere
    assert!(held.iter().all(|r| r.headers()["cache-control"] == "no-store"));
    assert_eq!(get_as("192.0.2.1").status(), 503);
    let other = get_as("192.0.2.2");
    assert_eq!(other.status(), 200);
    // let go without reading them out
    std::mem::forget(other);
    std::mem::forget(held);
    // too slow a reader is let go: after a minute, 256 KB/s all along
    use commonty_git_box::http::{client_key, keeps_up};
    assert!(keeps_up(10, 0) && keeps_up(20, 10 << 20));
    assert!(!keeps_up(20, (10 << 20) - 1) && !keeps_up(3600, 1 << 20));
    // one IPv6 /48 is one client
    assert_eq!(client_key("2001:db8:1:2:aaaa::1"), client_key("2001:db8:1:7:bbbb::9"));
    assert_ne!(client_key("2001:db8:1::1"), client_key("2001:db8:2::1"));
    assert_eq!(client_key("192.0.2.1"), "192.0.2.1");
    assert_eq!(commonty_git_box::http::send_deadline(0).as_secs(), 10);
    assert_eq!(commonty_git_box::http::send_deadline(5_000_000_000).as_secs(), 10 + 5_000_000_000 / (1 << 20));

    // private again: no box holds it in the clear, HTTP serves nothing of
    // it, and the devices still have it from storage
    commonty_git_testing::command(&w.p("laptop"), "ann", &["private", "big"]).unwrap();
    assert!(!boxes_hold(&w, &big[50_000_000..50_000_064]));
    assert!(!boxes_hold(&w, &small[1000..1064]));
    s.scan();
    assert_eq!(batch(&api, "download", &[&big_oid]).0, 404);
    let gone = w.fails("anon", w.tmp.path(), &["git", "clone", "-q", &format!("{site}/ann/big.git"), "e"]);
    assert!(!gone.is_empty());
    w.ok("desktop", w.tmp.path(), &["git", "clone", "-q", url, "f"]);
    assert!(std::fs::read(w.p("f/big.bin")).unwrap() == big, "the large file did not come back from storage");
    assert_eq!(std::fs::read(w.p("f/small.bin")).unwrap(), small);
}
