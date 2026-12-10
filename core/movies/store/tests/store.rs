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
        parsed, container: "mp4".into(), tracks: vec![], duration_ms: 60_000 }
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
    assert_eq!(m.purge(&lib, &Mine(&mine), 300 + 31 * 86_400).unwrap(), 2);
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
