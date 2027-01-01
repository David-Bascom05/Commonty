// What a TV gets of Photos (docs/design/tv.md), over real storage: the albums
// it was given, its keys open them and nothing beside them
mod common;
use commonty_photos_core::recipe::Recipe;
use commonty_photos_store::library::Upload;
use commonty_photos_store::tv::{Keys, List, Making, Pictures, Shelf};
use commonty_photos_store::{Added, Blobs, Given, Photos};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::shared::{self, RefReader};
use commonty_storage::shelf::ShelfKey;
use commonty_storage::{merged, Client};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

const T: i64 = 1_700_000_000;
const SUMMER: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
const OTHER: &str = "0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e0e";

struct Files(Mutex<Client>);
impl Blobs for Files {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).map_err(|e| e.to_string()) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().put(n, b).map(drop).map_err(|e| e.to_string()) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().delete(n).map(drop).map_err(|e| e.to_string()) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().list_under(p).into_iter().map(|l| (l.name, l.version.seq.to_string())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
    fn update(&self, n: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        merged::update(&mut self.0.lock().unwrap(), n, join, change)
    }
}

struct World { _dir: tempfile::TempDir, files: Files, photos: Photos, boxed: Arc<MemStore>, key: ShelfKey, on_box: BTreeMap<String, Vec<u8>>, before: List, drawn: usize }

fn jpeg(seed: u32) -> Vec<u8> {
    let px: Vec<u8> = (0..32u32 * 32 * 3).map(|i| (i.wrapping_mul(seed) >> 3) as u8).collect();
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 90).encode(&px, 32, 32, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

// `a` and `b` in the album SUMMER, `c` in OTHER
fn world() -> (World, [[u8; 32]; 3]) {
    let dir = tempfile::tempdir().unwrap();
    let boxed = Arc::new(MemStore::new(1 << 30));
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    c.attach(100, "r", "h", "box", boxed.clone());
    let files = Files(Mutex::new(c));
    let mut photos = Photos::open(&dir.path().join("photos"), [1; 32], [2; 32], common::World::default().facts(&dir.path().join("photos"))).unwrap();
    let up = |name: &str, seed| Upload { name: name.into(), bytes: jpeg(seed), from: None, modified: T, given: Given::default() };
    let ids: Vec<[u8; 32]> = photos.add(&files, vec![up("a.jpg", 7), up("b.jpg", 13), up("c.jpg", 29)], T).unwrap().iter()
        .map(|a| match a { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }).collect();
    for (album, of) in [(SUMMER, &ids[..2]), (OTHER, &ids[2..])] {
        photos.album(&files, album, |l| { l.album_new(album, album, T)?; l.album_add(album, of) }).unwrap();
    }
    let mut w = World { _dir: dir, files, photos, boxed, key: ShelfKey::from_bytes([5; 32]), on_box: BTreeMap::new(), before: List::default(), drawn: 0 };
    w.sync();
    (w, ids.try_into().unwrap())
}

impl World {
    fn sync(&mut self) {
        let mut c = self.files.0.lock().unwrap();
        c.save().unwrap();
        c.sync().unwrap();
    }
    // `drawn`: what a photo's edits are drawn as
    fn shelve(&mut self, albums: &[&str], drawn: impl Fn() -> Result<Pictures, String>) -> Shelf {
        let (files, photos, on_box, count) = (&self.files, &self.photos, Mutex::new(&mut self.on_box), &mut self.drawn);
        let s = photos.tv_shelf(&albums.iter().map(|a| a.to_string()).collect(), &mut Making {
            key: &self.key,
            keys: &mut |n| files.0.lock().unwrap().keyed_file(n).map_err(|e| e.to_string()),
            pictures: &mut |i| {
                *count += 1;
                if i.edits.is_some() { drawn() } else { Ok(([b"tile ", &i.id[..]].concat(), None)) }
            },
            has: &mut |n| on_box.lock().unwrap().contains_key(n),
            put: &mut |i| { on_box.lock().unwrap().insert(i.name, i.bytes); Ok(()) },
            before: &self.before,
        }).unwrap();
        self.before = s.list.clone();
        s
    }
    fn none(&mut self, albums: &[&str]) -> Shelf { self.shelve(albums, || panic!("nothing has edits")) }
    fn item(&self, name: &str) -> Vec<u8> { self.key.open_item(name, &self.on_box[name]).unwrap() }
    fn edit(&mut self, id: &[u8; 32]) {
        self.photos.edit(&self.files, id, T + 5, Some(Recipe { turns: 1, ..Recipe::default() })).unwrap();
        self.sync();
    }
}

fn ids(s: &Shelf) -> Vec<String> { s.list.albums.iter().flat_map(|a| &a.photos).map(|p| p.id.clone()).collect() }

#[test]
fn a_tvs_keys_open_the_photos_of_its_albums_and_no_other() {
    let (mut w, [a, b, c]) = world();
    assert_eq!(w.none(&[]), Shelf::default(), "none given, none there");
    let s = w.none(&[SUMMER, "gone"]);
    assert_eq!((s.list.albums.len(), ids(&s), s.waiting.len()), (1, vec![hex::encode(a), hex::encode(b)], 0));
    assert_eq!(w.on_box.keys().cloned().collect::<BTreeSet<_>>(), s.items);
    let keys = Keys::decode(&w.item(&s.list.albums[0].keys)).unwrap();
    assert!(keys.of(&hex::encode(c)).is_err());
    let f = shared::decode(&keys.of(&hex::encode(a)).unwrap()).unwrap();
    assert!(shared::bundles(&f.chunks).is_subset(&s.objects), "the pass names all it needs");
    let stores: HashMap<u64, Arc<dyn PieceStore>> = [(100, w.boxed.clone() as Arc<dyn PieceStore>)].into();
    let got = RefReader::new(w.files.0.lock().unwrap().owner(), stores).range_keyed(&f, 0, shared::length(&f).unwrap()).unwrap();
    assert_eq!(got, w.files.get(&format!("photos/s/{}", hex::encode(a))).unwrap(), "the picture the person keeps, not a copy");
    let told = serde_json::to_string(&s.list).unwrap();
    assert!(!told.contains("a.jpg") && !told.contains(OTHER) && !told.contains(&hex::encode(c)));
}

#[test]
fn a_photo_in_trash_or_hidden_is_on_no_tv() {
    let (mut w, [a, b, _]) = world();
    w.photos.change(&w.files, &a, T, |l| l.trash(&a, T)).unwrap();
    assert_eq!(ids(&w.none(&[SUMMER])), [hex::encode(b)]);
    w.photos.change(&w.files, &b, T, |l| l.hide(&b, true)).unwrap();
    assert_eq!(ids(&w.none(&[SUMMER])), Vec::<String>::new());
}

#[test]
fn a_photo_with_edits_goes_as_drawn_or_not_at_all() {
    let (mut w, [a, b, _]) = world();
    w.edit(&a);
    // its edits do not read, or were not drawn: it waits, the other goes
    for bad in [Err("its edits do not read".to_string()), Ok((b"unedited".to_vec(), None))] {
        let s = w.shelve(&[SUMMER], || bad.clone());
        assert_eq!((ids(&s), s.waiting.iter().map(|w| w.0.clone()).collect::<Vec<_>>()), (vec![hex::encode(b)], vec![hex::encode(a)]));
        assert!(!w.on_box.keys().any(|n| w.item(n) == b"unedited"));
    }
    let s = w.shelve(&[SUMMER], || Ok((b"small".to_vec(), Some(b"whole".to_vec()))));
    let p = &s.list.albums[0].photos[0];
    assert_eq!((w.item(p.tile.as_ref().unwrap()), w.item(p.drawn.as_ref().unwrap())), (b"small".to_vec(), b"whole".to_vec()));
    let keys = Keys::decode(&w.item(&s.list.albums[0].keys)).unwrap();
    assert_eq!(keys.0.keys().cloned().collect::<Vec<_>>(), [hex::encode(b)], "no key of it as it was taken");
}

#[test]
fn a_picture_is_drawn_again_only_when_its_photo_changed() {
    let (mut w, [a, ..]) = world();
    let s = w.none(&[SUMMER]);
    assert_eq!(w.drawn, 2);
    assert_eq!((w.none(&[SUMMER]), w.drawn), (s.clone(), 2), "the same, and nothing made");
    w.edit(&a);
    let two = || Ok((b"small".to_vec(), Some(b"whole".to_vec())));
    w.shelve(&[SUMMER], two);
    assert_eq!(w.drawn, 3);
    // one a box lost is made again
    let tile = s.list.albums[0].photos[1].tile.clone().unwrap();
    w.on_box.remove(&tile);
    w.shelve(&[SUMMER], two);
    assert!(w.drawn == 4 && w.on_box.contains_key(&tile));
}
