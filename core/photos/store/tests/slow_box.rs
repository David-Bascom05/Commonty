// A box that does not answer keeps no picture of another waiting, whichever
// way it is asked: under a refresh, or under another picture.
use commonty_photos_core::pack::Size;
use commonty_photos_store::library::Upload;
use commonty_photos_store::{Added, Blobs, Given, Photos, Shared};
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Duration;

const T: i64 = 1_700_000_000;
const HANGS: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
impl Blobs for Mem {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).cloned().ok_or_else(|| "not found".into()) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(n.into(), b.to_vec()); Ok(()) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().remove(n); Ok(()) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(p)).map(|(k, v)| (k.clone(), v.len().to_string())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

// the same storage behind a box that says it was asked, then waits
struct Slow<'a> { mem: &'a Mem, asked: Mutex<Sender<()>>, answer: Mutex<Receiver<()>> }
impl Slow<'_> {
    fn wait(&self) {
        self.asked.lock().unwrap().send(()).unwrap();
        // let go: every call from then on is answered at once
        assert_ne!(self.answer.lock().unwrap().recv_timeout(HANGS), Err(RecvTimeoutError::Timeout), "never let go");
    }
}
impl Blobs for Slow<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.wait(); self.mem.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { if p == "photos/e/" { self.wait(); } self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

fn library(dir: &std::path::Path, mem: &Mem) -> (Photos, Vec<[u8; 32]>) {
    let mut p = Photos::open(dir, [1; 32], [2; 32]).unwrap();
    let up = |n: u8| Upload { name: format!("{n}.jpg"), bytes: commonty_photos_render::sample(64, 48, n), from: None, modified: T, given: Given::default() };
    let ids = p.add(mem, vec![up(10), up(200)], T).unwrap().iter().map(|a| match a { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }).collect();
    (p, ids)
}

// `slow` waits on its box while `other` runs; only then does the box answer
fn while_waiting(mem: &Mem, slow: impl Fn(&dyn Blobs) + Sync, other: impl Fn() + Sync) {
    let ((asked, was_asked), (let_go, answer), (done, is_done)) = (channel(), channel::<()>(), channel());
    let slow_box = Slow { mem, asked: Mutex::new(asked), answer: Mutex::new(answer) };
    std::thread::scope(|s| {
        s.spawn(|| slow(&slow_box));
        was_asked.recv_timeout(HANGS).expect("the box was never asked");
        let other = &other;
        s.spawn(move || { other(); let _ = done.send(()); });
        let went = is_done.recv_timeout(HANGS);
        drop(let_go);
        assert!(went.is_ok(), "waited on the other's box");
    });
}

#[test]
fn a_refresh_from_a_slow_box_keeps_no_picture_waiting() {
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let (p, ids) = library(dir.path(), &mem);
    let lib = Shared::new(p);
    while_waiting(&mem, |b| lib.refresh(b).unwrap(), || {
        for size in [Size::Grid, Size::Screen] { assert!(!lib.read().image(&mem, size, &ids[0], false).unwrap().is_empty()); }
        assert_eq!(lib.read().library().items.len(), 2);
    });
}

#[test]
fn a_picture_from_a_slow_box_keeps_no_change_and_no_other_picture_waiting() {
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    // opened again, so no picture is in memory
    let (p, ids) = library(dir.path(), &mem);
    drop(p);
    let mut p = Photos::open_with(dir.path(), [1; 32], [2; 32], 0).unwrap();
    p.refresh(&mem).unwrap();
    let lib = Shared::new(p);
    while_waiting(&mem, |b| { lib.read().image(b, Size::Screen, &ids[0], false).unwrap(); }, || {
        lib.write().change(&mem, &ids[1], T + 1, |l| l.favourite(&ids[1], true)).unwrap();
        assert!(lib.read().get(&ids[1], false).unwrap().favourite, "the change is not in place");
        assert!(!lib.read().image(&mem, Size::Screen, &ids[1], false).unwrap().is_empty());
    });
}

#[test]
fn a_refresh_from_a_slow_box_keeps_no_change_waiting_and_loses_none() {
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let (p, ids) = library(dir.path(), &mem);
    drop(p);
    // another device's change, for the refresh to bring
    let there = tempfile::tempdir().unwrap();
    let mut other = Photos::open(there.path(), [1; 32], [2; 32]).unwrap();
    other.refresh(&mem).unwrap();
    other.change(&mem, &ids[0], T + 1, |l| l.caption(&ids[0], Some("a longer record".into()))).unwrap();
    let lib = Shared::new(Photos::open(dir.path(), [1; 32], [2; 32]).unwrap());
    while_waiting(&mem, |b| lib.refresh(b).unwrap(), || {
        lib.write().change(&mem, &ids[1], T + 2, |l| l.favourite(&ids[1], true)).unwrap();
        lib.write().album(&mem, "0123456789abcdef0123456789abcdef", |l| l.album_new("0123456789abcdef0123456789abcdef", "Summer", T)).unwrap();
        assert!(lib.read().get(&ids[1], false).unwrap().favourite, "the change is not in place");
    });
    let all = |p: &Photos| {
        assert!(p.get(&ids[1], false).unwrap().favourite, "the refresh took the change back");
        assert_eq!(p.library().albums.len(), 1, "the refresh took the album back");
        assert_eq!(p.get(&ids[0], false).unwrap().caption.as_deref(), Some("a longer record"));
    };
    all(&lib.read());
    drop(lib);
    all(&Photos::open(dir.path(), [1; 32], [2; 32]).unwrap());
}

// each time a refresh asks its box for a record, a change overtakes it, as an
// import does second by second
struct Overtaken<'a> { mem: &'a Mem, lib: &'a Shared, id: [u8; 32], asked: Mutex<u32>, held: Mutex<bool> }
impl Blobs for Overtaken<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> {
        let (tx, done) = channel();
        std::thread::scope(|s| {
            s.spawn(|| {
                let k = { let mut asked = self.asked.lock().unwrap(); *asked += 1; *asked };
                self.lib.write().change(self.mem, &self.id, T + 10 + i64::from(k), |l| l.caption(&self.id, Some("x".repeat(k as usize)))).unwrap();
                let _ = tx.send(());
            });
            // a change waiting here waits for this box
            if done.recv_timeout(Duration::from_secs(2)).is_err() { *self.held.lock().unwrap() = true; }
            self.mem.get(n)
        })
    }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

#[test]
fn a_refresh_overtaken_again_and_again_ends_and_holds_no_change() {
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let (p, ids) = library(dir.path(), &mem);
    drop(p);
    let there = tempfile::tempdir().unwrap();
    let mut other = Photos::open(there.path(), [1; 32], [2; 32]).unwrap();
    other.refresh(&mem).unwrap();
    other.change(&mem, &ids[0], T + 1, |l| l.caption(&ids[0], Some("from another device".into()))).unwrap();
    let lib = Shared::new(Photos::open(dir.path(), [1; 32], [2; 32]).unwrap());
    let b = Overtaken { mem: &mem, lib: &lib, id: ids[1], asked: Mutex::new(0), held: Mutex::new(false) };
    let (ended, end) = channel();
    std::thread::scope(|s| {
        s.spawn(|| { lib.refresh(&b).unwrap(); let _ = ended.send(()); });
        if end.recv_timeout(HANGS).is_err() { eprintln!("the refresh never ended"); std::process::abort(); }
    });
    let asked = *b.asked.lock().unwrap();
    assert!(!*b.held.lock().unwrap(), "a change waited for the box");
    assert!(asked > 1, "it was never overtaken");
    let now = lib.read();
    assert_eq!(now.get(&ids[0], false).unwrap().caption.as_deref(), Some("from another device"), "nothing new was taken in");
    assert_eq!(now.get(&ids[1], false).unwrap().caption.as_ref().map(String::len), Some(asked as usize), "a change was taken back");
}

// 300 entries in all, none of them in an index
fn many(mem: &Mem) {
    let one = mem.list("photos/e/").unwrap()[0].0.clone();
    let text = String::from_utf8(mem.get(&one).unwrap()).unwrap();
    let id: [u8; 32] = hex::decode(one.trim_start_matches("photos/e/")).unwrap().try_into().unwrap();
    let as_json = serde_json::to_string(&id).unwrap();
    for n in 0..298u32 {
        let mut other = id;
        other[..4].copy_from_slice(&n.to_be_bytes());
        let t = text.replace(&as_json, &serde_json::to_string(&other).unwrap()).replace(&hex::encode(id), &hex::encode(other));
        assert_ne!(t, text);
        mem.put(&format!("photos/e/{}", hex::encode(other)), t.as_bytes()).unwrap();
    }
}

// storage that answers this many reads, then none until it is let go
struct Some<'a> { mem: &'a Mem, left: std::sync::atomic::AtomicIsize, stuck: Mutex<Sender<()>>, go: std::sync::RwLock<()> }
impl Blobs for Some<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> {
        if self.left.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) <= 0 { let _ = self.stuck.lock().unwrap().send(()); drop(self.go.read()); }
        self.mem.get(n)
    }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Option::Some(0) }
}

// a new phone, with no index listed yet: what has come is shown and kept
// while the rest is still on its way
#[test]
fn much_to_read_is_shown_and_kept_as_it_comes() {
    let (dir, phone, mem) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), Mem::default());
    library(dir.path(), &mem);
    many(&mem);
    assert!(mem.list("photos/i/").unwrap().is_empty());
    let lib = Shared::new(Photos::open(phone.path(), [1; 32], [2; 32]).unwrap());
    let (stuck, is_stuck) = channel();
    let b = Some { mem: &mem, left: 100.into(), stuck: Mutex::new(stuck), go: Default::default() };
    std::thread::scope(|s| {
        let held = b.go.write().unwrap();
        s.spawn(|| lib.refresh(&b).unwrap());
        is_stuck.recv_timeout(HANGS).unwrap();
        let shown = lib.read().library().items.len();
        let kept = Photos::open(phone.path(), [1; 32], [2; 32]).unwrap().library().items.len();
        drop(held);
        assert!((60..200).contains(&shown), "{shown} shown");
        assert_eq!(kept, shown);
    });
    assert_eq!(lib.read().library().items.len(), 300);
    assert_eq!(lib.read().unread(), 0);
}

// counts the entries read, and those read as the person's own
struct Whose<'a> { mem: &'a Mem, all: std::sync::atomic::AtomicUsize, own: std::sync::atomic::AtomicUsize }
impl Blobs for Whose<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> {
        if n.starts_with("photos/e/") {
            self.all.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if !commonty_storage::boxes::behind() { self.own.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }
        }
        self.mem.get(n)
    }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Option::Some(0) }
}

#[test]
fn a_refresh_in_the_background_reads_nothing_as_the_persons_own() {
    for behind in [true, false] {
        let (dir, other, mem) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), Mem::default());
        library(dir.path(), &mem);
        many(&mem);
        let lib = Shared::new(Photos::open(other.path(), [1; 32], [2; 32]).unwrap());
        let b = Whose { mem: &mem, all: 0.into(), own: 0.into() };
        commonty_storage::boxes::as_behind(behind, || lib.refresh(&b)).unwrap();
        let (all, own) = (b.all.into_inner(), b.own.into_inner());
        assert_eq!((all, own), (300, if behind { 0 } else { 300 }), "read, and as the person's own");
    }
}
