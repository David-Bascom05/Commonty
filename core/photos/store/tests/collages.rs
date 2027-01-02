//! What the store promises of collages: one with a Hidden photo is Hidden,
//! its picture says nothing of the photos in it, a photo that leaves stays in
//! it, and its picture changes without a second one in the library.
use commonty_photos_collage::{Change, Collage, Fresh, Size};
use commonty_photos_core::library::View;
use commonty_photos_core::pack;
use commonty_photos_render::sample;
use commonty_photos_store::facts::Facts;
use commonty_photos_store::library::{collages, make, screen_name, store, Upload};
use commonty_photos_store::{Added, Blobs, Photos, Shared};
use std::collections::BTreeMap;
use std::sync::Mutex;

type Files = BTreeMap<String, Vec<u8>>;
type Meanwhile = Box<dyn FnOnce() + Send>;
// its files, and what another device does as the first picture is kept
#[derive(Default)]
struct Mem(Mutex<Files>, Mutex<Option<Meanwhile>>);
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.lock().unwrap().insert(name.into(), bytes.to_vec());
        if name.starts_with("photos/collages/p/") { if let Some(f) = self.1.lock().unwrap().take() { f(); } }
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.lock().unwrap().remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), blake3::hash(v).to_hex().to_string())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}
impl Mem {
    fn names(&self, prefix: &str) -> Vec<String> { self.list(prefix).unwrap().into_iter().map(|(k, _)| k).collect() }
}

const T: i64 = 1_700_000_000;

struct World { b: Mem, p: Shared, facts: Facts, photos: Vec<[u8; 32]>, _dir: tempfile::TempDir }

fn world(n: u8) -> World {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let facts = Facts::alone(&dir.path().join("records")).unwrap();
    let mut p = Photos::open(dir.path(), [1; 32], [2; 32], facts.clone()).unwrap();
    let up = |i: u8| Upload { name: format!("{i}.jpg"), bytes: sample(160, 120, u32::from(i) as _), from: None, modified: T + i64::from(i), given: Default::default() };
    let photos = p.add(&b, (1..=n).map(up).collect(), T).unwrap().iter().map(|a| match a { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }).collect();
    World { b, p: Shared::new(p), facts, photos, _dir: dir }
}

fn fresh(ids: &[[u8; 32]]) -> Vec<Fresh> { ids.iter().map(|i| Fresh { photo: hex::encode(i), w: 160, h: 120, ..Fresh::default() }).collect() }
fn collage(ids: &[[u8; 32]]) -> Collage { Collage::new("Us", Size::read("post").unwrap(), None, &fresh(ids), T).unwrap() }

impl World {
    fn show(&self, id: &str, c: &Collage, shade: u32, now: i64) -> [u8; 32] {
        let lib = self.p.read();
        let hidden = lib.collage_hidden(&self.b, c).unwrap();
        let mut made = make(&lib.fp_key(), Upload { name: "Us.jpg".into(), bytes: sample(200, 250, shade as _), from: None, modified: T, given: Default::default() });
        let placed = lib.place(&self.b, &mut made).unwrap();
        drop(lib);
        let ready = store(&self.b, made, placed).unwrap();
        self.p.show_collage(&self.b, collages::Picture { id: id.into(), ready, hidden, made: c.made }, now).unwrap()
    }
    fn hide(&self, photo: &[u8; 32]) { self.p.write().change(&self.b, photo, T + 50, |l| l.hide(photo, true)).unwrap(); }
    fn trash(&self, photo: &[u8; 32]) { self.p.write().change(&self.b, photo, T + 60, |l| l.trash(photo, T + 60)).unwrap(); }
}

#[test]
fn a_collage_with_a_hidden_photo_is_hidden() {
    let w = world(4);
    // made with one
    w.hide(&w.photos[0]);
    let c = collage(&w.photos[..2]);
    let id = collages::new_id().unwrap();
    collages::save(&w.b, &id, None, &c).unwrap();
    let e = w.show(&id, &c, 1, T + 70);
    assert!(w.p.read().get(&e, false).is_none() && w.p.read().get(&e, true).unwrap().hidden);
    // and hidden later
    let c = collage(&w.photos[2..]);
    let id = collages::new_id().unwrap();
    collages::save(&w.b, &id, None, &c).unwrap();
    let e = w.show(&id, &c, 2, T + 70);
    assert!(w.p.read().get(&e, false).is_some());
    assert_eq!(w.p.write().hide_collages(&w.b, T + 80).unwrap(), 0);
    w.hide(&w.photos[3]);
    assert_eq!(w.p.write().hide_collages(&w.b, T + 80).unwrap(), 1);
    assert!(w.p.read().get(&e, false).is_none());
    // and once it is gone for good
    w.trash(&w.photos[3]);
    w.p.purge(&w.b, T + 90, true, true).unwrap();
    assert!(w.p.read().get(&w.photos[3], true).is_none());
    let c = collages::read(&w.b, &id).unwrap();
    assert!(w.p.read().collage_hidden(&w.b, &c).unwrap(), "what was hidden of it is still in it");
}

#[test]
fn whoever_gets_its_picture_gets_nothing_of_the_photos() {
    let w = world(3);
    let c = collage(&w.photos);
    let id = collages::new_id().unwrap();
    collages::save(&w.b, &id, None, &c).unwrap();
    let e = w.show(&id, &c, 1, T + 70);
    let lib = w.p.read();
    let entry = serde_json::to_string(lib.get(&e, false).unwrap()).unwrap();
    let file = lib.original(&w.b, &e, false).unwrap();
    for p in &w.photos {
        let name = hex::encode(p);
        assert!(!entry.contains(&name) && !String::from_utf8_lossy(&file).contains(&name));
    }
    assert_eq!(file, sample(200, 250, 1));
}

#[test]
fn a_photo_that_leaves_stays_in_its_collages() {
    let w = world(3);
    let id = collages::new_id().unwrap();
    collages::save(&w.b, &id, None, &collage(&w.photos[..2])).unwrap();
    let [used, missing, other] = [w.photos[0], w.photos[1], w.photos[2]];
    let picture = w.b.get(&screen_name(&used)).unwrap();
    let kept = |p: &[u8; 32]| collages::read(&w.b, &id).unwrap().pages[0].tiles.iter().find(|t| t.photo == hex::encode(p)).and_then(|t| t.kept.clone());
    for p in &w.photos { w.trash(p); }
    // one whose picture cannot be kept does not leave
    let lost = w.b.0.lock().unwrap().remove(&screen_name(&missing)).unwrap();
    assert!(w.p.purge(&w.b, T + 90, true, true).is_err());
    let here = |p: &[u8; 32]| w.p.read().library().get(p).is_some();
    assert!(!here(&used) && here(&missing) && !here(&other));
    assert_eq!(collages::picture(&w.b, &kept(&used).unwrap()).unwrap(), picture);
    assert_eq!(w.b.names("photos/collages/p/").len(), 1, "one no collage has is not kept");
    w.b.put(&screen_name(&missing), &lost).unwrap();
    w.p.purge(&w.b, T + 91, true, true).unwrap();
    assert!(!here(&missing) && collages::picture(&w.b, &kept(&missing).unwrap()).is_ok());
    // while a collage cannot be read, nothing it may have leaves
    let w = world(1);
    w.b.put(&format!("photos/collages/d/{}", "0".repeat(32)), b"{").unwrap();
    w.trash(&w.photos[0]);
    assert!(w.p.purge(&w.b, T + 90, true, true).is_err());
    assert!(w.p.read().library().get(&w.photos[0]).is_some());
}

#[test]
fn the_picture_kept_has_the_photos_edit() {
    use commonty_photos_core::recipe::{Mark, Recipe, Rect};
    let covered = |r| Recipe { markup: vec![Mark::Rect { rect: Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, color: "#ff0000".into(), width: 0.2, opacity: None }], ..r };
    let w = world(3);
    let mut c = collage(&w.photos);
    let id = collages::new_id().unwrap();
    // one covered after it came, one covered and then turned in the collage,
    // one only turned there
    let plain = Recipe { turns: 1, ..Recipe::default() };
    for (i, edit) in [(0, None), (1, Some(covered(plain.clone()))), (2, Some(plain.clone()))] {
        let t = c.pages[0].tiles.iter_mut().find(|t| t.photo == hex::encode(w.photos[i])).unwrap();
        if edit.is_some() { (t.w, t.h) = (120, 160); }
        t.edit = edit;
    }
    collages::save(&w.b, &id, None, &c).unwrap();
    for i in [0, 1] { w.p.write().edit(&w.b, &w.photos[i], T + 50, Some(covered(Recipe::default()))).unwrap(); }
    let bare: Vec<_> = w.photos.iter().map(|p| w.b.get(&screen_name(p)).unwrap()).collect();
    for p in &w.photos { w.trash(p); }
    w.p.purge(&w.b, T + 90, true, true).unwrap();
    let after = collages::read(&w.b, &id).unwrap();
    for (i, size, red) in [(0, (160, 120), true), (1, (120, 160), true), (2, (120, 160), false)] {
        let t = after.pages[0].tiles.iter().find(|t| t.photo == hex::encode(w.photos[i])).unwrap();
        let kept = collages::picture(&w.b, t.kept.as_ref().unwrap()).unwrap();
        assert_ne!(kept, bare[i], "{i}: never the bare one");
        let img = image::load_from_memory(&kept).unwrap().into_rgb8();
        assert!(t.edit.is_none() && img.dimensions() == size && (t.w, t.h) == size, "{i}");
        // its border of red, drawn in
        let p = img.get_pixel(1, 1).0;
        assert_eq!(p[0] > 200 && p[1] < 60 && p[2] < 60, red, "{i}: {p:?}");
    }
}

// with a sticker of the person's own, and with a cover in it
#[test]
fn the_picture_kept_has_what_was_put_on_the_photo() {
    let w = world(1);
    let blue = image::RgbaImage::from_pixel(40, 40, image::Rgba([0, 0, 255, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    blue.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let own = commonty_photos_store::stickers::keep(&w.b, png.get_ref()).unwrap();
    let edit = serde_json::from_value(serde_json::json!({ "markup": [{ "kind": "cover", "rect": { "x": 0, "y": 0, "w": 0.3, "h": 1 }, "color": "#FF0000" },
        { "id": "s", "kind": "sticker", "of": own.id, "at": { "x": 0.7, "y": 0.5, "w": 0.2 } }] })).unwrap();
    w.p.write().edit_over(&w.b, &w.photos[0], T + 50, Some(edit), None, &[], &[]).unwrap();
    let id = collages::new_id().unwrap();
    collages::save(&w.b, &id, None, &collage(&w.photos)).unwrap();
    w.trash(&w.photos[0]);
    w.p.purge(&w.b, T + 90, true, true).unwrap();
    let after = collages::read(&w.b, &id).unwrap();
    let img = image::load_from_memory(&collages::picture(&w.b, after.pages[0].tiles[0].kept.as_ref().unwrap()).unwrap()).unwrap().into_rgb8();
    let at = |x: f32| img.get_pixel((x * img.width() as f32) as u32, img.height() / 2).0;
    assert!(at(0.1)[0] > 200 && at(0.1)[2] < 60 && at(0.7)[2] > 200 && at(0.7)[0] < 60, "{:?} {:?}", at(0.1), at(0.7));
}

#[test]
fn what_was_cut_out_of_a_hidden_photo_stays_hidden_once_that_is_gone() {
    use commonty_photos_store::stickers;
    let w = world(2);
    let png = |shade| { let mut out = std::io::Cursor::new(Vec::new()); image::RgbaImage::from_pixel(8, 8, image::Rgba([shade, 0, 0, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap(); out.into_inner() };
    let of = |i: usize| stickers::keep_of(&w.b, &png(i as u8), Some(hex::encode(w.photos[i]))).unwrap().id;
    let (secret, other) = (of(0), of(1));
    w.hide(&w.photos[0]);
    for p in &w.photos { w.trash(p); }
    w.p.purge(&w.b, T + 90, true, true).unwrap();
    assert!(w.p.read().library().get(&w.photos[0]).is_none());
    let hidden = |id: &str| stickers::read(&w.b).stickers.iter().find(|s| s.id == id).unwrap().hidden;
    assert!(hidden(&secret) && !hidden(&other));
}

#[test]
fn a_hidden_photo_leaves_no_picture_in_a_collage_that_is_shown() {
    let w = world(2);
    let c = collage(&w.photos);
    let id = collages::new_id().unwrap();
    collages::save(&w.b, &id, None, &c).unwrap();
    let entry = w.show(&id, &c, 1, T + 40);
    w.hide(&w.photos[0]);
    w.trash(&w.photos[0]);
    // the collage is not hidden yet: the photo waits, and nothing is kept of it
    assert!(w.p.purge(&w.b, T + 90, true, true).is_err());
    assert!(w.b.names("photos/collages/p/").is_empty() && w.b.names("photos/collages/h/").is_empty());
    assert!(w.p.read().library().get(&w.photos[0]).is_some());
    w.p.write().hide_collages(&w.b, T + 91).unwrap();
    w.p.purge(&w.b, T + 92, true, true).unwrap();
    assert!(w.p.read().library().get(&w.photos[0]).is_none());
    assert!(w.b.names("photos/collages/p/").is_empty() && w.b.names("photos/collages/h/").len() == 1);
    // and it stays Hidden, for the picture kept in it
    let c = collages::read(&w.b, &id).unwrap();
    assert!(w.p.read().collage_hidden(&w.b, &c).unwrap() && w.p.read().get(&entry, true).unwrap().hidden);
    // it goes with the collage
    w.trash(&entry);
    w.p.purge(&w.b, T + 93, true, true).unwrap();
    assert!(w.b.names("photos/collages/").is_empty());
}

// what another device does between the check and the photos' leaving
#[test]
fn a_photo_changed_while_trash_is_emptied_waits() {
    let w = world(4);
    let id = collages::new_id().unwrap();
    collages::save(&w.b, &id, None, &collage(&w.photos)).unwrap();
    let [hidden, trashed, plain, covered] = [w.photos[0], w.photos[1], w.photos[2], w.photos[3]];
    for p in [hidden, plain] { w.trash(&p); }
    w.trash(&covered);
    let (dir, facts) = (tempfile::tempdir().unwrap(), w.facts.clone());
    *w.b.1.lock().unwrap() = Some(Box::new(move || {
        let (b, mut two) = (Mem::default(), Photos::open(dir.path(), [1; 32], [2; 32], facts).unwrap());
        two.refresh(&b).unwrap();
        two.change(&b, &hidden, T + 80, |l| l.hide(&hidden, true)).unwrap();
        two.change(&b, &trashed, T + 80, |l| l.trash(&trashed, T + 80)).unwrap();
        two.edit(&b, &covered, T + 80, Some(commonty_photos_core::recipe::Recipe { turns: 1, ..Default::default() })).unwrap();
    }));
    let _ = w.p.purge(&w.b, T + 90, true, true);
    assert!(w.b.1.lock().unwrap().is_none());
    w.p.refresh(&w.b).unwrap();
    let there = |p: &[u8; 32]| w.p.read().library().get(p).is_some();
    assert!(there(&hidden), "hidden since its picture was kept");
    assert!(there(&covered), "edited since its picture was kept");
    assert!(there(&trashed), "in Trash since the collages were looked at");
    assert!(!there(&plain));
}

#[test]
fn its_new_picture_takes_the_place_of_the_last() {
    let w = world(3);
    let c = collage(&w.photos);
    let id = collages::new_id().unwrap();
    collages::save(&w.b, &id, None, &c).unwrap();
    let first = w.show(&id, &c, 1, T + 70);
    {
        let mut lib = w.p.write();
        lib.change(&w.b, &first, T + 71, |l| { l.favourite(&first, true)?; l.caption(&first, Some("All of us".into())) }).unwrap();
        let a = lib.album_named(&w.b, "Family", T).unwrap();
        lib.album(&w.b, &a, |l| l.album_add(&a, &[w.photos[0], first, w.photos[1]])).unwrap();
        lib.album_details(&w.b, &a, |d| d.cover = Some(hex::encode(first))).unwrap();
    }
    let second = w.show(&id, &c, 2, T + 80);
    let lib = w.p.read();
    assert!(lib.get(&first, true).is_none() && lib.timeline().len() == 4);
    let i = lib.get(&second, false).unwrap();
    assert!(i.favourite && i.caption.as_deref() == Some("All of us") && i.taken == T);
    assert_eq!(collages::of(i), Some(id.as_str()));
    let (a, _, items) = &lib.albums_shown(false)[0];
    assert_eq!(items, &vec![w.photos[0], second, w.photos[1]]);
    assert_eq!(lib.album_kept(a).unwrap().unwrap().1.cover, Some(hex::encode(second)));
    // nothing of the last one is left but its original, which the daily pass frees
    for n in w.b.names("photos/").into_iter().filter(|n| !n.starts_with("photos/p/")) { assert!(!n.contains(&hex::encode(first)), "{n}"); }
    for n in w.b.names("photos/p/") { assert!(!pack::ids(&w.b.get(&n).unwrap()).unwrap().contains(&first), "its tile is left in {n}"); }
    assert_eq!(w.b.names("photos/o/").len(), 5);
    assert!(lib.has_tile(&second) && !lib.has_tile(&first));
    assert_eq!(lib.summary(View::Timeline, false).iter().map(|m| m.count).sum::<u32>(), 4);
}

// one put in a collage on one device while another deletes it for good
#[test]
fn what_a_collage_shows_and_has_no_picture_of_keeps_its_original() {
    use commonty_photos_store::parts::Part;
    let w = world(2);
    w.trash(&w.photos[0]);
    w.p.purge(&w.b, T + 90, true, true).unwrap();
    let id = collages::new_id().unwrap();
    let c = collage(&w.photos);
    collages::save(&w.b, &id, None, &c).unwrap();
    assert!(collages::Collages.needs(&w.b).unwrap().photos.contains(&w.photos[0]));
    w.b.put(&format!("photos/collages/d/{}", "0".repeat(32)), b"{").unwrap();
    assert!(collages::Collages.needs(&w.b).is_err(), "one that does not read may show any");
}

#[test]
fn a_collage_goes_with_its_picture_and_comes_back_from_trash() {
    let w = world(2);
    let c = collage(&w.photos);
    let id = collages::new_id().unwrap();
    collages::save(&w.b, &id, None, &c).unwrap();
    let e = w.show(&id, &c, 1, T + 70);
    w.trash(&e);
    assert_eq!(collages::read(&w.b, &id).unwrap(), c, "in Trash it is still whole");
    w.p.write().change(&w.b, &e, T + 80, |l| l.restore(&e)).unwrap();
    w.trash(&e);
    w.p.purge(&w.b, T + 90, true, true).unwrap();
    assert!(collages::all(&w.b).unwrap().is_empty() && w.p.read().library().items.len() == 2);
}

#[test]
fn two_devices_changes_are_both_kept() {
    let w = world(4);
    let was = collage(&w.photos[..2]);
    let id = collages::new_id().unwrap();
    collages::save(&w.b, &id, None, &was).unwrap();
    let (mut one, mut two) = (was.clone(), was.clone());
    let page = was.pages[0].id.clone();
    one.change(&Change::Add { page: page.clone() }, &fresh(&w.photos[2..3]), None, T + 1).unwrap();
    two.change(&Change::Add { page }, &fresh(&w.photos[3..]), None, T + 2).unwrap();
    collages::save(&w.b, &id, Some(&was), &one).unwrap();
    let both = collages::save(&w.b, &id, Some(&was), &two).unwrap();
    assert_eq!(both.photos().len(), 4);
    assert_eq!(collages::read(&w.b, &id).unwrap(), both);
    for bad in ["", "../e/x", "ABCDEF00ABCDEF00ABCDEF00ABCDEF00"] { assert!(collages::read(&w.b, bad).is_err() && collages::save(&w.b, bad, None, &was).is_err()); }
}

#[test]
fn a_persons_stickers_and_styles() {
    use commonty_photos_pieces::Words;
    use commonty_photos_store::stickers;
    let b = Mem::default();
    let (one, two) = (sample(60, 30, 1), sample(30, 30, 2));
    let a = stickers::keep(&b, &one).unwrap();
    let c = stickers::keep(&b, &two).unwrap();
    assert_eq!((a.tall, c.tall), (0.5, 1.0));
    stickers::keep(&b, &one).unwrap();
    assert_eq!(stickers::read(&b).stickers.iter().map(|s| s.id.clone()).collect::<Vec<_>>(), [a.id.clone(), c.id.clone()]);
    assert_eq!(stickers::picture(&b, &a.id).unwrap(), one);
    // what is no picture is none, nor is one whose bytes are others
    assert!(stickers::keep(&b, b"<svg onload=x>").is_err());
    b.put(&format!("photos/stickers/{}", &a.id[4..]), &two).unwrap();
    assert!(stickers::picture(&b, &a.id).is_none());
    for bad in ["pic:", "pic:../../e/x", "set:star", "own:0123"] { assert!(stickers::picture(&b, bad).is_none()); }
    stickers::forget(&b, &a.id).unwrap();
    let style = Words { text: "Hello".into(), font: "anton".into(), size: 0.2, ..Words::default() };
    let k = stickers::keep_style(&b, " Loud ", &style).unwrap();
    assert!(k.stickers.len() == 1 && k.styles[0].name == "Loud" && k.styles[0].words.font == "anton" && k.styles[0].words.text.is_empty());
    assert!(stickers::keep_style(&b, "", &style).is_err() && stickers::keep_style(&b, "Big", &Words { size: 99.0, ..style }).is_err());
    assert!(stickers::forget(&b, &k.styles[0].id).unwrap().styles.is_empty());
}
