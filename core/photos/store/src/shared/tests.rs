use super::*;
use crate::library::Upload;
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(name.into(), bytes.to_vec()); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.lock().unwrap().remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().keys().filter(|k| k.starts_with(prefix)).map(|k| (k.clone(), String::new())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

#[derive(Default)]
struct Album(BTreeMap<String, Vec<u8>>);
impl Space for Album {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.get(name).cloned().ok_or_else(|| "no such file".into()) }
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.insert(name.into(), bytes.to_vec()); Ok(()) }
    fn remove(&mut self, name: &str) -> Result<(), String> { self.0.remove(name).map(|_| ()).ok_or_else(|| "no such file".into()) }
    fn names(&self) -> Vec<String> { self.0.keys().cloned().collect() }
}

fn jpeg(seed: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([(x + seed) as u8, (y * 3) as u8, (seed * 7) as u8]));
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 85).encode(img.as_raw(), 640, 480, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}
const T: i64 = 1_700_000_000;

#[test]
fn an_album_shares_copies_and_taking_one_out_leaves_every_library_alone() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut lib = Photos::open(d.path(), [3; 32], [9; 32]).unwrap();
    let up = |n: &str, s| Upload { name: n.into(), bytes: jpeg(s), from: Some("test".into()), modified: T + s as i64 };
    let ids: Vec<[u8; 32]> = lib.add(&b, vec![up("a.jpg", 1), up("b.jpg", 2), up("c.jpg", 3)], T).unwrap().into_iter()
        .map(|a| match a { crate::Added::Entry { id, .. } => id, crate::Added::Failed(e) => panic!("{e}") }).collect();
    lib.change(&b, &ids[2], T, |l| l.hide(&ids[2], true)).unwrap();
    let mut album = Album::default();
    name_album(&mut album, "  Grandma 90 ").unwrap();
    assert_eq!(album_name(&album), "Grandma 90");
    assert!(name_album(&mut album, " ").is_err());
    // a hidden photo is never shared
    assert!(add(&mut album, &lib, &b, &[ids[2]], "me", T).is_err());
    let added = add(&mut album, &lib, &b, &ids[..2], "me", T + 10).unwrap();
    let shown = entries(&album);
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0].name, "b.jpg", "newest first");
    // its pictures and its original, byte for byte, from the album alone
    for e in &added {
        for size in SIZES { assert!(picture(&album, e, size).unwrap().starts_with(&[0xff, 0xd8])); }
    }
    let a = shown.iter().find(|s| s.name == "a.jpg").unwrap();
    assert_eq!(original(&album, &a.entry).unwrap(), jpeg(1));
    // nothing of the library's ids goes in
    for id in &ids { assert!(album.0.keys().all(|k| !k.contains(&hex::encode(id)))); }
    // only who added it, or the album's owner, takes it out; nobody's library changes
    assert!(remove(&mut album, &a.entry, "someone else", false).is_err());
    remove(&mut album, &a.entry, "someone else", true).unwrap();
    assert_eq!(entries(&album).len(), 1);
    assert!(album.0.keys().all(|k| !k.contains(&a.entry)));
    assert_eq!(lib.original(&b, &ids[0], false).unwrap(), jpeg(1));
    // a made-up entry name reads nothing
    assert!(picture(&album, "../x", Size::Grid).is_err());
}

fn album_name(space: &dyn Space) -> String { album(space).unwrap().name }
