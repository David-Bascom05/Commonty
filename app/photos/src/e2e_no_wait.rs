//! An album made while a sync waits for a box that says nothing
use crate::prelude::*;
use commonty_app_device::testing::{again, with_slow_box, PIN};
use serde_json::json;
use std::time::{Duration, Instant};

#[test]
fn an_album_is_made_while_a_sync_waits_for_a_box() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(tmp.path());
    d.photos(&json!({ "do": "albums" })).unwrap();
    slow.hold();
    let syncing = d.clone();
    let sync = std::thread::spawn(move || syncing.sync_now());
    commonty_app_device::testing::until_a_sync_waits(&d, &slow);
    let began = Instant::now();
    d.photos(&json!({ "do": "albumNew", "album": "0123456789abcdef0123456789abcdef", "name": "Summer" })).unwrap();
    assert!(began.elapsed() < Duration::from_secs(4), "waited {:?}", began.elapsed());
    assert!(slow.waiting() > 0, "the box had not answered yet");
    let shown = |d: &commonty_app_device::device::Device| d.photos(&json!({ "do": "albums" })).unwrap().to_string().contains("Summer");
    assert!(shown(&d), "not on the screen at once");
    slow.release();
    sync.join().unwrap();
    // it gave way, and another is due: nothing is refused for that
    d.photos(&json!({ "do": "albumNew", "album": "1123456789abcdef0123456789abcdef", "name": "Autumn" })).unwrap();
    // the app stopped before any box heard of it
    drop(d);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    assert!(shown(&d), "gone with the app");
}

// However little this device knows of how new its view is, what a person
// makes, marks or adds is taken
#[test]
fn a_change_is_taken_however_old_the_view_is() {
    use commonty_app_device::testing::{that_knows, KNOWN};
    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, 60]));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).unwrap();
    let mut refused = Vec::new();
    for how in KNOWN {
        let tmp = tempfile::tempdir().unwrap();
        let d = that_knows(tmp.path(), how);
        let album = "0123456789abcdef0123456789abcdef";
        let mut said = |what: &str, r: Result<(), String>| {
            if let Err(e) = r {
                refused.push(format!("{how:?}, {what}: {e}"));
            }
        };
        said("album", d.photos(&json!({ "do": "albumNew", "album": album, "name": "Summer" })).map(|_| ()));
        let added = d.photos_add(vec![("beach.jpg".into(), jpeg.clone(), 1_700_000_000)]);
        let id = added.as_ref().ok().and_then(|a| a[0]["id"].as_str().map(str::to_string));
        said("import", id.clone().map(|_| ()).ok_or(format!("{added:?}")));
        let Some(id) = id else { continue };
        said("favourite", d.photos(&json!({ "do": "favourite", "id": id, "on": true })).map(|_| ()));
        said("into the album", d.photos(&json!({ "do": "albumAdd", "album": album, "ids": [id] })).map(|_| ()));
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

// Storage is read again, a box's answer awaited, with the library let go:
// the grid opens and a photo is marked meanwhile, and the mark stands
#[test]
fn the_library_goes_on_while_storage_is_read_again() {
    use commonty_photos_store::library::{Blobs, Photos};
    use std::sync::{Mutex, RwLock};
    #[derive(Default)]
    struct Mem(Mutex<std::collections::BTreeMap<String, Vec<u8>>>);
    impl Blobs for Mem {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).cloned().ok_or_else(|| "none".into()) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(n.into(), b.to_vec()); Ok(()) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().remove(n); Ok(()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
            Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(p)).map(|(k, v)| (k.clone(), blake3::hash(v).to_string())).collect())
        }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    // storage as a refresh reads it: every list first asks for the library
    struct Asks<'a>(&'a Mem, &'a RwLock<Photos>, Mutex<Vec<bool>>, [u8; 32]);
    impl Blobs for Asks<'_> {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
            let mut asked = self.2.lock().unwrap();
            let free = self.1.try_write().map(|mut l| if asked.is_empty() { l.change(self.0, &self.3, 1_700_000_100, |l| l.favourite(&self.3, true)).unwrap(); }).is_ok();
            asked.push(free);
            self.0.list(p)
        }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, 60]));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).unwrap();
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut lib = Photos::open(dir.path(), [3; 32], [9; 32]).unwrap();
    let up = commonty_photos_store::library::Upload { name: "a.jpg".into(), bytes: jpeg, from: None, modified: 1_700_000_000, given: Default::default() };
    let added = lib.add(&b, vec![up], 1_700_000_000).unwrap();
    let commonty_photos_store::library::Added::Entry { id, .. } = added[0] else { panic!("not added") };
    let p = RwLock::new(lib);
    let asks = Asks(&b, &p, Mutex::default(), id);
    crate::photos::refresh(&p, &asks).unwrap();
    let asked = asks.2.lock().unwrap().clone();
    assert!(asked.len() > 2 && asked.iter().all(|free| *free), "held while storage was read: {asked:?}");
    assert!(p.read().unwrap().get(&id, false).unwrap().favourite, "marked meanwhile, and lost");
}
