// A box that does not answer keeps no picture of another waiting, whichever
// way it is asked: under a refresh, or under another picture.
use commonty_photos_core::pack::Size;
use commonty_photos_store::library::Upload;
use commonty_photos_store::{Added, Blobs, Given, Photos, Shared};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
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
        assert!(shown >= 60 && shown < 200, "{shown} shown");
        assert_eq!(kept, shown);
    });
    assert_eq!(lib.read().library().items.len(), 300);
    assert_eq!(lib.read().unread(), 0);
}

// the first photos a new phone shows are few, so they come soon, and the
// newest month's are among them
#[test]
fn a_new_phone_shows_the_newest_month_first() {
    let (dir, phone, mem) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), Mem::default());
    let mut p = Photos::open(dir.path(), [1; 32], [2; 32]).unwrap();
    let up = |n: u8| Upload { name: format!("{n}.jpg"), bytes: commonty_photos_render::sample(64, 48, n), from: None, modified: T + i64::from(n / 24) * 31 * 86_400, given: Given::default() };
    p.add(&mem, (0..20).map(|n| up(n * 12)).collect(), T).unwrap();
    let all: Vec<_> = p.library().items.values().map(|i| (i.id, i.taken)).collect();
    assert_eq!(all.len(), 20);
    let last = all.iter().map(|i| i.1).max().unwrap();
    let lib = Shared::new(Photos::open(phone.path(), [1; 32], [2; 32]).unwrap());
    let (stuck, is_stuck) = channel();
    // the first portion's tables, entries and settings, and a little of the next
    let b = Some { mem: &mem, left: 14.into(), stuck: Mutex::new(stuck), go: Default::default() };
    std::thread::scope(|s| {
        let held = b.go.write().unwrap();
        s.spawn(|| lib.refresh(&b).unwrap());
        is_stuck.recv_timeout(HANGS).unwrap();
        let now = lib.read();
        drop(held);
        assert_eq!(now.library().items.len(), 8);
        for (id, _) in all.iter().filter(|i| i.1 > last - 86_400) { assert!(now.get(id, false).is_some(), "one of the newest month is missing"); }
    });
    assert_eq!(lib.read().library().items.len(), 20);
}

// The freeing pass reads what the device lacks with nothing held: a new
// device lacks all of it, and its boxes can be slow
#[test]
fn the_freeing_pass_keeps_no_change_waiting_while_it_reads() {
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let (_, ids) = library(dir.path(), &mem);
    let there = tempfile::tempdir().unwrap();
    let lib = Shared::new(Photos::open(there.path(), [1; 32], [2; 32]).unwrap());
    while_waiting(&mem, |b| { lib.weekly(b, T).unwrap().expect("due"); }, || {
        lib.write().album(&mem, "0123456789abcdef0123456789abcdef", |l| l.album_new("0123456789abcdef0123456789abcdef", "Summer", T)).unwrap();
    });
    assert!(lib.read().get(&ids[0], false).is_some() && lib.read().library().albums.len() == 1);
    assert_eq!(lib.weekly(&mem, T + 1).unwrap(), None, "it ran");
}

// An entry no box gives: another photo of the same file leaves Trash by time,
// and the file is not marked, now or later, until all was read
#[test]
fn a_library_read_in_part_frees_nothing() {
    struct Without<'a>(&'a Mem, String);
    impl Blobs for Without<'_> {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { if n == self.1 { Err("no box has it".into()) } else { self.0.get(n) } }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let (mut p, ids) = library(dir.path(), &mem);
    let name = |id: &[u8; 32]| format!("photos/e/{}", hex::encode(id));
    // the second photo is of the first one's file
    let content = p.get(&ids[0], false).unwrap().content.clone();
    let mut second: serde_json::Value = serde_json::from_slice(&mem.get(&name(&ids[1])).unwrap()).unwrap();
    second["content"] = content.into();
    mem.put(&name(&ids[1]), &serde_json::to_vec(&second).unwrap()).unwrap();
    p.refresh(&mem).unwrap();
    p.change(&mem, &ids[0], T, |l| l.trash(&ids[0], T)).unwrap();
    let there = tempfile::tempdir().unwrap();
    let lib = Shared::new(Photos::open(there.path(), [1; 32], [2; 32]).unwrap());
    let later = T + 400 * 86_400;
    let marks = || mem.list("photos/gone/").unwrap().len();
    assert!(lib.weekly(&Without(&mem, name(&ids[1])), later).is_err());
    assert!(mem.get(&name(&ids[0])).is_ok(), "left Trash");
    assert_eq!(marks(), 0, "a file still in use is marked");
    // read wholly, the same pass runs, and the file stays the second's
    assert_eq!(lib.weekly(&mem, later).unwrap().expect("still due").left_trash, 1);
    assert_eq!(marks(), 0);
}

// Entries the quick tries do not bring (their pieces moved) come last, one
// after another, and keep none of the others waiting
#[test]
fn what_the_quick_tries_do_not_bring_comes_last() {
    struct Moved<'a> { mem: &'a Mem, moved: Vec<String>, asked: Mutex<Vec<String>>, now: std::sync::atomic::AtomicUsize }
    impl Blobs for Moved<'_> {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> {
            if !self.moved.iter().any(|m| m == n) { self.asked.lock().unwrap().push(n.into()); return self.mem.get(n); }
            if commonty_storage::boxes::quick() { return Err("not where it was".into()); }
            assert_eq!(self.now.fetch_add(1, std::sync::atomic::Ordering::SeqCst), 0, "two at once");
            std::thread::sleep(Duration::from_millis(5));
            self.now.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            self.asked.lock().unwrap().push(n.into());
            self.mem.get(n)
        }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
        fn age(&self) -> Option<i64> { Option::Some(0) }
    }
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let mut p = Photos::open(dir.path(), [1; 32], [2; 32]).unwrap();
    let up = |n: u8| Upload { name: format!("{n}.jpg"), bytes: commonty_photos_render::sample(64, 48, n), from: None, modified: T + i64::from(n / 24) * 31 * 86_400, given: Given::default() };
    p.add(&mem, (0..20).map(|n| up(n * 12)).collect(), T).unwrap();
    let all: Vec<String> = mem.list("photos/e/").unwrap().into_iter().map(|e| e.0).collect();
    for moved in [all[3..6].to_vec(), all.clone()] {
        let phone = tempfile::tempdir().unwrap();
        let lib = Shared::new(Photos::open(phone.path(), [1; 32], [2; 32]).unwrap());
        let b = Moved { mem: &mem, moved, asked: Mutex::default(), now: 0.into() };
        lib.refresh(&b).unwrap();
        assert_eq!((lib.read().library().items.len(), lib.read().unread()), (20, 0));
        let asked: Vec<String> = b.asked.into_inner().unwrap().into_iter().filter(|n| n.starts_with("photos/e/")).collect();
        assert_eq!(asked.len(), 20, "one was read twice");
        if b.moved.len() == 3 { assert!(asked[17..].iter().all(|n| b.moved.contains(n)), "the others waited"); }
    }
}

// storage whose INDEX fails to come the next `fails` times, and while `away`
// nothing comes; what was asked for
struct NoIndex<'a> { mem: &'a Mem, fails: AtomicUsize, away: AtomicBool, asked: Mutex<Vec<String>> }
impl NoIndex<'_> {
    fn new(mem: &Mem, fails: usize) -> NoIndex<'_> { NoIndex { mem, fails: fails.into(), away: false.into(), asked: Mutex::default() } }
    fn entries(&self) -> usize { self.asked.lock().unwrap().iter().filter(|n| n.starts_with("photos/e/")).count() }
}
impl Blobs for NoIndex<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> {
        self.asked.lock().unwrap().push(n.into());
        let fails = self.away.load(Relaxed) || n == INDEX && self.fails.load(Relaxed) > 0 && self.fails.fetch_sub(1, Relaxed) > 0;
        if fails { Err("only 0 pieces could be read, 2 are needed".into()) } else { self.mem.get(n) }
    }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}
const INDEX: &str = "photos/i/1";

// 60 photos and the one file with all of them
fn indexed(dir: &std::path::Path) -> Mem {
    let mem = Mem::default();
    let mut p = Photos::open(dir, [1; 32], [2; 32]).unwrap();
    let up = |n: u8| Upload { name: format!("{n}.jpg"), bytes: commonty_photos_render::sample(64, 48, n), from: None, modified: T, given: Given::default() };
    p.add(&mem, (0..60).map(|n| up(n * 4)).collect(), T).unwrap();
    assert_eq!(p.library().items.len(), 60);
    p.refresh(&mem).unwrap();
    p.keep_index(&mem).unwrap();
    assert_eq!(mem.list(INDEX).unwrap().len(), 1);
    mem
}
fn phone() -> (tempfile::TempDir, Shared) {
    let dir = tempfile::tempdir().unwrap();
    let lib = Shared::new(Photos::open(dir.path(), [1; 32], [2; 32]).unwrap());
    (dir, lib)
}
fn whole(lib: &Shared) -> bool { (lib.read().library().items.len(), lib.read().unread()) == (60, 0) }

// One file that did not come is asked for again: read entry by entry, a new
// phone spent its minute at the relay on a thousand of them. One is asked for
// each time, to tell a box that is away from an INDEX that is of no use
#[test]
fn an_index_that_does_not_come_is_asked_for_again_not_the_entries() {
    let dir = tempfile::tempdir().unwrap();
    let mem = indexed(dir.path());
    let (_kept, lib) = phone();
    let b = NoIndex::new(&mem, 2);
    for _ in 0..2 { assert!(lib.refresh(&b).is_err() && lib.read().is_empty()); }
    lib.refresh(&b).unwrap();
    assert!(whole(&lib));
    assert_eq!(b.entries(), 2);
}

// However long no box is in reach: INDEX is what is asked for after it
#[test]
fn boxes_out_of_reach_do_not_count_against_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let mem = indexed(dir.path());
    let (_kept, lib) = phone();
    let b = NoIndex::new(&mem, 0);
    b.away.store(true, Relaxed);
    for _ in 0..20 { assert!(lib.refresh(&b).is_err()); }
    b.away.store(false, Relaxed);
    let tried = b.entries();
    lib.refresh(&b).unwrap();
    assert!(whole(&lib));
    assert_eq!(b.entries(), tried, "read entry by entry");
}

// Nor does a library stay unread for an INDEX that never comes, or is damaged;
// one written since is taken instead
#[test]
fn a_library_whose_index_is_of_no_use_is_read_entry_by_entry() {
    let dir = tempfile::tempdir().unwrap();
    let mem = indexed(dir.path());
    // (a stamp here is a length)
    let newer = [mem.get(INDEX).unwrap(), b" ".to_vec()].concat();
    let (_kept, lib) = phone();
    let b = NoIndex::new(&mem, usize::MAX);
    for _ in 0..6 { assert!(lib.refresh(&b).is_err()); }
    lib.refresh(&b).unwrap();
    assert!(whole(&lib));
    assert!(b.entries() >= 60);

    let (_kept, lib) = phone();
    let b = NoIndex::new(&mem, 7);
    for _ in 0..6 { assert!(lib.refresh(&b).is_err()); }
    mem.put(INDEX, &newer).unwrap();
    assert!(lib.refresh(&b).is_err(), "the newer one has its own tries");
    lib.refresh(&b).unwrap();
    assert!(whole(&lib));
    assert_eq!(b.entries(), 7, "the newer one not taken");

    mem.put(INDEX, b"{").unwrap();
    let (_kept, lib) = phone();
    lib.refresh(&mem).unwrap();
    assert!(whole(&lib));
}
