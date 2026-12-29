// A repository renamed, made public or made private keeps its issues,
// comments and rules (docs/design/git.md): stock git, two boxes that are
// directories.
use commonty_git::record::{hex, id_of, Meta, TipRecord};
use commonty_git::repo::{self, Fresh};
use commonty_git::storage::Storage;
use commonty_git::talk::{self, Place};
use commonty_git_core::collab::{Body, Field, Kind, Set};
use commonty_git_core::protect::{Enforcement, Rule, Ruleset, Target};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client, Listed};
use commonty_storage::keys::{DeviceKey, Key, Signers};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

struct World {
    t: tempfile::TempDir,
}

impl World {
    // "garden" with one commit, private, on two boxes
    fn new() -> World {
        let w = World { t: tempfile::tempdir().unwrap() };
        std::fs::create_dir_all(w.p("home")).unwrap();
        let (mut c, _) = Client::init(&w.p("laptop"), "laptop").unwrap();
        add_boxes(&w, &mut c);
        commonty_git::order::set(&c.owner(), Some(Arc::new(commonty_git_testing::MemoryOrder::default())));
        drop(c);
        w.ok(&["init", "-q", "-b", "main", "."]);
        w.commit("one");
        w.ok(&["remote", "add", "origin", "commonty://ann/garden"]);
        w.ok(&["push", "-q", "origin", "main"]);
        let mut c = w.synced("laptop");
        let fresh = Fresh::sync(&mut c, 0);
        repo::migrate(&mut c, &fresh).unwrap();
        w
    }
    fn p(&self, s: &str) -> PathBuf {
        self.t.path().join(s)
    }
    fn git(&self, args: &[&str]) -> (bool, String) {
        let mut path = std::env::var("PATH").unwrap_or_default();
        if let Some(b) = option_env!("CARGO_BIN_EXE_commonty-git-box") {
            path = format!("{}:{path}", Path::new(b).parent().unwrap().display());
        }
        std::fs::create_dir_all(self.p("w")).unwrap();
        let o = Command::new("git")
            .args(args)
            .current_dir(self.p("w"))
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.p("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Ann")
            .env("GIT_AUTHOR_EMAIL", "ann@example.org")
            .env("GIT_COMMITTER_NAME", "Ann")
            .env("GIT_COMMITTER_EMAIL", "ann@example.org")
            .env("COMMONTY_AGENT", commonty_git_testing::agent_for(&self.p("laptop"), "ann"))
            .output()
            .unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
    }
    fn ok(&self, args: &[&str]) -> String {
        let (ok, out) = self.git(args);
        assert!(ok, "git {args:?}: {out}");
        out
    }
    fn commit(&self, text: &str) -> String {
        std::fs::write(self.p("w").join("f.txt"), text).unwrap();
        self.ok(&["add", "-A"]);
        self.ok(&["commit", "-q", "-m", text]);
        self.ok(&["rev-parse", "HEAD"]).trim().to_string()
    }
    fn synced(&self, device: &str) -> Client {
        let mut c = commonty_git_testing::open(&self.p(device)).unwrap();
        c.sync().unwrap();
        c
    }
    fn away(&self, b: &str) {
        std::fs::rename(self.p(b), self.p(&format!("{b}.away"))).unwrap();
    }
    fn back(&self, b: &str) {
        std::fs::rename(self.p(&format!("{b}.away")), self.p(b)).unwrap();
    }
    fn set_public(&self, repo: &str, public: bool) -> Result<Meta, String> {
        let mut c = self.synced("laptop");
        let fresh = Fresh::sync(&mut c, 0);
        repo::move_to(&mut c, repo, public, &fresh)
    }
    fn rename(&self, repo: &str, to: &str) -> Result<Meta, String> {
        let mut c = self.synced("laptop");
        let fresh = Fresh::sync(&mut c, 0);
        let m = repo::rename(&mut c, repo, to, &fresh)?;
        self.ok(&["remote", "set-url", "origin", &format!("commonty://ann/{to}")]);
        Ok(m)
    }
}

fn add_boxes(w: &World, c: &mut Client) {
    for (i, b) in ["box1", "box2"].iter().enumerate() {
        c.add_box(&w.p(b), &format!("r{i}"), &format!("h{i}"), b).unwrap();
    }
    c.sync().unwrap();
}

fn second_device(w: &World) {
    let b1 = w.p("box1");
    let store: Arc<dyn PieceStore> = Arc::new(DirStore::open(&b1).unwrap());
    let path = std::fs::canonicalize(&b1).unwrap().to_string_lossy().into_owned();
    let place = u64::from_le_bytes(blake3::hash(path.as_bytes()).as_bytes()[..8].try_into().unwrap());
    let rec = BoxRec { place, path, region: "r0".into(), home: "h0".into(), name: "box1".into() };
    let code = request_join(&w.p("desktop"), "desktop", store.clone(), &rec).unwrap();
    Client::open(&w.p("laptop")).unwrap().approve(&code).unwrap();
    let (mut c, _) = finish_join(&w.p("desktop"), store).unwrap();
    add_boxes(w, &mut c);
    w.synced("laptop");
}

fn say(c: &mut dyn Storage, repo: &str, body: Body) -> String {
    let (owner, dk) = (c.owner(), c.device_key());
    let fresh = Fresh::sync(c, 0);
    let rid = talk::ensure_rid(c, repo, &fresh).unwrap();
    let (_, public) = repo::locate(c, repo);
    let b = talk::seal(&rid, &owner, true, dk.as_ref(), 10, None, &[body]).unwrap();
    hex(&talk::store(c, repo, &Place::Own { public }, &b).unwrap())
}

fn comment(text: &str) -> Body {
    Body::Comment { thread: 1, text: text.as_bytes().to_vec() }
}

fn rules() -> Body {
    let set = Ruleset { target: Target::Branch, enforcement: Enforcement::Active, include: vec![b"~DEFAULT_BRANCH".to_vec()], exclude: vec![], rules: vec![Rule::NonFastForward, Rule::Deletion], bypass: vec![] };
    Body::Set(Set { thread: 0, field: Field::Ruleset, key: b"main".to_vec(), seq: 1, value: set.encode() })
}

// the records a device finds where the repository is now
fn held(c: &mut dyn Storage, repo: &str) -> BTreeSet<String> {
    let (m, public) = repo::locate(c, repo);
    assert!(m.is_some(), "no {repo}");
    let ids = talk::batches(repo::area(c, repo, public).as_mut()).iter().map(|(id, _)| hex(id)).collect();
    ids
}

fn walk(d: &Path, out: &mut BTreeSet<PathBuf>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            walk(&e.path(), out);
        } else {
            out.insert(e.path());
        }
    }
}

// what the storage lists, and the boxes' public files
fn everything(w: &World) -> (BTreeSet<String>, BTreeSet<PathBuf>) {
    let mut files = BTreeSet::new();
    for b in ["box1", "box2"] {
        walk(&w.p(b).join("git"), &mut files);
    }
    (w.synced("laptop").list().into_iter().map(|l| l.path).collect(), files)
}

// the device, stopping at its nth write to storage and after, or unable to
// read one name
struct Stops {
    c: Client,
    left: usize,
    unread: Option<String>,
    // taken off the account
    removed: Option<u64>,
}

impl Stops {
    fn step(&mut self) -> Result<(), String> {
        self.left = self.left.checked_sub(1).ok_or("stopped")?;
        Ok(())
    }
}

impl Storage for Stops {
    fn owner(&self) -> Key { self.c.owner() }
    fn signers(&self) -> Signers { self.c.signers() }
    fn device_key(&self) -> Arc<dyn DeviceKey> { self.c.device_key() }
    fn dir(&self) -> &Path { self.c.dir() }
    fn boxes(&self) -> &[BoxRec] { Storage::boxes(&self.c) }
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> { self.c.store(place) }
    fn removed(&self, place: u64) -> bool { self.removed == Some(place) }
    fn list(&self) -> Vec<Listed> { self.c.list() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        if self.unread.as_deref().is_some_and(|u| name.contains(u)) {
            return Err("no box answers".into());
        }
        Storage::get(&self.c, name)
    }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        self.step()?;
        Storage::put(&mut self.c, name, data)
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        self.step()?;
        Storage::delete(&mut self.c, name)
    }
    fn sync(&mut self) -> Result<(), String> { Storage::sync(&mut self.c) }
    fn put_reader(&mut self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        self.step()?;
        Storage::put_reader(&mut self.c, name, r)
    }
    fn reader(&self, name: &str) -> Result<Box<dyn std::io::Read + '_>, String> { Storage::reader(&self.c, name) }
    fn on_boxes(&self, prefix: &str) -> bool { self.c.on_boxes(prefix) }
}

#[test]
fn issues_and_rules_come_along_and_count_from_the_first_push() {
    let w = World::new();
    let first = w.ok(&["rev-parse", "HEAD"]).trim().to_string();
    w.commit("two");
    w.ok(&["push", "-q", "origin", "main"]);
    let mut c = w.synced("laptop");
    let want: BTreeSet<String> = [say(&mut c, "garden", comment("Water them")), say(&mut c, "garden", rules())].into();
    drop(c);
    let check = |repo: &str, what: &str| {
        assert_eq!(held(&mut w.synced("laptop"), repo), want, "{what}");
        let (pushed, out) = w.git(&["push", "--force", "origin", &format!("{first}:refs/heads/main")]);
        assert!(!pushed && out.contains("protected branch"), "{what}: {out}");
        w.commit(what);
        w.ok(&["push", "-q", "origin", "main"]);
    };
    w.set_public("garden", true).unwrap();
    check("garden", "made public");
    w.set_public("garden", false).unwrap();
    check("garden", "made private");
    w.rename("garden", "beds").unwrap();
    check("beds", "renamed while private");
    w.set_public("beds", true).unwrap();
    w.rename("beds", "plots").unwrap();
    check("plots", "renamed while public");
    w.rename("plots", "garden").unwrap();
    check("garden", "its first name again");
    // nothing of it stays at the names it left
    let (listed, files) = everything(&w);
    assert!(!listed.iter().any(|n| n.starts_with("git/beds/") || n.starts_with("git/plots/")), "{listed:?}");
    assert!(!files.iter().any(|f| f.to_string_lossy().contains("/git/pub/beds/")), "{files:?}");
}

#[test]
fn a_record_that_does_not_read_stops_the_move_with_nothing_changed() {
    let w = World::new();
    let id = say(&mut w.synced("laptop"), "garden", comment("Water them"));
    let before = everything(&w);
    let mut s = Stops { c: w.synced("laptop"), left: usize::MAX, unread: Some(id.clone()), removed: None };
    let fresh = Fresh::sync(&mut s, 0);
    let e = repo::move_to(&mut s, "garden", true, &fresh).unwrap_err();
    assert!(e.contains("nothing was changed"), "{e}");
    let e = repo::rename(&mut s, "garden", "beds", &fresh).unwrap_err();
    assert!(e.contains("nothing was changed"), "{e}");
    drop(s);
    assert_eq!(everything(&w), before);

    // public: both boxes give other bytes
    w.set_public("garden", true).unwrap();
    let before = everything(&w);
    let at = |b: &str| w.p(b).join("git/pub/garden/talk").join(&id);
    let good = std::fs::read(at("box1")).unwrap();
    for b in ["box1", "box2"] {
        std::fs::write(at(b), b"other").unwrap();
    }
    let e = w.rename("garden", "beds").unwrap_err();
    assert!(e.contains("nothing was changed") && e.contains(&id), "{e}");
    assert_eq!(everything(&w), before);
    // it may be a rule: no push goes until it reads
    w.commit("two");
    let (pushed, out) = w.git(&["push", "origin", "main"]);
    assert!(!pushed && out.contains("rules cannot all be read") && out.contains(&id), "{out}");
    std::fs::write(at("box2"), &good).unwrap();
    w.ok(&["push", "-q", "origin", "main"]);
}

fn mode(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn public_files(w: &World, b: &str) -> Vec<String> {
    let at = w.p(b).join("git/pub/garden");
    let mut files = BTreeSet::new();
    walk(&at, &mut files);
    files.iter().map(|f| f.strip_prefix(&at).unwrap().to_string_lossy().into_owned()).filter(|f| !f.starts_with("meta/")).collect()
}

// Going private waits for no box: what one lists and does not give stays
// there, said by name, and only there
#[test]
fn a_box_that_lists_a_record_it_does_not_give_holds_back_only_that() {
    let w = World::new();
    let id = say(&mut w.synced("laptop"), "garden", comment("Water them"));
    w.set_public("garden", true).unwrap();
    let made_up = "ab".repeat(32);
    let at = w.p("box1/git/pub/garden/talk").join(&made_up);
    std::fs::write(&at, b"x").unwrap();
    mode(&at, 0);
    let pack = public_files(&w, "box1").into_iter().find(|f| f.starts_with("packs/")).unwrap();
    let versions = || DirStore::open(&w.p("box1")).unwrap().retained_versions_for_name(&format!("git/pub/garden/{pack}")).unwrap().len();
    // kept in a build with home-loss-protection
    println!("versions before: {}", versions());

    assert!(!w.set_public("garden", false).unwrap().public);
    let mut c = w.synced("laptop");
    assert_eq!(held(&mut c, "garden"), [id.clone()].into());
    assert!(!repo::locate(&mut c, "garden").1);
    assert_eq!(public_files(&w, "box1"), [format!("talk/{made_up}")]);
    assert!(public_files(&w, "box2").is_empty());
    assert_eq!(versions(), 0, "a version of the pack is still on the box");
    // a look at it later changes nothing, until it reads: a real one then
    // comes along
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert_eq!(public_files(&w, "box1").len(), 1);
    let (owner, dk) = (c.owner(), c.device_key());
    let fresh = Fresh::sync(&mut c, 0);
    let rid = talk::ensure_rid(&mut c, "garden", &fresh).unwrap();
    let late = talk::seal(&rid, &owner, true, dk.as_ref(), 12, None, &[comment("Late")]).unwrap();
    let real = hex(&id_of(&late));
    mode(&at, 0o600);
    std::fs::rename(&at, at.with_file_name(&real)).unwrap();
    std::fs::write(at.with_file_name(&real), &late).unwrap();
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert_eq!(held(&mut c, "garden"), [id, real].into());
    assert!(public_files(&w, "box1").is_empty());
}

#[test]
fn going_private_stops_the_boxes_first_and_goes_on_when_the_rest_reads() {
    use commonty_git_box::names::File as NameFile;
    use commonty_git_box::scan::{Scanner, Shared};
    let w = World::new();
    let head = w.ok(&["rev-parse", "HEAD"]).trim().to_string();
    let id = say(&mut w.synced("laptop"), "garden", comment("Water them"));
    w.set_public("garden", true).unwrap();
    std::fs::write(w.p("names"), format!("ann {}\n", hex(&w.synced("laptop").owner()))).unwrap();
    let shared = Arc::new(Shared::new(&w.p("state"), "https://git.example.org"));
    let mut s = Scanner::new(&w.p("box1"), shared.clone(), Box::new(NameFile::new(w.p("names")))).unwrap();
    s.scan();
    assert!(shared.entry("ann", "garden").is_some());
    let packs = |to: u32| {
        for b in ["box1", "box2"] {
            for f in public_files(&w, b).iter().filter(|f| f.starts_with("packs/")) {
                mode(&w.p(b).join("git/pub/garden").join(f), to);
            }
        }
    };
    let before = public_files(&w, "box1");
    packs(0);
    let e = w.set_public("garden", false).unwrap_err();
    assert!(e.contains("No box shows it") && e.contains("nothing of it was deleted"), "{e}");
    assert_eq!(public_files(&w, "box1"), before);
    s.scan();
    assert!(shared.entry("ann", "garden").is_none(), "still served");
    // what it holds is still found, and nothing is purged meanwhile
    let mut c = w.synced("laptop");
    assert_eq!(held(&mut c, "garden"), [id.clone()].into());
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert_eq!(public_files(&w, "box1"), before);
    drop(c);
    packs(0o600);
    // the app's next look ends it
    let app = commonty_git::app::Local::new(&w.p("laptop").join("agent-git"), "ann");
    app.tidy(&mut w.synced("laptop"), "garden").unwrap();
    let mut c = w.synced("laptop");
    assert!(!repo::locate(&mut c, "garden").1);
    assert_eq!(held(&mut c, "garden"), [id].into());
    assert!(public_files(&w, "box1").is_empty() && public_files(&w, "box2").is_empty());
    drop(c);
    assert!(w.ok(&["ls-remote", "origin", "refs/heads/main"]).starts_with(&head));
}

#[test]
fn a_move_cut_after_any_write_loses_nothing_and_ends_when_tried_again() {
    for renames in [true, false] {
        for left in 0.. {
            let w = World::new();
            let mut c = w.synced("laptop");
            let want: BTreeSet<String> = [say(&mut c, "garden", comment("Water them")), say(&mut c, "garden", rules())].into();
            drop(c);
            if !renames {
                w.set_public("garden", true).unwrap();
            }
            let mut s = Stops { c: w.synced("laptop"), left, unread: None, removed: None };
            let fresh = Fresh::sync(&mut s, 0);
            let done = if renames { repo::rename(&mut s, "garden", "beds", &fresh) } else { repo::move_to(&mut s, "garden", false, &fresh) }.is_ok();
            let whole = s.left > 0;
            drop(s);
            let mut c = w.synced("laptop");
            let there = repo::list(&mut c);
            assert!(!there.is_empty(), "unlisted, cut at {left}");
            for m in there {
                assert_eq!(held(&mut c, &m.repo), want, "{}, cut at {left}", m.repo);
            }
            // again, or finished by the next look
            repo::retry_purges(&mut c, &|_| Ok(0));
            let to = if renames { "beds" } else { "garden" };
            if !done {
                let fresh = Fresh::sync(&mut c, 0);
                if !renames {
                    repo::move_to(&mut c, "garden", false, &fresh).unwrap();
                } else if repo::locate(&mut c, "beds").0.is_none() {
                    repo::rename(&mut c, "garden", "beds", &fresh).unwrap();
                }
            }
            assert_eq!(held(&mut c, to), want, "cut at {left}, tried again");
            assert!(!repo::locate(&mut c, to).1);
            if done && whole {
                break;
            }
        }
    }
}

#[test]
fn an_issue_written_under_the_old_name_by_a_device_that_was_offline_comes_along() {
    let w = World::new();
    let first = say(&mut w.synced("laptop"), "garden", comment("Water them"));
    second_device(&w);
    let mut d = w.synced("desktop");
    let fresh = Fresh::sync(&mut d, 0);
    let rid = talk::ensure_rid(&mut d, "garden", &fresh).unwrap();
    let (owner, dk) = (d.owner(), d.device_key());
    let b = talk::seal(&rid, &owner, true, dk.as_ref(), 11, None, &[comment("From the desktop")]).unwrap();
    w.away("box1");
    w.away("box2");
    let late = hex(&talk::store(&mut d, "garden", &Place::Own { public: false }, &b).unwrap());
    drop(d);
    w.back("box1");
    w.back("box2");
    w.rename("garden", "beds").unwrap();
    w.rename("beds", "plots").unwrap();
    drop(w.synced("desktop"));
    let mut c = w.synced("laptop");
    repo::finish_deletes(&mut c);
    assert_eq!(held(&mut c, "plots"), [first, late].into());
    assert!(!c.list().iter().any(|l| l.path.starts_with("git/garden/") || l.path.contains("/left-")));
}

#[test]
fn a_record_only_a_box_that_was_away_has_comes_along_before_its_copy_goes() {
    for renames in [true, false] {
        let w = World::new();
        let first = say(&mut w.synced("laptop"), "garden", comment("Water them"));
        w.set_public("garden", true).unwrap();
        w.away("box1");
        let alone = say(&mut commonty_git_testing::open(&w.p("laptop")).unwrap(), "garden", comment("On one box"));
        w.back("box1");
        w.away("box2");
        let mut c = commonty_git_testing::open(&w.p("laptop")).unwrap();
        let fresh = Fresh::sync(&mut c, 0);
        let to = if renames { "beds" } else { "garden" };
        if renames {
            repo::rename(&mut c, "garden", "beds", &fresh).unwrap();
        } else {
            repo::move_to(&mut c, "garden", false, &fresh).unwrap();
        }
        assert_eq!(held(&mut c, to), [first.clone()].into());
        drop(c);
        w.back("box2");
        let mut c = w.synced("laptop");
        repo::retry_purges(&mut c, &|_| Ok(0));
        assert_eq!(held(&mut c, to), [first, alone].into(), "renamed: {renames}");
        assert!(!w.p("box2/git/pub/garden/talk").read_dir().is_ok_and(|mut d| d.next().is_some()), "still on the box");
    }
}

// the pull request and its reviews may be others' records, which a private
// repository does not have
#[test]
fn a_merged_pull_request_still_counts_after_a_move() {
    let w = World::new();
    w.set_public("garden", true).unwrap();
    say(&mut w.synced("laptop"), "garden", rules());
    w.commit("two");
    w.ok(&["push", "-q", "origin", "main"]);
    let merged = w.commit("three");
    w.ok(&["push", "-q", "origin", "main:refs/heads/beans"]);
    let mut c = w.synced("laptop");
    let (owner, signers, dk) = (c.owner(), c.signers(), c.device_key());
    {
        let mut a = repo::area(&mut c, "garden", true);
        let l = repo::Loaded::load(a.as_mut(), &owner, "garden", &signers);
        let (id, tip) = l.refs["refs/heads/main"].iter().max_by_key(|(_, t)| t.seq).unwrap().clone();
        assert!(!tip.protection.rules.is_empty());
        let mut next: TipRecord = tip;
        next.seq += 1;
        next.prev = Some(id);
        next.target = Some(merged.clone());
        next.protection.pull = 7;
        let b = next.sign(dk.as_ref()).encode();
        a.put_all(None, &[(format!("tips/{}", hex(&id_of(&b))), b)]).unwrap();
    }
    drop(c);
    let main = || w.ok(&["ls-remote", "origin", "refs/heads/main"]);
    assert!(main().starts_with(&merged), "public: {}", main());
    w.set_public("garden", false).unwrap();
    assert!(main().starts_with(&merged), "private: {}", main());
}

// A record nobody can read holds nothing up for good: the owner lets it go,
// by name, and no box can say so for them
#[test]
fn a_record_that_never_reads_is_let_go_by_its_owner_alone() {
    let w = World::new();
    let id = say(&mut w.synced("laptop"), "garden", comment("Water them"));
    w.set_public("garden", true).unwrap();
    let app = || commonty_git::app::Local::new(&w.p("laptop").join("agent-git"), "ann");
    let act = |a: serde_json::Value| app().run(&mut w.synced("laptop"), serde_json::from_value(a).unwrap()).unwrap();
    let (made_up, other) = ("ab".repeat(32), "cd".repeat(32));
    let at = w.p("box1/git/pub/garden/talk").join(&made_up);
    std::fs::write(&at, b"x").unwrap();
    // what a box writes is no such word
    for b in ["box1", "box2"] {
        std::fs::create_dir_all(w.p(b).join("git/.aside")).unwrap();
        std::fs::write(w.p(b).join("git/.aside").join(&made_up), b"").unwrap();
    }
    assert!(w.rename("garden", "beds").unwrap_err().contains(&made_up));
    let unread = json!({ "do": "unread", "repo": "garden" });
    assert_eq!(act(unread.clone()), json!({ "records": [made_up], "away": false }));
    // one that reads is never let go
    act(json!({ "do": "setAside", "repo": "garden", "ids": [id, other] }));
    assert_eq!(act(unread.clone())["records"], json!([made_up]));
    act(json!({ "do": "setAside", "repo": "garden", "ids": [made_up] }));
    assert_eq!(act(unread)["records"], json!([]));
    w.commit("two");
    w.ok(&["push", "-q", "origin", "main"]);
    w.rename("garden", "beds").unwrap();
    assert_eq!(held(&mut w.synced("laptop"), "beds"), [id].into());
    assert!(!at.exists());
}

#[test]
fn a_private_repository_s_leftover_goes_once_it_is_let_go() {
    let w = World::new();
    w.set_public("garden", true).unwrap();
    say(&mut w.synced("laptop"), "garden", comment("Water them"));
    let made_up = "ab".repeat(32);
    std::fs::write(w.p("box1/git/pub/garden/talk").join(&made_up), b"x").unwrap();
    w.set_public("garden", false).unwrap();
    let mut c = w.synced("laptop");
    assert_eq!(repo::unread(&mut c, "garden").unwrap(), (vec![made_up.clone()], false));
    repo::set_aside(&mut c, "garden", &[made_up]).unwrap();
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert!(public_files(&w, "box1").is_empty());
}

// a pull request's number is the pusher's own word
#[test]
fn naming_a_pull_request_passes_no_rule_that_needs_none() {
    for (forced, named) in [(true, true), (false, false)] {
        let w = World::new();
        let first = w.ok(&["rev-parse", "HEAD"]).trim().to_string();
        say(&mut w.synced("laptop"), "garden", rules());
        let second = w.commit("two");
        w.ok(&["push", "-q", "origin", "main"]);
        let third = w.commit("three");
        w.ok(&["push", "-q", "origin", "main:refs/heads/beans"]);
        let mut c = w.synced("laptop");
        let (owner, signers, dk) = (c.owner(), c.signers(), c.device_key());
        let mut a = repo::area(&mut c, "garden", false);
        let l = repo::Loaded::load(a.as_mut(), &owner, "garden", &signers);
        let (id, mut next) = l.refs["refs/heads/main"].iter().max_by_key(|(_, t)| t.seq).unwrap().clone();
        next.seq += 1;
        next.prev = Some(id);
        next.target = Some(if forced { first } else { third });
        next.force = forced;
        next.protection.pull = 7;
        if !named {
            next.protection.rules.clear();
        }
        let b = next.sign(dk.as_ref()).encode();
        a.put_all(None, &[(format!("tips/{}", hex(&id_of(&b))), b)]).unwrap();
        drop(a);
        drop(c);
        let main = w.ok(&["ls-remote", "origin", "refs/heads/main"]);
        assert!(main.starts_with(&second), "forced {forced}, named {named}: {main}");
    }
}

#[test]
fn the_newest_check_counts_whatever_name_the_repository_had() {
    use commonty_ci_workflow::checks::{Assignment, Check, Conclusion};
    let w = World::new();
    let runner = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
    let mut c = w.synced("laptop");
    let (signers, device) = (c.signers(), c.device_key());
    let commit = "c".repeat(40);
    let mut files = vec![("names/garden".to_string(), b"1".to_vec())];
    // a run's number says nothing about another name's
    for (name, job, run_id, issued, conclusion) in [
        ("garden", "test", 9, 10, Conclusion::Success),
        ("beds", "test", 1, 20, Conclusion::Failure),
        ("garden", "lint", 1, 40, Conclusion::Failure),
        ("beds", "lint", 9, 30, Conclusion::Success),
    ] {
        let a = Assignment { repository: format!("ann/{name}"), commit: commit.clone(), workflow: "ci.yml".into(), name: job.into(), run_id, attempt: 1, runner: hex(runner.verifying_key().as_bytes()), issued, assigner: String::new(), sig: String::new() };
        let a = a.sign_with(device.public(), &|m| device.sign(m)).unwrap();
        let b = serde_json::to_vec(&Check { assignment: a, event: "push".into(), conclusion, started: issued, finished: issued, sig: String::new() }.sign(&runner).unwrap()).unwrap();
        files.push((format!("checks/{}", hex(&id_of(&b))), b));
    }
    let mut a = repo::area(&mut c, "beds", false);
    a.put_all(None, &files).unwrap();
    let held = commonty_git::checks::Held::from_area(a.as_mut(), &signers, "ann/beds".into());
    let runs: Vec<(Vec<u8>, bool)> = held.runs(&commit, None).into_iter().map(|r| (r.name, r.passed)).collect();
    assert_eq!(runs, [(b"lint".to_vec(), false), (b"test".to_vec(), false)]);
}

#[test]
fn what_others_wrote_is_found_after_a_rename() {
    use commonty_git_box::names::File as NameFile;
    use commonty_git_box::scan::{Scanner, Shared};
    let w = World::new();
    let mut c = w.synced("laptop");
    let ann = c.owner();
    let fresh = Fresh::sync(&mut c, 0);
    let rid = talk::ensure_rid(&mut c, "garden", &fresh).unwrap();
    let counter = Numbers(ed25519_dalek::SigningKey::from_bytes(&[50; 32]));
    let issue = talk::numbered(&counter, &rid, &ann, Kind::Issue, "Slugs", "Many.", None).unwrap();
    let own = say(&mut c, "garden", Body::Open(issue));
    drop(c);
    w.set_public("garden", true).unwrap();
    let mut bc = bobs(&w);
    let (bob, bk) = (bc.owner(), bc.device_key());
    let b = talk::seal(&rid, &bob, false, bk.as_ref(), 11, None, &[comment("Here too")]).unwrap();
    let theirs = hex(&talk::store(&mut bc, "garden", &Place::Theirs { owner: ann }, &b).unwrap());
    std::fs::write(w.p("names"), format!("ann {}\nbob {}\n", hex(&ann), hex(&bob))).unwrap();

    w.rename("garden", "beds").unwrap();
    w.rename("beds", "plots").unwrap();
    let shared = Arc::new(Shared::new(&w.p("state"), "https://git.example.org"));
    let mut s = Scanner::new(&w.p("box1"), shared.clone(), Box::new(NameFile::new(w.p("names")))).unwrap();
    s.scan();
    let served = shared.served.read().unwrap();
    let e = served.repos.get(&("ann".to_string(), "plots".to_string())).expect("served");
    assert_eq!(e.talk.batches.iter().cloned().collect::<BTreeSet<_>>(), [own, theirs].into());
}

// another member's space on box1
fn bobs(w: &World) -> Client {
    let (mut c, _) = Client::init(&w.p("bob"), "phone").unwrap();
    let space = w.p("box1").join("o").join(hex(&c.owner()));
    std::fs::create_dir_all(&space).unwrap();
    c.add_box(&space, "r", "h", "box").unwrap();
    c.sync().unwrap();
    c
}

#[test]
fn a_star_given_before_a_rename_counts_and_is_taken_back_after_it() {
    use commonty_git_box::names::File as NameFile;
    use commonty_git_box::scan::{Scanner, Shared};
    let w = World::new();
    let mut c = w.synced("laptop");
    let ann = c.owner();
    let fresh = Fresh::sync(&mut c, 0);
    let rid = talk::ensure_rid(&mut c, "garden", &fresh).unwrap();
    drop(c);
    w.set_public("garden", true).unwrap();
    let mut bc = bobs(&w);
    let (bob, bk) = (bc.owner(), bc.device_key());
    std::fs::write(w.p("names"), format!("ann {}\nbob {}\n", hex(&ann), hex(&bob))).unwrap();
    let mut star = |repo: &str, seq: u64, value: u8| {
        let set = Body::Set(Set { thread: 0, field: Field::Star, key: vec![], seq, value: vec![value] });
        let b = talk::seal(&rid, &bob, false, bk.as_ref(), 10 + seq, None, &[set]).unwrap();
        talk::store(&mut bc, repo, &Place::Theirs { owner: ann }, &b).unwrap();
    };
    let shared = Arc::new(Shared::new(&w.p("state"), "https://git.example.org"));
    let mut s = Scanner::new(&w.p("box1"), shared.clone(), Box::new(NameFile::new(w.p("names")))).unwrap();
    let mut givers = |repo: &str| {
        s.scan();
        let served = shared.served.read().unwrap();
        let e = served.repos.get(&("ann".to_string(), repo.to_string())).expect("served");
        e.talk.shown.stars.iter().map(|s| s.who).collect::<Vec<_>>()
    };
    star("garden", 1, 1);
    assert_eq!(givers("garden"), [bob]);
    w.rename("garden", "beds").unwrap();
    assert_eq!(givers("beds"), [bob]);
    // a box that never served it under the old name finds the star too
    let fresh_box = Arc::new(Shared::new(&w.p("state2"), "https://git.example.org"));
    Scanner::new(&w.p("box1"), fresh_box.clone(), Box::new(NameFile::new(w.p("names")))).unwrap().scan();
    assert_eq!(fresh_box.served.read().unwrap().repos[&("ann".to_string(), "beds".to_string())].talk.shown.stars.len(), 1);
    star("beds", 2, 0);
    assert_eq!(givers("beds"), [] as [Key; 0]);
}

struct Numbers(ed25519_dalek::SigningKey);

impl talk::Counter for Numbers {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        use ed25519_dalek::Signer;
        Ok((1, self.0.sign(&commonty_git_core::collab::number_message(rid, 1, subject)).to_bytes()))
    }
}

// a batch only box2 has, which is then away
fn only_on_box2(w: &World) -> BTreeSet<String> {
    let first = say(&mut w.synced("laptop"), "garden", comment("Water them"));
    w.set_public("garden", true).unwrap();
    w.away("box1");
    let alone = say(&mut commonty_git_testing::open(&w.p("laptop")).unwrap(), "garden", comment("On one box"));
    w.back("box1");
    w.away("box2");
    [first, alone].into()
}

fn with_box2_away(w: &World, f: impl Fn(&mut Client, &Fresh)) {
    let mut c = commonty_git_testing::open(&w.p("laptop")).unwrap();
    let fresh = Fresh::sync(&mut c, 0);
    f(&mut c, &fresh);
}

fn on_box2(w: &World) -> usize {
    let mut files = BTreeSet::new();
    walk(&w.p("box2/git/pub/garden/talk"), &mut files);
    files.len()
}

#[test]
fn it_comes_along_whatever_became_of_the_names_since() {
    for (case, to) in [("there and back", "garden"), ("the middle name used again", "plots"), ("the first name used again", "beds")] {
        let w = World::new();
        let want = only_on_box2(&w);
        with_box2_away(&w, |c, f| drop(repo::rename(c, "garden", "beds", f).unwrap()));
        match to {
            "garden" => with_box2_away(&w, |c, f| drop(repo::rename(c, "beds", "garden", f).unwrap())),
            "plots" => {
                with_box2_away(&w, |c, f| drop(repo::rename(c, "beds", "plots", f).unwrap()));
                with_box2_away(&w, |c, f| drop(repo::create(c, "beds", "ann", "", false, f).unwrap()));
            }
            _ => {
                with_box2_away(&w, |c, f| drop(repo::create(c, "garden", "ann", "", false, f).unwrap()));
                with_box2_away(&w, |c, _| { repo::delete(c, "garden").unwrap(); });
            }
        }
        w.back("box2");
        let mut c = w.synced("laptop");
        for _ in 0..3 {
            repo::retry_purges(&mut c, &|_| Ok(0));
            c.sync().unwrap();
        }
        assert_eq!(held(&mut c, to), want, "{case}");
        if to != "garden" {
            assert_eq!(on_box2(&w), 0, "{case}: still on the box");
        }
    }
}

// Only the box that was away answers: no box says where the repository is now
#[test]
fn a_copy_no_repository_claims_waits_for_all_boxes() {
    let w = World::new();
    let want = only_on_box2(&w);
    with_box2_away(&w, |c, f| drop(repo::rename(c, "garden", "beds", f).unwrap()));
    w.away("box1");
    w.back("box2");
    let mut c = commonty_git_testing::open(&w.p("laptop")).unwrap();
    let _ = c.sync();
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert!(on_box2(&w) > 0, "gone while nobody knew whose it was");
    drop(c);
    w.back("box1");
    let mut c = w.synced("laptop");
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert_eq!((held(&mut c, "beds"), on_box2(&w)), (want, 0));
}

// What another box lists is no proof that it has it: the returning box's copy
// goes only once the bytes are read back where the repository is now
#[test]
fn a_copy_goes_only_once_a_box_gives_it_back() {
    for damaged in [false, true] {
        let w = World::new();
        let want = only_on_box2(&w);
        with_box2_away(&w, |c, f| drop(repo::rename(c, "garden", "beds", f).unwrap()));
        let at = w.p("box1/git/pub/beds/talk");
        let alone = want.iter().find(|id| !at.join(id).exists()).unwrap();
        std::fs::write(at.join(alone), if damaged { b"other".as_slice() } else { b"" }).unwrap();
        if !damaged {
            mode(&at.join(alone), 0);
        }
        w.back("box2");
        // neither box takes it where the repository is now
        let shut = [at.clone(), w.p("box2/git/pub")];
        shut.iter().for_each(|d| mode(d, 0o500));
        let mut c = w.synced("laptop");
        repo::retry_purges(&mut c, &|_| Ok(0));
        assert!(on_box2(&w) > 0, "damaged {damaged}: gone on box1's word");
        shut.iter().for_each(|d| mode(d, 0o700));
        for _ in 0..3 {
            repo::retry_purges(&mut c, &|_| Ok(0));
            c.sync().unwrap();
        }
        assert_eq!((held(&mut c, "beds"), on_box2(&w)), (want, 0), "damaged {damaged}");
    }
}

// A box that answers but does not give the record of where the repository is
// now: that is not "no repository claims it"
#[test]
fn a_repository_whose_record_does_not_read_is_not_taken_for_gone() {
    for private in [false, true] {
        let w = World::new();
        let want = only_on_box2(&w);
        with_box2_away(&w, |c, f| drop(repo::rename(c, "garden", "beds", f).unwrap()));
        if private {
            // a new repository holds the name, so its own listing is not what fails
            with_box2_away(&w, |c, f| drop(repo::create(c, "garden", "ann", "", false, f).unwrap()));
        }
        let meta = w.p("box1/git/pub/beds/meta");
        let files: Vec<_> = std::fs::read_dir(&meta).unwrap().map(|e| e.unwrap().path()).collect();
        assert!(!files.is_empty());
        files.iter().for_each(|f| mode(f, 0));
        w.back("box2");
        let mut c = w.synced("laptop");
        repo::retry_purges(&mut c, &|_| Ok(0));
        let left = on_box2(&w);
        files.iter().for_each(|f| mode(f, 0o600));
        for _ in 0..3 {
            repo::retry_purges(&mut c, &|_| Ok(0));
            c.sync().unwrap();
        }
        let now = held(&mut c, "beds");
        assert!(left > 0 && now == want, "name used again {private}: left on box2 {left}, in beds {} of {}", now.len(), want.len());
    }
}

// The same for a box that answers but does not list its public copies, and
// for a private repository whose record does not read from storage
#[test]
fn a_copy_waits_for_every_box_s_list_and_every_private_record() {
    for private in [false, true] {
        let w = World::new();
        let want = only_on_box2(&w);
        with_box2_away(&w, |c, f| drop(repo::rename(c, "garden", "beds", f).unwrap()));
        if private {
            with_box2_away(&w, |c, f| drop(repo::move_to(c, "beds", false, f).unwrap()));
            // purged there, or its records would say it too
            let _ = std::fs::remove_dir_all(w.p("box1/git/pub/beds"));
        }
        w.back("box2");
        let c = w.synced("laptop");
        let unread = private.then(|| "git/beds/meta/".to_string());
        assert_eq!(c.list().iter().any(|l| l.path.starts_with("git/beds/meta/")), private);
        let lists = w.p("box1/git/pub");
        if !private {
            mode(&lists, 0);
        }
        let mut s = Stops { c, left: usize::MAX, unread, removed: None };
        repo::retry_purges(&mut s, &|_| Ok(0));
        let left = on_box2(&w);
        if !private {
            mode(&lists, 0o700);
        }
        let mut c = s.c;
        for _ in 0..3 {
            repo::retry_purges(&mut c, &|_| Ok(0));
            c.sync().unwrap();
        }
        assert!(left > 0, "private {private}: gone from box2");
        assert_eq!((held(&mut c, "beds"), on_box2(&w)), (want, 0), "private {private}");
    }
}

// A copy of a repository deleted for good goes, whatever a box still has
// under a name nothing has now
#[test]
fn what_is_left_of_a_deleted_name_holds_nothing_up() {
    let w = World::new();
    only_on_box2(&w);
    with_box2_away(&w, |c, f| drop(repo::rename(c, "garden", "beds", f).unwrap()));
    with_box2_away(&w, |c, _| { repo::delete(c, "beds").unwrap(); });
    let left = w.p("box1/git/pub/beds/meta");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("0".repeat(64)), b"").unwrap();
    w.back("box2");
    let mut c = w.synced("laptop");
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert_eq!(on_box2(&w), 0);
}

// A comment that turns up under a private repository's old name while the
// record of where it is now does not read: it waits where a new repository of
// the name, made meanwhile, does not take it, and comes along later
#[test]
fn a_late_comment_waits_for_its_repository_and_holds_no_name_up() {
    let (w, first, late) = late_comment();
    let at = |c: &dyn Storage, dir: &str| c.list().iter().filter(|l| l.path.starts_with(&format!("git/.deleted/garden/{dir}"))).count();

    let mut s = Stops { c: w.synced("laptop"), left: usize::MAX, unread: Some("git/beds/meta/".into()), removed: None };
    repo::finish_deletes(&mut s);
    assert_eq!((at(&s, "wait/"), at(&s, "left-")), (1, 0));
    let fresh = Fresh::sync(&mut s, 0);
    repo::create(&mut s, "garden", "ann", "", false, &fresh).unwrap();
    repo::finish_deletes(&mut s);
    assert_eq!((at(&s, "wait/"), at(&s, "left-")), (1, 0));
    assert_eq!(held(&mut s, "garden"), BTreeSet::new());

    let mut c = s.c;
    repo::finish_deletes(&mut c);
    assert_eq!(held(&mut c, "beds"), [first, late].into());
    assert_eq!(held(&mut c, "garden"), BTreeSet::new());
    assert_eq!((at(&c, "wait/"), at(&c, "left-")), (0, 0));
}

// garden is beds now, and a comment of its turned up under the old name:
// the world, the comment it had, and that one
fn late_comment() -> (World, String, String) {
    let w = World::new();
    let first = say(&mut w.synced("laptop"), "garden", comment("Water them"));
    second_device(&w);
    let mut d = w.synced("desktop");
    let fresh = Fresh::sync(&mut d, 0);
    let rid = talk::ensure_rid(&mut d, "garden", &fresh).unwrap();
    let (owner, dk) = (d.owner(), d.device_key());
    let b = talk::seal(&rid, &owner, true, dk.as_ref(), 11, None, &[comment("From the desktop")]).unwrap();
    w.away("box1");
    w.away("box2");
    let late = hex(&talk::store(&mut d, "garden", &Place::Own { public: false }, &b).unwrap());
    drop(d);
    w.back("box1");
    w.back("box2");
    w.rename("garden", "beds").unwrap();
    drop(w.synced("desktop"));
    (w, first, late)
}

// The same comment, and its repository back at its first name, at once or after
// another had the name; stopped at any write and tried again. It is never gone
#[test]
fn a_comment_that_does_not_read_is_kept_as_its_repository_comes_back() {
    // (read again before the rename back, too)
    for (between, reads) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut left = 0;
        loop {
            let (w, first, late) = late_comment();
            let name = format!("git/garden/{}/{late}", talk::DIR);
            let kept = |c: &dyn Storage| c.list().iter().any(|l| l.path.ends_with(&format!("/{late}")) && !l.path.contains("/held/"));
            let mut s = Stops { c: w.synced("laptop"), left: usize::MAX, unread: Some(name.clone()), removed: None };
            if between {
                let fresh = Fresh::sync(&mut s, 0);
                repo::create(&mut s, "garden", "ann", "", false, &fresh).unwrap();
                repo::delete(&mut s, "garden").unwrap();
            }
            if reads { s.unread = None; }
            if reads && between { repo::finish_deletes(&mut s); }
            let fresh = Fresh::sync(&mut s, 0);
            repo::rename(&mut s, "beds", "garden", &fresh).unwrap();
            assert!(kept(&s), "gone by the rename: {between} {reads}");
            s.unread = None;
            s.left = left;
            repo::finish_deletes(&mut s);
            let through = s.left > 0;
            let mut c = s.c;
            assert!(kept(&c), "gone, stopped after {left}: {between} {reads}");
            for _ in 0..2 { repo::finish_deletes(&mut c); }
            assert_eq!(held(&mut c, "garden"), [first, late.clone()].into(), "stopped after {left}: {between} {reads}");
            assert!(!c.list().iter().any(|l| l.path.contains("/held/")), "a mark stays: {left} {between} {reads}");
            if through { break; }
            left += 1;
        }
    }
}

// Stopped as it goes to its repository, or beside the order as that one is
// gone: no mark is left without its file, and the file stands somewhere
#[test]
fn a_comment_held_apart_is_carried_whole_or_not_at_all() {
    for gone in [false, true] {
        let mut left = 0;
        loop {
            let (w, first, late) = late_comment();
            let name = format!("git/garden/{}/{late}", talk::DIR);
            let mut s = Stops { c: w.synced("laptop"), left: usize::MAX, unread: Some(name.clone()), removed: None };
            let fresh = Fresh::sync(&mut s, 0);
            repo::create(&mut s, "garden", "ann", "", false, &fresh).unwrap();
            if gone { repo::delete(&mut s, "beds").unwrap(); }
            s.unread = None;
            s.left = left;
            repo::finish_deletes(&mut s);
            let through = s.left > 0;
            let mut c = s.c;
            for _ in 0..2 { repo::finish_deletes(&mut c); }
            let at: Vec<String> = c.list().into_iter().map(|l| l.path).filter(|p| p.ends_with(&format!("/{late}"))).collect();
            assert!(at.len() == 1 && !at[0].contains("/held/") && at[0] != name, "gone {gone}, stopped after {left}: {at:?}");
            if !gone { assert_eq!(held(&mut c, "beds"), [first, late].into(), "stopped after {left}"); }
            if through { break; }
            left += 1;
        }
    }
}

// One that does not read itself stops no new repository of the name: it is not
// that one's, not when that one goes either, and comes to its own once it reads
#[test]
fn a_comment_that_does_not_read_holds_no_name_up() {
    let (w, first, late) = late_comment();
    let name = format!("git/garden/{}/{late}", talk::DIR);
    let there = |c: &dyn Storage| c.list().iter().any(|l| l.path == name);

    let mut s = Stops { c: w.synced("laptop"), left: usize::MAX, unread: Some(name.clone()), removed: None };
    assert!(there(&s));
    let fresh = Fresh::sync(&mut s, 0);
    repo::create(&mut s, "garden", "ann", "", false, &fresh).unwrap();
    let new = say(&mut s, "garden", comment("The new one's"));
    repo::finish_deletes(&mut s);
    assert_eq!(repo::unread(&mut s, "garden").unwrap().0, Vec::<String>::new());
    assert_eq!(held(&mut s, "garden"), [new].into());
    repo::delete(&mut s, "garden").unwrap();
    assert!(there(&s), "gone with the new one");

    let mut c = s.c;
    repo::finish_deletes(&mut c);
    assert_eq!(held(&mut c, "beds"), [first, late].into());
    assert!(!c.list().iter().any(|l| l.path == name || l.path.starts_with("git/.deleted/garden/held/")));
}

// The repository takes its old name again while one of its own still under it
// does not read
#[test]
fn a_comment_that_does_not_read_is_there_after_a_rename_and_back() {
    let w = World::new();
    let first = say(&mut w.synced("laptop"), "garden", comment("Water them"));
    second_device(&w);
    let mut d = w.synced("desktop");
    let fresh = Fresh::sync(&mut d, 0);
    let rid = talk::ensure_rid(&mut d, "garden", &fresh).unwrap();
    let (owner, dk) = (d.owner(), d.device_key());
    let b = talk::seal(&rid, &owner, true, dk.as_ref(), 11, None, &[comment("From the desktop")]).unwrap();
    w.away("box1");
    w.away("box2");
    let late = hex(&talk::store(&mut d, "garden", &Place::Own { public: false }, &b).unwrap());
    drop(d);
    w.back("box1");
    w.back("box2");
    w.rename("garden", "beds").unwrap();
    drop(w.synced("desktop"));
    let name = format!("git/garden/{}/{late}", talk::DIR);

    let mut s = Stops { c: w.synced("laptop"), left: usize::MAX, unread: Some(name.clone()), removed: None };
    let fresh = Fresh::sync(&mut s, 0);
    repo::rename(&mut s, "beds", "garden", &fresh).unwrap();
    assert!(s.list().iter().any(|l| l.path == name), "gone by the rename");
    let mut c = s.c;
    repo::finish_deletes(&mut c);
    assert_eq!(held(&mut c, "garden"), [first, late].into());
}

// The same made with the name in use at once, nothing having looked before
#[test]
fn a_name_is_free_while_another_repository_s_record_does_not_read() {
    let w = World::new();
    only_on_box2(&w);
    with_box2_away(&w, |c, f| drop(repo::rename(c, "garden", "beds", f).unwrap()));
    let meta = w.p("box1/git/pub/beds/meta");
    let files: Vec<_> = std::fs::read_dir(&meta).unwrap().map(|e| e.unwrap().path()).collect();
    files.iter().for_each(|f| mode(f, 0));
    w.back("box2");
    let mut c = w.synced("laptop");
    let fresh = Fresh::sync(&mut c, 0);
    let made = repo::create(&mut c, "garden", "ann", "", false, &fresh).map(|_| ());
    files.iter().for_each(|f| mode(f, 0o600));
    assert_eq!(made, Ok(()));
}

// Box1 answers and lists nothing of where the repository is now: the owner's
// own storage says it was renamed there
#[test]
fn a_repository_no_box_lists_is_not_taken_for_gone() {
    let w = World::new();
    let want = only_on_box2(&w);
    with_box2_away(&w, |c, f| drop(repo::rename(c, "garden", "beds", f).unwrap()));
    std::fs::rename(w.p("box1/git/pub/beds"), w.p("beds.aside")).unwrap();
    w.back("box2");
    let mut c = w.synced("laptop");
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert!(on_box2(&w) > 0, "gone from box2");
    std::fs::rename(w.p("beds.aside"), w.p("box1/git/pub/beds")).unwrap();
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert_eq!((held(&mut c, "beds"), on_box2(&w)), (want, 0));
}

// A box taken off the account holds up nothing its owner deleted, whatever it
// lists; one still on it does
#[test]
fn a_removed_box_holds_nothing_up() {
    for removed in [false, true] {
        let w = World::new();
        only_on_box2(&w);
        with_box2_away(&w, |c, f| drop(repo::rename(c, "garden", "beds", f).unwrap()));
        with_box2_away(&w, |c, _| { repo::delete(c, "beds").unwrap(); });
        w.back("box2");
        let mut c = w.synced("laptop");
        c.add_box(&w.p("box3"), "r3", "h3", "box3").unwrap();
        c.sync().unwrap();
        let place = Storage::boxes(&c).iter().find(|b| b.name == "box3").unwrap().place;
        let made_up = w.p("box3/git/pub/junk/meta");
        std::fs::create_dir_all(&made_up).unwrap();
        std::fs::write(made_up.join("0".repeat(64)), b"").unwrap();
        let mut s = Stops { c, left: usize::MAX, unread: None, removed: removed.then_some(place) };
        repo::retry_purges(&mut s, &|_| Ok(0));
        assert_eq!(on_box2(&w) == 0, removed);
    }
}

// The repository was deleted since, as far as this device knows: a box that is
// away may know better, so its copy goes only once all have answered
#[test]
fn a_copy_of_a_deleted_repository_waits_for_the_box_that_is_away() {
    let w = World::new();
    only_on_box2(&w);
    with_box2_away(&w, |c, f| drop(repo::rename(c, "garden", "beds", f).unwrap()));
    with_box2_away(&w, |c, _| { repo::delete(c, "beds").unwrap(); });
    w.away("box1");
    w.back("box2");
    let mut c = commonty_git_testing::open(&w.p("laptop")).unwrap();
    let _ = c.sync();
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert!(on_box2(&w) > 0, "gone with box1 away");
    drop(c);
    w.back("box1");
    let mut c = w.synced("laptop");
    repo::retry_purges(&mut c, &|_| Ok(0));
    assert_eq!(on_box2(&w), 0);
}
