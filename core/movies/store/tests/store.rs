use commonty_movies_core::library::Kind;
use commonty_movies_core::name::parse;
use commonty_movies_core::progress::Place;
use commonty_movies_store::{Adding, Blobs, Mine, Movies};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, (Vec<u8>, u64)>>);
impl Blobs for Mem {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).map(|x| x.0.clone()).ok_or_else(|| format!("no {n}")) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> {
        let mut g = self.0.lock().unwrap();
        let v = g.get(n).map_or(0, |x| x.1) + 1;
        g.insert(n.into(), (b.to_vec(), v));
        Ok(())
    }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().remove(n); Ok(()) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(p)).map(|(k, v)| (k.clone(), v.1.to_string())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

fn adding(name: &str, size: u64) -> Adding {
    let parsed = parse(name);
    Adding { name: name.into(), size, kind: if parsed.is_episode() { Kind::Show } else { Kind::Film }, title: parsed.title.clone(), year: parsed.year,
        parsed, container: "mp4".into(), tracks: vec![], duration_ms: 60_000, subtitles: vec![] }
}

fn bytes(n: usize, seed: u8) -> Vec<u8> { (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect() }

#[test]
fn add_play_and_progress_stays_personal() {
    let dir = tempfile::tempdir().unwrap();
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "family1").unwrap();
    let file = bytes(3 << 20, 7);
    let f2 = file.clone();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f2.clone()))) };
    let a = adding("Charade (1963).mp4", file.len() as u64);
    let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
    let v = m.add_file(&lib, &open, a, &t, 100).unwrap();
    // the same bytes again: a second entry, stored once
    let v2 = m.add_file(&lib, &open, adding("Charade (1963).mp4", file.len() as u64), &t, 101).unwrap();
    assert_ne!(v, v2);
    assert_eq!(lib.list("movies/o/").unwrap().len(), 1);
    assert_eq!(m.library().films().len(), 1);

    // ranges come back byte for byte, from storage and from the warm head
    let (r, total) = m.video_range(&lib, &v, 1000, 5000).unwrap();
    assert_eq!((r.as_slice(), total), (&file[1000..6000], file.len() as u64));
    m.warm(&lib, &v, 0).unwrap();
    assert_eq!(m.video_range(&lib, &v, (2 << 20) + 5, 100).unwrap().0, &file[(2 << 20) + 5..(2 << 20) + 105]);

    // progress goes to the person's own storage, never the library's
    m.set_place(&Mine(&mine), &v, Place::new(600, Some(6000), 200, "laptop"), true).unwrap();
    m.rate(&Mine(&mine), &t, Some(5), 201).unwrap();
    assert!(lib.list("movies/p/").unwrap().is_empty());
    assert_eq!(mine.list("movies/p/family1/").unwrap().len(), 1);

    // another device sees the library and the person's place
    let dir2 = tempfile::tempdir().unwrap();
    let mut other = Movies::open(dir2.path(), [3; 32], [2; 32], "family1").unwrap();
    other.refresh(&lib, &Mine(&mine)).unwrap();
    assert_eq!(other.library().continuing(other.records()).len(), 1);
    // a family member with their own storage sees the library, not the place
    let theirs = Mem::default();
    let dir3 = tempfile::tempdir().unwrap();
    let mut kid = Movies::open(dir3.path(), [4; 32], [2; 32], "family1").unwrap();
    kid.refresh(&lib, &Mine(&theirs)).unwrap();
    assert_eq!(kid.library().films().len(), 1);
    assert!(kid.library().continuing(kid.records()).is_empty());

    // Trash, then purge: both entries leave, and the original nothing refers to now
    m.trash(&lib, &t, 300).unwrap();
    assert_eq!(m.purge(&lib, 300 + 31 * 86_400).unwrap(), 2);
    assert_eq!(lib.list("movies/o/").unwrap().len(), 1, "marked, not yet freed");
    m.purge(&lib, 300 + 39 * 86_400).unwrap();
    assert!(lib.list("movies/o/").unwrap().is_empty());
}

// a video added before tracks were read at import: its length read later
// from the stored original's index, by range, and written alone
#[test]
fn an_older_video_has_its_index_read_from_storage() {
    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((8 + body.len()) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }
    let mut mvhd = vec![0u8; 12];
    mvhd.extend_from_slice(&600u32.to_be_bytes());
    mvhd.extend_from_slice(&(600 * 95u32).to_be_bytes());
    mvhd.extend_from_slice(&[0; 80]);
    let file = [bx(b"ftyp", b"isom"), bx(b"mdat", &bytes(1 << 20, 3)), bx(b"moov", &bx(b"mvhd", &mvhd))].concat();
    let dir = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let f2 = file.clone();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f2.clone()))) };
    let a = Adding { duration_ms: 0, ..adding("Ronin (1998).mp4", file.len() as u64) };
    let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
    let v = m.add_file(&lib, &open, a, &t, 100).unwrap();
    let found = m.probe_unread(&lib, 10);
    assert_eq!(found.len(), 1);
    m.set_probed(&lib, found).unwrap();
    assert_eq!(m.library().videos[&v].duration_ms, 95_000);
    assert!(m.probe_unread(&lib, 10).is_empty(), "read once");
}

// subtitles kept with their video, each its own object, read back, and gone
// with it from the Trash
#[test]
fn subtitles_are_kept_with_their_video() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let file = bytes(1 << 16, 5);
    let f2 = file.clone();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f2.clone()))) };
    let a = Adding { subtitles: vec![("en".into(), "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHi\n".into()), ("fr".into(), "WEBVTT\n".into())],
        ..adding("Heat (1995).mkv", file.len() as u64) };
    let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
    let v = m.add_file(&lib, &open, a, &t, 100).unwrap();
    assert_eq!(lib.list("movies/s/").unwrap().len(), 2);
    let (lang, text) = m.subtitle(&lib, &v, 0).unwrap();
    assert_eq!(lang, "en");
    assert!(text.contains("Hi"));
    assert!(m.subtitle(&lib, &v, 2).is_err());
    m.trash(&lib, &t, 200).unwrap();
    m.purge(&lib, 200 + 31 * 86400).unwrap();
    assert!(!lib.list("movies/s/").unwrap().is_empty(), "kept until the original goes");
    m.purge(&lib, 200 + 39 * 86400).unwrap();
    assert!(lib.list("movies/s/").unwrap().is_empty(), "gone with the video");
}

// a download: parts sealed on this device, played from them with no
// storage at all, gone when removed; room made from the oldest watched
// downloads only
#[test]
fn a_download_plays_offline_and_makes_room_only_from_watched() {
    struct Off<'a>(&'a Mem, std::sync::atomic::AtomicBool);
    impl Blobs for Off<'_> {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { if self.1.load(std::sync::atomic::Ordering::SeqCst) { Err("offline".into()) } else { self.0.get(n) } }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
        fn get_range(&self, n: &str, o: u64, l: u64) -> Result<Vec<u8>, String> { if self.1.load(std::sync::atomic::Ordering::SeqCst) { Err("offline".into()) } else { self.0.get_range(n, o, l) } }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    let dir = tempfile::tempdir().unwrap();
    let (mem, mine) = (Mem::default(), Mem::default());
    let lib = Off(&mem, std::sync::atomic::AtomicBool::new(false));
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let file = bytes(9 << 20, 9);
    let f2 = file.clone();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f2.clone()))) };
    let a = adding("Alien (1979).mkv", file.len() as u64);
    let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
    let v = m.add_file(&lib, &open, a, &t, 100).unwrap();
    let d = m.download_start(&v, true, 200).unwrap();
    assert_eq!(d.size, file.len() as u64);
    let mut i = 0;
    while !m.download_part(&lib, &v, i).unwrap() { i += 1; }
    m.download_done(&v).unwrap();
    assert_eq!(i, 2, "three parts of four MiB");
    lib.1.store(true, std::sync::atomic::Ordering::SeqCst);
    for (at, len) in [(0u64, 1000u64), ((4 << 20) - 10, 100), ((9 << 20) - 50, 50), (1 << 20, 6 << 20)] {
        let len = len.min(file.len() as u64 - at).min(8 << 20);
        let got = m.video_range(&lib, &v, at, len).unwrap().0;
        assert!(!got.is_empty() && got.len() as u64 <= len, "{at}+{len} offline: {}", got.len());
        assert!(got == file[at as usize..at as usize + got.len()], "{at}+{len} offline: other bytes");
    }
    // not watched: never removed for room
    assert!(!m.download_room(1, file.len() as u64).unwrap());
    assert!(m.downloads().contains_key(&v));
    m.set_place(&Mine(&mine), &v, Place::new(5990, Some(6000), 300, "phone"), false).unwrap();
    assert!(m.download_room(1, file.len() as u64).unwrap(), "watched: the first to go");
    assert!(m.downloads().is_empty());
    assert!(m.video_range(&lib, &v, 0, 10).is_err(), "gone from this device");
}

// The player closed while reads are still keeping what they brought: the
// close's write (its place) and the cache's writer never wait on each other.
// As the app holds the library: reads share it, the place takes it alone;
// pictures kept behind reads and put at once, past a small cap that trims
#[test]
fn a_close_while_the_cache_writes_never_waits_on_it() {
    let lib = std::sync::Arc::new(Mem::default());
    let mine = Mem::default();
    let d1 = tempfile::tempdir().unwrap();
    let one = Movies::open(d1.path(), [1; 32], [2; 32], "family1").unwrap();
    let names: Vec<String> = (0..300).map(|i| one.put_art(lib.as_ref(), &format!("poster {i}"), &bytes(64 << 10, i as u8)).unwrap()).collect();
    let d2 = tempfile::tempdir().unwrap();
    let two = Movies::open_with(d2.path(), [3; 32], [2; 32], "family1", 2 << 20).unwrap();
    two.settle();
    let two = std::sync::Arc::new(std::sync::RwLock::new(two));
    let (done, finished) = std::sync::mpsc::channel();
    let readers: Vec<_> = (0..3).map(|r| {
        let (two, lib, names) = (two.clone(), lib.clone(), names.clone());
        std::thread::spawn(move || {
            for (i, n) in names.iter().enumerate().filter(|(i, _)| i % 3 == r) {
                let m = two.read().unwrap();
                assert_eq!(*m.art(lib.as_ref(), n).unwrap(), bytes(64 << 10, i as u8));
                if i % 10 == 0 { m.put_art(lib.as_ref(), &format!("still {i}"), &bytes(32 << 10, 9)).unwrap(); }
            }
        })
    }).collect();
    std::thread::spawn(move || {
        for at in 0..300 {
            two_place(&two, &mine, at);
        }
        for r in readers { r.join().unwrap(); }
        two.read().unwrap().flush_kept();
        assert!(two.read().unwrap().recent_bytes() <= 2 << 20);
        done.send(()).unwrap();
    });
    finished.recv_timeout(std::time::Duration::from_secs(60)).expect("a close waited on the cache's writes");
}

fn two_place(two: &std::sync::RwLock<Movies>, mine: &Mem, at: u32) {
    let _ = two.write().unwrap().set_place(&Mine(mine), "00000000000000000000000000000001", Place::new(at, Some(6000), i64::from(at), "laptop"), at % 50 == 0);
}


// the person's own storage, down or up at will
struct Down<'a> { inner: &'a Mem, down: std::sync::atomic::AtomicBool }
impl Down<'_> {
    fn check(&self) -> Result<(), String> { if self.down.load(std::sync::atomic::Ordering::SeqCst) { Err("storage cannot be reached".into()) } else { Ok(()) } }
}
impl Blobs for Down<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.check()?; self.inner.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.check()?; self.inner.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.check()?; self.inner.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.check()?; self.inner.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

#[test]
fn a_place_whose_save_failed_is_marked_not_sent_and_sent_at_the_next_sync() {
    let dir = tempfile::tempdir().unwrap();
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "family1").unwrap();
    let file = bytes(1 << 20, 3);
    let f2 = file.clone();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f2.clone()))) };
    let a = adding("Charade (1963).mp4", file.len() as u64);
    let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
    let v = m.add_file(&lib, &open, a, &t, 100).unwrap();
    let down = Down { inner: &mine, down: std::sync::atomic::AtomicBool::new(true) };

    // the save to the person's own storage fails: the place stays here, with a mark that it was not sent
    assert!(m.set_place(&Mine(&down), &v, Place::new(600, Some(6000), 200, "laptop"), true).is_err());
    assert_eq!(m.unsent(), vec![t.clone()]);
    assert!(mine.list("movies/p/").unwrap().is_empty());
    // a place not asked to be stored (the player's own ticks) leaves no mark
    let before = m.unsent();
    m.set_place(&Mine(&down), &v, Place::new(650, Some(6000), 201, "laptop"), false).unwrap();
    assert_eq!(m.unsent(), before);
    // the mark is kept with the library: it is still there when the app is opened again
    drop(m);
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "family1").unwrap();
    assert_eq!(m.unsent(), vec![t.clone()]);

    // a sync while storage is down changes nothing; the next one that reaches it sends the place
    assert!(m.refresh(&lib, &Mine(&down)).is_err());
    assert_eq!(m.unsent(), vec![t.clone()]);
    down.down.store(false, std::sync::atomic::Ordering::SeqCst);
    m.refresh(&lib, &Mine(&down)).unwrap();
    assert!(m.unsent().is_empty());
    assert_eq!(mine.list("movies/p/family1/").unwrap().len(), 1);
    let dir2 = tempfile::tempdir().unwrap();
    let mut other = Movies::open(dir2.path(), [3; 32], [2; 32], "family1").unwrap();
    other.refresh(&lib, &Mine(&mine)).unwrap();
    assert_eq!(other.library().continuing(other.records()).len(), 1, "the other device sees where the person stopped");
}

// A read that this device's change overtook is not thrown away: `apply` gives it back, and `apply_over` takes in
// what another device added, keeps the change, and leaves for the next full read what only that read can say
#[test]
fn a_read_overtaken_by_a_change_is_gone_over_and_nothing_is_lost() {
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut me = Movies::open(d1.path(), [1; 32], [101; 32], "me").unwrap();
    let mut other = Movies::open(d2.path(), [2; 32], [102; 32], "me").unwrap();
    let kept = me.title_for(&lib, Kind::Film, "Kept", None, 10).unwrap();
    me.refresh(&lib, &Mine(&mine)).unwrap();
    // another device adds a title; this device reads storage; then this device changes its library
    let theirs = other.title_for(&lib, Kind::Film, "Theirs", None, 20).unwrap();
    let read = Movies::fetch(me.snapshot(), &lib, &Mine(&mine)).unwrap();
    let mine_now = me.title_for(&lib, Kind::Film, "Mine now", None, 30).unwrap();
    let given_back = me.apply(read).unwrap().expect("this device changed it since: the read is given back");
    assert!(!me.library().titles.contains_key(&theirs), "nothing was taken by apply");
    me.apply_over(given_back).unwrap();
    for id in [&kept, &theirs, &mine_now] { assert!(me.library().titles.contains_key(id), "{id}"); }
    // a title this device has is not replaced by an older read, and the next full read finds both sides in agreement
    me.refresh(&lib, &Mine(&mine)).unwrap();
    assert_eq!(me.library().titles.len(), 3);
    assert_eq!(me.unread(), 0);
}

// What this device freed while a read was under way is not brought back by going over that read
#[test]
fn going_over_an_overtaken_read_does_not_bring_back_what_this_device_freed() {
    let dir = tempfile::tempdir().unwrap();
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "family1").unwrap();
    let file = bytes(300_000, 9);
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(file.clone()))) };
    let a = adding("Charade (1963).mp4", 300_000);
    let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
    m.add_file(&lib, &open, a, &t, 100).unwrap();
    m.trash(&lib, &t, 300).unwrap();
    // read while the title and its file are still in storage, then freed here before the read is taken in
    let read = Movies::fetch(Movies::open(tempfile::tempdir().unwrap().path(), [1; 32], [2; 32], "family1").unwrap().snapshot(), &lib, &Mine(&mine)).unwrap();
    assert_eq!(m.purge(&lib, 300 + 31 * 86_400).unwrap(), 1);
    assert!(m.library().titles.is_empty() && lib.list("movies/t/").unwrap().is_empty());
    // that read began from nothing, so it lists what has just been freed; this device's change since gives it back
    let back = m.apply(read).unwrap().expect("overtaken");
    m.apply_over(back).unwrap();
    assert!(m.library().titles.is_empty() && m.library().videos.is_empty(), "freed here, not brought back by an older read");
}

// A store that takes `left` more writes and then no more, as a full disk
struct Fills<'a> { mem: &'a Mem, left: std::sync::atomic::AtomicUsize }
impl Fills<'_> {
    #[allow(deprecated)] // fetch_update supports the repository's Rust 1.85 MSRV.
    fn room(&self) -> Result<(), String> {
        self.left.fetch_update(std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst, |n| n.checked_sub(1)).map(drop).map_err(|_| "no storage space".into())
    }
}
impl Blobs for Fills<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.mem.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.room()?; self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.room()?; self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

// Adding a video stopped by a full disk at any write leaves no file for good:
// what has no entry is freed in time, and a video that was added keeps its own
#[test]
fn files_of_a_video_not_added_are_freed() {
    for n in 0.. {
        let dir = tempfile::tempdir().unwrap();
        let lib = Mem::default();
        let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
        let file = bytes(2 << 20, 7);
        let f2 = file.clone();
        let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f2.clone()))) };
        let mut a = adding("Charade (1963).mp4", file.len() as u64);
        a.subtitles = vec![("en".into(), "WEBVTT".into())];
        let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
        let full = Fills { mem: &lib, left: n.into() };
        let added = m.add_file(&full, &open, a, &t, 100).is_ok();
        // an app before this one fails to empty Trash on a mark whose file is not there
        if let Ok(marks) = lib.get("movies/marks") {
            let marks: std::collections::BTreeMap<String, i64> = serde_json::from_slice(&marks).unwrap();
            for name in marks.keys() { assert!(lib.get(name).is_ok(), "write {n}: {name} marked and not written"); }
        }
        drop(m);
        let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
        m.refresh(&lib, &Mine(&Mem::default())).unwrap();
        free(&mut m, &lib, 100 + WEEKS);
        free(&mut m, &lib, 100 + 2 * WEEKS);
        let files = lib.list("movies/o/").unwrap().len() + lib.list("movies/s/").unwrap().len();
        assert_eq!(files, if added { 2 } else { 0 }, "write {n}");
        if added { break; }
    }
}

const WEEKS: i64 = 8 * 86_400;

fn free(m: &mut Movies, b: &dyn Blobs, now: i64) {
    let Some(read) = Movies::read_unadded(b).unwrap() else { return };
    let due = m.due_unadded(&read, now).unwrap();
    Movies::free_unadded(b, due).unwrap();
}

fn device(dir: &std::path::Path) -> Movies { Movies::open(dir, [1; 32], [2; 32], "me").unwrap() }

fn add(m: &mut Movies, b: &dyn Blobs) -> Result<String, String> {
    let file = bytes(300_000, 9);
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(file.clone()))) };
    let a = adding("Charade (1963).mp4", 300_000);
    let t = m.title_for(b, a.kind, &a.title, a.year, 100)?;
    m.add_file(b, &open, a, &t, 100)
}

// Another device's entry that this library does not hold yet: nothing is freed,
// however old the note
#[test]
fn nothing_is_freed_while_an_entry_is_not_taken_in() {
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let lib = Mem::default();
    let (mut one, mut two) = (device(d1.path()), device(d2.path()));
    add(&mut one, &lib).unwrap();
    free(&mut two, &lib, 100 + WEEKS);
    free(&mut two, &lib, 100 + 3 * WEEKS);
    assert_eq!(lib.list("movies/o/").unwrap().len(), 1, "a film another device added is gone");
    two.refresh(&lib, &Mine(&Mem::default())).unwrap();
    free(&mut two, &lib, 100 + 5 * WEEKS);
    assert_eq!(lib.list("movies/o/").unwrap().len(), 1);
}

// Storage that runs `during` once, when a file has just been written
struct After<'a, F: FnMut()> { mem: &'a Mem, during: Mutex<F> }
impl<F: FnMut() + Send> Blobs for After<'_, F> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.mem.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
    fn put_reader(&self, n: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        self.mem.put_reader(n, r)?;
        (self.during.lock().unwrap())();
        Ok(())
    }
}

// An add paused for weeks, its file freed by another device meanwhile: it
// fails, and no video is left without its file
#[test]
fn an_add_whose_file_was_freed_while_it_was_paused_makes_no_video() {
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let lib = Mem::default();
    let (mut one, mut two) = (device(d1.path()), device(d2.path()));
    let during = || {
        two.refresh(&lib, &Mine(&Mem::default())).unwrap();
        free(&mut two, &lib, 100 + WEEKS);
        free(&mut two, &lib, 100 + 2 * WEEKS);
    };
    let added = add(&mut one, &After { mem: &lib, during: Mutex::new(during) });
    assert!(added.is_err_and(|e| e.contains("add it again")));
    assert!(lib.list("movies/v/").unwrap().is_empty() && lib.list("movies/o/").unwrap().is_empty());
}

// A note renewed after it was chosen keeps its file
#[test]
fn a_note_renewed_since_it_was_read_keeps_its_file() {
    let d = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = device(d.path());
    lib.put("movies/o/x", b"film").unwrap();
    lib.put("movies/adding", br#"{"movies/o/x":100}"#).unwrap();
    let read = Movies::read_unadded(&lib).unwrap().unwrap();
    assert!(m.due_unadded(&read, 100 + WEEKS).is_ok());
    let due = m.due_unadded(&read, 100 + 2 * WEEKS).unwrap();
    lib.put("movies/adding", br#"{"movies/o/x":200}"#).unwrap();
    Movies::free_unadded(&lib, due).unwrap();
    assert!(lib.get("movies/o/x").is_ok());
}

// Storage that takes no write, as for a member who may only read
struct ReadOnly<'a>(&'a Mem);
impl Blobs for ReadOnly<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
    fn put(&self, n: &str, _: &[u8]) -> Result<(), String> { panic!("wrote {n}") }
    fn delete(&self, n: &str) -> Result<(), String> { panic!("deleted {n}") }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

// A shared library: an add notes nothing, and nothing is written or freed
// there, whatever notes it has
#[test]
fn a_shared_library_is_never_written_to_free_a_file() {
    let d = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = Movies::open(d.path(), [1; 32], [2; 32], "family1").unwrap();
    add(&mut m, &lib).unwrap();
    assert!(lib.list("movies/adding").unwrap().is_empty());
    lib.put("movies/o/x", b"film").unwrap();
    lib.put("movies/adding", br#"{"movies/o/x":100}"#).unwrap();
    m.refresh(&lib, &Mine(&Mem::default())).unwrap();
    free(&mut m, &ReadOnly(&lib), 100 + WEEKS);
    free(&mut m, &ReadOnly(&lib), 100 + 3 * WEEKS);
    assert!(lib.get("movies/o/x").is_ok());
}
