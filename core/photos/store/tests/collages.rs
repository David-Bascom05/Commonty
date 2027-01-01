//! What the store promises of collages: one with a Hidden photo is Hidden,
//! its picture says nothing of the photos in it, a photo that leaves stays in
//! it, and its picture changes without a second one in the library.
use commonty_photos_collage::{Change, Collage, Fresh, Size};
use commonty_photos_core::library::View;
use commonty_photos_core::pack;
use commonty_photos_render::sample;
use commonty_photos_store::library::{collages, make, screen_name, store, Upload};
use commonty_photos_store::{Added, Blobs, Photos, Shared};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(name.into(), bytes.to_vec()); Ok(()) }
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

struct World { b: Mem, p: Shared, photos: Vec<[u8; 32]>, _dir: tempfile::TempDir }

fn world(n: u8) -> World {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut p = Photos::open(dir.path(), [1; 32], [2; 32]).unwrap();
    let up = |i: u8| Upload { name: format!("{i}.jpg"), bytes: sample(160, 120, u32::from(i) as _), from: None, modified: T + i64::from(i), given: Default::default() };
    let photos = p.add(&b, (1..=n).map(up).collect(), T).unwrap().iter().map(|a| match a { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }).collect();
    World { b, p: Shared::new(p), photos, _dir: dir }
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
    assert_eq!(lib.album_kept(a).unwrap().1.cover, Some(hex::encode(second)));
    // nothing of the last one is left but its original, which the weekly pass frees
    for n in w.b.names("photos/").into_iter().filter(|n| !n.starts_with("photos/p/")) { assert!(!n.contains(&hex::encode(first)), "{n}"); }
    for n in w.b.names("photos/p/") { assert!(!pack::ids(&w.b.get(&n).unwrap()).unwrap().contains(&first), "its tile is left in {n}"); }
    assert_eq!(w.b.names("photos/gone/").len(), 1);
    assert!(lib.has_tile(&second) && !lib.has_tile(&first));
    assert_eq!(lib.summary(View::Timeline, false).iter().map(|m| m.count).sum::<u32>(), 4);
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
