//! The app interface between two devices: each kind of field merges as its
//! type says, a newer app takes a table over, and what was found stays found.
use commonty_records_store::app::{position, Bytes, Counter, Db, Indexes, Kept, Set, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::{Error, Standing, Store};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::path::Path;
use std::sync::Arc;

const SONGS: Table = Table::new("songs", 1);
const TITLE: Text = Text::new("title");
const ARTIST: Text = Text::new("artist");
const SECRET: Kept = Kept::new("password");
const TAGS: Set = Set::new("tags");
const PLAYS: Counter = Counter::new("plays");
const ORDER: Bytes = Bytes::new("order");

fn db(dir: &Path, n: u8) -> (Db, Keys) {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[n; 32])), "personal");
    let store = Store::open(dir, keys.clone(), Box::new(|_| Standing::Now)).unwrap();
    let indexes = Indexes::default().by_value(&SONGS, ARTIST).words(&SONGS, TITLE);
    (Db::new(store, &keys, indexes).unwrap(), keys)
}

#[test]
fn each_field_merges_as_its_type_says() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = DirStore::create_local(&dir.path().join("box")).unwrap();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut a, ak) = db(&dir.path().join("a"), 11);
    let (mut b, bk) = db(&dir.path().join("b"), 12);
    a.sync(&ak, &boxes).unwrap();
    let song = a
        .edit(&SONGS, |e| {
            let song = e.new_record();
            e.put(song, TITLE, "Blue in Green");
            e.put(song, ARTIST, "Davis");
            e.put(song, SECRET, "one");
            e.add(song, TAGS, "jazz");
            e.add(song, TAGS, "old");
            e.count(song, PLAYS, 1);
            e.count(song, PLAYS, 1);
            song
        })
        .unwrap();
    assert_eq!((a.total(&SONGS, song, PLAYS), a.find(&SONGS, ARTIST, "Davis")), (2, vec![song]));
    a.sync(&ak, &boxes).unwrap();
    b.sync(&bk, &boxes).unwrap();
    assert_eq!(b.search(&SONGS, "green blue"), vec![song]);

    // both change apart
    a.edit(&SONGS, |e| {
        e.put(song, SECRET, "from a");
        e.remove(song, TAGS, "old");
        e.count(song, PLAYS, 3);
    })
    .unwrap();
    b.edit(&SONGS, |e| {
        e.put(song, SECRET, "from b");
        e.add(song, TAGS, "trumpet");
        e.count(song, PLAYS, 5);
    })
    .unwrap();
    a.sync(&ak, &boxes).unwrap();
    b.sync(&bk, &boxes).unwrap();
    a.sync(&ak, &boxes).unwrap();
    for d in [&a, &b] {
        assert_eq!(d.total(&SONGS, song, PLAYS), 10);
        assert_eq!(d.members(&SONGS, song, TAGS), ["jazz", "trumpet"]);
        let mut kept = d.kept(&SONGS, song, SECRET);
        kept.sort();
        assert_eq!(kept, ["from a", "from b"]);
    }
    a.edit(&SONGS, |e| e.put(song, SECRET, "chosen")).unwrap();
    assert_eq!(a.kept(&SONGS, song, SECRET), ["chosen"]);
    a.edit(&SONGS, |e| e.delete(song)).unwrap();
    assert!(a.list(&SONGS, 10).is_empty() && a.find(&SONGS, ARTIST, "Davis").is_empty());
    a.edit(&SONGS, |e| e.restore(song)).unwrap();
    assert_eq!(a.list(&SONGS, 10), vec![song]);
}

#[test]
fn a_newer_app_takes_a_table_over() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = DirStore::create_local(&dir.path().join("box")).unwrap();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (mut old, ok) = db(&dir.path().join("old"), 11);
    let (mut new, nk) = db(&dir.path().join("new"), 12);
    old.sync(&ok, &boxes).unwrap();
    let song = old.edit(&SONGS, |e| { let s = e.new_record(); e.put(s, TITLE, "a"); s }).unwrap();
    old.sync(&ok, &boxes).unwrap();
    new.sync(&nk, &boxes).unwrap();
    let newer = Table::new("songs", 2);
    new.edit(&newer, |e| e.put(song, TITLE, "b")).unwrap();
    new.sync(&nk, &boxes).unwrap();
    old.sync(&ok, &boxes).unwrap();
    assert!(!old.writable(&SONGS));
    assert!(matches!(old.edit(&SONGS, |e| e.put(song, TITLE, "c")), Err(Error::NewerApp)));
    assert_eq!(old.text(&SONGS, song, TITLE).as_deref(), Some("b"));
}

#[test]
fn a_position_always_fits_between_two() {
    let mut list = vec![position(b"", b"")];
    let mut seed = 7u64;
    for _ in 0..3000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        // often at one end or the other, where keys grow
        let at = match seed >> 60 {
            0..=5 => 0,
            6..=11 => list.len(),
            _ => (seed >> 8) as usize % (list.len() + 1),
        };
        let after = at.checked_sub(1).map_or(&b""[..], |i| list[i].as_slice());
        let before = list.get(at).map_or(&b""[..], Vec::as_slice);
        let p = position(after, before);
        assert!(p.as_slice() > after && (before.is_empty() || p.as_slice() < before), "{after:?} {p:?} {before:?}");
        list.insert(at, p);
    }
    let _ = ORDER;
}
