//! A video cut shorter is a file and an entry of its own.
use commonty_photos_core::library::Item;
use commonty_photos_store::library::{store, Opener, Upload};
use commonty_photos_store::trimmed::{entry, made, Parts};
use commonty_photos_store::{Added, Blobs, Photos};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};

#[path = "../../core/tests/film/mod.rs"]
mod film;

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(name.into(), bytes.to_vec()); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.lock().unwrap().remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> { Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), blake3::hash(v).to_string())).collect()) }
    fn age(&self) -> Option<i64> { Some(0) }
}
const T: i64 = 1_700_000_000;
fn open(b: &Mem) -> Photos { let mut p = Photos::open(&tempfile::tempdir().unwrap().keep(), [1; 32], [2; 32]).unwrap(); p.refresh(b).unwrap(); p }
fn whole(p: &Photos, b: &Mem, id: &[u8; 32]) -> Vec<u8> { p.video_range(b, id, true, 0, 4 << 20).unwrap().0 }

#[test]
fn a_cut_video_stands_by_itself() {
    let (b, f) = (Mem::default(), film::video(false, &[]).file);
    let mut p = open(&b);
    let Added::Entry { id: of, .. } = p.add(&b, vec![Upload { name: "walk.mp4".into(), bytes: f.clone(), from: None, modified: T, given: Default::default() }], T).unwrap()[0] else { panic!() };
    p.change(&b, &of, T + 1, |l| { l.favourite(&of, true)?; l.caption(&of, Some("By the lake".into()))?; l.hide(&of, true) }).unwrap();
    assert!(p.film(&b, &of, false).is_err(), "hidden");
    let film = p.film(&b, &of, true).unwrap();
    let cut = Arc::new(film.cut(800, 1200).unwrap());
    let src = f.clone();
    let source = { let cut = cut.clone(); move || -> std::io::Result<Box<dyn commonty_photos_store::library::ReadSeek>> { let src = src.clone(); Ok(Box::new(Parts::new(cut.clone(), move |at, n| Ok(src[at as usize..(at + n.min(50)) as usize].to_vec())))) } };
    // read through, and from anywhere
    let mut all = Vec::new();
    source().unwrap().read_to_end(&mut all).unwrap();
    assert_eq!(all.len() as u64, cut.len);
    for at in (0..all.len()).step_by(37) {
        let (mut r, mut got) = (source().unwrap(), [0; 20]);
        r.read_exact(&mut got[..3]).unwrap();
        r.seek(SeekFrom::Start(at as u64)).unwrap();
        let n = 20.min(all.len() - at);
        r.read_exact(&mut got[..n]).unwrap();
        assert_eq!(got[..n], all[at..at + n]);
    }
    let item: Item = p.get(&of, true).unwrap().clone();
    let opener: Opener = &source;
    let mut m = made(&p.fp_key(), &item, cut.len, opener, None).unwrap();
    let placed = p.place(&b, &mut m).unwrap();
    let ready = entry(store(&b, m, placed).unwrap(), &item);
    let Added::Entry { id, shared: false } = p.finish(&b, vec![ready], T + 9).unwrap()[0] else { panic!() };
    let i = p.get(&id, true).unwrap().clone();
    assert!(p.get(&id, false).is_none(), "hidden as the other is");
    assert_eq!((i.taken, i.caption.as_deref(), i.name.as_str(), i.media, i.favourite, i.trashed), (item.taken, Some("By the lake"), "walk.mp4", 1, false, None));
    assert!(i.content != item.content && i.fp != item.fp && i.bytes == cut.len && i.duration_ms.abs_diff(400) <= 2, "{i:?}");
    // as it was stored it plays, and the other is as it was
    let q = open(&b);
    assert!(q.film(&b, &id, true).unwrap().duration_ms().abs_diff(400) <= 2);
    assert!(whole(&q, &b, &id).windows(8).all(|w| w != b"<1:0000>") && whole(&q, &b, &of) == f);
    // the other gone for good, it is still there
    p.change(&b, &of, T + 10, |l| l.trash(&of, T + 10)).unwrap();
    p.purge(&b, T + 10, true, true).unwrap();
    for d in [200, 400] { p.gc(&b, T + d * 86_400).unwrap(); }
    let q = open(&b);
    assert!(q.get(&of, true).is_none() && b.list("photos/o/").unwrap().len() == 1, "{:?}", b.list("photos/").unwrap());
    assert!(q.film(&b, &id, true).is_ok());
}

// a file that ends while it is read is not stored as half of one
#[test]
fn a_source_that_ends_too_soon_is_an_error() {
    let f = film::video(false, &[]).file;
    let cut = Arc::new(commonty_photos_core::trim::Film::read(&mut |at, n| Ok(f[at as usize..at as usize + n].to_vec()), f.len() as u64).unwrap().cut(800, 1200).unwrap());
    for short in [0usize, 1] {
        let mut calls = 0;
        let mut r = Parts::new(cut.clone(), |at, n| { calls += 1; if calls > 2 { Ok(vec![1; short * (n as usize + 1)]) } else { Ok(f[at as usize..(at + n) as usize].to_vec()) } });
        assert!(r.read_to_end(&mut Vec::new()).is_err());
    }
}
