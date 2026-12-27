//! What commonty-movies-store promises its dependents: a library over any
//! Blobs, ranges byte for byte, progress only in the person's own storage,
//! a device copy sealed under its key that reopens without the network, and
//! no write from a device whose view of storage is stale.
use commonty_movies_core::library::Kind;
use commonty_movies_core::name::parse;
use commonty_movies_core::progress::Place;
use commonty_movies_store::{Adding, Blobs, Mine, Movies, Prefs, MOST_READ};
use std::collections::BTreeMap;
use std::sync::Mutex;

struct Mem { files: Mutex<BTreeMap<String, (Vec<u8>, u64)>>, age: Option<i64> }
impl Default for Mem { fn default() -> Mem { Mem { files: Mutex::default(), age: Some(0) } } }
impl Blobs for Mem {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.files.lock().unwrap().get(n).map(|x| x.0.clone()).ok_or_else(|| format!("no {n}")) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> {
        let mut g = self.files.lock().unwrap();
        let v = g.get(n).map_or(0, |x| x.1) + 1;
        g.insert(n.into(), (b.to_vec(), v));
        Ok(())
    }
    fn delete(&self, n: &str) -> Result<(), String> { self.files.lock().unwrap().remove(n); Ok(()) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.files.lock().unwrap().iter().filter(|(k, _)| k.starts_with(p)).map(|(k, v)| (k.clone(), v.1.to_string())).collect())
    }
    fn age(&self) -> Option<i64> { self.age }
}

fn bytes(n: usize) -> Vec<u8> { (0..n).map(|i| (i as u8).wrapping_mul(29).wrapping_add(3)).collect() }

// a library with one film of `file`; the video's id and its title's
fn with_film(m: &mut Movies, lib: &Mem, file: &[u8]) -> (String, String) {
    let parsed = parse("Zabriskie Point (1970).mp4");
    let a = Adding { name: "Zabriskie Point (1970).mp4".into(), size: file.len() as u64, kind: Kind::Film, title: parsed.title.clone(), year: parsed.year,
        parsed, container: "mp4".into(), tracks: vec![], duration_ms: 60_000, subtitles: vec![], unread: vec![] };
    let t = m.title_for(lib, Kind::Film, &a.title, a.year, 100).unwrap();
    let f = file.to_vec();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f.clone()))) };
    (m.add_file(lib, &open, a, &t, 100).unwrap(), t)
}

fn files_under(dir: &std::path::Path) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { out.extend(files_under(&p)) } else { out.push(std::fs::read(&p).unwrap()) }
    }
    out
}

#[test]
fn a_space_must_be_an_id() {
    let dir = tempfile::tempdir().unwrap();
    for bad in ["", "../up", "a/b", "a b"] {
        assert!(Movies::open(dir.path(), [1; 32], [2; 32], bad).is_err(), "{bad:?} opened");
    }
}

#[test]
fn ranges_come_back_byte_for_byte_and_never_past_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let file = bytes((MOST_READ + 4096) as usize);
    let (v, _) = with_film(&mut m, &lib, &file);
    let (r, total) = m.video_range(&lib, &v, 0, u64::MAX).unwrap();
    assert_eq!((r.len() as u64, total), (MOST_READ, file.len() as u64), "one read is at most MOST_READ");
    assert_eq!(r, &file[..MOST_READ as usize]);
    let end = file.len() as u64 - 10;
    assert_eq!(m.video_range(&lib, &v, end, 100).unwrap().0, &file[end as usize..]);
    assert!(m.video_range(&lib, &v, file.len() as u64, 1).is_err());
    assert!(m.video_range(&lib, "nope", 0, 1).is_err());
}

#[test]
fn progress_ratings_and_the_list_go_only_to_the_persons_own_storage() {
    let dir = tempfile::tempdir().unwrap();
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "fam").unwrap();
    let (v, t) = with_film(&mut m, &lib, &bytes(4096));
    let before = lib.list("").unwrap();
    m.set_place(&Mine(&mine), &v, Place::new(60, Some(600), 200, "tv"), true).unwrap();
    m.rate(&Mine(&mine), &t, Some(4), 201).unwrap();
    m.list(&Mine(&mine), &t, true, 202).unwrap();
    assert_eq!(lib.list("").unwrap(), before, "the library's storage did not change");
    assert!(mine.list("movies/p/fam/").unwrap().len() == 1);
}

#[test]
fn a_device_with_a_stale_view_of_storage_does_not_write() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    for age in [None, Some(commonty_movies_store::LAG + 1)] {
        let stale = Mem { age, ..Mem::default() };
        assert!(m.title_for(&stale, Kind::Film, "Heat", Some(1995), 1).is_err());
        assert!(stale.list("").unwrap().is_empty());
    }
}

#[test]
fn the_library_reopens_from_this_device_without_the_network() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    with_film(&mut m, &lib, &bytes(4096));
    m.flush_kept();
    drop(m);
    let again = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    assert_eq!(again.library().films().len(), 1);
    // another key reads nothing of it
    let other = Movies::open(dir.path(), [9; 32], [2; 32], "me").unwrap();
    assert!(other.library().films().is_empty());
}

#[test]
fn this_devices_files_hold_no_plaintext() {
    let dir = tempfile::tempdir().unwrap();
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let file = bytes(8192);
    let (v, _) = with_film(&mut m, &lib, &file);
    m.warm(&lib, &v, 0).unwrap();
    m.set_place(&Mine(&mine), &v, Place::new(60, Some(600), 200, "tv"), true).unwrap();
    m.flush_kept();
    for f in files_under(dir.path()) {
        assert!(!f.windows(9).any(|w| w == b"Zabriskie"), "a title in the clear");
        assert!(!f.windows(64).any(|w| w == &file[1000..1064]), "video bytes in the clear");
    }
}

#[test]
fn picture_names_reveal_nothing_and_foreign_names_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let name = m.put_art(&lib, "poster Zabriskie Point", b"jpeg").unwrap();
    assert!(name.bytes().all(|c| c.is_ascii_hexdigit()) && !name.contains("Zabriskie"));
    assert_eq!(m.art(&lib, &name).unwrap().as_slice(), b"jpeg");
    for bad in ["../t/x", "a/b", ""] {
        assert!(Movies::art_object(bad).is_err());
        assert!(m.art(&lib, bad).is_err());
    }
}

#[test]
fn bad_choices_are_refused_and_good_ones_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mine = Mem::default();
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    assert!(m.prefs().lookup && m.prefs().volume == 100, "TMDB on and full sound by default");
    for bad in [
        Prefs { volume: 101, ..Prefs::default() },
        Prefs { size: "huge".into(), ..Prefs::default() },
        Prefs { language: "en/../x".into(), ..Prefs::default() },
        Prefs { sound: "en/../x".into(), ..Prefs::default() },
    ] {
        assert!(m.set_prefs(&Mine(&mine), bad).is_err());
    }
    assert!(mine.list("").unwrap().is_empty());
    let good = Prefs { language: "fr".into(), size: "large".into(), volume: 40, sound: "ger".into(), ..Prefs::default() };
    m.set_prefs(&Mine(&mine), good.clone()).unwrap();
    drop(m);
    assert_eq!(Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap().prefs(), &good);
}
