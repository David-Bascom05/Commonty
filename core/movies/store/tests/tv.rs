// What a TV gets of Movies (docs/design/tv.md), over real storage: what it
// is given plays from the boxes with nothing of the person's but the shelf's key
use commonty_movies_core::library::Kind;
use commonty_movies_core::meta::{Details, Episode, Found};
use commonty_movies_core::name::parse;
use commonty_movies_core::progress::Place;
use commonty_movies_store::tv::{stored_at, Given, List, Making, Shelf, Stopped, StoppedAt};
use commonty_movies_store::{Adding, Blobs, Mine, Movies};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::shared::{self, RefReader};
use commonty_storage::shelf::ShelfKey;
use commonty_storage::Client;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

struct Files(Mutex<Client>);
impl Blobs for Files {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).map_err(|e| e.to_string()) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().put(n, b).map(|_| ()).map_err(|e| e.to_string()) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().delete(n).map(|_| ()).map_err(|e| e.to_string()) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().list_under(p).into_iter().map(|l| (l.name, l.version.seq.to_string())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

struct World { _dir: tempfile::TempDir, files: Files, movies: Movies, boxed: Arc<MemStore>, key: ShelfKey, on_box: BTreeMap<String, Vec<u8>> }

fn bytes(n: usize, seed: u8) -> Vec<u8> { blake3::Hasher::new_keyed(&[seed; 32]).finalize_xof().take_bytes(n) }
trait Take { fn take_bytes(self, n: usize) -> Vec<u8>; }
impl Take for blake3::OutputReader { fn take_bytes(mut self, n: usize) -> Vec<u8> { let mut v = vec![0; n]; self.fill(&mut v); v } }

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let boxed = Arc::new(MemStore::new(1 << 30));
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    c.attach(100, "r", "h", "box", boxed.clone());
    let movies = Movies::open(&dir.path().join("movies"), [1; 32], [2; 32], "me").unwrap();
    World { _dir: dir, files: Files(Mutex::new(c)), movies, boxed, key: ShelfKey::from_bytes([5; 32]), on_box: BTreeMap::new() }
}

impl World {
    // a file added as an import adds it; its video's and its title's id
    fn add(&mut self, name: &str, kind: Kind, body: &[u8]) -> (String, String) {
        let parsed = parse(name);
        let a = Adding { name: name.into(), size: body.len() as u64, kind, title: parsed.title.clone(), year: parsed.year, parsed,
            container: "mp4".into(), tracks: vec![], duration_ms: 60_000, subtitles: vec![("en".into(), format!("WEBVTT\n\n{name}"))], unread: vec![] };
        let t = self.movies.title_for(&self.files, kind, &a.title, a.year, 100).unwrap();
        let f = body.to_vec();
        let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(f.clone()))) };
        (self.movies.add_file(&self.files, &open, a, &t, 100).unwrap(), t)
    }
    fn sync(&self) {
        let mut c = self.files.0.lock().unwrap();
        c.save().unwrap();
        c.sync().unwrap();
    }
    fn shelve(&mut self, given: &Given) -> Shelf {
        let (files, on_box) = (&self.files, &mut self.on_box);
        self.movies.tv_shelf(given, &mut Making {
            key: &self.key,
            from: files,
            keys: &mut |n| files.0.lock().unwrap().keyed_file(n),
            put: &mut |i| { on_box.insert(i.name, i.bytes); Ok(()) },
        }).unwrap()
    }
    // as the TV reads an item: from the box, by the shelf's key
    fn item(&self, name: &str) -> Vec<u8> { self.key.open_item(name, &self.on_box[name]).unwrap() }
    fn plays(&self, shelf: &Shelf, keys: &str, at: u64, len: u64) -> Vec<u8> {
        let f = shared::decode(&self.item(keys)).unwrap();
        assert!(shared::bundles(&f.chunks).is_subset(&shelf.objects), "the pass names all it needs");
        let stores: HashMap<u64, Arc<dyn PieceStore>> = [(100, self.boxed.clone() as Arc<dyn PieceStore>)].into();
        RefReader::new(self.files.0.lock().unwrap().owner(), stores).range_keyed(&f, stored_at(at), len).unwrap()
    }
}

fn found(title: &str) -> Found { Found { title: title.into(), overview: format!("About {title}"), ..Found::default() } }

#[test]
fn a_film_given_plays_from_the_box_with_its_picture_and_subtitles() {
    let mut w = world();
    let body = bytes(5_000_000, 1);
    let (v, t) = w.add("Zabriskie Point (1970).mp4", Kind::Film, &body);
    let poster = w.movies.put_art(&w.files, "poster", b"a jpeg").unwrap();
    w.movies.set_details(&w.files, &t, Details { looked: 1, found: Some(Found { poster: Some(poster), ..found("Zabriskie Point") }) }).unwrap();
    w.movies.set_place(&Mine(&w.files), &v, Place::new(40, Some(60 * 60), 5, "laptop"), true).unwrap();
    w.sync();
    let s = w.shelve(&Given::All);
    // as sealed, from the list alone
    let sealed = w.key.seal_list(1, &s.list.encode().unwrap()).unwrap();
    let list = List::decode(&w.key.open_list(&sealed, 0).unwrap().1).unwrap();
    let film = &list.titles[0];
    assert_eq!((list.titles.len(), film.name.as_str(), film.year, film.overview.as_str()), (1, "Zabriskie Point", Some(1970), "About Zabriskie Point"));
    assert_eq!(w.item(film.poster.as_ref().unwrap()), b"a jpeg");
    let f = &film.files[0];
    assert_eq!((f.size, f.subtitles[0].0.as_str()), (body.len() as u64, "en"));
    assert!(w.item(&f.subtitles[0].1).starts_with(b"WEBVTT"));
    let place = f.place.as_ref().unwrap();
    assert_eq!((place.at, place.device.as_str()), (40, ""), "where, and not on which device");
    assert_eq!(w.plays(&s, &f.keys, 0, body.len() as u64), body);
    assert_eq!(w.plays(&s, &f.keys, 4_000_000, 1000), &body[4_000_000..4_001_000], "a jump");
    assert_eq!(w.on_box.keys().cloned().collect::<BTreeSet<_>>(), s.items);
    // the file's own name may say more than the title: it stays home
    assert!(!String::from_utf8(s.list.encode().unwrap()).unwrap().contains("(1970).mp4"));
}

#[test]
fn a_title_not_given_leaves_no_trace_on_the_shelf() {
    let mut w = world();
    let (_, yes) = w.add("Zabriskie Point (1970).mp4", Kind::Film, &bytes(2_000_000, 1));
    w.sync();
    let alone = w.shelve(&Given::All);
    let (_, no) = w.add("Secret (2001).mp4", Kind::Film, &bytes(2_000_000, 2));
    w.movies.set_details(&w.files, &no, Details { looked: 1, found: Some(found("Secret")) }).unwrap();
    w.sync();
    w.on_box.clear();
    let s = w.shelve(&Given::Titles([yes].into()));
    assert_eq!(s, alone, "as if the other were not there");
    assert!(w.on_box.values().all(|b| !b.windows(6).any(|x| x == b"Secret")));
    assert_eq!(w.shelve(&Given::Titles(BTreeSet::new())), Shelf::default());
}

#[test]
fn a_title_in_trash_goes_from_the_shelf() {
    let mut w = world();
    let (_, t) = w.add("Zabriskie Point (1970).mp4", Kind::Film, &bytes(2_000_000, 1));
    w.sync();
    assert_eq!(w.shelve(&Given::All).list.titles.len(), 1);
    w.movies.trash(&w.files, &t, 200).unwrap();
    assert_eq!(w.shelve(&Given::All), Shelf::default());
}

#[test]
fn a_video_not_on_the_boxes_yet_waits_and_holds_up_nothing() {
    let mut w = world();
    w.add("Zabriskie Point (1970).mp4", Kind::Film, &bytes(2_000_000, 1));
    w.sync();
    let (late, _) = w.add("Blowup (1966).mp4", Kind::Film, &bytes(2_000_000, 2));
    let s = w.shelve(&Given::All);
    assert_eq!(s.list.titles.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Zabriskie Point"]);
    assert_eq!(s.waiting.iter().map(|w| &w.0).collect::<Vec<_>>(), [&late]);
    w.sync();
    let s = w.shelve(&Given::All);
    assert_eq!((s.list.titles.len(), s.waiting.len()), (2, 0));
}

#[test]
fn a_series_comes_in_order_with_what_is_known_of_each_episode() {
    let mut w = world();
    let (_, t) = w.add("Twin Peaks S01E02.mp4", Kind::Show, &bytes(1_500_000, 2));
    w.add("Twin Peaks S01E01.mp4", Kind::Show, &bytes(1_500_000, 1));
    let pilot = Episode { name: "Pilot".into(), overview: "A body".into(), ..Episode::default() };
    let seasons = [(1, [(1, pilot)].into())].into();
    w.movies.set_details(&w.files, &t, Details { looked: 1, found: Some(Found { seasons, ..found("Twin Peaks") }) }).unwrap();
    w.sync();
    let s = w.shelve(&Given::All);
    let files = &s.list.titles[0].files;
    assert_eq!(files.iter().map(|f| (f.season, f.episode, f.name.as_str())).collect::<Vec<_>>(), [(Some(1), Some(1), "Pilot"), (Some(1), Some(2), "")]);
    assert_eq!(w.plays(&s, &files[1].keys, 7, 100), &bytes(1_500_000, 2)[7..107]);
}

#[test]
fn a_tv_says_where_a_film_given_to_it_was_stopped_and_nothing_more() {
    let mut w = world();
    let (v, t) = w.add("Zabriskie Point (1970).mp4", Kind::Film, &bytes(2_000_000, 1));
    let (secret, other) = w.add("Secret (2001).mp4", Kind::Film, &bytes(2_000_000, 2));
    let given = Given::Titles([t.clone()].into());
    let says = |at, when| Stopped { places: [(v.clone(), StoppedAt { at, when }), (secret.clone(), StoppedAt { at, when })].into() };
    assert!(w.movies.stopped_on_tv(&given, "Living room", &says(20, 1000), 1000).unwrap());
    assert!(!w.movies.records().contains_key(&other), "a title it was not given");
    let place = |w: &World| w.movies.records()[&t].places[&v].clone();
    assert_eq!(place(&w), Place::new(20, Some(60), 1000, "Living room"));
    assert_eq!(w.movies.unsent(), std::slice::from_ref(&t), "for the person's other devices");
    assert!(!w.movies.stopped_on_tv(&given, "Living room", &says(20, 1000), 2000).unwrap(), "the same note again");
    assert!(!w.movies.stopped_on_tv(&given, "Living room", &says(50, 999), 2000).unwrap(), "an older place");
    assert!(!w.movies.stopped_on_tv(&given, "Living room", &says(50, 2301), 2000).unwrap(), "one that is still to come");
    assert_eq!(place(&w).at, 20);
    // no further than the film is long
    assert!(w.movies.stopped_on_tv(&given, "Living room", &says(u32::MAX, 2300), 2000).unwrap());
    assert_eq!((place(&w).at, place(&w).done), (60, true));
}

#[test]
fn a_tvs_places_are_of_its_list_and_the_later_one_counts() {
    let mut w = world();
    let (v, _) = w.add("Zabriskie Point (1970).mp4", Kind::Film, &bytes(2_000_000, 1));
    w.movies.set_place(&Mine(&w.files), &v, Place::new(40, Some(60), 500, "laptop"), true).unwrap();
    w.sync();
    let mut list = w.shelve(&Given::All).list;
    let mut s = Stopped { places: [("gone".to_string(), StoppedAt { at: 1, when: 1 })].into() };
    let at = |s: &Stopped, l: &List| s.place(&l.titles[0].files[0]).unwrap().at;
    assert_eq!(at(&s, &list), 40, "stopped on the laptop");
    s.stop(&list, &v, 9, 499);
    assert_eq!((at(&s, &list), s.places.len()), (40, 1), "the laptop's is later, and a file that went is let go");
    s.stop(&list, &v, 9, 501);
    assert_eq!(at(&s, &list), 9);
    // a note stays small however much is watched: the box takes 64 KiB
    let one = list.titles[0].files[0].clone();
    list.titles[0].files = (0..400).map(|i| commonty_movies_store::tv::File { id: format!("{i:064}"), ..one.clone() }).collect();
    for i in 0..400u32 {
        s.stop(&list, &format!("{i:064}"), u32::MAX, 1_800_000_000 + i64::from(i));
    }
    assert!(!s.places.contains_key(&format!("{:064}", 99)) && s.places.contains_key(&format!("{:064}", 100)), "the oldest go");
    let sealed = w.key.seal_note(&serde_json::to_vec(&serde_json::json!({ "movies": s })).unwrap()).unwrap();
    assert!(sealed.len() < 64 * 1024, "{}", sealed.len());
}
