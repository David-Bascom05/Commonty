//! The front of a large repository pushed before packs had their order
//! (commonty_git's front.rs): added once, by a device that has all of it and
//! may push, and nothing else changed
use crate::git::GitExt;
use commonty_app_device::device::Device;
use commonty_app_device::signin::{write_bound, Bound};
use commonty_app_device::testing::{second, until_whole, with_slow_box, Slow};
use commonty_git::app::Local;
use commonty_git::record::{hex, Key};
use commonty_git::storage::Storage;
use commonty_storage::boxes::PieceStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{Client, Listed};
use commonty_storage::keys::{DeviceKey, Signers};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

// each test's own: that one has just moved is told by its name, to the whole
// process
fn repo() -> String {
    std::thread::current().name().unwrap().rsplit(':').next().unwrap().replace('_', "-")
}

fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let o = std::process::Command::new("git").arg("-C").arg(dir)
        .args(["-c", "user.name=maria", "-c", "user.email=maria@example.org", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}

/// Storage as a device writes it that puts packs in git's own order, or as
/// one that may not push has it
struct Older<'a> {
    c: &'a mut dyn Storage,
    work: Option<PathBuf>,
}

impl Storage for Older<'_> {
    fn owner(&self) -> Key { self.c.owner() }
    fn signers(&self) -> Signers {
        let mut s = self.c.signers();
        if self.work.is_none() { s.devices.clear() }
        s
    }
    fn device_key(&self) -> Arc<dyn DeviceKey> { self.c.device_key() }
    fn dir(&self) -> &Path { self.c.dir() }
    fn boxes(&self) -> &[BoxRec] { self.c.boxes() }
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> { self.c.store(place) }
    fn list(&self) -> Vec<Listed> { self.c.list() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.c.get(name) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        let Some((dir, _)) = name.rsplit_once('/').filter(|(d, _)| d.ends_with("/packs")) else { return self.c.put(name, data) };
        let work = self.work.as_ref().ok_or("may not push")?;
        std::fs::write(work.join(".git/all"), "main\n").unwrap();
        let o = std::process::Command::new("git").arg("-C").arg(work).args(["pack-objects", "--revs", "--stdout", "-q", "--delta-base-offset"])
            .stdin(std::fs::File::open(work.join(".git/all")).unwrap()).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        self.c.put(&format!("{dir}/{}.pack", hex(&commonty_git::record::id_of(&o.stdout))), &o.stdout)
    }
    fn delete(&mut self, name: &str) -> Result<(), String> { self.c.delete(name) }
    fn sync(&mut self) -> Result<(), String> { self.c.sync() }
    fn put_reader(&mut self, name: &str, reader: &mut dyn Read) -> Result<(), String> { self.c.put_reader(name, reader) }
    fn reader(&self, name: &str) -> Result<Box<dyn Read + '_>, String> { self.c.reader(name) }
}

fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..n.div_ceil(8)).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).take(n).collect()
}

/// maria's garden, `mb` MB of large files before 60 small ones, pushed by a
/// device of before (`older`) or of now
fn pushed(tmp: &Path, mb: usize, older: bool) -> (Device, Arc<Slow>) {
    let (d, slow) = with_slow_box(&tmp.join("one"));
    let work = tmp.join("work");
    for dir in ["assets", "zones/north"] {
        std::fs::create_dir_all(work.join(dir)).unwrap();
    }
    git(&work, &["init", "-q", "-b", "main"]);
    for f in 0..mb {
        std::fs::write(work.join(format!("assets/{f}.bin")), noise(f as u64 + 1, 1 << 20)).unwrap();
    }
    for f in 0..60 {
        std::fs::write(work.join(format!("zones/north/bed{f:02}.rs")), format!("// bed {f}\n{}", hex(&noise(f + 1000, 900)))).unwrap();
    }
    std::fs::write(work.join("README.md"), "# Garden\n").unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-qm", "All of it"]);
    push(&d, tmp, None, older);
    (d, slow)
}

fn push(d: &Device, tmp: &Path, had: Option<String>, older: bool) -> String {
    let work = tmp.join("work");
    let g = commonty_git::gitcli::Git::at(&work.join(".git"));
    let tip = g.rev_parse("main").unwrap();
    let listed = had.into_iter().map(|t| ("refs/heads/main".to_string(), t)).collect();
    let kept = tmp.join("pushed");
    std::fs::create_dir_all(&kept).unwrap();
    d.with_client_mut(|c| {
        let up = [commonty_git::repo::Update { src: Some(tip.clone()), dst: "refs/heads/main".into(), force: false }];
        let fresh = commonty_git::repo::Fresh::sync(c, 0);
        let mut o = Older { c, work: Some(work.clone()) };
        let c: &mut dyn Storage = if older { &mut o } else { &mut *o.c };
        let (answers, _) = commonty_git::repo::push(c, &g, &repo(), "maria", &up, &listed, &fresh, &kept, &|_, _| true);
        answers.into_iter().try_for_each(|(_, a)| a)
    }).unwrap();
    until_whole(d);
    tip
}

fn act(v: Value) -> commonty_git::app::Action { crate::git::action(v).unwrap() }

/// Everything stored of it, with its bytes' hash
fn stored(c: &Client) -> std::collections::BTreeMap<String, String> {
    Storage::list(c).into_iter().map(|l| { assert!(!l.conflict, "{}", l.path); let b = Storage::get(c, &l.path).unwrap(); (l.path, hex(blake(&b).as_slice())) }).collect()
}
fn blake(b: &[u8]) -> [u8; 32] { commonty_git::record::id_of(b) }

fn whole(tmp: &Path, name: &str, c: &mut Client) -> Local {
    let local = Local::new(&tmp.join(name).join("git"), "maria");
    c.sync().unwrap();
    local.run(c, act(json!({ "do": "repo", "repo": repo() }))).unwrap();
    local
}

/// Every object of it is there and sound, and main is where it was pushed
fn sound(tmp: &Path, local: &Local) {
    let bare = local.bare(&repo());
    git(&bare, &["fsck", "--strict", "--full"]);
    assert_eq!(git(&bare, &["rev-parse", "main"]), git(&tmp.join("work"), &["rev-parse", "main"]));
    assert_eq!(git(&bare, &["rev-list", "--objects", "main"]), git(&tmp.join("work"), &["rev-list", "--objects", "main"]));
}

#[test]
fn a_large_one_gets_its_front_once_and_nothing_else_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = pushed(tmp.path(), 24, true);
    let mut c = second(&d, &tmp.path().join("two"), &slow);
    let local = Local::new(&tmp.path().join("two/git"), "maria");
    // no whole copy here yet
    assert!(local.front(&mut c, &repo()).unwrap().is_none());
    let local2 = whole(tmp.path(), "two", &mut c);
    // a device that may not push
    assert!(local2.front(&mut Older { c: &mut c, work: None }, &repo()).unwrap().is_none());
    let before = stored(&c);
    let made = local.front(&mut c, &repo()).unwrap().expect("no front");
    assert!(!local.keep_front(&mut Older { c: &mut c, work: None }, &repo(), &made).unwrap());
    assert_eq!(stored(&c), before);
    assert!(local.keep_front(&mut c, &repo(), &made).unwrap());
    // one pack more, a twentieth at most, and all that was there as it was
    let after = stored(&c);
    let new: Vec<&String> = after.keys().filter(|k| !before.contains_key(*k)).collect();
    assert!(new.len() == 1 && new[0].contains("/packs/") && new[0].ends_with(".pack"), "{new:?}");
    assert!(before.iter().all(|(k, v)| after.get(k) == Some(v)));
    let sizes: Vec<u64> = Storage::list(&c).into_iter().filter(|l| l.path.contains("/packs/")).map(|l| l.size).collect();
    let (least, all) = (*sizes.iter().min().unwrap(), sizes.iter().sum::<u64>());
    assert!(least * 20 <= all && least <= 10_000_000, "{least} of {all}");
    // once: not from here, nor from another device, nor after another push
    let whole2 = whole(tmp.path(), "two", &mut c);
    sound(tmp.path(), &whole2);
    std::fs::remove_file(local.kept(&repo()).join("front")).unwrap();
    assert!(local.front(&mut c, &repo()).unwrap().is_none());
    let mut c3 = second(&d, &tmp.path().join("three"), &slow);
    let local3 = whole(tmp.path(), "three", &mut c3);
    assert!(local3.front(&mut c3, &repo()).unwrap().is_none());
    let had = String::from_utf8(git(&tmp.path().join("work"), &["rev-parse", "main"])).unwrap().trim().to_string();
    std::fs::write(tmp.path().join("work/zones/south.rs"), "// new\n").unwrap();
    git(&tmp.path().join("work"), &["add", "-A"]);
    git(&tmp.path().join("work"), &["commit", "-qm", "South"]);
    push(&d, tmp.path(), Some(had), false);
    c3.sync().unwrap();
    // one pack of it is not here yet: not this device's to say
    std::fs::remove_file(local3.kept(&repo()).join("front")).ok();
    assert!(local3.front(&mut c3, &repo()).unwrap().is_none());
    let local3 = whole(tmp.path(), "three", &mut c3);
    assert!(local3.front(&mut c3, &repo()).unwrap().is_none());
    sound(tmp.path(), &local3);
}

#[test]
fn two_devices_at_once_leave_it_readable() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = pushed(tmp.path(), 24, true);
    let (mut a, mut b) = (second(&d, &tmp.path().join("two"), &slow), second(&d, &tmp.path().join("three"), &slow));
    let (la, lb) = (whole(tmp.path(), "two", &mut a), whole(tmp.path(), "three", &mut b));
    // as another version of git would pack it: other bytes
    git(&lb.bare(&repo()), &["-c", "pack.compression=1", "repack", "-q", "-a", "-d", "-F"]);
    let (fa, fb) = (la.front(&mut a, &repo()).unwrap().unwrap(), lb.front(&mut b, &repo()).unwrap().unwrap());
    assert!(fa.id() != fb.id());
    assert!(la.keep_front(&mut a, &repo(), &fa).unwrap() && lb.keep_front(&mut b, &repo(), &fb).unwrap());
    a.sync().unwrap();
    b.sync().unwrap();
    a.sync().unwrap();
    let mut c = second(&d, &tmp.path().join("four"), &slow);
    let packs = stored(&c).keys().filter(|k| k.contains("/packs/")).count();
    assert_eq!(packs, 3);
    let local = whole(tmp.path(), "four", &mut c);
    sound(tmp.path(), &local);
    assert!(local.front(&mut c, &repo()).unwrap().is_none());
}

#[test]
fn two_devices_writing_the_same_front_leave_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = pushed(tmp.path(), 24, true);
    let (mut a, mut b) = (second(&d, &tmp.path().join("two"), &slow), second(&d, &tmp.path().join("three"), &slow));
    let la = whole(tmp.path(), "two", &mut a);
    let lb = whole(tmp.path(), "three", &mut b);
    let front = la.front(&mut a, &repo()).unwrap().unwrap();
    // neither has heard of the other's
    let quiet = |l: &Local, c: &mut Client| l.keep_front(&mut Alone(c), &repo(), &front).unwrap();
    assert!(quiet(&la, &mut a) && quiet(&lb, &mut b));
    a.sync().unwrap();
    b.sync().unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    let mut c = second(&d, &tmp.path().join("four"), &slow);
    let packs = Storage::list(&c).into_iter().filter(|l| l.path.contains("/packs/") && !l.conflict).count();
    assert_eq!(packs, 2);
    let local = whole(tmp.path(), "four", &mut c);
    sound(tmp.path(), &local);
}

/// A device's storage that is not synced yet
struct Alone<'a>(&'a mut Client);
impl Storage for Alone<'_> {
    fn owner(&self) -> Key { Storage::owner(self.0) }
    fn signers(&self) -> Signers { Storage::signers(self.0) }
    fn device_key(&self) -> Arc<dyn DeviceKey> { Storage::device_key(self.0) }
    fn dir(&self) -> &Path { Storage::dir(self.0) }
    fn boxes(&self) -> &[BoxRec] { Storage::boxes(self.0) }
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> { Storage::store(self.0, place) }
    fn list(&self) -> Vec<Listed> { Storage::list(self.0) }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { Storage::get(self.0, name) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> { Storage::put(self.0, name, data) }
    fn delete(&mut self, name: &str) -> Result<(), String> { Storage::delete(self.0, name) }
    fn sync(&mut self) -> Result<(), String> { Ok(()) }
    fn put_reader(&mut self, name: &str, reader: &mut dyn Read) -> Result<(), String> { Storage::put_reader(self.0, name, reader) }
    fn reader(&self, name: &str) -> Result<Box<dyn Read + '_>, String> { Storage::reader(self.0, name) }
}

#[test]
fn one_that_needs_none_gets_none() {
    // pushed in the order of now, and one that is not large
    for (mb, older) in [(24, false), (4, true)] {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = pushed(tmp.path(), mb, older);
        let mut c = second(&d, &tmp.path().join("two"), &slow);
        let local = whole(tmp.path(), "two", &mut c);
        assert!(local.front(&mut c, &repo()).unwrap().is_none(), "{mb} MB, older: {older}");
    }
}

/// Made public while it was being made: nothing is written in the clear
#[test]
fn one_made_public_meanwhile_gets_none() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = pushed(tmp.path(), 24, true);
    let mut c = second(&d, &tmp.path().join("two"), &slow);
    crate::gitworld::ordered(&Storage::owner(&c));
    let local = whole(tmp.path(), "two", &mut c);
    let front = local.front(&mut c, &repo()).unwrap().unwrap();
    local.run(&mut c, act(json!({ "do": "visibility", "repo": repo(), "public": true }))).unwrap();
    let before = stored(&c);
    assert!(!local.keep_front(&mut c, &repo(), &front).unwrap() && local.front(&mut c, &repo()).unwrap().is_none());
    assert_eq!(stored(&c), before);
}

/// The app itself: behind the look a person's page asks for, which waits for
/// none of it
#[test]
fn the_app_makes_it_behind_the_page() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("one")).unwrap();
    write_bound(&tmp.path().join("one"), &Bound { username: "maria".into(), account: hex(&[7; 32]), joining: false, guest: false }).unwrap();
    let (d, _slow) = pushed(tmp.path(), 24, true);
    d.git(act(json!({ "do": "repo", "repo": repo() }))).unwrap();
    d.git(act(json!({ "do": "refresh", "repo": repo() }))).unwrap();
    let packs = || d.with_client(|c| Ok(Storage::list(c).into_iter().filter(|l| l.path.contains("/packs/")).count())).unwrap();
    let began = Instant::now();
    while packs() < 2 && began.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(packs(), 2);
}
