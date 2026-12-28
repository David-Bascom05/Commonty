// What a device stored before it left the account: while a record of it does
// not count here, nothing is moved or deleted that it may name (git.md, Public
// and private). In this process, two devices of one owner and two boxes.
use commonty_git::{caches, ci, packages, record, releases, repo};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

struct World {
    tmp: tempfile::TempDir,
}

impl World {
    // a laptop, a phone it approved, and a repository "garden" of the laptop's
    fn new() -> World {
        let w = World { tmp: tempfile::tempdir().unwrap() };
        let (mut c, _) = Client::init(&w.p("laptop"), "laptop").unwrap();
        w.boxes(&mut c);
        drop(c);
        let box1 = std::fs::canonicalize(w.p("box1")).unwrap();
        let path = box1.to_string_lossy().into_owned();
        let place = u64::from_le_bytes(blake3::hash(path.as_bytes()).as_bytes()[..8].try_into().unwrap());
        let store: Arc<dyn PieceStore> = Arc::new(DirStore::open(&box1).unwrap());
        let rec = BoxRec { place, path, region: "r0".into(), home: "h0".into(), name: "box1".into() };
        let code = request_join(&w.p("phone"), "phone", store.clone(), &rec).unwrap();
        w.open("laptop").approve(&code).unwrap();
        let (mut c, _) = finish_join(&w.p("phone"), store).unwrap();
        w.boxes(&mut c);
        drop(c);
        w.open("laptop").sync().unwrap();
        w.git(&["init", "-q", "-b", "main"]);
        w
    }
    // with the repository public, a large file on its branch
    fn public() -> World {
        let w = World::new();
        w.push("laptop", "main", "one");
        let mut c = w.open("laptop");
        let f = repo::Fresh::sync(&mut c, 0);
        repo::move_to(&mut c, "garden", true, &f).unwrap();
        c.sync().unwrap();
        drop(c);
        w
    }
    fn p(&self, s: &str) -> PathBuf {
        self.tmp.path().join(s)
    }
    fn boxes(&self, c: &mut Client) {
        for (i, b) in ["box1", "box2"].iter().enumerate() {
            c.add_box(&self.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
        }
        c.sync().unwrap();
    }
    fn open(&self, device: &str) -> Client {
        Client::open(&self.p(device)).unwrap()
    }
    fn git(&self, args: &[&str]) -> String {
        let src = self.p("src");
        std::fs::create_dir_all(&src).unwrap();
        let o = Command::new("git").arg("-C").arg(&src).args(["-c", "user.name=Ann", "-c", "user.email=ann@example.org", "-c", "filter.lfs.required=false"]).args(args).output().unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    }
    // a commit of one large file on a branch, pushed by `device`; its hash
    fn push(&self, device: &str, branch: &str, text: &str) -> String {
        let oid = commonty_git::area::sha256_hex(text.as_bytes());
        self.git(&["checkout", "-q", "-B", branch]);
        std::fs::write(self.p("src/a.bin"), format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n", text.len())).unwrap();
        self.git(&["add", "."]);
        self.git(&["commit", "-q", "-m", text]);
        let commit = self.git(&["rev-parse", "HEAD"]);
        let file = self.p("large");
        std::fs::write(&file, text).unwrap();
        let mut c = self.open(device);
        let fresh = repo::Fresh::sync(&mut c, 0);
        let public = repo::locate(&mut c, "garden").1;
        let (owner, signers) = (c.owner(), c.signers());
        let listed = repo::Loaded::load(repo::area(&mut c, "garden", public).as_mut(), &owner, "garden", &signers).listing().into_iter().collect();
        repo::area(&mut c, "garden", public).lfs_put(&oid, &file).unwrap();
        let update = repo::Update { src: Some(commit), dst: format!("refs/heads/{branch}"), force: false };
        let git = commonty_git::gitcli::Git::at(&self.p("src/.git"));
        for r in repo::push(&mut c, &git, "garden", "ann", &[update], &listed, &fresh, &self.p(&format!("{device}-kept")), &|_, _| true).0 {
            r.1.unwrap();
        }
        c.sync().unwrap();
        oid
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let p = self.p(name);
        std::fs::write(&p, text).unwrap();
        p
    }
    // each kind of thing that names files, or one of them, by `device`
    fn makes(&self, device: &str, n: &str, only: Option<&str>) {
        let kind = |k: &str| only.is_none_or(|o| o == k);
        let mut c = self.open(device);
        let f = repo::Fresh::sync(&mut c, 0);
        let public = repo::locate(&mut c, "garden").1;
        if kind("cache") {
            let archive = self.file("cache.tar", &format!("cache {n}"));
            caches::save(&mut c, "garden", "refs/heads/main", n, "v", &archive, 10, &f).unwrap();
        }
        let held = releases::upload(&mut c, "garden", "seed", &self.file("wheel", &format!("package {n}"))).unwrap();
        let owner = c.owner();
        let p = packages::Package {
            owner, repo: "garden".into(), kind: "pypi".into(), name: format!("seed-{n}"), version: "1.0".into(),
            files: vec![packages::File { name: format!("seed_{n}-1.0.tar.gz"), oid: held.oid, size: held.size }], meta: serde_json::json!({}), published: 1, seq: 1, deleted: false,
        };
        let key = c.device_key();
        if kind("package") {
            commonty_git::signed::put(repo::area(&mut c, "garden", public).as_mut(), &p, key.as_ref()).unwrap();
        }
        let log = ci::File { name: "log".into(), kind: record::OutputKind::Log, path: self.file("log", &format!("log {n}")) };
        if kind("run") {
            ci::store(&mut c, "garden", self.run(n), &[log], &[], &f).unwrap();
        }
        let asset = releases::upload(&mut c, "garden", "tool.bin", &self.file("tool.bin", &format!("release {n}"))).unwrap();
        if kind("release") {
            self.release(&mut c, n, asset);
        }
        c.sync().unwrap();
    }
    fn release(&self, c: &mut Client, n: &str, asset: releases::Asset) {
        let public = repo::locate(c, "garden").1;
        let r = releases::Release {
            owner: c.owner(), repo: "garden".into(), tag: n.into(), commit: self.git(&["rev-parse", "HEAD"]), name: n.into(), notes: String::new(),
            draft: false, prerelease: false, assets: vec![asset], created: 1, seq: 1, deleted: false,
        };
        let key = c.device_key();
        commonty_git::signed::put(repo::area(c, "garden", public).as_mut(), &r, key.as_ref()).unwrap();
    }
    fn run(&self, n: &str) -> ci::Run {
        ci::Run { run: format!("run-{n}"), commit: self.git(&["rev-parse", "HEAD"]), workflow: "ci".into(), job: "test".into(), conclusion: "success".into(), started: 1, finished: 2 }
    }
    // every file the boxes hold for the repository in the clear, the days
    // they keep a deleted one included
    fn on_boxes(&self) -> Vec<PathBuf> {
        fn under(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_dir() { under(&e.path(), out) } else { out.push(e.path()) }
            }
        }
        let mut out = Vec::new();
        for b in ["box1", "box2"] {
            under(&self.p(b).join("git/pub/garden"), &mut out);
        }
        out.sort();
        out
    }
    fn leaves(&self, device: &str, by: &str) {
        let mut c = self.open(by);
        c.sync().unwrap();
        c.revoke(device).unwrap();
        c.sync().unwrap();
    }
}

// A phone that pushed a branch with a large file, or made one thing that
// holds files, has left: the repository stays public, whole, and says why
#[test]
fn a_repository_goes_private_only_with_every_record_read() {
    for kind in ["branch", "release", "package", "cache", "run"] {
        let w = World::public();
        match kind {
            "branch" => {
                w.push("phone", "seeds", "the phone's large file");
            }
            _ => w.makes("phone", "a", Some(kind)),
        }
        w.leaves("phone", "laptop");
        let before = w.on_boxes();
        let mut c = w.open("laptop");
        for lose in [false, true] {
            let f = repo::Fresh::sync(&mut c, 0);
            let e = repo::move_to_with(&mut c, "garden", false, &f, lose).expect_err(kind);
            assert!(e.contains("nothing was changed") && e.contains(kind), "{kind}: {e}");
        }
        let f = repo::Fresh::sync(&mut c, 0);
        let e = repo::rename(&mut c, "garden", "yard", &f).expect_err(kind);
        assert!(e.contains("nothing was changed") && e.contains(kind), "{kind}: {e}");
        assert!(repo::locate(&mut c, "garden").1, "still public");
        assert_eq!(w.on_boxes(), before);
    }
}

// A record no box gives back whole stops it too, unless it goes on without
// it. One signed by a key the account never had stops nothing: anyone who
// runs a box could put it there
#[test]
fn a_record_that_cannot_be_read_stops_it_and_a_strangers_does_not() {
    let w = World::public();
    w.makes("laptop", "a", Some("release"));
    let mut c = w.open("laptop");
    let mut theirs = releases::list(&mut c, "garden").unwrap().remove(0);
    theirs.tag = "strange".into();
    let stranger = commonty_storage::keys::FileDeviceKey::from_secret([7; 32]);
    let bytes = commonty_git::signed::encode(&theirs, &stranger).unwrap();
    let name = record::hex(&record::id_of(&bytes));
    let put = |name: &str, bytes: &[u8]| {
        for b in ["box1", "box2"] {
            std::fs::write(w.p(b).join("git/pub/garden/releases").join(name), bytes).unwrap();
        }
    };
    put(&name, &bytes);
    let junk = b"nothing of anyone's";
    put(&record::hex(&record::id_of(junk)), junk);
    let mut newer: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    newer["body"] = "{\"of\":\"a later version\"}".into();
    let newer = newer.to_string();
    let later = record::hex(&record::id_of(newer.as_bytes()));
    put(&later, newer.as_bytes());
    let damaged = "a".repeat(64);
    put(&damaged, b"not what its name says");
    let f = repo::Fresh::sync(&mut c, 0);
    let e = repo::move_to(&mut c, "garden", false, &f).unwrap_err();
    assert!(e.contains("cannot be read") && e.contains("or go on without what is missing") && e.contains(&damaged[..12]) && e.contains(&later[..12]) && !e.contains("strange"), "{e}");
    assert!(!e.contains(&record::hex(&record::id_of(junk))[..12]), "{e}");
    let f = repo::Fresh::sync(&mut c, 0);
    assert!(releases::delete(&mut c, "garden", "a", &f).unwrap_err().contains("nothing was changed"));
    let f = repo::Fresh::sync(&mut c, 0);
    repo::move_to_with(&mut c, "garden", false, &f, true).unwrap();
    let kept = releases::list(&mut c, "garden").unwrap().remove(0);
    releases::asset(&mut c, "garden", &kept.tag, "tool.bin", &w.p("back")).unwrap();
}

// What an older push left is held where a newer one that counts has its
// commits: that a device left stops nothing then
#[test]
fn an_older_push_that_a_newer_one_holds_stops_nothing() {
    let w = World::public();
    let theirs = w.push("phone", "main", "two");
    w.push("laptop", "main", "three");
    w.leaves("phone", "laptop");
    let mut c = w.open("laptop");
    let f = repo::Fresh::sync(&mut c, 0);
    repo::move_to(&mut c, "garden", false, &f).unwrap();
    repo::area(&mut c, "garden", false).lfs_get(&theirs, 3, &w.p("back")).unwrap();
    assert_eq!(std::fs::read(w.p("back")).unwrap(), b"two");
}

// Each kind of deletion, of a thing whose files a record that does not
// count may name too
#[test]
fn nothing_is_deleted_while_a_record_does_not_count() {
    for public in [true, false] {
        let w = if public { World::public() } else { World::new() };
        w.push("laptop", "main", "two");
        w.makes("laptop", "b", None);
        // the same files, held by a release of the phone's
        let mut c = w.open("phone");
        c.sync().unwrap();
        let shared: Vec<releases::Asset> = {
            let mut all = vec![releases::list(&mut c, "garden").unwrap()[0].assets[0].clone()];
            let k = caches::list(&mut c, "garden").unwrap().remove(0);
            all.push(releases::Asset { name: "cache".into(), oid: k.oid, size: k.size });
            let p = packages::list(&mut c, "garden").unwrap().remove(0).files.remove(0);
            all.push(releases::Asset { name: "package".into(), oid: p.oid, size: p.size });
            let r = ci::runs(&mut c, "garden").unwrap()["run-b"].outputs[0].clone();
            all.push(releases::Asset { name: "log".into(), oid: r.oid, size: r.size });
            all
        };
        for (i, a) in shared.iter().enumerate() {
            w.release(&mut c, &format!("theirs-{i}"), a.clone());
        }
        c.sync().unwrap();
        drop(c);
        w.leaves("phone", "laptop");
        let mut c = w.open("laptop");
        let f = repo::Fresh::sync(&mut c, 0);
        let said = [
            releases::delete(&mut c, "garden", "b", &f),
            caches::delete(&mut c, "garden", &|_| true, &f).map(|_| ()),
            packages::delete(&mut c, "garden", "pypi", "seed-b", "1.0", &f),
            ci::delete(&mut c, "garden", "run-b", &f),
        ];
        for a in &shared {
            repo::area(&mut c, "garden", public).lfs_get(&a.oid, a.size, &w.p("back")).unwrap_or_else(|e| panic!("public {public}: {} is gone: {e}", a.name));
        }
        for s in said {
            let e = s.expect_err("deleted");
            assert!(e.contains("nothing was changed") && e.contains("release theirs-"), "{e}");
        }
        assert_eq!(releases::list(&mut c, "garden").unwrap().len(), 1);
        assert!(!ci::runs(&mut c, "garden").unwrap()["run-b"].deleted);
    }
}

impl World {
    fn away(&self, b: &str) {
        std::fs::rename(self.p(b), self.p(&format!("{b}.away"))).unwrap();
    }
    fn back(&self, b: &str) {
        std::fs::rename(self.p(&format!("{b}.away")), self.p(b)).unwrap();
    }
    fn everywhere(&self, name: &str, bytes: &[u8]) {
        for b in ["box1", "box2"] {
            let p = self.p(b).join("git/pub/garden").join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
    }
}

// A box that does not say what it holds stops it like a record nobody gives
// back: a push that box alone took would be cleared unread when it is back
#[test]
fn a_box_that_is_away_is_not_taken_for_an_empty_one() {
    let w = World::public();
    w.makes("laptop", "b", None);
    let before = w.on_boxes();
    let only = w.push("laptop", "seeds", "on one box");
    for f in w.on_boxes() {
        if !before.contains(&f) && f.starts_with(w.p("box1")) { std::fs::remove_file(f).unwrap() }
    }
    w.away("box2");
    let mut c = w.open("laptop");
    let order = Arc::new(commonty_git_testing::MemoryOrder::default());
    let f = repo::Fresh::with(true, 0, Some(order.clone()));
    // (ordered, as the app has it: a box away stops no change by itself)
    {
        use commonty_git::order::Order;
        let id = repo::locate(&mut c, "garden").0.unwrap();
        order.order(&commonty_git::order::repo_hash(&c.owner(), "garden"), id.1.seq, &id.0, true).unwrap();
        order.migrated().unwrap();
    }
    let said = [
        repo::move_to(&mut c, "garden", false, &f).map(|_| ()),
        repo::rename(&mut c, "garden", "yard", &f).map(|_| ()),
        releases::delete(&mut c, "garden", "b", &f),
        caches::delete(&mut c, "garden", &|_| true, &f).map(|_| ()),
        packages::delete(&mut c, "garden", "pypi", "seed-b", "1.0", &f),
        ci::delete(&mut c, "garden", "run-b", &f),
    ];
    for s in said {
        let e = s.expect_err("a box is away");
        assert!(e.contains("nothing was changed") && e.contains("1 of your boxes does not answer"), "{e}");
    }
    drop(c);
    w.back("box2");
    let mut c = w.open("laptop");
    let f = repo::Fresh::sync(&mut c, 0);
    repo::move_to(&mut c, "garden", false, &f).unwrap();
    let (owner, signers) = (c.owner(), c.signers());
    let l = repo::Loaded::load(repo::area(&mut c, "garden", false).as_mut(), &owner, "garden", &signers);
    assert!(l.refs.contains_key("refs/heads/seeds"), "{:?}", l.refs.keys());
    repo::area(&mut c, "garden", false).lfs_get(&only, 10, &w.p("back")).unwrap();
}

// what happens on the boxes once going private is ordered
struct Meanwhile(commonty_git_testing::MemoryOrder, Box<dyn Fn() + Send + Sync>);
impl commonty_git::order::Order for Meanwhile {
    fn current(&self, repo: &[u8; 32]) -> Result<(Option<commonty_git::order::Head>, bool), String> { self.0.current(repo) }
    fn order(&self, repo: &[u8; 32], seq: u64, meta: &[u8; 32], public: bool) -> Result<commonty_git::order::Head, String> {
        let h = self.0.order(repo, seq, meta, public);
        (self.1)();
        h
    }
    fn migrated(&self) -> Result<(), String> { self.0.migrated() }
}

// What was read once goes along though no box gives it back a second time;
// what came since and cannot be read stops it before anything is cleared
#[test]
fn what_is_moved_is_what_was_read() {
    let w = World::public();
    w.push("laptop", "seeds", "two");
    w.makes("laptop", "b", None);
    let at: Vec<PathBuf> = ["box1", "box2"].iter().map(|b| w.p(b).join("git/pub/garden")).collect();
    let lost = at.clone();
    let order = Meanwhile(Default::default(), Box::new(move || {
        for b in &lost {
            for d in ["tips", "releases", "packages", "caches", "ci"] {
                std::fs::remove_dir_all(b.join(d)).unwrap();
            }
        }
    }));
    let mut c = w.open("laptop");
    let f = repo::Fresh::with(true, 0, Some(Arc::new(order)));
    repo::move_to(&mut c, "garden", false, &f).unwrap();
    let (owner, signers) = (c.owner(), c.signers());
    let l = repo::Loaded::load(repo::area(&mut c, "garden", false).as_mut(), &owner, "garden", &signers);
    assert_eq!(l.refs.keys().collect::<Vec<_>>(), ["refs/heads/main", "refs/heads/seeds"]);
    releases::asset(&mut c, "garden", "b", "tool.bin", &w.p("back")).unwrap();
    assert_eq!((packages::list(&mut c, "garden").unwrap().len(), caches::list(&mut c, "garden").unwrap().len(), ci::runs(&mut c, "garden").unwrap().len()), (1, 1, 1));

    let w = World::public();
    w.makes("laptop", "b", Some("release"));
    let to: Vec<PathBuf> = ["box1", "box2"].iter().map(|b| w.p(b).join("git/pub/garden/releases").join("a".repeat(64))).collect();
    let order = Meanwhile(Default::default(), Box::new(move || to.iter().for_each(|p| std::fs::write(p, b"damaged").unwrap())));
    let mut c = w.open("laptop");
    let f = repo::Fresh::with(true, 0, Some(Arc::new(order)));
    let e = repo::move_to(&mut c, "garden", false, &f).unwrap_err();
    assert!(e.contains("before anything was cleared") && e.contains("came meanwhile"), "{e}");
    releases::asset(&mut c, "garden", "b", "tool.bin", &w.p("back")).unwrap();
    repo::move_to_with(&mut c, "garden", false, &f, true).unwrap();
    releases::asset(&mut c, "garden", "b", "tool.bin", &w.p("back")).unwrap();
}

// Issues, pull requests and comments are not carried yet: a repository with
// some is not made private or renamed. Going public they stay, private
#[test]
fn a_repository_with_issues_stays_where_it_is() {
    let w = World::public();
    w.everywhere(&format!("talk/{}", "b".repeat(64)), b"an issue");
    let before = w.on_boxes();
    let mut c = w.open("laptop");
    let f = repo::Fresh::sync(&mut c, 0);
    for e in [repo::move_to_with(&mut c, "garden", false, &f, true).unwrap_err(), repo::rename(&mut c, "garden", "yard", &f).unwrap_err()] {
        assert!(e.contains("nothing was changed") && e.contains("issues, pull requests and comments"), "{e}");
    }
    assert_eq!(w.on_boxes(), before);
    let w = World::new();
    w.push("laptop", "main", "one");
    let mut c = w.open("laptop");
    c.put("git/garden/talk/x", b"an issue").unwrap();
    let f = repo::Fresh::sync(&mut c, 0);
    assert!(repo::rename(&mut c, "garden", "yard", &f).unwrap_err().contains("issues, pull requests and comments"));
    repo::move_to(&mut c, "garden", true, &f).unwrap();
    assert_eq!(c.get("git/garden/talk/x").unwrap(), b"an issue");
}
