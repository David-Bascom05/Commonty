//! What is kept on this device of a library (movies.md, Downloads)
use commonty_movies_core::library::Kind;
use commonty_movies_core::name::parse;
use commonty_movies_core::progress::Place;
use commonty_movies_store::{Adding, Blobs, Kept, Mine, Movies, Prefs};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
impl Blobs for Mem {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).cloned().ok_or_else(|| format!("no {n}")) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(n.into(), b.to_vec()); Ok(()) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().remove(n); Ok(()) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(p)).map(|(k, v)| (k.clone(), v.len().to_string())).collect()) }
    fn age(&self) -> Option<i64> { Some(0) }
}

fn add(m: &mut Movies, b: &Mem, name: &str) -> (String, String) {
    let parsed = parse(name);
    let kind = if parsed.is_episode() { Kind::Show } else { Kind::Film };
    let bytes = name.as_bytes().repeat(50);
    let a = Adding { name: name.into(), size: bytes.len() as u64, kind, title: parsed.title.clone(), year: parsed.year, parsed, container: "mp4".into(), tracks: vec![], duration_ms: 60_000, subtitles: vec![], unread: vec![] };
    let t = m.title_for(b, a.kind, &a.title, a.year, 100).unwrap();
    let open = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(bytes.clone()))) };
    let v = m.add_file(b, &open, a, &t, 100).unwrap();
    (t, v)
}

fn ids(m: &Movies, k: &Kept) -> Vec<String> { m.kept_videos(k).unwrap().iter().map(|v| v.id.clone()).collect() }
fn watch(m: &mut Movies, b: &Mem, v: &str) { m.set_place(&Mine(b), v, Place::new(5990, Some(6000), 300, "phone"), false).unwrap(); }

#[test]
fn ids_are_read_back_and_nothing_else_is_one() {
    for id in ["f/ab1", "s/ab1/2", "n/ab1", "v/ab1"] { assert_eq!(Kept::parse(id).unwrap().id(), id); }
    for id in ["", "f/", "f/a/b", "f/../x", "s/ab1", "s/ab1/", "s/ab1/02", "s/ab1/-1", "x/ab1", "ab1"] { assert!(Kept::parse(id).is_none(), "{id}"); }
}

#[test]
fn a_season_follows_and_with_watched_ones_going_the_next_come() {
    let (dir, b) = (tempfile::tempdir().unwrap(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let (show, e1) = add(&mut m, &b, "Dark S01E01.mp4");
    let season = Kept::Season(show.clone(), 1);
    assert_eq!(ids(&m, &season), std::slice::from_ref(&e1));
    let e2 = add(&mut m, &b, "Dark S01E02.mp4").1;
    let n1 = add(&mut m, &b, "Dark S02E01.mp4").1;
    let n2 = add(&mut m, &b, "Dark S02E02.mp4").1;
    assert_eq!(ids(&m, &season), [e1.clone(), e2.clone()], "one added later, of this season only");
    assert_eq!(m.files_of(&season).unwrap().len(), 2);
    assert!(m.files_of(&season).unwrap().iter().all(|f| b.get(f).is_ok()));
    // watched ones stay unless the person chose that they go
    watch(&mut m, &b, &e1);
    assert_eq!(ids(&m, &season).len(), 2);
    m.prefs_here(Prefs { auto_remove: true, ahead: 2, ..m.prefs().clone() }).unwrap();
    assert_eq!(ids(&m, &season), [e2.clone(), n1.clone()]);
    assert_eq!(ids(&m, &Kept::Next(show.clone())), [e2.clone(), n1.clone()]);
    watch(&mut m, &b, &e2);
    assert_eq!(ids(&m, &season), [n1, n2]);
    assert!(m.kept_videos(&Kept::Season(show.clone(), 7)).is_none());
    assert!(m.kept_videos(&Kept::Film(show)).is_none(), "a show is no film");
}

// episodes that came in as a show each and were kept here as that show's
// season, or its next ones, are kept on once they are put together
#[test]
fn what_is_kept_stays_kept_when_episodes_are_put_together() {
    let (dir, b) = (tempfile::tempdir().unwrap(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let mut one = |n: &str, t: &str| {
        let a = Adding { name: n.into(), size: 4, kind: Kind::Show, title: t.into(), year: None, parsed: parse(n), container: "mp4".into(), tracks: vec![], duration_ms: 60_000, subtitles: vec![], unread: vec![] };
        let show = m.title_for(&b, Kind::Show, t, None, 100).unwrap();
        let open = || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(t.as_bytes().to_vec()))) };
        let v = m.add_file(&b, &open, a, &show, 100).unwrap();
        (show, v)
    };
    let (_, e1) = one("S01E01 Pilot.mp4", "S01E01 Pilot");
    let (was, e2) = one("S01E02 Home.mp4", "S01E02 Home");
    let show = m.together(&b, &[e1.clone(), e2.clone()], "Dark").unwrap();
    assert_ne!(show, was);
    for kept in [Kept::Season(was.clone(), 1), Kept::Next(was.clone())] { assert_eq!(ids(&m, &kept), std::slice::from_ref(&e2)); }
    assert_eq!(ids(&m, &Kept::Season(show.clone(), 1)), [e1, e2.clone()]);
    // and not once it is in Trash
    m.trash(&b, &show, 400).unwrap();
    assert!(m.kept_videos(&Kept::Season(was, 1)).is_none());
}

#[test]
fn a_film_in_trash_is_not_kept_and_is_again_once_put_back() {
    let (dir, b) = (tempfile::tempdir().unwrap(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let (film, v) = add(&mut m, &b, "Alien (1979).mp4");
    assert_eq!(ids(&m, &Kept::Film(film.clone())), std::slice::from_ref(&v));
    m.trash(&b, &film, 200).unwrap();
    assert!(m.kept_videos(&Kept::Film(film.clone())).is_none() && m.kept_videos(&Kept::Video(v.clone())).is_none());
    m.restore(&b, &film).unwrap();
    assert_eq!(ids(&m, &Kept::Film(film)), [v]);
}

#[test]
fn old_downloads_become_what_they_were_of() {
    let (dir, b) = (tempfile::tempdir().unwrap(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let (film, f) = add(&mut m, &b, "Alien (1979).mp4");
    let (dark, d1) = add(&mut m, &b, "Dark S01E01.mp4");
    let d2 = add(&mut m, &b, "Dark S01E02.mp4").1;
    let (lost, l1) = add(&mut m, &b, "Lost S01E01.mp4");
    add(&mut m, &b, "Lost S01E02.mp4");
    for v in [&f, &d1, &d2, &l1] { m.download_start(v, false, 5).unwrap(); }
    let of = |m: &Movies| m.taken_over().into_iter().map(|(v, k, _)| (v, k)).collect::<BTreeMap<_, _>>();
    let all = BTreeMap::from([(f.clone(), Kept::Film(film)), (d1, Kept::Season(dark.clone(), 1)), (d2, Kept::Season(dark, 1)), (l1.clone(), Kept::Video(l1.clone()))].map(|(v, k)| (v, k)));
    assert_eq!(of(&m), all);
    m.prefs_here(Prefs { auto_remove: true, ahead: 2, ..m.prefs().clone() }).unwrap();
    assert_eq!(of(&m)[&l1], Kept::Next(lost), "not the whole season, which was not asked for");
    // taken over once, and that is known after a restart
    m.download_moved(&all.into_iter().collect::<Vec<_>>()).unwrap();
    drop(m);
    let m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    assert!(m.taken_over().is_empty());
    assert_eq!(m.downloads()[&f].at, 5, "still here: its parts go only once all of it is kept");
}

#[test]
fn the_bars_pictures_are_kept_here_alone_for_what_is_likely_played_next() {
    let (dir, b) = (tempfile::tempdir().unwrap(), Mem::default());
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    let e1 = add(&mut m, &b, "Dark S01E01.mp4").1;
    let e2 = add(&mut m, &b, "Dark S01E02.mp4").1;
    let (film, f) = add(&mut m, &b, "Alien (1979).mp4");
    watch(&mut m, &b, &e1);
    m.set_place(&Mine(&b), &f, Place::new(600, Some(6000), 400, "phone"), false).unwrap();
    // part-way through, the next episode, then the rest
    assert_eq!(m.bars_wanted(), [f.clone(), e2.clone(), e1.clone()]);
    let names = b.list("").unwrap();
    let bar = commonty_movies_store::Bar { done: false, every: 10, pictures: vec![vec![1, 2], vec![3]] };
    m.keep_bar(&f, &bar);
    assert_eq!((m.bar_state(&f), m.bar_picture(&f, 1), m.bar_picture(&f, 2)), ((false, 10, 2), Some(vec![3]), None));
    assert_eq!(m.bars_wanted()[0], f, "not all of them yet");
    m.keep_bar(&f, &commonty_movies_store::Bar { done: true, ..bar.clone() });
    assert_eq!(m.bars_wanted(), [e2.clone(), e1.clone()]);
    // never stored, there again after a restart, none for what is not in the library
    assert_eq!(b.list("").unwrap(), names);
    m.keep_bar("nothing", &bar);
    assert_eq!(m.bar_state("nothing"), (false, 0, 0));
    drop(m);
    let mut m = Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
    assert_eq!(m.bar(&f).pictures, bar.pictures);
    m.trash(&b, &film, 500).unwrap();
    assert_eq!(m.bars_wanted(), [e2, e1], "none for what is in Trash");
    // with nothing recent kept, none
    let dir = tempfile::tempdir().unwrap();
    let mut m = Movies::open_with(dir.path(), [1; 32], [2; 32], "me", 0).unwrap();
    let f = add(&mut m, &Mem::default(), "Heat (1995).mp4").1;
    m.keep_bar(&f, &bar);
    assert_eq!(m.bar_state(&f), (false, 0, 0));
}
