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
    // says which version it wrote, as a person's own storage does
    fn change(&self, n: &str, join: commonty_storage::merged::Join, _: Option<&str>, before: &[u8], mine: &[u8]) -> Result<(Option<String>, Vec<u8>), String> {
        let now = join(Some(before), &self.get(n)?, mine).ok_or("does not read")?;
        self.put(n, &now)?;
        Ok((Some(now.len().to_string()), now))
    }
    fn put_stamped(&self, n: &str, b: &[u8]) -> Result<Option<String>, String> { self.put(n, b)?; Ok(Some(b.len().to_string())) }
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

// a storage that was closed, as a lock closes it
struct Closed;
impl Blobs for Closed {
    fn get(&self, _: &str) -> Result<Vec<u8>, String> { Err("locked".into()) }
    fn put(&self, _: &str, _: &[u8]) -> Result<(), String> { Err("locked".into()) }
    fn delete(&self, _: &str) -> Result<(), String> { Err("locked".into()) }
    fn list(&self, _: &str) -> Result<Vec<(String, String)>, String> { Err("locked".into()) }
    fn age(&self) -> Option<i64> { None }
}

// what can't be looked up is not a name that is taken: it was asked for
// name after name, without an end
#[test]
fn an_upload_ends_when_its_storage_closes() {
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let (p, _) = library(dir.path(), &mem);
    let (say, ended) = channel();
    std::thread::spawn(move || {
        let up = Upload { name: "9.jpg".into(), bytes: commonty_photos_render::sample(64, 48, 9), from: None, modified: T, given: Given::default() };
        let mut made = commonty_photos_store::library::make(&p.fp_key(), up);
        let _ = say.send(p.place(&Closed, &mut made).map(drop));
    });
    assert_eq!(ended.recv_timeout(HANGS).expect("no end to it"), Err("locked".into()));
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
    // these ask no box (`merged::change_on`, `merged::update_here`)
    fn change(&self, n: &str, join: commonty_storage::merged::Join, seen: Option<&str>, before: &[u8], mine: &[u8]) -> Result<(Option<String>, Vec<u8>), String> { self.mem.change(n, join, seen, before, mine) }
    fn update_here(&self, n: &str, join: commonty_storage::merged::Join, change: &mut commonty_storage::merged::Change) -> Result<Option<Vec<u8>>, String> { self.mem.update_here(n, join, change) }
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

// Emptying Trash, the weekly pass and new thumbnails read what they are made
// from with nothing held: a change goes through at every one of their reads,
// and stays
#[test]
fn trash_the_weekly_pass_and_new_thumbnails_keep_no_change_waiting() {
    let later = T + 60 * 86_400;
    for what in ["empty", "weekly", "import", "frame"] {
        let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
        let (mut p, ids) = library(dir.path(), &mem);
        let leaves = what == "empty" || what == "weekly";
        if leaves { p.change(&mem, &ids[0], T + 1, |l| l.trash(&ids[0], T + 1)).unwrap(); }
        drop(p);
        // no pack is on this device
        let lib = Shared::new(Photos::open_with(dir.path(), [1; 32], [2; 32], 0).unwrap());
        let b = Overtaken { mem: &mem, lib: &lib, id: ids[1], asked: Mutex::new(0), held: Mutex::new(false) };
        match what {
            "empty" => assert_eq!(lib.purge(&b, T + 2, true, false).unwrap(), 1),
            "weekly" => assert_eq!(lib.weekly(&b, later).unwrap().unwrap().left_trash, 1),
            "import" => {
                let up = Upload { name: "c.jpg".into(), bytes: commonty_photos_render::sample(64, 48, 90), from: None, modified: T, given: Given::default() };
                let mut m = commonty_photos_store::library::make(&[2; 32], up);
                let placed = lib.read().place(&mem, &mut m).unwrap();
                let ready = commonty_photos_store::library::store(&mem, m, placed).unwrap();
                assert!(matches!(lib.finish(&b, vec![ready], T + 2).unwrap()[..], [Added::Entry { .. }]));
            }
            _ => lib.add_frame(&b, &ids[0], &commonty_photos_render::sample(64, 48, 90)).unwrap(),
        }
        assert!(*b.asked.lock().unwrap() > 0, "{what}: nothing was read");
        assert!(!*b.held.lock().unwrap(), "{what}: a change waited for the box");
        let now = lib.read();
        assert_eq!(now.get(&ids[1], false).unwrap().caption.as_ref().unwrap().len() as u32, *b.asked.lock().unwrap(), "{what}: a change was taken back");
        assert!(!now.image(&mem, Size::Grid, &ids[1], false).unwrap().is_empty(), "{what}: a tile was lost");
        assert_eq!(now.get(&ids[0], true).is_none(), leaves, "{what}");
    }
}

// another device changes `busy` each time it is read here; `lost` does not read
struct Restless<'a> { mem: &'a Mem, busy: String, lost: Option<String>, times: Mutex<usize> }
impl Blobs for Restless<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> {
        if self.lost.as_deref() == Some(n) { return Err("no box answers".into()); }
        let was = self.mem.get(n)?;
        if n == self.busy {
            let mut times = self.times.lock().unwrap();
            *times += 1;
            let mut now: serde_json::Value = serde_json::from_slice(&was).unwrap();
            now["caption"] = "x".repeat(*times).into();
            now["changed"] = (now["changed"].as_i64().unwrap() + 1).into();
            self.mem.put(n, &serde_json::to_vec(&now).unwrap()).unwrap();
        }
        Ok(was)
    }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

// A photo that has changed again each time it was read holds up no other:
// they leave Trash and their originals are freed, now and in the weekly
// pass. It stays itself, with its original
#[test]
fn a_photo_that_changes_at_every_read_keeps_no_other_from_leaving() {
    const WEEK: i64 = 7 * 86_400;
    let entry = |id: &[u8; 32]| format!("photos/e/{}", hex::encode(id));
    for by_hand in [true, false] {
        let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
        let (mut p, ids) = library(dir.path(), &mem);
        for id in &ids[..2] { p.change(&mem, id, T + 1, |l| l.trash(id, T + 1)).unwrap(); }
        let original = |p: &Photos, at: usize| format!("photos/o/{}", p.get(&ids[at], true).unwrap().content);
        let [steady, busy] = [0, 1].map(|at| original(&p, at));
        drop(p);
        let lib = Shared::new(Photos::open(dir.path(), [1; 32], [2; 32]).unwrap());
        let mut b = Restless { mem: &mem, busy: entry(&ids[1]), lost: None, times: Mutex::new(0) };
        let mut now = T + 60 * 86_400;
        if by_hand {
            assert!(lib.purge(&b, now, true, false).unwrap_err().contains("stay in Trash"));
        } else {
            assert_eq!(lib.weekly(&b, now).unwrap().unwrap().left_trash, 1);
        }
        let there = |n: &str| mem.get(n).is_ok();
        assert!(!there(&entry(&ids[0])) && there(&entry(&ids[1])), "by hand {by_hand}");
        assert!(there(&steady), "its original waits its time");
        assert!(lib.read().get(&ids[0], true).is_none() && lib.read().get(&ids[1], true).is_some());
        assert!(!lib.read().image(&mem, Size::Grid, &ids[1], false).unwrap().is_empty(), "its tile was lost");
        // first seen by this device's weekly pass, then freed by one after
        for _ in 0..4 { now += WEEK; lib.weekly(&b, now).unwrap().unwrap(); }
        assert!(!there(&steady), "by hand {by_hand}: never freed");
        assert!(there(&busy) && there(&entry(&ids[1])), "by hand {by_hand}");
        assert!(*b.times.lock().unwrap() > 10, "it hardly changed");
        // one not known here that does not read may refer to any original
        mem.put("photos/gone/feed", now.to_string().as_bytes()).unwrap();
        mem.put("photos/o/feed", b"x").unwrap();
        now += WEEK;
        lib.weekly(&b, now).unwrap().unwrap();
        let new = format!("photos/e/{}", "ab".repeat(32));
        mem.put(&new, b"{}").unwrap();
        b.lost = Some(new);
        for _ in 0..4 { now += WEEK; assert!(lib.weekly(&b, now).unwrap_err().contains("nothing is freed")); }
        assert!(there("photos/o/feed"), "freed without having read all");
        b.lost = None;
        mem.delete(&format!("photos/e/{}", "ab".repeat(32))).unwrap();
        lib.weekly(&b, now + WEEK).unwrap().unwrap();
        assert!(!there("photos/o/feed"), "held for good");
    }
}

// storage where another device does `then` as the entries are listed for the
// `at`th time; `lost` never reads
struct Arrives<'a> { mem: &'a Mem, at: usize, lists: Mutex<usize>, lost: Option<String>, then: &'a (dyn Fn(&Mem) + Sync) }
impl Blobs for Arrives<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { if self.lost.as_deref() == Some(n) { Err("no box answers".into()) } else { self.mem.get(n) } }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        if p == "photos/e/" {
            let mut lists = self.lists.lock().unwrap();
            *lists += 1;
            if *lists == self.at { (self.then)(self.mem); }
        }
        self.mem.list(p)
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

// An original is freed only if every entry was read, whenever in the pass one
// comes or changes: an entry never read is not made up for by another that
// changed, and one that first shows late refers to what it refers to
#[test]
fn an_original_an_entry_not_read_may_refer_to_is_never_freed() {
    const WEEK: i64 = 7 * 86_400;
    for never_read in [None, Some(true), Some(false)] {
        let mut at = 1;
        loop {
            let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
            let (p, ids) = library(dir.path(), &mem);
            drop(p);
            let lib = Shared::new(Photos::open(dir.path(), [1; 32], [2; 32]).unwrap());
            mem.put("photos/gone/feed", T.to_string().as_bytes()).unwrap();
            mem.put("photos/o/feed", b"x").unwrap();
            // seen by this device, and its time is up at the next pass
            lib.weekly(&mem, T + WEEK).unwrap().unwrap();
            let entry = |id: &[u8; 32]| format!("photos/e/{}", hex::encode(id));
            let another = {
                let mut e: serde_json::Value = serde_json::from_slice(&mem.get(&entry(&ids[0])).unwrap()).unwrap();
                (e["id"], e["content"]) = ("ab".repeat(32).into(), "feed".into());
                serde_json::to_vec(&e).unwrap()
            };
            let new = entry(&[0xab; 32]);
            if never_read == Some(true) { mem.put(&new, &another).unwrap(); }
            let then = |mem: &Mem| match never_read {
                None => {}
                Some(false) => mem.put(&new, &another).unwrap(),
                Some(true) => {
                    let mut e: serde_json::Value = serde_json::from_slice(&mem.get(&entry(&ids[1])).unwrap()).unwrap();
                    e["caption"] = "changed meanwhile".into();
                    mem.put(&entry(&ids[1]), &serde_json::to_vec(&e).unwrap()).unwrap();
                }
            };
            let b = Arrives { mem: &mem, at, lists: Mutex::new(0), lost: (never_read == Some(true)).then(|| new.clone()), then: &then };
            let did = lib.weekly(&b, T + 5 * WEEK);
            let there = mem.get("photos/o/feed").is_ok();
            if *b.lists.lock().unwrap() < at { assert!(at > 3, "listed {} times", at - 1); break; }
            assert_eq!(there, never_read.is_some(), "{never_read:?}, at list {at}: {did:?}");
            at += 1;
        }
    }
}

// the first delete of an entry, and another device puts `back` out of Trash
struct PutBack<'a> { mem: &'a Mem, back: Mutex<Vec<String>> }
impl Blobs for PutBack<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.mem.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> {
        if n.starts_with("photos/e/") {
            for back in std::mem::take(&mut *self.back.lock().unwrap()).iter().filter(|b| *b != n) {
                let mut e: serde_json::Value = serde_json::from_slice(&self.mem.get(back).unwrap()).unwrap();
                (e["trashed"], e["changed"]) = (serde_json::Value::Null, (T + 50).into());
                self.mem.put(back, &serde_json::to_vec(&e).unwrap()).unwrap();
            }
        }
        self.mem.delete(n)
    }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

// Each photo is looked at again right before it is deleted
#[test]
fn a_photo_put_back_while_others_leave_trash_stays() {
    let (dir, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let (mut p, ids) = library(dir.path(), &mem);
    for id in &ids { p.change(&mem, id, T + 1, |l| l.trash(id, T + 1)).unwrap(); }
    let lib = Shared::new(p);
    let entry = |id: &[u8; 32]| format!("photos/e/{}", hex::encode(id));
    let b = PutBack { mem: &mem, back: Mutex::new(ids.iter().map(entry).collect()) };
    assert!(lib.purge(&b, T + 2, true, false).unwrap_err().contains("stay in Trash"));
    let left: Vec<&[u8; 32]> = ids.iter().filter(|id| mem.get(&entry(id)).is_ok()).collect();
    assert_eq!(left.len(), 1);
    lib.refresh(&mem).unwrap();
    assert!(lib.read().get(left[0], false).unwrap().trashed.is_none());
    assert!(!lib.read().image(&mem, Size::Grid, left[0], false).unwrap().is_empty(), "its tile was lost");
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
