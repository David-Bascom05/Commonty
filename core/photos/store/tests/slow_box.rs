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

// what the library shows, and how far it says it is, each time its box is
// asked for an entry; one entry never reads
struct Watched<'a> { mem: &'a Mem, lib: &'a Shared, never: String, seen: Mutex<Vec<Seen>> }
type Seen = (usize, Option<(usize, usize)>);
impl Blobs for Watched<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> {
        self.seen.lock().unwrap().push((self.lib.read().library().items.len(), self.lib.reading()));
        if n == self.never { return Err("this box is away".into()); }
        self.mem.get(n)
    }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

#[test]
fn a_library_new_to_a_device_is_shown_as_it_comes_and_says_how_far_it_is() {
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let (p, ids) = library(dir.path(), &mem);
    let one = p.get(&ids[0], false).unwrap().clone();
    for n in 0..598u16 {
        let mut id = [0u8; 32];
        id[..2].copy_from_slice(&n.to_be_bytes());
        let mut item = one.clone();
        item.id = id;
        mem.put(&format!("photos/e/{}", hex::encode(id)), &serde_json::to_vec(&item).unwrap()).unwrap();
    }
    let there = tempfile::tempdir().unwrap();
    let lib = Shared::new(Photos::open(there.path(), [1; 32], [2; 32]).unwrap());
    assert!(!lib.known(), "nothing was read here yet");
    let b = Watched { mem: &mem, lib: &lib, never: format!("photos/e/{}", hex::encode([0u8; 32])), seen: Mutex::default() };
    let (ended, end) = channel();
    std::thread::scope(|s| {
        s.spawn(|| { lib.refresh(&b).unwrap(); let _ = ended.send(()); });
        if end.recv_timeout(HANGS).is_err() { eprintln!("the refresh never ended"); std::process::abort(); }
    });
    let seen = b.seen.lock().unwrap();
    assert!(seen.contains(&(0, None)) && seen.contains(&(255, Some((256, 600)))) && seen.contains(&(511, Some((512, 600)))), "{:?}", seen.iter().collect::<std::collections::BTreeSet<_>>());
    assert_eq!((lib.reading(), lib.read().library().items.len()), (None, 599));
    // one that did not read is asked for again by the next refresh, alone
    lib.refresh(&mem).unwrap();
    assert_eq!(lib.read().library().items.len(), 600);
    drop(lib);
    assert_eq!(Photos::open(there.path(), [1; 32], [2; 32]).unwrap().library().items.len(), 600, "not written down");
    // an account without photos is known to have none
    let none = tempfile::tempdir().unwrap();
    let lib = Shared::new(Photos::open(none.path(), [1; 32], [2; 32]).unwrap());
    lib.refresh(&Mem::default()).unwrap();
    assert!(lib.known());
}
