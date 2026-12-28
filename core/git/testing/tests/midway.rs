// A repository made public on one device while another of the member's looks
// at it (git.md, Public and private): the other still holds the record that
// says private, and clears nothing the change has sent. Its own test binary:
// the order is the process's (commonty_git::order::set).
use commonty_git::app::{Action, Local};
use commonty_git::area::sha256_hex;
use commonty_git::order::{Head, Order};
use commonty_git::repo::{self, Fresh};
use commonty_git_testing::MemoryOrder;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

type Then = Box<dyn FnOnce() + Send>;

// The users service of a test, and what happens elsewhere once the box holds
// so many files in the clear in a folder (`lfs`, `packs`, `tips`, `meta`):
// where public Git is placed is asked after each write
#[derive(Default)]
struct Midway {
    order: MemoryOrder,
    then: Mutex<Option<(PathBuf, usize, Then)>>,
    // what happens elsewhere between the users service's answer that the
    // repository, on the box as public, is public, and its reaching this
    // device
    answered: Mutex<Option<(PathBuf, Then)>>,
    // what happens once a private record is ordered
    private: Mutex<Option<Then>>,
    // the boxes public Git is placed on, by name
    placed: Arc<Mutex<Option<Vec<String>>>>,
}

impl Midway {
    fn once(&self, top: &Path, dir: &str, n: usize, f: impl FnOnce() + Send + 'static) {
        self.once_in("garden", top, dir, n, f);
    }
    fn once_in(&self, repo: &str, top: &Path, dir: &str, n: usize, f: impl FnOnce() + Send + 'static) {
        *self.then.lock().unwrap() = Some((top.join("box/git/pub").join(repo).join(dir), n, Box::new(f)));
    }
    fn silent(&self, on: bool) {
        self.order.away.store(on, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Order for Midway {
    fn current(&self, repo: &[u8; 32]) -> Result<(Option<Head>, bool), String> {
        let said = self.order.current(repo);
        // the box has the record and the private copies are about to go
        let due = matches!(&said, Ok((Some(h), _)) if h.public).then(|| self.answered.lock().unwrap().take_if(|(d, _)| std::fs::read_dir(d).is_ok_and(|d| d.count() > 0))).flatten();
        if let Some((_, f)) = due {
            f();
        }
        said
    }
    fn order(&self, repo: &[u8; 32], seq: u64, meta: &[u8; 32], public: bool) -> Result<Head, String> {
        let r = self.order.order(repo, seq, meta, public);
        let due = (!public).then(|| self.private.lock().unwrap().take()).flatten();
        if let Some(f) = due {
            f();
        }
        r
    }
    fn migrated(&self) -> Result<(), String> {
        self.order.migrated()
    }
    fn placed(&self) -> Option<Vec<String>> {
        let due = self.then.lock().unwrap().take_if(|(d, n, _)| std::fs::read_dir(d).map_or(0, |d| d.count()) >= *n);
        if let Some((_, _, f)) = due {
            f();
        }
        self.placed.lock().unwrap().clone()
    }
}

struct World {
    tmp: TempDir,
    order: Arc<Midway>,
    // two large files: name (its SHA-256) and bytes
    large: Vec<(String, Vec<u8>)>,
    repo: &'static str,
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let o = std::process::Command::new("git").args(args).current_dir(cwd).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Ann").env("GIT_AUTHOR_EMAIL", "ann@example.org").env("GIT_COMMITTER_NAME", "Ann").env("GIT_COMMITTER_EMAIL", "ann@example.org")
        .output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

// ann's laptop and phone on one box, and her private repository "garden"
// with two large files
fn world() -> World {
    world_of("garden")
}

fn world_of(repo: &'static str) -> World {
    let tmp = TempDir::new().unwrap();
    let p = |s: &str| tmp.path().join(s);
    let (mut c, _) = Client::init(&p("laptop"), "laptop").unwrap();
    c.add_box(&p("box"), "r", "h", "box").unwrap();
    c.sync().unwrap();
    let order = Arc::new(Midway::default());
    commonty_git::order::set(&c.owner(), Some(order.clone()));

    let store: Arc<dyn PieceStore> = Arc::new(DirStore::open(&p("box")).unwrap());
    let path = std::fs::canonicalize(p("box")).unwrap().to_string_lossy().into_owned();
    let place = u64::from_le_bytes(blake3::hash(path.as_bytes()).as_bytes()[..8].try_into().unwrap());
    let rec = BoxRec { place, path, region: "r".into(), home: "h".into(), name: "box".into() };
    let code = request_join(&p("phone"), "phone", store.clone(), &rec).unwrap();
    c.approve(&code).unwrap();
    let (mut phone, _) = finish_join(&p("phone"), store).unwrap();
    phone.add_box(&p("box"), "r", "h", "box").unwrap();
    phone.sync().unwrap();
    c.sync().unwrap();

    let large: Vec<(String, Vec<u8>)> = [b"a large model\n".repeat(900), b"another one\n".repeat(700)].into_iter().map(|b| (sha256_hex(&b), b)).collect();
    std::fs::create_dir_all(p("a")).unwrap();
    git(&p("a"), &["init", "-q", "-b", "main"]);
    for (i, (oid, b)) in large.iter().enumerate() {
        std::fs::write(p("a").join(format!("{i}.stl")), format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n", b.len())).unwrap();
    }
    git(&p("a"), &["add", "-A"]);
    git(&p("a"), &["commit", "-q", "-m", "models"]);
    let w = World { tmp, order, large, repo };
    w.pushed(&mut c);
    drop(c);
    w.look();
    w
}

impl World {
    fn p(&self, s: &str) -> PathBuf {
        self.tmp.path().join(s)
    }
    fn client(&self, device: &str) -> Client {
        commonty_git_testing::open(&self.p(device)).unwrap()
    }
    fn pushed(&self, c: &mut Client) {
        for (oid, b) in &self.large {
            let f = self.p("one");
            std::fs::write(&f, b).unwrap();
            repo::area(c, self.repo, false).lfs_put(oid, &f).unwrap();
        }
        let fresh = Fresh::sync(c, 0);
        let g = commonty_git::gitcli::Git { dir: Some(self.p("a/.git")) };
        let up = repo::Update { src: Some(git(&self.p("a"), &["rev-parse", "HEAD"])), dst: "refs/heads/main".into(), force: false };
        let (said, _) = repo::push(c, &g, self.repo, "ann", &[up], &Default::default(), &fresh, &self.p("laptop-git/seen"), &|_, _| true);
        for (r, e) in said {
            assert!(e.is_ok(), "{r}: {e:?}");
        }
        c.sync().unwrap();
        assert_eq!(repo::named_objects(c, self.repo).unwrap().len(), 2);
        assert!(!repo::locate(c, self.repo).1);
    }
    fn local(&self, device: &str) -> Local {
        Local::new(&self.p(&format!("{device}-git")), "ann")
    }
    fn public(&self, on: bool) -> Result<serde_json::Value, String> {
        self.local("laptop").run(&mut self.client("laptop"), Action::Visibility { repo: self.repo.into(), public: on, lose_missing: false })
    }
    // the phone looks at the repository afresh
    fn look(&self) {
        looked_at(self.tmp.path(), "phone", self.repo);
    }
    // the app closed at that point of going public: nothing after it runs
    fn closed_at(&self, dir: &str, n: usize) {
        self.order.once_in(self.repo, self.tmp.path(), dir, n, || std::panic::resume_unwind(Box::new("the app was closed")));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.public(true))).is_err(), "not closed at {dir}");
    }
    // the public files the box holds beside the records of what it is
    fn left(&self) -> [usize; 3] {
        ["packs", "tips", "lfs"].map(|d| std::fs::read_dir(self.p(format!("box/git/pub/{}", self.repo).as_str()).join(d)).map_or(0, |d| d.count()))
    }
    // the parts of large files the box holds in the clear
    fn in_the_clear(&self) -> usize {
        clear(self.tmp.path()).len()
    }
    fn is_public(&self, device: &str) -> bool {
        let mut c = self.client(device);
        c.sync().unwrap();
        repo::locate(&mut c, self.repo).1
    }
    // every large file, whole, from where the repository now is
    fn all_there(&self, device: &str) {
        let mut c = self.client(device);
        c.sync().unwrap();
        let public = repo::locate(&mut c, self.repo).1;
        for (oid, b) in &self.large {
            let f = self.p("back");
            repo::area(&mut c, self.repo, public).lfs_get(oid, b.len() as u64, &f).unwrap_or_else(|e| panic!("{device}, public {public}: {e}"));
            assert_eq!(&std::fs::read(&f).unwrap(), b);
        }
    }
}

fn look(top: &Path) {
    looked(top, "phone");
}

fn looked(top: &Path, device: &str) {
    looked_at(top, device, "garden");
}

fn looked_at(top: &Path, device: &str, repo: &str) {
    let mut c = commonty_git_testing::open(&top.join(device)).unwrap();
    let _ = c.sync();
    Local::new(&top.join(format!("{device}-git")), "ann").tidy(&mut c, repo).unwrap();
}

fn clear(top: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(top.join("box/git/pub/garden/lfs")).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

#[test]
fn a_look_in_the_middle_of_going_public_clears_nothing() {
    let w = world();
    let top = w.tmp.path().to_path_buf();
    // both large files are sent, the record that says public is not
    w.order.once(w.tmp.path(), "lfs", 2, move || {
        assert_eq!(clear(&top).len(), 2);
        look(&top);
    });
    w.public(true).unwrap();
    assert!(w.is_public("laptop") && w.is_public("phone"));
    w.all_there("laptop");
    w.all_there("phone");
}

#[test]
fn a_users_service_that_says_nothing_has_nothing_cleared() {
    let w = world();
    let top = w.tmp.path().to_path_buf();
    let o = w.order.clone();
    w.order.once(w.tmp.path(), "lfs", 1, move || {
        o.silent(true);
        look(&top);
        o.silent(false);
        assert_eq!(clear(&top).len(), 1);
    });
    w.public(true).unwrap();
    w.all_there("phone");
}

// What was sent is gone again before the change is through, whoever took it
// away: the private copies stay until each public one was read back whole,
// and what lacks is sent again
#[test]
fn private_copies_go_only_once_the_public_ones_are_there() {
    for (dir, n) in [("lfs", 2), ("packs", 1), ("tips", 1), ("meta", 1)] {
        let w = world();
        let top = w.tmp.path().to_path_buf();
        w.order.once(w.tmp.path(), dir, n, move || clear(&top).into_iter().for_each(|f| std::fs::remove_file(f).unwrap()));
        let r = w.public(true);
        assert!(r.is_ok(), "{dir}: {r:?}");
        w.all_there("laptop");
        w.all_there("phone");
    }
    // the box away for good once it all was sent: nothing is thrown away
    let w = world();
    let (from, to) = (w.p("box/git/pub"), w.p("aside"));
    w.order.once(w.tmp.path(), "packs", 1, move || {
        std::fs::rename(&from, &to).unwrap();
        std::fs::write(&from, b"no folder").unwrap();
    });
    assert!(w.public(true).is_err());
    std::fs::remove_file(w.p("box/git/pub")).unwrap();
    w.all_there("laptop");
}

// Private, and the users service says so: what a box kept of the public time
// goes, as before
#[test]
fn what_is_left_of_the_public_time_is_cleared() {
    let w = world();
    w.public(true).unwrap();
    let kept: Vec<(PathBuf, Vec<u8>)> = clear(w.tmp.path()).into_iter().map(|f| (f.clone(), std::fs::read(f).unwrap())).collect();
    assert_eq!(kept.len(), 2);
    w.public(false).unwrap();
    assert_eq!(w.in_the_clear(), 0);
    let again = || {
        std::fs::create_dir_all(w.p("box/git/pub/garden/lfs")).unwrap();
        kept.iter().for_each(|(f, b)| std::fs::write(f, b).unwrap());
    };
    again();
    w.order.silent(true);
    w.look();
    assert_eq!(w.in_the_clear(), 2);
    w.order.silent(false);
    w.look();
    assert_eq!(w.in_the_clear(), 0);
    w.all_there("phone");
}

// Going public fails once its packs are on the box and before the record is:
// the repository stays private, and a look, or choosing private, clears what
// was sent
#[test]
fn what_a_failed_change_sent_does_not_stay_in_the_clear() {
    let w = world();
    let (from, to) = (w.p("box/git/pub"), w.p("aside"));
    w.order.once(w.tmp.path(), "packs", 1, move || {
        std::fs::rename(&from, &to).unwrap();
        std::fs::write(&from, b"no folder").unwrap();
    });
    assert!(w.public(true).is_err());
    std::fs::remove_file(w.p("box/git/pub")).unwrap();
    std::fs::rename(w.p("aside"), w.p("box/git/pub")).unwrap();
    assert!(!w.is_public("laptop") && !w.is_public("phone"));
    let left = || ["packs", "tips", "lfs"].map(|d| std::fs::read_dir(w.p("box/git/pub/garden").join(d)).map_or(0, |d| d.count()));
    let after = left();
    w.look();
    let looked = left();
    let chosen = w.public(false).is_ok();
    assert_eq!((looked, left()), ([0; 3], [0; 3]), "left after the failure {after:?}, after a look, after choosing private (answered ok: {chosen})");
}

// The app is closed in the middle of going public: its next look undoes the
// change, or finishes it once the box has the record
#[test]
fn a_change_the_app_was_closed_in_is_undone_or_finished() {
    for dir in ["lfs", "packs", "tips"] {
        let w = world();
        w.closed_at(dir, 1);
        assert_ne!(w.left(), [0; 3]);
        // another device clears nothing by itself: it may still be running
        w.look();
        assert_ne!(w.left(), [0; 3], "{dir}");
        looked(w.tmp.path(), "laptop");
        assert_eq!(w.left(), [0; 3], "{dir}");
        assert!(!w.is_public("laptop") && !w.is_public("phone"));
        w.all_there("laptop");
        // and it goes public after all, chosen again
        w.public(true).unwrap();
        assert!(w.is_public("phone"));
        w.all_there("phone");
    }
    let w = world();
    w.closed_at("meta", 1);
    looked(w.tmp.path(), "laptop");
    assert!(w.is_public("laptop") && w.is_public("phone"));
    w.all_there("phone");
    let mut c = w.client("laptop");
    assert!(repo::area(&mut c, "garden", false).lfs_objects().is_empty() && repo::area(&mut c, "garden", false).packs().is_empty(), "the private copies are gone");
}

// Private chosen on the phone, whose laptop was closed part way and never
// came back: the users service says public, and no box has that record
#[test]
fn choosing_private_takes_back_a_change_that_never_came_through() {
    let w = world();
    w.closed_at("tips", 1);
    let phone = || w.local("phone").run(&mut w.client("phone"), Action::Visibility { repo: "garden".into(), public: false, lose_missing: false });
    w.order.silent(true);
    assert!(phone().is_err(), "nothing said, and files in the clear");
    w.order.silent(false);
    phone().unwrap();
    assert_eq!(w.left(), [0; 3]);
    looked(w.tmp.path(), "laptop");
    assert!(!w.is_public("laptop") && !w.is_public("phone"));
    w.all_there("laptop");
}

// Private chosen on the phone while the laptop still sends: it is private,
// nothing stays in the clear, and nothing is lost
#[test]
fn private_chosen_in_the_middle_of_going_public_wins() {
    for dir in ["lfs", "packs", "tips"] {
        let w = world();
        let top = w.tmp.path().to_path_buf();
        w.order.once(w.tmp.path(), dir, 1, move || {
            let mut c = commonty_git_testing::open(&top.join("phone")).unwrap();
            Local::new(&top.join("phone-git"), "ann").run(&mut c, Action::Visibility { repo: "garden".into(), public: false, lose_missing: false }).unwrap();
        });
        assert!(w.public(true).is_err(), "{dir}");
        looked(w.tmp.path(), "laptop");
        assert_eq!(w.left(), [0; 3], "{dir}");
        assert!(!w.is_public("laptop") && !w.is_public("phone"));
        w.all_there("laptop");
        w.all_there("phone");
    }
}

// A box takes the record that says public and the write is still told as
// failed: the repository is public, with every file
#[test]
fn a_record_taken_without_a_word_leaves_the_repository_whole() {
    let w = world();
    let mut c = w.client("laptop");
    c.add_box(&w.p("box2"), "r2", "h2", "box2").unwrap();
    c.sync().unwrap();
    drop(c);
    // public Git is placed on box2, which stops taking files before the
    // record comes: box has it, and the write says no box that counts took it
    let placed = w.order.placed.clone();
    let pubs = w.p("box2/git/pub");
    w.order.once(w.tmp.path(), "meta", 1, move || {
        std::fs::remove_dir_all(&pubs).ok();
        *placed.lock().unwrap() = Some(vec!["elsewhere".into(), "box2".into()]);
    });
    // the hook runs as the write of the record is counted
    let blocked = w.p("box2/git/pub/garden/meta");
    std::fs::create_dir_all(blocked.parent().unwrap()).unwrap();
    std::fs::write(&blocked, b"no folder").unwrap();
    let r = w.public(true);
    assert!(w.is_public("laptop"), "{r:?}");
    w.all_there("laptop");
    assert!(r.is_ok(), "{r:?}");
}

// The app closed once the private record is ordered and before anything
// moved: the next look makes it private, every file there and none in the clear
#[test]
fn going_private_goes_on_after_the_app_was_closed() {
    let w = world();
    w.public(true).unwrap();
    *w.order.private.lock().unwrap() = Some(Box::new(|| std::panic::resume_unwind(Box::new("the app was closed"))));
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.public(false))).is_err(), "not closed");
    w.all_there("phone");
    looked(w.tmp.path(), "laptop");
    assert!(!w.is_public("laptop") && !w.is_public("phone"));
    assert_eq!(w.left(), [0; 3]);
    w.all_there("laptop");
    w.all_there("phone");
}

// A repository named as a file is: a look finds what waits of it too
#[test]
fn a_name_with_a_dot_is_undone_as_any_other() {
    let w = world_of("site.js");
    w.closed_at("packs", 1);
    assert_ne!(w.left(), [0; 3]);
    looked_at(w.tmp.path(), "laptop", "site.js");
    assert_eq!(w.left(), [0; 3]);
    assert!(!w.is_public("laptop") && !w.is_public("phone"));
    w.all_there("laptop");
}

fn private(top: &Path, device: &str) -> Result<serde_json::Value, String> {
    let mut c = commonty_git_testing::open(&top.join(device)).unwrap();
    let _ = c.sync();
    Local::new(&top.join(format!("{device}-git")), "ann").run(&mut c, Action::Visibility { repo: "garden".into(), public: false, lose_missing: false })
}

fn private_and_whole(w: &World) {
    assert!(!w.is_public("laptop") && !w.is_public("phone"));
    assert_eq!(w.left(), [0; 3]);
    let mut c = w.client("phone");
    c.sync().unwrap();
    assert_eq!(repo::area(&mut c, "garden", false).packs().len(), 1);
    drop(c);
    w.all_there("laptop");
    w.all_there("phone");
}

// The laptop was told "public" and goes on to clear its private copies;
// before it does, private is chosen on the phone, from its first step to its
// last. What the laptop clears then is not what the phone keeps
#[test]
fn private_chosen_between_an_answer_and_what_is_cleared_on_it() {
    let w = world();
    let top = w.tmp.path().to_path_buf();
    *w.order.answered.lock().unwrap() = Some((w.p("box/git/pub/garden/meta"), Box::new(move || {
        private(&top, "phone").unwrap();
    })));
    let _ = w.public(true);
    assert!(w.order.answered.lock().unwrap().is_none(), "never asked");
    private_and_whole(&w);
}

// The same, the laptop clearing its private copies, and the boxes having
// that, once the phone has ordered private and before it copies: what lacks
// comes back before the public files go
#[test]
fn private_copies_cleared_while_private_is_chosen_come_back() {
    let w = world();
    let top = w.tmp.path().to_path_buf();
    let (told, is_told) = std::sync::mpsc::channel::<()>();
    let (go, may_go) = std::sync::mpsc::channel::<()>();
    *w.order.answered.lock().unwrap() = Some((w.p("box/git/pub/garden/meta"), Box::new(move || {
        told.send(()).unwrap();
        may_go.recv().unwrap();
    })));
    let w = &w;
    let took = std::thread::scope(|s| {
        let laptop = s.spawn(move || { let _ = w.public(true); });
        is_told.recv().unwrap();
        let (done, is_done) = std::sync::mpsc::channel::<()>();
        *w.order.private.lock().unwrap() = Some(Box::new(move || {
            go.send(()).unwrap();
            is_done.recv().unwrap();
        }));
        s.spawn(move || { laptop.join().unwrap(); done.send(()).unwrap(); });
        let began = std::time::Instant::now();
        private(&top, "phone").unwrap();
        began.elapsed()
    });
    private_and_whole(w);
    // as long as what the laptop was told may stand
    assert!(took >= std::time::Duration::from_secs(2), "{took:?}");
}
