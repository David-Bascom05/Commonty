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
        parsed, container: "mp4".into(), tracks: vec![], duration_ms: 60_000, subtitles: vec![], unread: vec![] }
}

fn bytes(n: usize, seed: u8) -> Vec<u8> { (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect() }

// Episodes that came in as a show each become one, for everyone in the family,
// and each person's own place goes with its episode
#[test]
fn episodes_apart_are_put_together_and_places_go_with_them() {
    let (lib, mine, theirs) = (Mem::default(), Mem::default(), Mem::default());
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let mut m = Movies::open(dirs[0].path(), [1; 32], [2; 32], "family1").unwrap();
    let add = |m: &mut Movies, name: &str, title: &str, seed: u8, now: i64| {
        let file = bytes(4096, seed);
        let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(file.clone()))) };
        let t = m.title_for(&lib, Kind::Show, title, None, now).unwrap();
        (t.clone(), m.add_file(&lib, &open, adding(name, 4096), &t, now).unwrap())
    };
    let (two_t, two) = add(&mut m, "S01E02 Death on Sun Mountain.mkv", "S01E02 Death on Sun Mountain", 1, 100);
    let (one_t, one) = add(&mut m, "S01E01 A Rose for Lotta.mkv", "S01E01 A Rose for Lotta", 2, 101);
    let (named, _) = add(&mut m, "Maverick S01E01.mkv", "Maverick", 3, 102);
    let ids = |m: &Movies, t: &str| m.library().apart(t).iter().map(|v| v.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&m, &two_t), [two.clone(), one.clone()], "the one that is open first");
    assert!(ids(&m, &named).is_empty(), "a show with a name is offered nothing");

    // another member stopped in the second episode, on their own device
    let mut kid = Movies::open(dirs[1].path(), [4; 32], [2; 32], "family1").unwrap();
    kid.refresh(&lib, &Mine(&theirs)).unwrap();
    kid.set_place(&Mine(&theirs), &two, Place::new(600, Some(3000), 200, "tablet"), true).unwrap();
    m.set_place(&Mine(&mine), &one, Place::new(700, Some(3000), 201, "laptop"), true).unwrap();

    assert!(m.together(&lib, &[one.clone(), "nothing".into()], "Bonanza").is_err());
    let show = m.together(&lib, &[one.clone(), two.clone()], "Bonanza").unwrap();
    assert_eq!(show, one_t);
    assert_eq!(m.library().shows().iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Bonanza", "Maverick"]);
    assert_eq!(m.library().episodes(&show).iter().map(|v| v.id.clone()).collect::<Vec<_>>(), [one.clone(), two.clone()]);
    assert!(ids(&m, &show).is_empty(), "offered once");
    assert_eq!(m.library().continuing(m.records())[0].video.unwrap().id, one);

    kid.refresh(&lib, &Mine(&theirs)).unwrap();
    assert_eq!(kid.library().shows().len(), 2);
    assert_eq!(kid.records()[&show].places[&two].at, 600, "their place went with it");
    assert_eq!(kid.library().continuing(kid.records())[0].title.name, "Bonanza");
    kid.send_unsent(&Mine(&theirs)).unwrap();
    assert!(theirs.list("movies/p/family1/").unwrap().iter().any(|(n, _)| n.ends_with(&show)));

    // one that comes in so later goes to the show that is there
    let (late_t, late) = add(&mut m, "S01E03.mkv", "S01E03", 4, 300);
    assert_eq!(ids(&m, &late_t), std::slice::from_ref(&late));
    assert_eq!(m.together(&lib, &[late], "bonanza").unwrap(), show);
    assert_eq!(m.library().episodes(&show).len(), 3);
}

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

// an MP4 added when its subtitles were not read yet: read later from the
// stored original, kept as an import keeps them, once; nothing of it is
// kept or lost while storage does not answer
#[test]
fn an_older_mp4s_subtitles_are_read_from_storage() {
    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> { [&((8 + body.len()) as u32).to_be_bytes()[..], kind, body].concat() }
    fn nums(n: &[u32]) -> Vec<u8> { n.iter().flat_map(|v| v.to_be_bytes()).collect() }
    struct Silent<'a>(&'a Mem, u64);
    impl Blobs for Silent<'_> {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
        fn age(&self) -> Option<i64> { Some(0) }
        // the words' own place does not answer, the index does
        fn get_range(&self, n: &str, o: u64, l: u64) -> Result<Vec<u8>, String> { if l == self.1 { Err("offline".into()) } else { self.0.get_range(n, o, l) } }
    }
    // a pause of 1 s, then "Hallo" for 2 s, in one chunk at byte 24
    let words = [&[0u8, 0, 0, 5][..], b"Hallo"].concat();
    let stbl = [bx(b"stsd", &[nums(&[0, 1]), bx(b"tx3g", &[0; 38])].concat()), bx(b"stts", &nums(&[0, 2, 1, 1000, 1, 2000])), bx(b"stsz", &nums(&[0, 0, 2, 2, 7])),
        bx(b"stsc", &nums(&[0, 1, 1, 2, 1])), bx(b"stco", &nums(&[0, 1, 24]))].concat();
    let mdia = [bx(b"mdhd", &[nums(&[0, 0, 0, 1000, 3000]), vec![0x10, 0xb5, 0, 0]].concat()), bx(b"hdlr", &[nums(&[0, 0]), b"sbtl".to_vec(), vec![0; 13]].concat()),
        bx(b"minf", &bx(b"stbl", &stbl))].concat();
    let moov = bx(b"moov", &[bx(b"mvhd", &[nums(&[0, 0, 0, 1000, 3000]), vec![0; 80]].concat()), bx(b"trak", &bx(b"mdia", &mdia))].concat());
    let file = [bx(b"ftyp", b"isomisom"), bx(b"mdat", &words), moov].concat();
    let dir = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let f2 = file.clone();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f2.clone()))) };
    let a = Adding { subtitles: vec![("fr".into(), "WEBVTT\n".into())], unread: vec![("deu".into(), "tx3g subtitles in a .mp4 file".into())], ..adding("Heat (1995).mp4", file.len() as u64) };
    let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
    let v = m.add_file(&lib, &open, a, &t, 100).unwrap();
    let due = m.wordless(10);
    assert_eq!(due.len(), 1);
    assert_eq!(m.wordless_one(&v).map(|w| w.id), Some(v.clone()));
    assert!(commonty_movies_store::read_words(&Silent(&lib, 7), &due[0]).is_none(), "asked again another time");
    let w = commonty_movies_store::read_words(&lib, &due[0]).expect("read");
    m.set_words(&lib, &v, w).unwrap();
    assert!(m.wordless(10).is_empty() && m.wordless_one(&v).is_none(), "read once");
    let kept = &m.library().videos[&v];
    assert!(kept.unread.is_empty());
    assert_eq!(kept.subtitles.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["fr", "deu"]);
    assert_eq!(m.subtitle(&lib, &v, 1).unwrap(), ("deu".into(), "WEBVTT\n\n00:00:01.000 --> 00:00:03.000\nHallo\n\n".into()));
}

// a Matroska film added before its compressed subtitles were read, of which
// nothing was kept or said: read by its index, once, beside those it has; one
// whose index lists none is said, and not asked again
#[test]
fn an_older_matroska_films_subtitles_are_read_by_its_index() {
    fn el(id: u32, body: &[u8]) -> Vec<u8> {
        let id: Vec<u8> = id.to_be_bytes().iter().copied().skip_while(|b| *b == 0).collect();
        [id, vec![0x01], (body.len() as u64).to_be_bytes()[1..].to_vec(), body.to_vec()].concat()
    }
    let track = |n: u8, lang: &[u8]| el(0xAE, &[el(0xD7, &[n]), el(0x86, b"S_TEXT/UTF8"), el(0x22_B59C, lang)].concat());
    let film = |listed: bool| -> Vec<u8> {
        let tracks = el(0x1654_AE6B, &[track(2, b"eng"), track(3, b"ger")].concat());
        let cue = |n: u8, text: &[u8]| el(0xA0, &[el(0xA1, &[&[0x80 | n, 0x03, 0xE8, 0][..], text].concat()), el(0x9B, &2000u16.to_be_bytes())].concat());
        let (time, one, two) = (el(0xE7, &60_000u32.to_be_bytes()), cue(2, b"Hello"), cue(3, b"Hallo"));
        let cluster = el(0x1F43_B675, &[time.clone(), one.clone(), two].concat());
        let seek = |at: u64| el(0x114D_9B74, &el(0x4DBB, &[el(0x53AB, &0x1C53_BB6Bu32.to_be_bytes()), el(0x53AC, &at.to_be_bytes())].concat()));
        let from = (seek(0).len() + tracks.len()) as u64;
        let point = |n: u8, rel: usize| el(0xBB, &el(0xB7, &[el(0xF7, &[n]), el(0xF1, &from.to_be_bytes()), el(0xF0, &(rel as u64).to_be_bytes())].concat()));
        let index = el(0x1C53_BB6B, &if listed { [point(2, time.len()), point(3, time.len() + one.len())].concat() } else { point(1, 0) });
        [el(0x1A45_DFA3, &el(0x4282, b"matroska")), el(0x1853_8067, &[seek(from + cluster.len() as u64), tracks, cluster, index].concat())].concat()
    };
    let text = |lang: &str| commonty_movies_core::library::Track { kind: "text".into(), codec: "S_TEXT/UTF8".into(), language: lang.into(), width: 0, height: 0 };
    let dir = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    for (name, listed) in [("Heat (1995).mkv", true), ("Ronin (1998).mkv", false)] {
        let file = film(listed);
        let f2 = file.clone();
        let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f2.clone()))) };
        // (its English was not compressed: kept then)
        let english = "WEBVTT\n\n00:01:01.000 --> 00:01:03.000\nHello\n\n".to_string();
        let a = Adding { container: "mkv".into(), tracks: vec![text("eng"), text("ger")], subtitles: if listed { vec![("eng".into(), english)] } else { vec![] }, ..adding(name, file.len() as u64) };
        let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
        let v = m.add_file(&lib, &open, a, &t, 100).unwrap();
        let due = m.wordless(10);
        assert_eq!(due.len(), 1, "{name}");
        let w = commonty_movies_store::read_words(&lib, &due[0]).expect("read");
        m.set_words(&lib, &v, w).unwrap();
        assert!(m.wordless(10).is_empty(), "read once: {name}");
        let kept = &m.library().videos[&v];
        if listed {
            assert_eq!(kept.subtitles.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["eng", "ger"]);
            assert!(m.subtitle(&lib, &v, 1).unwrap().1.contains("00:01:01.000 --> 00:01:03.000\nHallo"));
        } else {
            assert!(kept.subtitles.is_empty() && kept.unread.len() == 2, "{:?}", kept.unread);
        }
    }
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

// offline, or storage away: never refused, and never only on this device
#[test]
fn a_rating_and_my_list_that_storage_did_not_take_are_kept_and_sent_at_the_next_sync() {
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut m = Movies::open(dirs[0].path(), [1; 32], [2; 32], "family1").unwrap();
    let file = bytes(1 << 20, 3);
    let mut add = |name: &str| {
        let f = file.clone();
        let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f.clone()))) };
        let a = adding(name, file.len() as u64);
        let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
        m.add_file(&lib, &open, a, &t, 100).unwrap();
        t
    };
    let (rated, listed) = (add("Charade (1963).mp4"), add("Notorious (1946).mp4"));
    // rated on both devices before: there is a record to join
    m.rate(&Mine(&mine), &rated, Some(2), 150).unwrap();
    let mut other = Movies::open(dirs[1].path(), [3; 32], [2; 32], "family1").unwrap();
    other.refresh(&lib, &Mine(&mine)).unwrap();

    let down = Down { inner: &mine, down: std::sync::atomic::AtomicBool::new(true) };
    m.rate(&Mine(&down), &rated, Some(5), 200).expect("a rating is not refused");
    m.list(&Mine(&down), &listed, true, 201).expect("nor My list");
    assert_eq!(m.unsent().len(), 2);
    drop(m);
    let mut m = Movies::open(dirs[0].path(), [1; 32], [2; 32], "family1").unwrap();
    assert_eq!(m.records().get(&rated).unwrap().rating, Some(5), "there when the app is opened again");
    down.down.store(false, std::sync::atomic::Ordering::SeqCst);
    m.refresh(&lib, &Mine(&down)).unwrap();
    assert!(m.unsent().is_empty());
    other.refresh(&lib, &Mine(&mine)).unwrap();
    assert_eq!(other.records().get(&rated).unwrap().rating, Some(5), "the other device has it");
    assert!(other.records().get(&listed).unwrap().listed);
}

// the app sends with the library free: what is changed while a record is on
// its way is not taken for sent with it
#[test]
fn a_change_made_while_the_record_was_being_sent_stays_marked() {
    let dir = tempfile::tempdir().unwrap();
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "family1").unwrap();
    let f = bytes(1 << 20, 3);
    let len = f.len() as u64;
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f.clone()))) };
    let a = adding("Charade (1963).mp4", len);
    let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
    let v = m.add_file(&lib, &open, a, &t, 100).unwrap();
    m.place_here(&v, Place::new(600, Some(6000), 200, "laptop"), true).unwrap();
    let (name, record) = m.record_of(&t).unwrap();
    Movies::store_record_as(&Mine(&mine), &name, record.clone()).unwrap();
    let down = Down { inner: &mine, down: std::sync::atomic::AtomicBool::new(true) };
    let _ = m.rate(&Mine(&down), &t, Some(4), 201);
    m.sent(&t, &record).unwrap();
    assert_eq!(m.unsent(), vec![t.clone()], "the rating is not there yet");
    m.send_unsent(&Mine(&mine)).unwrap();
    assert!(m.unsent().is_empty());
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

// storage that does not answer reads (a sync holds the client, the boxes are
// slow): what is kept on this device must not wait for it
struct Silent<'a>(&'a Mem);
impl Blobs for Silent<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { Err(format!("storage is busy: {n}")) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

const VTT: &str = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHi\n";

#[test]
fn a_subtitle_is_read_from_this_device_while_storage_does_not_answer() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let file = bytes(1 << 16, 5);
    let f2 = file.clone();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f2.clone()))) };
    let a = Adding { subtitles: vec![("en".into(), VTT.into())], ..adding("Heat (1995).mkv", file.len() as u64) };
    let t = m.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
    let v = m.add_file(&lib, &open, a, &t, 100).unwrap();
    let (lang, text) = m.subtitle(&Silent(&lib), &v, 0).expect("the copy kept at import answers");
    assert_eq!((lang.as_str(), text.as_str()), ("en", VTT));
}

#[test]
fn a_subtitle_read_once_from_storage_is_kept_for_the_next_read() {
    // a film imported on another device, or by a version that kept none here
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut first = Movies::open(d1.path(), [1; 32], [2; 32], "me").unwrap();
    let file = bytes(1 << 16, 5);
    let f2 = file.clone();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f2.clone()))) };
    let a = Adding { subtitles: vec![("en".into(), VTT.into())], ..adding("Heat (1995).mkv", file.len() as u64) };
    let t = first.title_for(&lib, a.kind, &a.title, a.year, 100).unwrap();
    let v = first.add_file(&lib, &open, a, &t, 100).unwrap();
    let mut second = Movies::open(d2.path(), [1; 32], [2; 32], "me").unwrap();
    second.refresh(&lib, &Mine(&mine)).unwrap();
    assert!(second.subtitle(&Silent(&lib), &v, 0).is_err(), "nothing here yet, and storage silent");
    assert_eq!(second.subtitle(&lib, &v, 0).unwrap().1, VTT);
    assert_eq!(second.subtitle(&Silent(&lib), &v, 0).unwrap().1, VTT, "kept after the first read");
}

// Storage as it is while a large file goes up: the upload stands until it is let on
struct Uploading<'a> { b: &'a Mem, began: std::sync::mpsc::SyncSender<()>, on: Mutex<std::sync::mpsc::Receiver<()>> }
impl Blobs for Uploading<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.b.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.b.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.b.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.b.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
    fn put_reader(&self, n: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        let _ = self.began.send(());
        let _ = self.on.lock().unwrap().recv_timeout(std::time::Duration::from_secs(20));
        let mut all = Vec::new();
        r.read_to_end(&mut all).map_err(|e| e.to_string())?;
        self.b.put(n, &all)
    }
}

// a film plays without a break, and the page is drawn, while a large one is added
#[test]
fn a_film_plays_while_another_is_added() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let m = std::sync::RwLock::new(Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap());
    let opener = |b: Vec<u8>| move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(b.clone()))) };
    let film = bytes(3 << 20, 7);
    let playing = commonty_movies_store::add(&m, &lib, &opener(film.clone()), adding("Charade (1963).mp4", film.len() as u64), 100).unwrap().video;
    let large = bytes(4 << 20, 9);
    let (began, begins) = std::sync::mpsc::sync_channel(1);
    let (go, on) = std::sync::mpsc::channel();
    let slow = Uploading { b: &lib, began, on: Mutex::new(on) };
    std::thread::scope(|s| {
        let (m, slow, large) = (&m, &slow, &large);
        let adds = s.spawn(move || commonty_movies_store::add(m, slow, &opener(large.clone()), adding("Heat (1995).mp4", large.len() as u64), 101));
        begins.recv_timeout(Duration::from_secs(10)).unwrap();
        // played by another thread, so that one that waits is seen, not waited for
        let (said, says) = std::sync::mpsc::channel();
        let (lib, playing, film) = (&lib, &playing, &film);
        s.spawn(move || {
            for i in 0..20u64 {
                let at = i * 100_000;
                let read = m.read().unwrap().video_range(lib, playing, at, 100_000).unwrap().0;
                assert_eq!(read, film[at as usize..at as usize + 100_000]);
                // where it is, kept as it plays, and the page's own list
                m.write().unwrap().place_here(playing, Place::new(i as u32 * 60, Some(6000), 200 + i as i64, "laptop"), false).unwrap();
                assert_eq!(m.read().unwrap().library().films().len(), 1, "the one going up is not in yet");
                let _ = said.send(Instant::now());
            }
        });
        let t0 = Instant::now();
        let played = (0..20).filter(|_| says.recv_timeout(Duration::from_secs(5).saturating_sub(t0.elapsed())).is_ok()).count();
        go.send(()).unwrap();
        let added = adds.join().unwrap().unwrap().video;
        assert_eq!(played, 20, "pieces played while the other film went up");
        assert_eq!(m.read().unwrap().video_range(lib, &added, 0, large.len() as u64).unwrap().0, *large);
        assert_eq!(m.read().unwrap().library().films().len(), 2);
    });
}

// the stored copy a file was to share is gone when its entry is made: it goes up itself
#[test]
fn a_file_whose_stored_copy_went_meanwhile_goes_up_itself() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let m = std::sync::RwLock::new(Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap());
    let film = bytes(2 << 20, 3);
    let whole = film.clone();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(whole.clone()))) };
    let commonty_movies_store::Added { video: first, title, .. } = commonty_movies_store::add(&m, &lib, &open, adding("Charade (1963).mp4", film.len() as u64), 100).unwrap();
    let sent = m.read().unwrap().adder().send(&lib, &open, &adding("Charade (1963).mp4", film.len() as u64)).unwrap();
    assert_eq!(lib.list("movies/o/").unwrap().len(), 1, "kept once");
    {
        let mut m = m.write().unwrap();
        m.trash(&lib, &title, 101).unwrap();
        m.purge(&lib, 101 + 400 * 86_400).unwrap();
        assert!(!m.library().videos.contains_key(&first));
        assert!(m.enter(&lib, sent, adding("Charade (1963).mp4", film.len() as u64), 102 + 400 * 86_400).unwrap().is_none(), "not entered over a copy that is to be freed");
    }
    let again = commonty_movies_store::add(&m, &lib, &open, adding("Charade (1963).mp4", film.len() as u64), 103 + 400 * 86_400).unwrap().video;
    assert_eq!(lib.list("movies/o/").unwrap().len(), 2, "a copy of its own");
    assert_eq!(m.read().unwrap().video_range(&lib, &again, 0, film.len() as u64).unwrap().0, film);
}

// adding the same files again, here or on the person's other device, adds
// nothing; another version of the film is added beside it
#[test]
fn a_file_already_there_is_passed_over() {
    use commonty_movies_store::add;
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let lib = Mem::default();
    let here = std::sync::RwLock::new(Movies::open(one.path(), [1; 32], [2; 32], "me").unwrap());
    let opener = |b: Vec<u8>| move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(b.clone()))) };
    let (film, other) = (bytes(1 << 20, 3), bytes(1 << 20, 4));
    let a = |lib: &std::sync::RwLock<Movies>, b: &Mem, file: &Vec<u8>, name: &str, at: i64| {
        let mut what = adding(name, file.len() as u64);
        what.subtitles = vec![("eng".into(), "WEBVTT".into())];
        add(lib, b, &opener(file.clone()), what, at).unwrap()
    };
    let first = a(&here, &lib, &film, "Charade (1963).mp4", 100);
    assert!(!first.already);
    let stood = lib.0.lock().unwrap().len();
    let again = a(&here, &lib, &film, "Charade (1963).mp4", 101);
    assert_eq!((again.already, &again.video), (true, &first.video));
    // also under another name, and on a device that never saw the file itself
    assert!(a(&here, &lib, &film, "charade-dvd.mp4", 102).already);
    let mut m = Movies::open(two.path(), [3; 32], [2; 32], "me").unwrap();
    m.refresh(&lib, &Mine(&Mem::default())).unwrap();
    let there = std::sync::RwLock::new(m);
    assert!(a(&there, &lib, &film, "Charade (1963).mp4", 103).already);
    assert_eq!(lib.0.lock().unwrap().len(), stood, "nothing was written");
    // as long, but another file: a second version of the film
    let second = a(&here, &lib, &other, "Charade (1963).mp4", 104);
    assert_eq!((second.already, &second.title), (false, &first.title));
    assert_eq!(here.read().unwrap().library().films().len(), 1);
    // one in Trash is not there: it is added again
    here.write().unwrap().trash(&lib, &first.title, 105).unwrap();
    assert!(!a(&here, &lib, &film, "Charade (1963).mp4", 106).already);
}
