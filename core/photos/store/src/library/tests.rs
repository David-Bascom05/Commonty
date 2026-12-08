use super::*;
use std::sync::Mutex;

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(name.into(), bytes.to_vec()); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.lock().unwrap().remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<String>, String> { Ok(self.0.lock().unwrap().keys().filter(|k| k.starts_with(prefix)).cloned().collect()) }
}

fn jpeg(seed: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([(x + seed) as u8, (y * 3) as u8, (seed * 7) as u8]));
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 85).encode(img.as_raw(), 640, 480, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

fn up(name: &str, bytes: Vec<u8>, modified: i64) -> Upload { Upload { name: name.into(), bytes, from: Some("test".into()), modified } }

fn device(dir: &Path) -> Photos { Photos::open(dir, [3; 32], [9; 32]).unwrap() }

#[test]
fn photos_added_on_one_device_show_on_another_from_its_own_disk() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = device(d1.path());
    let added = one.add(&b, vec![up("a.jpg", jpeg(1), 1_700_000_000), up("b.jpg", jpeg(2), 1_700_000_100), up("note.txt", b"hello".to_vec(), 1_700_000_200)], 0).unwrap();
    assert_eq!(added.len(), 3);
    let months = one.summary(View::Timeline);
    assert_eq!(months.iter().map(|m| m.count).sum::<u32>(), 3);
    let photos = one.month(View::Timeline, months[0].month);
    let Added::Entry { id, .. } = added[0] else { panic!() };
    for size in [Size::Grid, Size::Grid2x, Size::Screen] {
        assert!(one.image(&b, size, &id).unwrap().starts_with(&[0xff, 0xd8]));
    }
    assert_eq!(one.original(&b, &id).unwrap(), jpeg(1));
    // nothing here but ciphertext of the device's own key: storage holds
    // the account's files, this test's Mem stands in for it
    assert!(b.list("photos/p/g/").unwrap().len() == 1);
    // another device: its disk is empty until it takes the library once
    let mut two = device(d2.path());
    assert!(two.is_empty());
    two.refresh(&b).unwrap();
    assert_eq!(two.month(View::Timeline, months[0].month).len(), photos.len());
    // and from then on opens from its own disk, without storage
    let three = device(d2.path());
    assert_eq!(three.month(View::Timeline, months[0].month).len(), photos.len());
    assert!(three.image(&Mem::default(), Size::Grid, &id).is_ok(), "the grid comes from this device's disk");
}

#[test]
fn the_same_photo_twice_is_two_entries_sharing_verified_bytes() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let first = p.add(&b, vec![up("a.jpg", jpeg(1), 1)], 0).unwrap();
    let second = p.add(&b, vec![up("a copy.jpg", jpeg(1), 2)], 0).unwrap();
    assert!(matches!(first[0], Added::Entry { shared: false, .. }));
    assert!(matches!(second[0], Added::Entry { shared: true, .. }));
    assert_eq!(b.list("photos/o/").unwrap().len(), 1);
    assert_eq!(p.library().items.len(), 2);
    // a stored copy that no longer reads back the same is never trusted
    let k = b.list("photos/o/").unwrap()[0].clone();
    let mut bad = b.get(&k).unwrap();
    let n = bad.len();
    bad[n - 1] ^= 1;
    b.put(&k, &bad).unwrap();
    let third = p.add(&b, vec![up("again.jpg", jpeg(1), 3)], 0).unwrap();
    assert!(matches!(third[0], Added::Entry { shared: false, .. }));
    assert_eq!(b.list("photos/o/").unwrap().len(), 2);
}

#[test]
fn trash_frees_only_what_nothing_refers_to() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = p.add(&b, vec![up("a.jpg", jpeg(1), 1), up("b.jpg", jpeg(1), 2), up("c.jpg", jpeg(3), 3)], 0).unwrap();
    let ids: Vec<[u8; 32]> = a.iter().map(|x| match x { Added::Entry { id, .. } => *id, _ => panic!() }).collect();
    p.change(&b, &ids[0], |l| l.trash(&ids[0], 0)).unwrap();
    p.change(&b, &ids[2], |l| l.trash(&ids[2], 0)).unwrap();
    assert_eq!(p.purge(&b, 0, true).unwrap(), 2);
    // a's bytes are b's too: kept; c's freed
    assert_eq!(b.list("photos/o/").unwrap().len(), 1);
    assert_eq!(p.original(&b, &ids[1]).unwrap(), jpeg(1));
    assert!(b.get(&screen_name(&ids[2])).is_err());
}

#[test]
fn a_grid_tile_in_memory_is_served_in_well_under_a_millisecond() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = p.add(&b, (0..40).map(|i| up(&format!("{i}.jpg"), jpeg(i), 1_700_000_000 + i64::from(i))).collect(), 0).unwrap();
    let Added::Entry { id, .. } = a[7] else { panic!() };
    let month = p.summary(View::Timeline)[0].month;
    p.prefetch(&b, Size::Grid, month);
    let t = std::time::Instant::now();
    for _ in 0..1000 { p.image(&b, Size::Grid, &id).unwrap(); }
    assert!(t.elapsed() < std::time::Duration::from_millis(200), "{:?} for 1000 tiles", t.elapsed());
}
