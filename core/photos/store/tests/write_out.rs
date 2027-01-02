//! A copy written out as a file of its own (photos.md, Saving an edit), where
//! another device, a cut-off or a second import comes between: no edit, file
//! or photo is lost, and nothing stays stored that no photo needs.
use commonty_photos_core::pack::Size;
use commonty_photos_core::{copies, library::Item, recipe::{Recipe, Rect}};
use commonty_photos_pieces::Bare;
use commonty_photos_store::copies::{drawn, write_out, write_out_all};
use commonty_photos_store::library::{make, read_original, Upload};
use commonty_photos_store::{joined, Added, Blobs, Photos, Shared};
use image::{Rgb, RgbImage};
use std::collections::BTreeMap;
use std::sync::Mutex;

// storage; `left`: how many writes go through before the app ends; `away`: a
// file no box gives now
#[derive(Default)]
struct Mem { files: Mutex<BTreeMap<String, Vec<u8>>>, left: Mutex<Option<usize>>, away: Mutex<Option<String>> }
impl Mem {
    fn step(&self) -> Result<(), String> { match &mut *self.left.lock().unwrap() { Some(0) => Err("ended".into()), Some(n) => { *n -= 1; Ok(()) } None => Ok(()) } }
    fn count(&self, prefix: &str) -> usize { self.list(prefix).unwrap().len() }
}
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        if self.away.lock().unwrap().as_deref() == Some(name) { return Err("no box answers".into()); }
        self.files.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into())
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.step()?; self.files.lock().unwrap().insert(name.into(), bytes.to_vec()); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.step()?; self.files.lock().unwrap().remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> { Ok(self.files.lock().unwrap().iter().filter(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), blake3::hash(v).to_string())).collect()) }
    fn age(&self) -> Option<i64> { Some(0) }
}

const T: i64 = 1_700_000_000;
const LATER: i64 = 200 * 86_400;
fn photo() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    RgbImage::from_fn(400, 200, |x, _| if x >= 300 { Rgb([250, 10, 200]) } else { Rgb([120, 120, 120]) }).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
fn up() -> Upload { Upload { name: "a.png".into(), bytes: photo(), from: None, modified: T, given: Default::default() } }
fn open(dir: &tempfile::TempDir) -> Photos { Photos::open(dir.path(), [1; 32], [2; 32]).unwrap() }
fn fresh(b: &Mem) -> Photos { let mut p = Photos::open(&tempfile::tempdir().unwrap().keep(), [1; 32], [2; 32]).unwrap(); p.refresh(b).unwrap(); p }
fn crop(w: f32) -> Recipe { Recipe { crop: Some(Rect { x: 0.0, y: 0.0, w, h: 1.0 }), ..Recipe::default() } }
fn entry(id: &[u8; 32]) -> String { format!("photos/e/{}", hex::encode(id)) }
fn size(j: &[u8]) -> (u32, u32) { let i = image::load_from_memory(j).unwrap(); (i.width(), i.height()) }
// what a person sees of it, at full size
fn shown(b: &Mem, p: &Photos, id: &[u8; 32]) -> (u32, u32) {
    match drawn(b, &Bare, p.get(id, true).unwrap()).unwrap() { Some(d) => size(&d.file), None => size(&p.original(b, id, true).unwrap()) }
}
fn freed(b: &Mem) -> Photos { let mut q = fresh(b); for d in [T + LATER, T + 2 * LATER] { q.gc(b, d).unwrap(); } q }

// a library with a copy, cropped to half, whose original is not there any more
fn orphan(b: &Mem) -> (Photos, [u8; 32], [u8; 32]) {
    let mut p = fresh(b);
    let Added::Entry { id: of, .. } = p.add(b, vec![up()], T).unwrap()[0] else { panic!() };
    let pics = p.copied(b, &of, true).unwrap();
    let id = p.copy(b, &of, &crop(0.5), pics, T + 5).unwrap();
    gone(&mut p, b, &of);
    (p, of, id)
}
fn gone(p: &mut Photos, b: &Mem, of: &[u8; 32]) { p.change(b, of, T + 6, |l| l.trash(of, T + 6)).unwrap(); p.purge(b, T + 6, true, true).unwrap(); }

#[test]
fn an_edit_from_another_device_is_written_out_and_not_the_one_before_it() {
    for all in [true, false] {
        let b = Mem::default();
        let (p, _, id) = orphan(&b);
        fresh(&b).edit(&b, &id, T + 50, Some(crop(0.9))).unwrap();
        let p = Shared::new(p);
        // this device has not read its library again
        if all { assert_eq!(write_out_all(&p, &b, &Bare, T + 100), 1); } else { assert_eq!(write_out(&p, &b, &Bare, &id, T + 100), Ok(true)); }
        let q = fresh(&b);
        assert!(q.get(&id, true).unwrap().edits.is_none());
        assert_eq!(size(&q.original(&b, &id, true).unwrap()), (360, 200));
    }
}

#[test]
fn an_edit_is_drawn_once_whoever_wrote_the_copy_out() {
    for (what, at, based) in [("favourite", T + 200, true), ("trash", T + 200, true), ("edit", T + 200, true), ("edit", T + 50, true), ("edit", T + 200, false)] {
        let b = Mem::default();
        let (p, _, id) = orphan(&b);
        let before = b.get(&entry(&id)).unwrap();
        let p = Shared::new(p);
        assert_eq!(write_out(&p, &b, &Bare, &id, T + 100), Ok(true));
        let mut theirs: Item = serde_json::from_slice(&before).unwrap();
        match what { "favourite" => theirs.favourite = true, "trash" => theirs.trashed = Some(at), _ => theirs.edits = Some(crop(0.25)) }
        theirs.changed = at;
        let (mine, theirs) = (b.get(&entry(&id)).unwrap(), serde_json::to_vec(&theirs).unwrap());
        let base = based.then_some(&before[..]);
        let one = joined::entry(base, &mine, &theirs).unwrap();
        assert_eq!(one, joined::entry(base, &theirs, &mine).unwrap(), "the same either way round");
        b.put(&entry(&id), &one).unwrap();
        let want = if what == "edit" && at > T + 100 { (100, 200) } else { (200, 200) };
        let q = fresh(&b);
        let i = q.get(&id, true).unwrap();
        assert_eq!((shown(&b, &q, &id), i.favourite, i.trashed.is_some()), (want, what == "favourite", what == "trash"), "{what} {at}");
        // and as a file of its own, with only that stored in the end
        let q = Shared::new(q);
        write_out_all(&q, &b, &Bare, T + 300);
        let r = freed(&b);
        let i = r.get(&id, true).unwrap();
        assert!(i.edits.is_none() && copies::original_of(i).is_none() && copies::beside(i).is_empty(), "{what} {at}");
        assert_eq!(size(&r.original(&b, &id, true).unwrap()), want, "{what} {at}");
        for s in [Size::Screen, Size::Half] { let (w, h) = size(&r.image(&b, s, &id, true).unwrap()); assert!((w * want.1).abs_diff(h * want.0) < 3 * want.1, "{what} {at} {s:?}: {w}x{h}"); }
        assert_eq!((b.count("photos/o/"), b.count("photos/gone/")), (1, 0), "{what} {at}");
    }
}

// the other device was away for so long that the old original was freed
#[test]
fn an_edit_of_a_file_that_is_freed_leaves_the_photo_there_is() {
    let b = Mem::default();
    let (p, _, id) = orphan(&b);
    let before = b.get(&entry(&id)).unwrap();
    write_out(&Shared::new(p), &b, &Bare, &id, T + 100).unwrap();
    freed(&b);
    assert_eq!(b.count("photos/o/"), 1);
    let mut theirs: Item = serde_json::from_slice(&before).unwrap();
    (theirs.edits, theirs.changed) = (Some(crop(0.25)), T + 200);
    let one = joined::entry(Some(&before), &b.get(&entry(&id)).unwrap(), &serde_json::to_vec(&theirs).unwrap()).unwrap();
    b.put(&entry(&id), &one).unwrap();
    // a pass that comes first frees nothing of it either
    let q = Shared::new(freed(&b));
    write_out_all(&q, &b, &Bare, T + 3 * LATER);
    let r = freed(&b);
    assert_eq!((size(&r.original(&b, &id, true).unwrap()), r.get(&id, true).unwrap().edits.is_none()), ((200, 200), true));
}

#[test]
fn a_file_brought_in_again_gets_an_entry_of_its_own_beside_a_copy() {
    let b = Mem::default();
    let (p, _, id) = orphan(&b);
    let mut m = make(&p.fp_key(), up());
    let placed = p.place(&b, &mut m).unwrap();
    assert!(p.already(&placed).is_none(), "the copy is not that photo");
    let p = Shared::new(p);
    let ready = commonty_photos_store::library::store(&b, m, placed).unwrap();
    let Added::Entry { id: new, .. } = p.finish(&b, vec![ready], T + 9).unwrap()[0] else { panic!() };
    assert_eq!(write_out(&p, &b, &Bare, &id, T + 10), Ok(true));
    let q = freed(&b);
    assert_eq!((q.original(&b, &new, true).unwrap(), b.count("photos/o/")), (photo(), 2));
}

#[test]
fn an_original_that_did_not_come_is_not_taken_for_gone() {
    let b = Mem::default();
    let mut p = fresh(&b);
    let Added::Entry { id: of, .. } = p.add(&b, vec![up()], T).unwrap()[0] else { panic!() };
    let pics = p.copied(&b, &of, true).unwrap();
    let id = p.copy(&b, &of, &crop(0.5), pics, T + 5).unwrap();
    let there = tempfile::tempdir().unwrap();
    *b.away.lock().unwrap() = Some(entry(&of));
    open(&there).refresh(&b).unwrap();
    // the app starts again and does not know that something was not read
    let q = Shared::new(open(&there));
    assert!(!q.read().orphans().is_empty());
    assert_eq!(write_out(&q, &b, &Bare, &id, T + 10), Ok(false));
    assert_eq!(write_out_all(&q, &b, &Bare, T + 10), 0);
    assert!(b.count("photos/gone/") == 0 && fresh(&b.back()).get(&id, true).unwrap().edits.is_some());
}
impl Mem { fn back(&self) -> Mem { Mem { files: Mutex::new(self.files.lock().unwrap().clone()), ..Mem::default() } } }

#[test]
fn a_write_out_cut_off_leaves_nothing_behind_and_shows_the_edit_once() {
    for steps in 0..60 {
        let b = Mem::default();
        let (p, _, id) = orphan(&b);
        let p = Shared::new(p);
        *b.left.lock().unwrap() = Some(steps);
        let first = write_out(&p, &b, &Bare, &id, T + 8);
        *b.left.lock().unwrap() = None;
        let q = Shared::new(fresh(&b));
        write_out_all(&q, &b, &Bare, T + 9);
        let r = freed(&b);
        assert_eq!((shown(&b, &r, &id), size(&r.original(&b, &id, true).unwrap())), ((200, 200), (200, 200)), "{steps}");
        assert_eq!((b.count("photos/o/"), b.count("photos/gone/")), (1, 0), "{steps}");
        if first == Ok(true) && steps > 12 { return; }
    }
    panic!("never done");
}

// the boxes refuse one write and take the next: the pictures are put back
#[test]
fn a_write_out_that_is_refused_puts_the_pictures_back() {
    struct Once(Mem, Mutex<bool>);
    impl Blobs for Once {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
        fn put(&self, n: &str, x: &[u8]) -> Result<(), String> {
            if n.starts_with("photos/marks/") && std::mem::take(&mut *self.1.lock().unwrap()) { return Err("refused".into()); }
            self.0.put(n, x)
        }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    let b = Mem::default();
    let (p, _, id) = orphan(&b);
    let b = Once(b, Mutex::new(true));
    assert!(write_out(&Shared::new(p), &b, &Bare, &id, T + 8).is_err());
    let q = fresh(&b.0);
    assert!(q.get(&id, true).unwrap().edits.is_some());
    assert_eq!(size(&q.image(&b, Size::Screen, &id, true).unwrap()), (400, 200));
}

#[test]
fn two_devices_that_write_it_out_at_once_leave_one_file() {
    let b = Mem::default();
    let (p, _, id) = orphan(&b);
    let before = b.get(&entry(&id)).unwrap();
    assert_eq!(write_out(&Shared::new(p), &b, &Bare, &id, T + 100), Ok(true));
    // the other's, as if neither had heard of it
    let mine = std::mem::replace(b.files.lock().unwrap().get_mut(&entry(&id)).unwrap(), before.clone());
    assert_eq!(write_out(&Shared::new(fresh(&b)), &b, &Bare, &id, T + 100), Ok(true));
    let theirs = b.get(&entry(&id)).unwrap();
    b.put(&entry(&id), &joined::entry(Some(&before), &mine, &theirs).unwrap()).unwrap();
    write_out_all(&Shared::new(fresh(&b)), &b, &Bare, T + 101);
    let r = freed(&b);
    assert_eq!((size(&r.original(&b, &id, true).unwrap()), b.count("photos/o/"), b.count("photos/gone/")), ((200, 200), 1, 0));
    assert!(b.list("photos/o/").unwrap().iter().all(|(n, _)| read_original(&b, n).is_ok()));
}
