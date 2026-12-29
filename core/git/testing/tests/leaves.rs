// What a device stored before it left the account: while a record of it does
// not count here, nothing is moved or deleted that it may name (git.md, Public
// and private). In this process, two devices of one owner and two boxes.
use commonty_git::{caches, ci, environments, left_out, packages, record, releases, repo, secrets};
use commonty_git::talk::{Body, Field, Set};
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
        let (mut c, key) = Client::init(&w.p("laptop"), "laptop").unwrap();
        std::fs::write(w.p("key"), key).unwrap();
        w.boxes(&mut c);
        drop(c);
        w.joins("phone", "laptop", "box1");
        w.open("laptop").sync().unwrap();
        w.git(&["init", "-q", "-b", "main"]);
        w
    }
    // a new device, approved by one there, by way of a box
    fn joins(&self, device: &str, by: &str, at: &str) {
        let dir = std::fs::canonicalize(self.p(at)).unwrap();
        let path = dir.to_string_lossy().into_owned();
        let place = u64::from_le_bytes(blake3::hash(path.as_bytes()).as_bytes()[..8].try_into().unwrap());
        let store: Arc<dyn PieceStore> = Arc::new(DirStore::open(&dir).unwrap());
        let i = &at[3..].parse::<usize>().unwrap() - 1;
        let rec = BoxRec { place, path, region: format!("r{i}"), home: format!("h{i}"), name: at.into() };
        let code = request_join(&self.p(device), device, store.clone(), &rec).unwrap();
        self.open(by).approve(&code).unwrap();
        let (mut c, _) = finish_join(&self.p(device), store).unwrap();
        self.boxes(&mut c);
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
        for (i, b) in ["box1", "box2"].iter().enumerate().filter(|(_, b)| !self.p(&format!("{b}.away")).exists()) {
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

// someone else, and the id of their repository
const THEM: [u8; 32] = [5; 32];
const RID: [u8; 16] = [6; 16];

struct Numbers(Arc<dyn commonty_storage::keys::DeviceKey>);
impl commonty_git::talk::Counter for Numbers {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        Ok((1, self.0.sign(&commonty_git::talk::number_message(rid, 1, subject))))
    }
}

// Every kind of record of the repository that counts for a device which has
// seen nothing of it before
impl World {
    fn all_of(&self, device: &str) {
        self.push(device, "main", "one");
        self.makes(device, "a", None);
        let mut c = self.open(device);
        let f = repo::Fresh::sync(&mut c, 0);
        secrets::set(&mut c, "garden", "TOKEN", "value", &[], &[], 1).unwrap();
        environments::set(&mut c, "garden", environments::Environment { name: "live".into(), branches: vec![], approve: false }, &f).unwrap();
        self.does(&mut c, serde_json::json!({ "do": "newIssue", "repo": "garden", "title": "Which beans", "body": "" }));
        // and to someone else's repository
        let star = [Body::Set(Set { thread: 0, field: Field::Star, key: vec![], seq: 1, value: vec![1] })];
        let b = commonty_git::talk::seal(&RID, &c.owner(), false, c.device_key().as_ref(), 1, None, &star).unwrap();
        commonty_git::talk::store(&mut c, "orchard", &commonty_git::talk::Place::Theirs { owner: THEM }, &b).unwrap();
        c.sync().unwrap();
    }
    // what the app does
    fn does(&self, c: &mut Client, action: serde_json::Value) -> serde_json::Value {
        let names: Arc<dyn commonty_storage::keys::DeviceKey> = Arc::new(commonty_storage::keys::FileDeviceKey::from_secret([7; 32]));
        let key = names.public();
        commonty_git::app::Local::new(&self.p("app-git"), "ann").with_counter(Arc::new(Numbers(names)), Some(key)).run(c, serde_json::from_value(action).unwrap()).unwrap()
    }
    fn counts(&self, device: &str) -> Vec<&'static str> {
        let mut c = self.open(device);
        c.sync().unwrap();
        let (meta, public) = repo::locate(&mut c, "garden");
        let (owner, signers) = (c.owner(), commonty_git::storage::Storage::signers(&c));
        let refs = repo::Loaded::load(repo::area(&mut c, "garden", public).as_mut(), &owner, "garden", &signers).refs;
        let there = meta.is_some();
        let issues = there && self.does(&mut c, serde_json::json!({ "do": "issues", "repo": "garden", "kind": "issue" }))["items"].as_array().is_some_and(|i| i.len() == 1);
        [
            ("repository", there),
            ("issue", issues),
            ("branch", refs.contains_key("refs/heads/main")),
            ("release", releases::list(&mut c, "garden").is_ok_and(|r| r.len() == 1)),
            ("package", packages::list(&mut c, "garden").is_ok_and(|r| r.len() == 1)),
            ("cache", caches::list(&mut c, "garden").is_ok_and(|r| r.len() == 1)),
            ("run", ci::runs(&mut c, "garden").is_ok_and(|r| r.len() == 1)),
            ("secret", secrets::list(&mut c, "garden").is_ok_and(|r| r.len() == 1)),
            ("star elsewhere", {
                let stores = commonty_git::area::Public::of(&c, "orchard").stores;
                let (me, signers) = (c.owner(), commonty_git::storage::Storage::signers(&c));
                let theirs = commonty_git::talk::batches(&mut commonty_git::area::Public::at(stores, &commonty_git::talk::theirs(&THEM, "orchard")));
                theirs.len() == 1 && commonty_git::talk::open(&theirs[0].1, &RID, &me, &|_| signers.clone()).is_ok()
            }),
            ("environment", environments::get(&mut c, "garden", "live").is_ok_and(|e| e.is_some())),
        ]
        .into_iter()
        .filter_map(|(n, there)| there.then_some(n))
        .collect()
    }
    fn leaves_well(&self, device: &str, by: &str) {
        self.leaves(device, by);
        assert_eq!(self.writes_down(by), Vec::<String>::new());
    }
    fn phone_key(&self) -> [u8; 32] {
        self.open("laptop").left_waiting("git").unwrap()[0].device
    }
    // what the app does after a sync; what it asks about
    fn writes_down(&self, on: &str) -> Vec<String> {
        let mut c = self.open(on);
        let waiting = c.left_waiting("git").unwrap();
        let judged = left_out::judge(&c, &waiting, &|_| false);
        left_out::write_down(&mut c, &judged).unwrap();
        c.sync().unwrap();
        judged.into_iter().flat_map(|j| j.ask.into_values()).collect()
    }
    // the ways a phone leaves the account; the device that looks afterwards
    fn removed(&self, way: &str) -> &'static str {
        let key = std::fs::read_to_string(self.p("key")).unwrap();
        match way {
            "by another device" => {
                self.leaves_well("phone", "laptop");
                "laptop"
            }
            // the same phone under a new key, which takes the old one off
            "by itself under a new key" => {
                self.joins("phone again", "laptop", "box1");
                self.leaves_well("phone", "phone again");
                "phone again"
            }
            // no other device is left: one set up with the recovery key
            "with the recovery key" => {
                let mut c = Client::recover(&self.p("new"), "new", &key).unwrap();
                self.boxes(&mut c);
                drop(c);
                self.leaves_well("phone", "new");
                self.leaves_well("laptop", "new");
                "new"
            }
            // each took the other off, on a box of its own: the account is
            // taken back with the recovery key
            "with the account taken back" => {
                self.away("box1");
                self.open("phone").revoke("laptop").unwrap();
                self.back("box1");
                self.away("box2");
                self.joins("tablet", "laptop", "box1");
                self.back("box2");
                let mut c = self.open("laptop");
                let root = commonty_storage::keys::Keys::from_recovery(&key).unwrap();
                let plan = c.plan_take_back().unwrap();
                assert_eq!(c.take_back(&root, &plan).unwrap().removed.len(), 1);
                c.sync().unwrap();
                drop(c);
                assert_eq!(self.writes_down("laptop"), Vec::<String>::new());
                "laptop"
            }
            // the device that wrote it down leaves in its turn
            "and then the one that took it off" => {
                self.joins("tablet", "laptop", "box1");
                self.leaves_well("phone", "laptop");
                self.leaves_well("laptop", "tablet");
                "tablet"
            }
            _ => unreachable!(),
        }
    }
}

const WAYS: [&str; 5] = ["by another device", "by itself under a new key", "with the recovery key", "with the account taken back", "and then the one that took it off"];

// A phone made the repository and everything in it, and left the account
fn all_stays(public: bool) {
    let mut lost = Vec::new();
    for way in WAYS {
        let w = World::new();
        w.all_of("phone");
        if public {
            let mut c = w.open("phone");
            let f = repo::Fresh::sync(&mut c, 0);
            repo::move_to(&mut c, "garden", true, &f).unwrap();
            c.sync().unwrap();
            // runs and issues from before stay private: one of each since
            w.does(&mut c, serde_json::json!({ "do": "newIssue", "repo": "garden", "title": "Which peas", "body": "" }));
            drop(c);
            w.makes("phone", "b", Some("run"));
        }
        let before = w.counts("laptop");
        assert_eq!(before.len(), 10, "{before:?}");
        let after = w.counts(w.removed(way));
        if after != before {
            lost.push(format!("{way}: {:?}", before.iter().filter(|k| !after.contains(k)).collect::<Vec<_>>()));
        }
    }
    assert!(lost.is_empty(), "public {public}, no longer there, {lost:#?}");
}

#[test]
fn a_private_repository_stays_as_it_is_when_a_device_leaves() {
    all_stays(false);
}

#[test]
fn a_public_repository_stays_as_it_is_when_a_device_leaves() {
    all_stays(true);
}

// What the key of a device that left signs afterwards counts for nothing,
// whatever date it has and wherever it is put, and neither does a line of its
// own; what it signed before, and the newest of it, stays
#[test]
fn a_device_that_left_adds_nothing() {
    let w = World::public();
    w.push("phone", "seeds", "two");
    w.makes("phone", "a", Some("release"));
    let key = w.open("phone").device_key();
    w.leaves_well("phone", "laptop");
    let mut c = w.open("laptop");
    let (owner, signers) = (c.owner(), commonty_git::storage::Storage::signers(&c));
    let mut a = repo::area(&mut c, "garden", true);
    let before = repo::Loaded::load(a.as_mut(), &owner, "garden", &signers);
    let theirs = before.refs["refs/heads/seeds"][0].1.clone();
    let mut later = theirs.clone();
    (later.seq, later.time, later.target) = (theirs.seq + 1, 1, None);
    let later = later.sign(key.as_ref()).encode();
    let mut release = commonty_git::signed::newest::<releases::Release>(a.as_mut(), &owner, "garden", &signers).remove("a").unwrap();
    (release.seq, release.deleted) = (release.seq + 1, true);
    let release = commonty_git::signed::encode(&release, key.as_ref()).unwrap();
    let id = |b: &[u8]| record::hex(&record::id_of(b));
    a.put_all(None, &[(format!("tips/{}", id(&later)), later.clone()), (format!("releases/{}", id(&release)), release.clone())]).unwrap();
    drop(a);
    let said = [record::id_of(&later), record::id_of(&release)].into_iter().collect();
    let line = commonty_storage::left::Line::sign(owner, key.public(), 3, &said, key.as_ref()).unwrap().encode();
    c.put(&format!(".commonty/left/{}/{}", record::hex(&key.public()), id(&line)), &line).unwrap();
    c.sync().unwrap();
    let signers = commonty_git::storage::Storage::signers(&c);
    let after = repo::Loaded::load(repo::area(&mut c, "garden", true).as_mut(), &owner, "garden", &signers);
    assert_eq!(after.refs.keys().collect::<Vec<_>>(), before.refs.keys().collect::<Vec<_>>());
    assert_eq!(after.refs["refs/heads/seeds"][0].1, theirs);
    assert_eq!(releases::list(&mut c, "garden").unwrap().len(), 1);
    // and with what counts known again, going private takes it along
    let f = repo::Fresh::sync(&mut c, 0);
    let e = repo::move_to(&mut c, "garden", false, &f).unwrap_err();
    assert!(e.contains("nothing was changed") && e.contains("release a"), "{e}");
}

// The line comes later, by a device that did not take it off: what two homes
// hold counts, and what one box alone has is asked about, not dropped
#[test]
fn a_late_line_takes_what_two_homes_hold_and_asks_about_the_rest() {
    let w = World::public();
    w.joins("tablet", "laptop", "box1");
    w.push("phone", "seeds", "two");
    let before = w.on_boxes();
    w.push("phone", "beans", "three");
    for f in w.on_boxes() {
        if !before.contains(&f) && f.starts_with(w.p("box1")) && f.parent().unwrap().ends_with("tips") { std::fs::remove_file(f).unwrap() }
    }
    w.leaves("phone", "laptop");
    w.open("tablet").sync().unwrap();
    for _ in 0..2 {
        assert_eq!(w.writes_down("tablet"), ["garden: branch beans"], "asked until it is answered");
    }
    let mut c = w.open("tablet");
    let (owner, signers) = (c.owner(), commonty_git::storage::Storage::signers(&c));
    let l = repo::Loaded::load(repo::area(&mut c, "garden", true).as_mut(), &owner, "garden", &signers);
    assert_eq!(l.refs.keys().collect::<Vec<_>>(), ["refs/heads/main", "refs/heads/seeds"]);
    drop(c);
    // the one that took it off had seen what the boxes named before
    assert_eq!(w.writes_down("laptop"), Vec::<String>::new());
    let mut c = w.open("laptop");
    let signers = commonty_git::storage::Storage::signers(&c);
    let l = repo::Loaded::load(repo::area(&mut c, "garden", true).as_mut(), &owner, "garden", &signers);
    assert_eq!(l.refs.len(), 3);
    assert!(c.left_waiting("git").unwrap().is_empty());
}

// A box that is away keeps nothing back: what is known counts at once, the
// rest once it answers
#[test]
fn a_box_away_holds_no_line_up() {
    let w = World::new();
    w.all_of("phone");
    let before = w.counts("laptop");
    w.leaves("phone", "laptop");
    w.away("box2");
    w.writes_down("laptop");
    assert_eq!(w.open("laptop").left_waiting("git").unwrap().len(), 1, "looked at again once the box is back");
    assert_eq!(w.counts("laptop"), before);
    w.back("box2");
    w.writes_down("laptop");
    assert!(w.open("laptop").left_waiting("git").unwrap().is_empty());
}

// Before its line is there, what a device that left had made is not written
// over by something new of the same name; afterwards it is replaced as ever
#[test]
fn nothing_new_takes_the_name_of_what_waits() {
    let w = World::new();
    w.all_of("phone");
    w.leaves("phone", "laptop");
    let stored = |w: &World| {
        let c = w.open("laptop");
        let mut all: Vec<(String, Vec<u8>)> = c.list_under("git/").into_iter().map(|l| (l.path, c.get(&l.name).unwrap())).collect();
        all.sort();
        all
    };
    let before = stored(&w);
    let mut c = w.open("laptop");
    let f = repo::Fresh::sync(&mut c, 0);
    let e = repo::create(&mut c, "Garden", "ann", "", false, &f).unwrap_err();
    assert!(e.contains("a device that has left"), "{e}");
    drop(c);
    assert_eq!(stored(&w), before);
    // the repository known again, and its secret and environment not yet
    let gone = w.phone_key();
    let mut c = w.open("laptop");
    let metas: std::collections::BTreeSet<[u8; 32]> = before.iter().filter(|(p, _)| p.contains("/meta/")).map(|(_, b)| record::id_of(b)).collect();
    c.keep_left(gone, &metas).unwrap();
    let f = repo::Fresh::sync(&mut c, 0);
    for e in [
        secrets::set(&mut c, "garden", "TOKEN", "new", &[], &[], 2).unwrap_err(),
        environments::set(&mut c, "garden", environments::Environment { name: "Live".into(), branches: vec![], approve: true }, &f).unwrap_err(),
    ] {
        assert!(e.contains("a device that has left"), "{e}");
    }
    drop(c);
    assert_eq!(stored(&w), before);
    w.writes_down("laptop");
    let mut c = w.open("laptop");
    let f = repo::Fresh::sync(&mut c, 0);
    secrets::set(&mut c, "garden", "TOKEN", "new", &[], &[], 2).unwrap();
    environments::set(&mut c, "garden", environments::Environment { name: "Live".into(), branches: vec![], approve: true }, &f).unwrap();
    assert!(environments::get(&mut c, "garden", "live").unwrap().unwrap().approve);
}

// For boxes and apps that do not know the line: the newest records of a
// public repository once more, by a device that is there. No branch moves,
// nothing is beside one, and it is done once
#[test]
fn a_public_repository_s_newest_records_are_signed_again() {
    let w = World::new();
    w.push("phone", "main", "one");
    w.push("phone", "beans", "two");
    let mut c = w.open("phone");
    let f = repo::Fresh::sync(&mut c, 0);
    repo::move_to(&mut c, "garden", true, &f).unwrap();
    c.sync().unwrap();
    drop(c);
    let read = |c: &Client, known: bool| {
        let mut signers = commonty_git::storage::Storage::signers(c);
        if !known {
            signers.left = Default::default();
        }
        let l = repo::Loaded::load(&mut commonty_git::area::Public::of(c, "garden"), &c.owner(), "garden", &signers);
        let times: Vec<u64> = l.refs.keys().filter_map(|r| l.head(r)).map(|(_, t)| t.time).collect();
        (l.meta.is_some(), l.listing(), times)
    };
    let before = read(&w.open("laptop"), false);
    assert_eq!(before.1.len(), 2, "{before:?}");
    w.leaves_well("phone", "laptop");
    let mut c = w.open("laptop");
    c.sync().unwrap();
    assert_eq!(read(&c, false), (false, vec![], vec![]));
    // not while a box is away
    w.away("box2");
    let mut without = w.open("laptop");
    let f = repo::Fresh::sync(&mut without, 0);
    assert_eq!(repo::say_again(&mut without, "garden", &f).unwrap(), 0);
    drop(without);
    w.back("box2");
    let mut c = w.open("laptop");
    c.sync().unwrap();
    let f = repo::Fresh::sync(&mut c, 0);
    assert_eq!(repo::say_again(&mut c, "garden", &f).unwrap(), 3);
    assert_eq!(read(&c, false), before);
    assert_eq!(read(&c, true), before);
    let f = repo::Fresh::sync(&mut c, 0);
    assert_eq!(repo::say_again(&mut c, "garden", &f).unwrap(), 0, "once");
}

// A device that left with nothing written down about it yet, and names that
// were made again since
impl World {
    fn leaves_unsaid(&self) {
        self.leaves("phone", "laptop");
        let _ = std::fs::remove_dir_all(self.p("laptop/left-waiting"));
    }
    fn goes(&self, device: &str, public: bool) {
        let mut c = self.open(device);
        let f = repo::Fresh::sync(&mut c, 0);
        repo::move_to(&mut c, "garden", public, &f).unwrap();
        c.sync().unwrap();
    }
    fn issue(&self, device: &str, title: &str) {
        let mut c = self.open(device);
        self.does(&mut c, serde_json::json!({ "do": "newIssue", "repo": "garden", "title": title, "body": "" }));
        c.sync().unwrap();
    }
    // what the laptop shows: how many repositories, whether public, the
    // branches with their commits, the issues
    fn shows(&self) -> (usize, bool, Vec<(String, String)>, Vec<String>) {
        let mut c = self.open("laptop");
        c.sync().unwrap();
        let (meta, public) = repo::locate(&mut c, "garden");
        if meta.is_none() {
            return Default::default();
        }
        let (owner, signers) = (c.owner(), commonty_git::storage::Storage::signers(&c));
        let branches = repo::Loaded::load(repo::area(&mut c, "garden", public).as_mut(), &owner, "garden", &signers).listing();
        let issues = self.does(&mut c, serde_json::json!({ "do": "issues", "repo": "garden", "kind": "issue" }));
        let issues = issues["items"].as_array().unwrap().iter().map(|i| i["title"].as_str().unwrap().to_string()).collect();
        (repo::list(&mut c).len(), public, branches, issues)
    }
    // every file stored of it, sealed or in the clear
    fn stored(&self) -> Vec<String> {
        let mut c = self.open("laptop");
        c.sync().unwrap();
        let sealed = c.list().into_iter().map(|l| l.path).filter(|p| p.starts_with("git/garden/"));
        sealed.chain(self.on_boxes().iter().map(|p| p.to_string_lossy().into_owned())).collect()
    }
    // a repository of the name a device had once, as made by one that knows
    // nothing of it
    fn anew(&self, device: &str, public: bool) {
        let mut c = self.open(device);
        let mut m = record::Meta::new(c.owner(), "garden", "ann");
        (m.public, m.seq, m.time) = (public, 1, repo::now() + 1);
        let b = m.sign(c.device_key().as_ref()).encode();
        let mut a = repo::area(&mut c, "garden", public);
        a.put_all(None, &[(format!("meta/{}", record::hex(&record::id_of(&b))), b)]).unwrap();
        a.done().unwrap();
        drop(a);
        c.sync().unwrap();
        drop(c);
        std::fs::remove_dir_all(self.p("src")).unwrap();
        self.git(&["init", "-q", "-b", "main"]);
        self.push(device, "main", "another");
        self.issue(device, "Which peas");
    }
    // a repository of the phone's, and after it left another of the same name;
    // with what was stored of the first
    fn made_again(old: bool, new: bool) -> (World, Vec<String>) {
        let w = World::new();
        w.push("phone", "main", "one");
        if old { w.goes("phone", true) }
        w.issue("phone", "Which beans");
        w.leaves_unsaid();
        let had = w.stored();
        w.anew("laptop", new);
        (w, had)
    }
    fn looks(&self) {
        let mut c = self.open("laptop");
        commonty_git::app::Local::new(&self.p("app-git"), "ann").tidy(&mut c, "garden").unwrap();
        c.sync().unwrap();
    }
}

/// All of it is there after the first look, whoever made it and whoever
/// pushed last
#[test]
fn what_a_device_that_left_had_made_is_all_there() {
    for public in [false, true] {
        for (maker, pusher) in [("phone", "laptop"), ("laptop", "phone"), ("phone", "phone"), ("laptop", "laptop")] {
            let w = World::new();
            w.push(maker, "main", "one");
            if public { w.goes(maker, true) }
            w.issue(maker, "Which beans");
            w.push(pusher, "main", "two");
            w.push(pusher, "seeds", "three");
            let before = w.shows();
            assert_eq!((before.0, before.1, before.2.len(), before.3.len()), (1, public, 2, 1));
            w.leaves_unsaid();
            assert_eq!(w.writes_down("laptop"), Vec::<String>::new());
            w.looks();
            assert_eq!(w.shows(), before, "public {public}, made on the {maker}, pushed on the {pusher}");
        }
    }
}

/// Made again under the name meanwhile: neither covers the other or is joined
/// with it, and nothing stored of either goes
#[test]
fn a_name_made_again_joins_and_clears_nothing() {
    for (old, new) in [(false, false), (true, true), (true, false), (false, true)] {
        let case = format!("before public {old}, now public {new}");
        let (w, had) = World::made_again(old, new);
        let shown = w.shows();
        assert_eq!((shown.0, shown.1, shown.2.len(), &shown.3), (1, new, 1, &vec!["Which peas".to_string()]), "{case}");
        for _ in 0..2 {
            assert_eq!(w.writes_down("laptop"), Vec::<String>::new(), "{case}");
            w.looks();
            assert_eq!(w.shows(), shown, "{case}");
            let now = w.stored();
            let gone: Vec<_> = had.iter().filter(|p| !now.contains(p)).collect();
            assert!(gone.is_empty(), "{case}: {gone:?}");
        }
        let c = w.open("laptop");
        let judged = left_out::judge(&c, &c.left_waiting("git").unwrap(), &|_| false);
        assert_eq!(judged[0].earlier.iter().collect::<Vec<_>>(), ["garden"], "{case}");
    }
}

/// A release of a device that left goes along when the repository goes private,
/// once it counts again; until then nothing of it moves
#[test]
fn a_release_goes_private_with_its_repository() {
    let w = World::public();
    w.makes("phone", "a", Some("release"));
    w.leaves_unsaid();
    let before = w.on_boxes();
    let mut c = w.open("laptop");
    let f = repo::Fresh::sync(&mut c, 0);
    assert!(repo::move_to(&mut c, "garden", false, &f).unwrap_err().contains("release a"));
    drop(c);
    assert_eq!(w.on_boxes(), before);
    assert_eq!(w.writes_down("laptop"), Vec::<String>::new());
    w.goes("laptop", false);
    w.looks();
    let mut c = w.open("laptop");
    let r = releases::list(&mut c, "garden").unwrap();
    assert_eq!((r.len(), repo::locate(&mut c, "garden").1), (1, false));
    let at = w.p("back");
    repo::area(&mut c, "garden", false).lfs_get(&r[0].assets[0].oid, r[0].assets[0].size, &at).unwrap();
    assert_eq!(std::fs::read_to_string(at).unwrap(), "release a");
}

/// What was moved is cleared on a box that was away, also after the device
/// that made it left
#[test]
fn a_public_copy_that_was_moved_is_cleared_when_its_maker_has_left() {
    let w = World::public();
    w.push("phone", "seeds", "two");
    w.makes("phone", "a", None);
    w.away("box2");
    let mut c = w.open("laptop");
    let f = repo::Fresh::sync(&mut c, 0);
    repo::move_to_with(&mut c, "garden", false, &f, true).unwrap();
    drop(c);
    w.leaves_unsaid();
    w.back("box2");
    let left = |w: &World| w.on_boxes().iter().filter(|p| ["tips", "packs", "lfs", "releases", "packages", "ci"].iter().any(|d| p.parent().unwrap().ends_with(d))).count();
    assert!(left(&w) > 0);
    w.looks();
    assert_eq!(left(&w), 0);
}

impl World {
    // the repository went private while box2 was away, which alone has what
    // `makes` made meanwhile
    fn only_on_box2(makes: impl Fn(&World)) -> World {
        let w = World::public();
        w.issue("laptop", "Which beans");
        let before = w.on_boxes();
        makes(&w);
        for f in w.on_boxes() {
            if !before.contains(&f) && f.starts_with(w.p("box1")) { std::fs::remove_file(f).unwrap() }
        }
        w.away("box2");
        let mut c = w.open("laptop");
        let f = repo::Fresh::sync(&mut c, 0);
        repo::move_to_with(&mut c, "garden", false, &f, true).unwrap();
        c.sync().unwrap();
        drop(c);
        w.back("box2");
        w
    }
    // what box2 has of it in the clear, but for its settings
    fn on_box2(&self) -> Vec<PathBuf> {
        self.on_boxes().into_iter().filter(|p| p.starts_with(self.p("box2")) && !p.parent().unwrap().ends_with("meta")).collect()
    }
    // the phone's settings changed, still in its name and not signed by it
    fn forged(&self, change: &dyn Fn(&mut record::Meta)) {
        let me = self.open("laptop").device_key().public();
        for b in ["box1", "box2"] {
            let at = self.p(b).join("git/pub/garden/meta");
            let phone = std::fs::read_dir(&at).unwrap().flatten().filter_map(|f| record::Meta::decode(&std::fs::read(f.path()).unwrap())).find(|m| m.signer != me).unwrap();
            let mut m = phone;
            change(&mut m);
            let bytes = m.encode();
            std::fs::write(at.join(record::hex(&record::id_of(&bytes))), bytes).unwrap();
        }
    }
}

/// Deleting the newer of two of one name says there is an earlier one, and
/// deletes nothing yet
#[test]
fn deleting_the_newer_one_names_the_earlier_one() {
    for (old, new) in [(false, false), (true, true), (true, false), (false, true)] {
        let case = format!("before public {old}, now public {new}");
        let (w, had) = World::made_again(old, new);
        let before = w.stored();
        let mut c = w.open("laptop");
        let said = repo::delete(&mut c, "garden").map(|_| ());
        c.sync().unwrap();
        drop(c);
        let now = w.stored();
        assert!(had.iter().all(|p| now.contains(p)), "{case}: the earlier one is gone");
        assert!(said.expect_err(&case).contains("earlier"), "{case}");
        assert_eq!(now, before, "{case}");
        assert_eq!(w.shows().0, 1, "{case}");
        let mut c = w.open("laptop");
        let f = repo::Fresh::sync(&mut c, 0);
        assert!(repo::rename(&mut c, "garden", "yard", &f).unwrap_err().contains("nothing was changed"), "{case}");
        assert!(repo::locate(&mut c, "yard").0.is_none(), "{case}");
        // the person said both; a box that was away removes them once it is back
        drop(c);
        w.away("box2");
        let mut c = w.open("laptop");
        assert_eq!(repo::delete_with(&mut c, "garden", true).unwrap().waiting, 1, "{case}");
        drop(c);
        w.back("box2");
        let mut c = w.open("laptop");
        repo::retry_purges(&mut c, &|_| Ok(0));
        drop(c);
        assert_eq!(w.stored(), Vec::<String>::new(), "{case}");
    }
}

/// A box that was away while the newer one was deleted has the earlier one
/// alone: it is not removed there
#[test]
fn a_box_that_was_away_keeps_the_earlier_one() {
    let (w, had) = World::made_again(true, false);
    for f in w.on_boxes() {
        if f.starts_with(w.p("box1")) { std::fs::remove_file(f).unwrap() }
    }
    w.away("box2");
    let mut c = w.open("laptop");
    for l in c.list().into_iter().filter(|l| l.path.starts_with("git/garden/meta/")) {
        let theirs = record::Meta::decode(&c.get(&l.name).unwrap()).is_some_and(|m| m.signer != c.device_key().public());
        if theirs { c.delete(&l.name).unwrap() }
    }
    repo::delete(&mut c, "garden").unwrap();
    drop(c);
    w.back("box2");
    let mut c = w.open("laptop");
    repo::retry_purges(&mut c, &|_| Ok(0));
    drop(c);
    let kept = || {
        let now = w.stored();
        let gone: Vec<_> = had.iter().filter(|p| p.contains("box2/") && !now.contains(p)).collect();
        assert!(gone.is_empty(), "{gone:?}");
    };
    kept();
    // it is not taken for the deleted one's later on, and is named
    let c = w.open("laptop");
    let judged = left_out::judge(&c, &c.left_waiting("git").unwrap(), &|_| false);
    assert_eq!(judged[0].earlier.iter().collect::<Vec<_>>(), ["garden"]);
    assert!(judged[0].stay.is_empty());
    drop(c);
    w.writes_down("laptop");
    let mut c = w.open("laptop");
    repo::retry_purges(&mut c, &|_| Ok(0));
    drop(c);
    kept();
    let mut c = w.open("laptop");
    // until the person says it goes too
    assert!(repo::delete(&mut c, "garden").is_err());
    assert_eq!(repo::delete_earlier(&mut c, "garden").unwrap().waiting, 0);
    drop(c);
    assert_eq!(w.stored(), Vec::<String>::new());
}

/// A box that does not say what it holds keeps what it has
#[test]
fn a_box_that_does_not_say_what_it_holds_keeps_it() {
    let w = World::only_on_box2(|w| w.makes("phone", "a", Some("release")));
    w.leaves_unsaid();
    let (at, aside) = (w.p("box2/git/pub/garden/releases"), w.p("aside"));
    std::fs::rename(&at, &aside).unwrap();
    std::fs::write(&at, b"no folder").unwrap();
    let had = w.on_box2();
    w.looks();
    assert_eq!(w.on_box2(), had);
    std::fs::remove_file(&at).unwrap();
    std::fs::rename(&aside, &at).unwrap();
    let had = w.on_box2();
    w.looks();
    assert_eq!(w.on_box2(), had);
}

/// A record nobody can read, and one of a later version, keep the copy
#[test]
fn a_record_that_is_not_understood_keeps_the_public_copy() {
    let newer = serde_json::json!({ "body": "{\"of\":\"a later version\"}", "signer": "00".repeat(32), "sig": "00".repeat(64) }).to_string().into_bytes();
    let of = |b: &[u8]| record::hex(&record::id_of(b));
    for (what, dir, name, bytes) in [
        ("damaged", "releases", "a".repeat(64), b"not what its name says".to_vec()),
        ("a later release", "releases", of(&newer), newer.clone()),
        ("a later run", "ci", of(b"CGR9 later"), b"CGR9 later".to_vec()),
        ("a later branch", "tips", of(b"CGT9 later"), b"CGT9 later".to_vec()),
        ("later settings", "meta", of(b"CGM9 later"), b"CGM9 later".to_vec()),
    ] {
        let w = World::only_on_box2(|_| ());
        w.leaves_unsaid();
        let at = w.p("box2/git/pub/garden").join(dir);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join(name), bytes).unwrap();
        let had = w.on_box2();
        assert!(!had.is_empty());
        w.looks();
        assert_eq!(w.on_box2(), had, "{what}");
    }
}

/// The same number is the same thing only where it says the same
#[test]
fn two_of_one_number_are_compared_by_what_they_say() {
    for kind in ["release", "run"] {
        for (same, stays) in [(true, false), (false, true)] {
            let w = World::only_on_box2(|w| w.makes("phone", "a", Some(kind)));
            if !same { w.git(&["commit", "-q", "--allow-empty", "-m", "another"]); }
            w.makes("laptop", "a", Some(kind));
            w.leaves_unsaid();
            let had = w.on_box2();
            w.looks();
            let now = w.on_box2();
            assert_eq!(now == had, stays, "{kind}, the same {same}");
            assert_eq!(now.is_empty(), !stays, "{kind}, the same {same}");
        }
    }
    // two of the phone's with one number, one of them known here
    let w = World::only_on_box2(|w| {
        w.makes("phone", "a", Some("release"));
        let mut c = w.open("phone");
        let other = releases::upload(&mut c, "garden", "tool.bin", &w.file("tool.bin", "another file")).unwrap();
        w.release(&mut c, "a", other);
        c.sync().unwrap();
    });
    w.makes("laptop", "a", Some("release"));
    w.leaves_unsaid();
    let had = w.on_box2();
    w.looks();
    assert_eq!(w.on_box2(), had);
}

/// A comment one box alone took goes along once that box is back, and the
/// copy is cleared after it, not before
#[test]
fn a_comment_one_box_took_goes_along_when_it_is_back() {
    for by in ["laptop", "phone"] {
        let w = World::only_on_box2(|w| {
            let mut c = w.open(by);
            w.does(&mut c, serde_json::json!({ "do": "comment", "repo": "garden", "number": 1, "text": "The brown ones" }));
            c.sync().unwrap();
        });
        let said = || {
            let mut c = w.open("laptop");
            c.sync().unwrap();
            w.does(&mut c, serde_json::json!({ "do": "issue", "repo": "garden", "number": 1 })).to_string().contains("The brown ones")
        };
        assert!(!said());
        w.leaves_unsaid();
        w.looks();
        if by == "phone" {
            // one home alone has it: the person is asked, and it stays there until then
            assert!(!w.on_box2().is_empty());
            let mut c = w.open("laptop");
            for j in left_out::judge(&c, &c.left_waiting("git").unwrap(), &|_| false) {
                assert_eq!(j.ask.values().collect::<Vec<_>>(), ["garden: comments"]);
                c.keep_left(j.waited.device, &j.ask.keys().copied().collect()).unwrap();
            }
            c.sync().unwrap();
        }
        w.looks();
        w.looks();
        assert!(said(), "by the {by}");
        assert_eq!(w.on_box2(), Vec::<PathBuf>::new(), "by the {by}");
    }
}

/// A record in a device's name it did not sign decides nothing: two stay two,
/// and one is not held back
#[test]
fn settings_nobody_signed_decide_nothing() {
    let (w, _) = World::made_again(true, true);
    let shown = w.shows();
    let mut c = w.open("laptop");
    let rid = repo::locate(&mut c, "garden").0.unwrap().1.rid;
    assert!(rid.is_some());
    drop(c);
    w.forged(&|m| m.rid = rid);
    w.writes_down("laptop");
    assert_eq!(w.shows(), shown);

    let w = World::new();
    w.push("phone", "main", "one");
    w.goes("phone", true);
    w.issue("phone", "Which beans");
    w.push("laptop", "main", "two");
    let mut c = w.open("laptop");
    let f = repo::Fresh::sync(&mut c, 0);
    repo::describe(&mut c, "garden", Some("Beans".into()), None, None, &f).unwrap();
    c.sync().unwrap();
    drop(c);
    let before = w.shows();
    w.leaves_unsaid();
    w.forged(&|m| m.rid = Some([9; 16]));
    w.writes_down("laptop");
    assert_eq!(w.shows(), before);
}

/// Settings that are listed and cannot be read leave it open which repository
/// the rest is of: nothing is joined
#[test]
fn settings_that_cannot_be_read_join_nothing() {
    let (w, _) = World::made_again(true, true);
    let shown = w.shows();
    let mut c = w.open("laptop");
    let me = c.device_key().public();
    let theirs = |b: &[u8]| record::Meta::decode(b).is_some_and(|m| m.signer != me);
    // (what stayed private as it went public)
    for l in c.list().into_iter().filter(|l| l.path.starts_with("git/garden/meta/")) {
        if theirs(&c.get(&l.name).unwrap()) { c.delete(&l.name).unwrap() }
    }
    c.sync().unwrap();
    drop(c);
    for b in ["box1", "box2"] {
        for f in std::fs::read_dir(w.p(b).join("git/pub/garden/meta")).unwrap().flatten() {
            if theirs(&std::fs::read(f.path()).unwrap()) { std::fs::write(f.path(), b"damaged").unwrap() }
        }
    }
    w.writes_down("laptop");
    assert_eq!(w.shows(), shown);
}

/// Settings nobody can read, or of a later version, leave it open whether there
/// is an earlier one: nothing is deleted or renamed until the person says so
#[test]
fn in_doubt_nothing_is_deleted_or_renamed() {
    for (what, bytes) in [("damaged", &b"not what its name says"[..]), ("later", b"CGM9 later")] {
        let w = World::public();
        let name = if what == "later" { record::hex(&record::id_of(bytes)) } else { "a".repeat(64) };
        for b in ["box1", "box2"] {
            std::fs::write(w.p(b).join("git/pub/garden/meta").join(&name), bytes).unwrap();
        }
        let before = w.stored();
        let mut c = w.open("laptop");
        let e = repo::delete(&mut c, "garden").map(|_| ()).expect_err(what);
        assert!(e.contains("cannot be told") && e.contains("nothing was deleted"), "{what}: {e}");
        let f = repo::Fresh::sync(&mut c, 0);
        let e = repo::rename(&mut c, "garden", "yard", &f).map(|_| ()).expect_err(what);
        assert!(e.contains("nothing was changed"), "{what}: {e}");
        drop(c);
        assert_eq!(w.stored(), before, "{what}");
        let mut c = w.open("laptop");
        repo::delete_with(&mut c, "garden", true).unwrap();
        drop(c);
        assert_eq!(w.stored(), Vec::<String>::new(), "{what}");
    }
}

/// The same on a box that was away while it was deleted
#[test]
fn in_doubt_a_box_that_was_away_removes_nothing() {
    for (what, bytes) in [("damaged", &b"not what its name says"[..]), ("later", b"CGM9 later")] {
        let w = World::public();
        w.away("box2");
        let mut c = w.open("laptop");
        assert_eq!(repo::delete(&mut c, "garden").unwrap().waiting, 1);
        drop(c);
        w.back("box2");
        let name = if what == "later" { record::hex(&record::id_of(bytes)) } else { "a".repeat(64) };
        std::fs::write(w.p("box2/git/pub/garden/meta").join(&name), bytes).unwrap();
        let had = w.on_box2();
        let mut c = w.open("laptop");
        repo::retry_purges(&mut c, &|_| Ok(0));
        assert_eq!(w.on_box2(), had, "{what}");
    }
}

/// Two devices that left each made one of the name: the id one of them shares
/// with the one there now says nothing of the other's
#[test]
fn one_shared_id_does_not_make_all_the_same() {
    for public in [false, true] {
        let w = World::new();
        w.push("phone", "main", "one");
        if public { w.goes("phone", true) }
        w.issue("phone", "Which beans");
        w.leaves_unsaid();
        w.joins("tablet", "laptop", "box1");
        w.anew("tablet", public);
        let mut c = w.open("laptop");
        let f = repo::Fresh::sync(&mut c, 0);
        repo::describe(&mut c, "garden", Some("Peas".into()), None, None, &f).unwrap();
        c.sync().unwrap();
        drop(c);
        let shown = w.shows();
        assert_eq!((shown.0, shown.1, shown.2.len(), &shown.3), (1, public, 1, &vec!["Which peas".to_string()]));
        w.leaves("tablet", "laptop");
        let _ = std::fs::remove_dir_all(w.p("laptop/left-waiting"));
        let had = w.stored();
        let mut c = w.open("laptop");
        assert!(repo::delete(&mut c, "garden").map(|_| ()).expect_err("deleted").contains("earlier"), "public {public}");
        drop(c);
        assert_eq!(w.stored(), had, "public {public}");
        assert_eq!(w.writes_down("laptop"), Vec::<String>::new());
        assert_eq!(w.shows(), shown, "public {public}: the tablet's is whole, the phone's not joined");
    }
}

/// Settings of another repository, put into this one's folder, say nothing here
#[test]
fn settings_of_another_folder_decide_nothing() {
    let (w, had) = World::made_again(true, true);
    let shown = w.shows();
    let c = w.open("laptop");
    let me = c.device_key();
    let at = |b: &str| w.p(b).join("git/pub/garden/meta");
    let mut m = std::fs::read_dir(at("box1")).unwrap().flatten().filter_map(|f| record::Meta::decode(&std::fs::read(f.path()).unwrap())).find(|m| m.signer != me.public() && m.rid.is_some()).unwrap();
    m.repo = "yard".into();
    let bytes = m.sign(me.as_ref()).encode();
    for b in ["box1", "box2"] {
        std::fs::write(at(b).join(record::hex(&record::id_of(&bytes))), &bytes).unwrap();
    }
    drop(c);
    let mut c = w.open("laptop");
    assert!(repo::delete(&mut c, "garden").map(|_| ()).expect_err("deleted").contains("earlier"));
    drop(c);
    let now = w.stored();
    assert!(had.iter().all(|p| now.contains(p)));
    w.writes_down("laptop");
    assert_eq!(w.shows(), shown);
}

/// While no box says all it holds the clean-up waits, and a comment of any
/// later version keeps the copy
#[test]
fn a_clean_up_waits_for_a_box_that_says_what_it_holds() {
    let w = World::only_on_box2(|_| ());
    let bytes = [&[7u8][..], &[1; 90]].concat();
    let at = w.p("box2/git/pub/garden/talk");
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join(record::hex(&record::id_of(&bytes))), &bytes).unwrap();
    let had = w.on_box2();
    w.looks();
    assert_eq!(w.on_box2(), had);
    for b in ["box1", "box2"] {
        let r = w.p(b).join("git/pub/garden/releases");
        let _ = std::fs::remove_dir_all(&r);
        std::fs::write(&r, b"no folder").unwrap();
    }
    let mut c = w.open("laptop");
    let m = repo::locate(&mut c, "garden").0.unwrap().1;
    let f = repo::Fresh::sync(&mut c, 0);
    repo::clean_public(&mut c, "garden", &m, &f).unwrap();
    assert_eq!(w.on_box2().len(), had.len() + 1);
}

impl World {
    // the newer of two of the name deleted while box2, which has the earlier
    // one, was away
    fn earlier_on_box2() -> World {
        let (w, _) = World::made_again(true, false);
        for f in w.on_boxes() {
            if f.starts_with(w.p("box1")) { std::fs::remove_file(f).unwrap() }
        }
        w.away("box2");
        let mut c = w.open("laptop");
        for l in c.list().into_iter().filter(|l| l.path.starts_with("git/garden/meta/")) {
            let theirs = record::Meta::decode(&c.get(&l.name).unwrap()).is_some_and(|m| m.signer != c.device_key().public());
            if theirs { c.delete(&l.name).unwrap() }
        }
        repo::delete(&mut c, "garden").unwrap();
        drop(c);
        w.back("box2");
        w
    }
    // the name in use again, by the app's own way
    fn makes_new(&self, device: &str, public: bool) {
        let mut c = self.open(device);
        c.sync().unwrap();
        let f = repo::Fresh::sync(&mut c, 0);
        repo::create(&mut c, "garden", "ann", "", public, &f).unwrap();
        c.sync().unwrap();
        drop(c);
        std::fs::remove_dir_all(self.p("src")).unwrap();
        // as the app forgets a deleted one
        for d in ["laptop", "tablet"] { let _ = std::fs::remove_dir_all(self.p(&format!("{d}-kept"))); }
        self.git(&["init", "-q", "-b", "main"]);
        self.push(device, "main", "third");
    }
    fn asks_to_delete_the_earlier(&self) -> Result<serde_json::Value, String> {
        let mut c = self.open("laptop");
        let action = serde_json::from_value(serde_json::json!({ "do": "deleteEarlier", "repo": "garden" })).map_err(|e| e.to_string())?;
        let r = commonty_git::app::Local::new(&self.p("app-git"), "ann").run(&mut c, action);
        c.sync().unwrap();
        r
    }
}

/// The yes to an earlier one a box still has is for that one alone: made again
/// meanwhile, the new one stays whole on every box
#[test]
fn deleting_the_earlier_one_never_touches_one_made_since() {
    for public in [false, true] {
        let w = World::earlier_on_box2();
        assert_eq!(repo::with_an_earlier_one(&mut w.open("laptop")).into_iter().collect::<Vec<_>>(), ["garden"]);
        w.makes_new("laptop", public);
        let (shown, stored) = (w.shows(), w.stored());
        assert_eq!((shown.0, shown.1, shown.2.len()), (1, public, 1));
        assert!(repo::with_an_earlier_one(&mut w.open("laptop")).is_empty(), "offered while the name is in use");
        assert!(w.asks_to_delete_the_earlier().unwrap_err().contains("in use again"), "public {public}");
        assert_eq!((w.shows(), w.stored()), (shown, stored), "public {public}");
    }
    // while it is not, the earlier one goes
    let w = World::earlier_on_box2();
    assert_eq!(w.asks_to_delete_the_earlier().unwrap()["waiting"], 0);
    assert_eq!(w.stored(), Vec::<String>::new());
    // and with nothing of it left there is nothing to do
    w.makes_new("laptop", false);
    let stored = w.stored();
    assert!(w.asks_to_delete_the_earlier().is_err());
    assert_eq!(w.stored(), stored);
}

/// A yes to both counts for that delete alone, not for a later one of the name
#[test]
fn a_yes_to_both_is_for_one_delete() {
    let (w, _) = World::made_again(true, false);
    w.away("box2");
    let mut c = w.open("laptop");
    assert_eq!(repo::delete_with(&mut c, "garden", true).unwrap().waiting, 1);
    drop(c);
    w.makes_new("laptop", false);
    let mut c = w.open("laptop");
    assert_eq!(repo::delete(&mut c, "garden").unwrap().waiting, 1);
    drop(c);
    w.back("box2");
    let had = w.on_box2();
    assert!(!had.is_empty());
    let mut c = w.open("laptop");
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert_eq!(w.on_box2(), had);
}

/// What a device wrote to the one made since is that one's, though a box still
/// has the earlier one
#[test]
fn what_was_written_to_the_one_made_since_stays_its_own() {
    for public in [false, true] {
        for maker in ["laptop", "tablet"] {
            let case = format!("public {public}, made on the {maker}");
            let w = World::earlier_on_box2();
            w.joins("tablet", "laptop", "box1");
            w.makes_new(maker, public);
            w.push("tablet", "seeds", "fourth");
            let shown = w.shows();
            assert_eq!((shown.0, shown.1, shown.2.len()), (1, public, 2), "{case}");
            let had = w.on_box2();
            w.leaves("tablet", "laptop");
            let _ = std::fs::remove_dir_all(w.p("laptop/left-waiting"));
            // public, only one home has it while the other has the earlier one
            let asked = w.writes_down("laptop");
            assert_eq!(asked.is_empty(), !public, "{case}: {asked:?}");
            let mut c = w.open("laptop");
            for j in left_out::judge(&c, &c.left_waiting("git").unwrap(), &|_| false) {
                c.keep_left(j.waited.device, &j.ask.keys().copied().collect()).unwrap();
            }
            drop(c);
            assert_eq!(w.shows(), shown, "{case}");
            let c = w.open("laptop");
            let judged = left_out::judge(&c, &c.left_waiting("git").unwrap(), &|_| false);
            assert!(judged.iter().any(|j| j.earlier.contains("garden")), "{case}: the earlier one is not named");
            drop(c);
            assert!(had.iter().all(|p| w.on_box2().contains(p)), "{case}");
        }
    }
}

/// Renamed without what cannot be read: whole under the new name, and the box
/// that has it keeps the old name's files
#[test]
fn renamed_in_doubt_the_box_keeps_what_it_has() {
    let w = World::public();
    std::fs::write(w.p("box2/git/pub/garden/meta").join("a".repeat(64)), b"not what its name says").unwrap();
    let before = w.shows();
    let had = w.on_box2();
    let mut c = w.open("laptop");
    let f = repo::Fresh::sync(&mut c, 0);
    assert!(repo::rename(&mut c, "garden", "yard", &f).is_err());
    let f = repo::Fresh::sync(&mut c, 0);
    repo::rename_with(&mut c, "garden", "yard", &f, true).unwrap();
    c.sync().unwrap();
    let (owner, signers) = (c.owner(), commonty_git::storage::Storage::signers(&c));
    let mut a = repo::area(&mut c, "yard", true);
    let l = repo::Loaded::load(a.as_mut(), &owner, "yard", &signers);
    assert_eq!(l.listing(), before.2);
    let packs = a.packs();
    assert!(!packs.is_empty());
    for p in packs { a.get_pack(&p).unwrap(); }
    let oid = commonty_git::area::sha256_hex(b"one");
    a.lfs_get(&oid, 3, &w.p("back")).unwrap();
    drop(a);
    assert!(repo::locate(&mut c, "garden").0.is_none());
    repo::retry_purges(&mut c, &|_| Ok(0));
    drop(c);
    let now = w.on_box2();
    assert!(had.iter().all(|p| now.contains(p)), "cleared");
}
