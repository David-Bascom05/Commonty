//! What the photos store promises the app: a photo added reads back as its
//! exact original from the layout lib.rs names, identical bytes are stored
//! once, Hidden stays out unless open, this device's files are sealed, its
//! caches keep to their caps, and a hostile map file is refused.
use commonty_photos_core::kept;
use commonty_photos_core::library::View;
use commonty_photos_core::pack::Size;
use commonty_photos_render::sample;
use commonty_photos_store::cache::{Disk, Memory, Recent, PHOTOS};
use commonty_photos_store::library::{head_len, screen_name, Upload};
use commonty_photos_store::pmtiles::{self, Header, PmTiles};
use commonty_photos_store::{Added, Blobs, Given, Photos};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(name.into(), bytes.to_vec()); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.lock().unwrap().remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), format!("{}", v.len()))).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}
impl Mem {
    fn names(&self, prefix: &str) -> Vec<String> { self.list(prefix).unwrap().into_iter().map(|(k, _)| k).collect() }
}

const T: i64 = 1_700_000_000;

fn up(name: &str, bytes: Vec<u8>) -> Upload {
    Upload { name: name.into(), bytes, from: None, modified: T, given: Given::default() }
}

fn id(a: &Added) -> [u8; 32] {
    match a { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }
}

#[test]
fn an_added_photo_reads_back_its_exact_original() {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut p = Photos::open(dir.path(), [1; 32], [2; 32]).unwrap();
    let photo = sample(320, 240, 5);
    let x = id(&p.add(&b, vec![up("a.jpg", photo.clone())], T).unwrap()[0]);
    assert_eq!(p.original(&b, &x, false).unwrap(), photo);
    // the layout lib.rs promises: a kept original and a screen picture
    let o = b.names("photos/o/");
    assert_eq!(o.len(), 1);
    assert!(kept::head(&b.get(&o[0]).unwrap()).is_ok());
    assert!(b.get(&screen_name(&x)).unwrap().starts_with(&[0xff, 0xd8]));
    assert!(p.image(&b, Size::Grid, &x, false).unwrap().starts_with(&[0xff, 0xd8]));
}

#[test]
fn identical_bytes_make_two_entries_and_one_stored_original() {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut p = Photos::open(dir.path(), [1; 32], [2; 32]).unwrap();
    let photo = sample(200, 200, 9);
    let first = p.add(&b, vec![up("a.jpg", photo.clone())], T).unwrap();
    let again = p.add(&b, vec![up("copy.jpg", photo.clone())], T + 1).unwrap();
    assert!(matches!(first[0], Added::Entry { shared: false, .. }));
    assert!(matches!(again[0], Added::Entry { shared: true, .. }));
    assert_ne!(id(&first[0]), id(&again[0]));
    assert_eq!(b.names("photos/o/").len(), 1);
    assert_eq!(p.original(&b, &id(&again[0]), false).unwrap(), photo);
}

#[test]
fn a_hidden_photo_shows_only_while_hidden_is_open() {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut p = Photos::open(dir.path(), [1; 32], [2; 32]).unwrap();
    let x = id(&p.add(&b, vec![up("a.jpg", sample(100, 100, 1))], T).unwrap()[0]);
    p.change(&b, &x, T + 1, |l| l.hide(&x, true)).unwrap();
    assert!(p.get(&x, false).is_none());
    assert!(p.original(&b, &x, false).is_err());
    assert!(p.summary(View::Hidden, false).is_empty());
    assert!(p.summary(View::Timeline, false).is_empty());
    assert!(p.get(&x, true).is_some());
    assert_eq!(p.summary(View::Hidden, true).iter().map(|m| m.count).sum::<u32>(), 1);
}

#[test]
fn another_device_sees_the_library_after_refresh() {
    let (b, d1, d2) = (Mem::default(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = Photos::open(d1.path(), [1; 32], [2; 32]).unwrap();
    let x = id(&one.add(&b, vec![up("a.jpg", sample(100, 80, 3))], T).unwrap()[0]);
    let mut two = Photos::open(d2.path(), [7; 32], [2; 32]).unwrap();
    assert!(two.is_empty());
    two.refresh(&b).unwrap();
    assert_eq!(two.get(&x, false).map(|i| i.name.as_str()), Some("a.jpg"));
}

#[test]
fn this_devices_files_are_sealed_to_its_key() {
    let dir = tempfile::tempdir().unwrap();
    let secret = b"the library's own small records";
    Disk::new(dir.path(), [4; 32]).unwrap().put("local/a", secret).unwrap();
    assert_eq!(Disk::new(dir.path(), [4; 32]).unwrap().get("local/a").unwrap(), secret);
    assert_eq!(Disk::new(dir.path(), [5; 32]).unwrap().get("local/a"), None);
    for f in std::fs::read_dir(dir.path()).unwrap() {
        let raw = std::fs::read(f.unwrap().path()).unwrap();
        assert!(!raw.windows(secret.len()).any(|w| w == secret), "plaintext on disk");
    }
}

#[test]
fn the_recent_cache_keeps_to_its_cap_least_recent_out_first() {
    let dir = tempfile::tempdir().unwrap();
    let r = Recent::new(dir.path(), [6; 32], 2500, PHOTOS).unwrap();
    for n in ["photos/s/a", "photos/s/b", "photos/s/c"] { r.put(n, &[1; 1000]); }
    r.get("photos/s/a");
    r.settle();
    assert!(r.bytes() <= 2500);
    assert!(r.has("photos/s/a") && r.has("photos/s/c") && !r.has("photos/s/b"));
    // a cap of 0 keeps nothing, and nothing past the cap alone is kept
    r.put("photos/s/big", &[1; 3000]);
    assert!(!r.has("photos/s/big"));
    let none = Recent::new(tempfile::tempdir().unwrap().path(), [6; 32], 0, PHOTOS).unwrap();
    none.put("photos/s/a", b"x");
    assert!(!none.has("photos/s/a"));
}

#[test]
fn memory_keeps_to_its_bytes_least_recent_out_first() {
    let m = Memory::new(250);
    for n in ["a", "b", "c"] { m.put(n, Arc::new(vec![0; 100])); }
    assert!(!m.has("a") && m.has("b") && m.has("c"));
    m.get("b");
    m.put("d", Arc::new(vec![0; 100]));
    assert!(m.has("b") && !m.has("c") && m.has("d"));
}

#[test]
fn a_videos_opening_is_bounded_and_never_past_its_end() {
    assert_eq!(head_len(500, 10_000), 500);
    assert!(head_len(10 << 30, 1000) <= 32 << 20);
    assert!(head_len(1 << 30, 3_600_000) >= 1 << 20);
    assert_eq!(head_len(100 << 20, 0), 32 << 20);
}

#[test]
fn map_tile_ids_follow_the_pmtiles_curve() {
    assert_eq!(pmtiles::tile_id(0, 0, 0), Some(0));
    let mut z1: Vec<u64> = [(0, 0), (0, 1), (1, 0), (1, 1)].iter().map(|&(x, y)| pmtiles::tile_id(1, x, y).unwrap()).collect();
    z1.sort();
    assert_eq!(z1, [1, 2, 3, 4]);
    assert_eq!(pmtiles::tile_id(2, 0, 0), Some(5));
    assert_eq!(pmtiles::tile_id(1, 2, 0), None);
    assert_eq!(pmtiles::tile_id(32, 0, 0), None);
}

#[test]
fn a_hostile_map_file_is_refused_not_a_panic() {
    assert!(Header::parse(b"PMTiles").is_err());
    assert!(PmTiles::open(b"not a map at all".to_vec()).is_err());
    let mut head = b"PMTiles\x03".to_vec();
    head.resize(pmtiles::HEADER as usize, 0);
    head[97] = 9;
    assert!(Header::parse(&head).is_err(), "an unknown compression");
    // a directory claiming more entries than its bytes hold
    assert!(pmtiles::parse_directory(&[0xff, 0xff, 0x3f]).is_err());
    assert!(pmtiles::parse_directory(&[]).is_err());
}
