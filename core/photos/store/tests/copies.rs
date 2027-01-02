//! An edit saved as a copy (photos.md, Saving an edit): what others get of it
//! has nothing of what was cut away or covered; the original stays; a save cut
//! off leaves a whole copy or none; a copy outlives its original.
use commonty_photos_core::{copies, exif, library::View, recipe::{Mark, Recipe, Rect}, tools::Tool};
use commonty_photos_core::pack::Size;
use commonty_photos_store::copies::{drawn, write_out};
use commonty_photos_store::library::Upload;
use commonty_photos_store::{Added, Blobs, Given, Photos, Shared};
use image::{Rgb, RgbImage};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[allow(dead_code)]
#[path = "common/mod.rs"]
mod common;
use common::World;
use commonty_records_store::app::{Kept, Table};

// storage; `left`: how many writes go through before the app ends
#[derive(Default)]
struct Mem { files: Mutex<BTreeMap<String, Vec<u8>>>, left: Mutex<Option<usize>>, world: Arc<World> }
impl Mem {
    fn step(&self) -> Result<(), String> {
        match &mut *self.left.lock().unwrap() { Some(0) => Err("ended".into()), Some(n) => { *n -= 1; Ok(()) } None => Ok(()) }
    }
    fn names(&self, prefix: &str) -> Vec<String> { self.list(prefix).unwrap().into_iter().map(|(k, _)| k).collect() }
}
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.files.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.step()?; self.files.lock().unwrap().insert(name.into(), bytes.to_vec()); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.step()?; self.files.lock().unwrap().remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.files.lock().unwrap().iter().filter(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), blake3::hash(v).to_string())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

const T: i64 = 1_700_000_000;
const SECRET: Rgb<u8> = Rgb([250, 10, 200]);

// grey but for a strong colour at its right, and in a square in the middle
fn photo() -> Vec<u8> {
    let img = RgbImage::from_fn(400, 200, |x, y| if x >= 300 || ((140..160).contains(&x) && (90..110).contains(&y)) { SECRET } else { Rgb([120, 120, 120]) });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
// the right cut away, the square blurred, and lighter
fn recipe() -> Recipe {
    let mut r = Recipe { crop: Some(Rect { x: 0.0, y: 0.0, w: 0.7, h: 1.0 }), ..Recipe::default() };
    r.markup.push(Mark::Blur { rect: Rect { x: 0.3, y: 0.2, w: 0.5, h: 0.6 }, size: 0.2 });
    r.set("exposure", Some(Tool::new(1, serde_json::json!({ "amount": 0.5 }))));
    r
}
fn open(b: &Mem, dir: &tempfile::TempDir) -> Photos { Photos::open(dir.path(), [1; 32], [2; 32], b.world.facts(dir.path())).unwrap() }
fn library(b: &Mem, dir: &tempfile::TempDir) -> (Photos, [u8; 32]) {
    let mut p = open(b, dir);
    let given = Given { place: Some((42.36, -71.06)), caption: Some("At home".into()), ..Given::default() };
    let a = p.add(b, vec![Upload { name: "a.png".into(), bytes: photo(), from: None, modified: T, given }], T).unwrap();
    let Added::Entry { id, .. } = a[0] else { panic!("{a:?}") };
    (p, id)
}
fn copy(p: &mut Photos, b: &Mem, of: &[u8; 32], now: i64) -> Result<[u8; 32], String> { let pics = p.copied(b, of, false)?; p.copy(b, of, &recipe(), pics, now) }
// how far a picture goes towards the secret's colour
fn secret(jpeg: &[u8]) -> i32 { image::load_from_memory(jpeg).unwrap().into_rgb8().pixels().map(|p| i32::from(p[0]) - i32::from(p[1])).max().unwrap() }

#[test]
fn what_is_shared_is_drawn_and_has_nothing_of_what_was_hidden() {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let (mut p, of) = library(&b, &dir);
    assert!(drawn(&p, &b, &commonty_photos_pieces::Bare, p.get(&of, false).unwrap()).unwrap().is_none(), "without edits its original is shared");
    let id = copy(&mut p, &b, &of, T + 5).unwrap();
    let item = p.get(&id, false).unwrap().clone();
    let d = drawn(&p, &b, &commonty_photos_pieces::Bare, &item).unwrap().unwrap();
    let whole = image::load_from_memory(&d.file).unwrap();
    assert_eq!((whole.width(), whole.height()), (280, 200), "full size, cropped");
    for (what, j) in [("file", &d.file), ("grid", &d.pictures.grid), ("grid2x", &d.pictures.grid2x), ("screen", &d.pictures.screen), ("half", &d.pictures.half)] {
        assert!(secret(j) < 60, "{what}: {}", secret(j));
        let e = exif::read(j);
        assert!(e.lat.is_none() && e.camera.is_none(), "{what}");
        for word in ["tools", "exposure", "markup", "At home"] { assert!(!j.windows(word.len()).any(|w| w == word.as_bytes()), "{what} says {word}"); }
    }
    assert_eq!(exif::read(&d.file).taken, Some(item.taken));
    // an edit that does not read, or can't be drawn here: nothing at all
    let app = b.world.home(dir.path()).app(commonty_photos_store::facts::APP);
    let write = |text: &str| app.edit(&Table::new("photos.entries", 1), |e| e.put(id[..16].try_into().unwrap(), Kept::new("edits"), text)).unwrap();
    write("not an edit");
    assert!(drawn(&p, &b, &commonty_photos_pieces::Bare, &item).is_err());
    write(&serde_json::to_string(&recipe()).unwrap());
    let mut later = recipe();
    later.set("cover", Some(Tool { hides: true, ..Tool::new(1, serde_json::json!({})) }));
    p.edit(&b, &id, T + 9, Some(later)).unwrap();
    assert!(drawn(&p, &b, &commonty_photos_pieces::Bare, p.get(&id, false).unwrap()).is_err());
}

#[test]
fn a_copy_stands_beside_its_original_over_the_same_bytes() {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let (mut p, of) = library(&b, &dir);
    p.album_named(&b, "Trip", T).unwrap();
    let album = p.albums_shown(false)[0].0.clone();
    p.album(&b, &album, |l| l.album_add(&album, &[of])).unwrap();
    let before = p.get(&of, false).unwrap().clone();
    let id = copy(&mut p, &b, &of, T + 5).unwrap();
    assert_eq!(p.get(&of, false).unwrap(), &before, "the original is as it was");
    let c = p.get(&id, false).unwrap().clone();
    assert_eq!((c.taken, &c.place, &c.caption, &c.content, copies::original_of(&c)), (before.taken, &before.place, &before.caption, &before.content, Some(of)));
    assert_eq!(p.edits(&id).unwrap().edits, Some(recipe()));
    assert!(b.names("photos/o/").len() == 1 && p.image(&b, Size::Grid, &id, false).is_ok() && p.image(&b, Size::Screen, &id, false).is_ok());
    assert_eq!(p.albums_shown(false)[0].2, [of], "no album is told");
    // another device has it, and a copy of a copy is of the same original
    let (there, at) = (tempfile::tempdir().unwrap(), copy(&mut p, &b, &id, T + 6).unwrap());
    let mut q = open(&b, &there);
    b.world.sync_all();
    q.refresh(&b).unwrap();
    assert_eq!(q.summary(View::Timeline, false)[0].count, 3);
    assert_eq!(copies::original_of(q.get(&at, false).unwrap()), Some(of));
    // one of a hidden photo is hidden; none of one in Trash, or of no edit
    p.change(&b, &of, T + 7, |l| l.hide(&of, true)).unwrap();
    let pics = p.copied(&b, &of, true).unwrap();
    let h = p.copy(&b, &of, &recipe(), pics, T + 8).unwrap();
    assert!(p.get(&h, false).is_none() && p.get(&h, true).is_some());
    let pics = || q.copied(&b, &id, false).unwrap();
    assert!(p.copy(&b, &id, &Recipe::default(), pics(), T + 9).is_err());
    p.change(&b, &id, T + 9, |l| l.trash(&id, T + 9)).unwrap();
    assert!(p.copy(&b, &id, &recipe(), pics(), T + 9).is_err());
}

#[test]
fn a_save_that_ends_at_any_step_leaves_a_whole_copy_or_none() {
    let mut whole = 0;
    for steps in 0..40 {
        let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
        let (mut p, of) = library(&b, &dir);
        let before = p.get(&of, false).unwrap().clone();
        *b.left.lock().unwrap() = Some(steps);
        let _ = copy(&mut p, &b, &of, T + 5);
        *b.left.lock().unwrap() = None;
        // the app starts again
        let there = tempfile::tempdir().unwrap();
        let mut q = open(&b, &there);
    b.world.sync_all();
        q.refresh(&b).unwrap();
        assert_eq!(q.get(&of, false).unwrap(), &before, "{steps}");
        for i in q.library().items.values().filter(|i| i.id != of) {
            whole += 1;
            assert_eq!(q.edits(&i.id).unwrap().edits, Some(recipe()), "{steps}");
            for s in [Size::Grid, Size::Grid2x, Size::Half, Size::Screen] { assert!(q.image(&b, s, &i.id, false).is_ok(), "{steps} {s:?}"); }
            assert!(drawn(&q, &b, &commonty_photos_pieces::Bare, i).unwrap().is_some());
        }
        if whole > 2 { return; }
        assert!(steps > 3 || q.library().items.len() == 1);
    }
    panic!("no copy was ever whole");
}

#[test]
fn a_copy_outlives_its_original_as_a_file_of_its_own() {
    // cut off after any number of steps, and then done to the end
    for steps in [None, Some(0), Some(2), Some(3), Some(4), Some(5), Some(6), Some(7), Some(8), Some(9)] {
        let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
        let (mut p, of) = library(&b, &dir);
        let id = copy(&mut p, &b, &of, T + 5).unwrap();
        let old = p.get(&id, false).unwrap().content.clone();
        assert!(p.orphans().is_empty());
        p.change(&b, &of, T + 6, |l| l.trash(&of, T + 6)).unwrap();
        p.purge(&b, T + 7, true, false).unwrap();
        assert_eq!(p.orphans(), [id]);
        let want = drawn(&p, &b, &commonty_photos_pieces::Bare, p.get(&id, false).unwrap()).unwrap().unwrap().file;
        let p = Shared::new(p);
        *b.left.lock().unwrap() = steps;
        let first = write_out(&p, &b, &commonty_photos_pieces::Bare, &id, T + 8);
        *b.left.lock().unwrap() = None;
        assert!(steps.is_some() || first == Ok(true), "{first:?}");
        for id in p.read().orphans() { assert_eq!(write_out(&p, &b, &commonty_photos_pieces::Bare, &id, T + 9), Ok(true), "{steps:?}"); }
        let lib = p.read();
        let c = lib.get(&id, false).unwrap();
        assert!(c.edits.is_none() && copies::original_of(c).is_none() && c.content != old && (c.width, c.height) == (280, 200), "{steps:?} {c:?}");
        assert_eq!((c.taken, c.caption.as_deref()), (T, Some("At home")));
        assert_eq!(lib.original(&b, &id, false).unwrap(), want);
        let e = lib.edits(&id).unwrap();
        assert!(e.edits.is_none() && e.apart.is_empty(), "{e:?}");
        for s in [Size::Grid, Size::Screen, Size::Half] { assert!(secret(&lib.image(&b, s, &id, false).unwrap()) < 60, "{steps:?} {s:?}"); }
        // the old original is the freeing pass's to let go (letting.rs)
        if steps.is_none() { assert!(b.names("photos/o/").len() == 2); }
    }
}
