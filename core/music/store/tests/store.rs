use commonty_music_core::access::{Library, Rung};
use commonty_music_core::entry::TrackRef;
use commonty_music_core::rights::{Action, Holders, Rights, Role, Standing};
use commonty_music_core::tags::{Codec, Container, Lyrics, Picture, PictureKind, Read, Tags};
use commonty_music_store::mine::{Choices, Item, Playlist, Queue, Repeat, Settings};
use commonty_music_store::{Blobs, CacheAsk, Mine, Music, Quality, READ};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, (Vec<u8>, u64)>>);
impl Blobs for Mem {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).map(|x| x.0.clone()).ok_or_else(|| format!("no {n}")) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> {
        let mut g = self.0.lock().unwrap();
        let v = g.get(n).map_or(0, |x| x.1) + 1;
        g.insert(n.into(), (b.to_vec(), v));
        Ok(())
    }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().remove(n); Ok(()) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(p)).map(|(k, v)| (k.clone(), v.1.to_string())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

// every request a library's storage was asked, and storage cut off at will
struct Seen<'a> { b: &'a dyn Blobs, asked: Mutex<Vec<(String, String, u64, u64)>>, off: AtomicBool }
impl<'a> Seen<'a> {
    fn new(b: &'a dyn Blobs) -> Seen<'a> { Seen { b, asked: Mutex::new(Vec::new()), off: AtomicBool::new(false) } }
    fn note(&self, op: &str, n: &str, at: u64, len: u64) -> Result<(), String> {
        self.asked.lock().unwrap().push((op.into(), n.into(), at, len));
        if self.off.load(Ordering::SeqCst) { Err("offline".into()) } else { Ok(()) }
    }
    fn take(&self) -> Vec<(String, String, u64, u64)> { std::mem::take(&mut *self.asked.lock().unwrap()) }
}
impl Blobs for Seen<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.note("get", n, 0, 0)?; self.b.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.note("put", n, 0, 0)?; self.b.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.note("delete", n, 0, 0)?; self.b.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.note("list", p, 0, 0)?; self.b.list(p) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> Result<Vec<u8>, String> { self.note("range", n, o, l)?; self.b.get_range(n, o, l) }
    fn put_reader(&self, n: &str, r: &mut dyn std::io::Read) -> Result<(), String> { self.note("put", n, 0, 0)?; self.b.put_reader(n, r) }
    fn age(&self) -> Option<i64> { Some(0) }
}

// deterministic bytes that do not repeat
fn bytes(n: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(n + 8);
    while out.len() < n {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(n);
    out
}

fn read(title: &str, artist: &str, album: &str, cover: Option<Vec<u8>>, lyric: Option<&str>) -> Read {
    Read {
        container: Container::Flac, codec: Codec::Flac, rate: 44_100, channels: 2, depth: Some(16), length_ms: Some(200_000), bitrate: Some(900),
        delay: 0, padding: 0,
        tags: Tags { title: Some(title.into()), artists: vec![artist.into()], album: Some(album.into()), track: Some(1), ..Default::default() },
        pictures: cover.into_iter().map(|data| Picture { kind: PictureKind::Front, mime: "image/jpeg".into(), data }).collect(),
        lyrics: Lyrics { plain: lyric.map(str::to_string), synced: vec![] },
    }
}

type Opener = Box<dyn Fn() -> std::io::Result<Box<dyn std::io::Read>>>;
fn opener(b: &[u8]) -> Opener {
    let b = b.to_vec();
    Box::new(move || Ok(Box::new(std::io::Cursor::new(b.clone())) as Box<dyn std::io::Read>))
}

fn own(dir: &std::path::Path, key: u8) -> Music {
    Music::open(dir, [key; 32], [key + 100; 32], [9; 32], "me", Library::Personal("ann".into()), "ann").unwrap()
}

fn none(_: &str, _: u64) -> Standing { Standing { role: None, rung: None, rights: Rights::default() } }

fn add(m: &mut Music, lib: &dyn Blobs, audio: &[u8], small: Option<&[u8]>, title: &str) -> String {
    let small = small.map(opener);
    m.add_file(lib, &*opener(audio), &read(title, "Someone", "An Album", None, None), Tags::default(), small.as_deref(), 100).unwrap()
}

#[test]
fn add_once_read_by_range_and_another_device_sees_it() {
    let d = tempfile::tempdir().unwrap();
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut m = own(d.path(), 1);
    let audio = bytes(3 * READ as usize + 777, 1);
    let small = bytes(READ as usize + 5, 2);
    let a = add(&mut m, &lib, &audio, Some(&small), "One");
    // the same bytes again: a second entry, stored once
    let b = add(&mut m, &lib, &audio, Some(&small), "One again");
    assert_ne!(a, b);
    assert_eq!(lib.list("music/o/").unwrap().len(), 1);
    assert_eq!(lib.list("music/c/").unwrap().len(), 1);
    assert_eq!(lib.list("music/t/").unwrap().len(), 2);
    for (at, len) in [(0u64, 10u64), (READ - 50, 100), (2 * READ + 3, READ + 700), (audio.len() as u64 - 9, 50)] {
        let (got, total) = m.track_range(&lib, &a, Quality::Original, at, len).unwrap();
        let end = (at + len).min(audio.len() as u64);
        assert_eq!((got.as_slice(), total), (&audio[at as usize..end as usize], audio.len() as u64), "{at}+{len}");
    }
    let (got, total) = m.track_range(&lib, &b, Quality::Small, READ - 10, 100).unwrap();
    assert_eq!((got.as_slice(), total), (&small[READ as usize - 10..], small.len() as u64));
    // another device of the person draws the library after one refresh
    let d2 = tempfile::tempdir().unwrap();
    let mut other = own(d2.path(), 2);
    other.refresh(&lib, &Mine(&mine), &none, 1_000).unwrap();
    assert_eq!(other.tracks().count(), 2);
    assert_eq!(other.grouped().albums.len(), 1);
    // and with no network at all once it has (the index is sealed on disk)
    drop(other);
    let other = own(d2.path(), 2);
    assert_eq!(other.tracks().count(), 2);
    assert!(other.refused().is_empty());
}

// T1: a box reads no title, artist, cover, lyric or audio. The library over
// real storage (sealed, padded) on in-memory boxes; every piece any box got
// is scanned for each known string and for slices of the audio and cover.
#[test]
fn t1_boxes_see_no_title_artist_cover_lyric_or_audio() {
    use commonty_storage::boxes::{MemStore, PieceStore};
    use commonty_storage::client::Client;
    use std::sync::Arc;
    struct Stored(Mutex<Client>);
    impl Blobs for Stored {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).map_err(|e| e.to_string()) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().put(n, b).map(|_| ()).map_err(|e| e.to_string()) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().delete(n).map_err(|e| e.to_string()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
            Ok(self.0.lock().unwrap().list().into_iter().filter(|l| l.name.starts_with(p)).map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect())
        }
        fn put_reader(&self, n: &str, r: &mut dyn std::io::Read) -> Result<(), String> { self.0.lock().unwrap().put_reader(n, r).map(|_| ()).map_err(|e| e.to_string()) }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    let tmp = tempfile::tempdir().unwrap();
    let (mut c, _) = Client::init(&tmp.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in boxes.iter().enumerate() { c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone()); }
    let lib = Stored(Mutex::new(c));
    let mine_tmp = tempfile::tempdir().unwrap();
    let (mut mc, _) = Client::init(&mine_tmp.path().join("dev"), "laptop").unwrap();
    mc.clock = Some(1_000_000);
    for (i, b) in boxes.iter().enumerate() { mc.attach(200 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone()); }
    let mine = Stored(Mutex::new(mc));

    let (title, artist, album, lyric, list) = ("Zebra Quilting Anthem", "Ottoline Brackenbury", "Periwinkle Harbour Sessions", "moonlit periwinkle chorus line", "Saturday Gooseberry Mix");
    let cover = bytes(20_000, 7);
    let audio = bytes(2 * READ as usize + 99, 8);
    let small = bytes(300_000, 9);
    let d = tempfile::tempdir().unwrap();
    let mut m = own(d.path(), 1);
    let s = opener(&small);
    let id = m.add_file(&lib, &*opener(&audio), &read(title, artist, album, Some(cover.clone()), Some(lyric)), Tags::default(), Some(&*s), 100).unwrap();
    let mut p = Music::new_playlist(list, 100).unwrap();
    p.tracks.push(TrackRef::new("me", &id));
    m.save_playlist(&Mine(&mine), p).unwrap();
    m.mark(&Mine(&mine), &Item::Track(id.clone()), true, Some(5), 101).unwrap();
    assert!(m.played(&Mine(&mine), "laptop", &id, 1_000, 150).unwrap());
    assert_eq!(m.track_range(&lib, &id, Quality::Original, 0, 100).unwrap().0, audio[..100]);
    lib.0.lock().unwrap().flush().unwrap();
    mine.0.lock().unwrap().flush().unwrap();

    let mut needles: Vec<Vec<u8>> = [title, artist, album, lyric, list, "Zebra", "Brackenbury", "periwinkle"].iter().map(|s| s.as_bytes().to_vec()).collect();
    for at in [0, 7_000, 13_000] { needles.push(cover[at..at + 64].to_vec()); }
    for at in [0, 500_000, READ as usize + 3, audio.len() - 64] { needles.push(audio[at..at + 64].to_vec()); }
    for at in [0, 150_000, small.len() - 64] { needles.push(small[at..at + 64].to_vec()); }
    let mut scanned = 0;
    for b in &boxes {
        for n in b.list("").unwrap() {
            assert!(!n.contains("music") && !n.contains(&id), "a box sees a name: {n}");
            let raw = b.get(&n).unwrap();
            scanned += raw.len();
            for x in &needles { assert!(!raw.windows(x.len()).any(|w| w == x.as_slice()), "{n} holds a known string or audio"); }
        }
    }
    assert!(scanned > audio.len(), "the boxes hold the library: {scanned}");
}

// T2: a play reads only whole blocks at block offsets, of objects named at
// random: no request names the track, its title or anything of it
#[test]
fn t2_a_play_reads_whole_blocks_and_names_no_track() {
    let d = tempfile::tempdir().unwrap();
    let mem = Mem::default();
    let mut m = own(d.path(), 1);
    let audio = bytes(5 * READ as usize + 1234, 3);
    let small = bytes(2 * READ as usize + 1, 4);
    let id = add(&mut m, &mem, &audio, Some(&small), "Played Title");
    let d2 = tempfile::tempdir().unwrap();
    let mut player = own(d2.path(), 2);
    player.refresh(&mem, &Mine(&Mem::default()), &none, 1_000).unwrap();
    let lib = Seen::new(&mem);
    let mut at = 0u64;
    let mut step = 1u64;
    while at < audio.len() as u64 {
        let (got, _) = player.track_range(&lib, &id, Quality::Original, at, step * 4099).unwrap();
        assert_eq!(got, audio[at as usize..at as usize + got.len()]);
        at += got.len() as u64;
        step = step * 7 % 997 + 1;
    }
    player.track_range(&lib, &id, Quality::Small, 17, 300_000).unwrap();
    player.warm(&lib, &id, Quality::Original).unwrap();
    let asked = lib.take();
    assert!(!asked.is_empty());
    for (op, n, o, l) in &asked {
        assert_eq!(op, "range", "{op} {n}");
        assert!(n.starts_with("music/o/") || n.starts_with("music/c/"), "{n}");
        assert!(!n.contains(&id) && !n.contains("Played"), "{n}");
        assert_eq!((o % READ, *l), (0, READ), "{n} {o}+{l}");
    }
    // a block once read is not asked again while held
    let blocks: std::collections::BTreeSet<_> = asked.iter().map(|a| (a.1.clone(), a.2)).collect();
    assert_eq!(blocks.len(), asked.len());
}

// T3: playlists, marks, history and the queue go only to the person's own
// storage; nothing read from a family library is ever taken as one, even
// planted there by a member
#[test]
fn t3_no_read_of_a_family_library_returns_personal_records() {
    let d = tempfile::tempdir().unwrap();
    let (fam, mine) = (Mem::default(), Mem::default());
    let admin = |_: &str, _: u64| Standing { role: Some(Role::Admin), rung: Some(Rung::Write), rights: Rights::default() };
    let mut m = Music::open(d.path(), [1; 32], [2; 32], [9; 32], "fam1", Library::Shared("fam1".into()), "ann").unwrap();
    m.set_standing(5, admin("ann", 5), 1_000);
    let id = add(&mut m, &fam, &bytes(1000, 1), None, "Shared Song");
    let mut p = Music::new_playlist("Ann's", 100).unwrap();
    p.tracks.push(TrackRef::new("fam1", &id));
    m.save_playlist(&Mine(&mine), p.clone()).unwrap();
    m.mark(&Mine(&mine), &Item::Album("al1".into()), true, None, 100).unwrap();
    m.played(&Mine(&mine), "laptop", &id, 5_000, 300).unwrap();
    m.set_queue(&Mine(&mine), Queue { tracks: vec![TrackRef::new("fam1", &id)], index: 0, position_ms: 10, changed: 100, device: "laptop".into(), ..Default::default() }).unwrap();
    m.set_settings(&Mine(&mine), Settings { history_paused: false, changed: 100, ..Default::default() }).unwrap();
    assert!(fam.list("music/p/").unwrap().is_empty(), "nothing personal in the family library");
    assert_eq!(mine.list("music/p/").unwrap().len(), 5);
    assert!(mine.list("music/t/").unwrap().is_empty());
    // a member plants records in the family library: never read, never taken
    let planted = Playlist { id: "planted".into(), name: "Bo's secret".into(), picture: None, tracks: vec![], changed: 999, deleted: false };
    fam.put("music/p/pl/planted", &serde_json::to_vec(&planted).unwrap()).unwrap();
    fam.put("music/p/queue", b"{}").unwrap();
    // the kid's device: the family library, their own empty storage
    let kid_dir = tempfile::tempdir().unwrap();
    let mut kid = Music::open(kid_dir.path(), [3; 32], [4; 32], [9; 32], "fam1", Library::Shared("fam1".into()), "kid").unwrap();
    kid.set_standing(5, admin("kid", 5), 1_000);
    let seen = Seen::new(&fam);
    kid.refresh(&seen, &Mine(&Mem::default()), &admin, 1_000).unwrap();
    assert_eq!(kid.tracks().count(), 1);
    assert_eq!(kid.playlists().count(), 0);
    assert!(kid.queue().is_none() && kid.history().is_empty() && kid.marks("fam1").is_none());
    for (op, n, _, _) in seen.take() { assert!(!n.starts_with("music/p"), "{op} {n} read from the family library"); }
    // Ann's other device has hers, from her storage
    let d3 = tempfile::tempdir().unwrap();
    let mut ann2 = Music::open(d3.path(), [5; 32], [6; 32], [9; 32], "fam1", Library::Shared("fam1".into()), "ann").unwrap();
    ann2.set_standing(5, admin("ann", 5), 1_000);
    ann2.refresh(&fam, &Mine(&mine), &admin, 1_000).unwrap();
    assert_eq!(ann2.playlists().collect::<Vec<_>>(), vec![&p]);
    assert_eq!(ann2.history().len(), 1);
    assert!(ann2.marks("fam1").unwrap().items.contains_key("al:al1"));
}

// T4: versions from a writer without the right are not taken, on every
// device, and the window can say who tried; this device refuses its own
#[test]
fn shared_rights_fold_and_name_who_tried() {
    let rights = Rights { add: Holders::Everyone, edit: Holders::Managers, delete: Holders::Named(["cy".to_string()].into()) };
    let r2 = rights.clone();
    let standing = move |w: &str, _: u64| match w {
        "ann" => Standing { role: Some(Role::Admin), rung: Some(Rung::Write), rights: r2.clone() },
        "gus" => Standing { role: Some(Role::Guest), rung: Some(Rung::Read), rights: r2.clone() },
        _ => Standing { role: Some(Role::Member), rung: Some(Rung::Write), rights: r2.clone() },
    };
    let fam = Mem::default();
    let open = |dir: &std::path::Path, who: &str| {
        let mut m = Music::open(dir, [1; 32], [2; 32], [9; 32], "fam1", Library::Shared("fam1".into()), who).unwrap();
        m.set_standing(3, standing(who, 3), 1_000);
        m
    };
    let (da, db, dc, dv) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut ann = open(da.path(), "ann");
    let mut bo = open(db.path(), "bo");
    let mut cy = open(dc.path(), "cy");
    let id = add(&mut ann, &fam, &bytes(500, 1), None, "Original Title");
    let bos = add(&mut bo, &fam, &bytes(600, 2), None, "Bo's Song");
    // this device refuses what its person may not do
    bo.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert!(bo.edit(&fam, &id, |t| t.edited.title = Some("x".into())).is_err());
    assert!(bo.remove(&fam, &id, 200).is_err());
    // a member writing past their device: an edit, then a Trash
    let forged = |title: &str, trashed: Option<i64>| {
        let mut e = ann.entry(&id).unwrap().clone();
        e.track.edited.title = Some(title.into());
        (e.writer, e.position, e.trashed) = ("bo".into(), 4, trashed);
        serde_json::to_vec(&e).unwrap()
    };
    let mut viewer = open(dv.path(), "dee");
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    fam.put(&format!("music/t/{id}"), &forged("Bo was here", None)).unwrap();
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert_eq!(viewer.track(&id).unwrap().title().as_deref(), Some("Original Title"));
    assert_eq!(viewer.refused().iter().map(|r| (r.writer.as_str(), r.action)).collect::<Vec<_>>(), vec![("bo", Action::Edit)]);
    fam.put(&format!("music/t/{id}"), &forged("Original Title", Some(300))).unwrap();
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert!(viewer.trash().is_empty());
    assert_eq!(viewer.refused().last().map(|r| (r.writer.as_str(), r.action)), Some(("bo", Action::Trash)));
    // cy holds delete: her Trash is taken; the adds stood
    cy.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    cy.remove(&fam, &bos, 400).unwrap();
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert_eq!(viewer.trash().len(), 1);
    assert_eq!(viewer.tracks().count(), 1);
    // a guest's add is no add at all
    let mut e = viewer.entry(&id).unwrap().clone();
    e.track.id = "guestadd".into();
    (e.writer, e.position) = ("gus".into(), 5);
    fam.put("music/t/guestadd", &serde_json::to_vec(&e).unwrap()).unwrap();
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert!(viewer.track("guestadd").is_none());
    assert_eq!(viewer.refused().last().map(|r| (r.writer.as_str(), r.action)), Some(("gus", Action::Add)));
    // a member freeing Trash: only an owner
    assert!(cy.purge(&fam, &Mine(&Mem::default()), 400 + 31 * 86_400, &standing).is_err());
    let _ = rights;
}

// In a person's own library only they write
#[test]
fn an_own_library_takes_only_its_owner() {
    let d = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = own(d.path(), 1);
    let id = add(&mut m, &lib, &bytes(500, 1), None, "Mine");
    let mut e = m.entry(&id).unwrap().clone();
    e.track.edited.title = Some("Not yours".into());
    e.writer = "eve".into();
    lib.put(&format!("music/t/{id}"), &serde_json::to_vec(&e).unwrap()).unwrap();
    let d2 = tempfile::tempdir().unwrap();
    let mut other = own(d2.path(), 2);
    other.refresh(&lib, &Mine(&Mem::default()), &none, 1_000).unwrap();
    assert!(other.track(&id).is_none(), "never taken: the only version is not the owner's");
    m.refresh(&lib, &Mine(&Mem::default()), &none, 1_000).unwrap();
    assert_eq!(m.track(&id).unwrap().title().as_deref(), Some("Mine"));
    assert_eq!(m.refused()[0].writer, "eve");
}

#[test]
fn merges_are_the_same_whatever_order_devices_meet() {
    let r = |id: &str| TrackRef::new("me", id);
    let a = Playlist { id: "p1".into(), name: "A".into(), picture: None, tracks: vec![r("x")], changed: 10, deleted: false };
    let b = Playlist { name: "B".into(), tracks: vec![r("y"), r("x")], changed: 12, ..a.clone() };
    let c = Playlist { name: "C".into(), changed: 12, ..a.clone() };
    assert_eq!(a.merge(&b), b);
    assert_eq!(b.merge(&a), b);
    assert_eq!(b.merge(&c), c.merge(&b), "the same second: the same pick everywhere");
    let gone = Playlist { deleted: true, changed: 13, ..a.clone() };
    assert!(b.merge(&gone).deleted && gone.merge(&b).deleted);

    // marks: per item, later wins
    let d1 = tempfile::tempdir().unwrap();
    let d2 = tempfile::tempdir().unwrap();
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut one = own(d1.path(), 1);
    let mut two = own(d2.path(), 2);
    let t1 = add(&mut one, &lib, &bytes(100, 1), None, "T1");
    let t2 = add(&mut one, &lib, &bytes(200, 2), None, "T2");
    two.refresh(&lib, &Mine(&mine), &none, 1_000).unwrap();
    one.mark(&Mine(&mine), &Item::Track(t1.clone()), true, Some(4), 100).unwrap();
    // said before it knew of that one: the later stands
    two.mark(&Mine(&mine), &Item::Track(t1.clone()), false, Some(2), 99).unwrap();
    two.mark(&Mine(&mine), &Item::Track(t2.clone()), true, None, 101).unwrap();
    one.refresh(&lib, &Mine(&mine), &none, 1_000).unwrap();
    two.refresh(&lib, &Mine(&mine), &none, 1_000).unwrap();
    for m in [&one, &two] {
        let marks = m.marks("me").unwrap();
        assert_eq!((marks.items[&format!("t:{t1}")].star, marks.items[&format!("t:{t1}")].rating), (true, Some(4)));
        assert!(marks.items[&format!("t:{t2}")].star);
    }
    // history: each device its own month, merged; nothing lost, once each
    assert!(one.played(&Mine(&mine), "laptop", &t1, 1_000, 200).unwrap());
    assert!(two.played(&Mine(&mine), "phone", &t1, 2_000, 200).unwrap());
    assert!(two.played(&Mine(&mine), "phone", &t2, 3_000, 200).unwrap());
    assert!(!two.played(&Mine(&mine), "phone", &t2, 4_000, 10).unwrap(), "too short to count");
    one.refresh(&lib, &Mine(&mine), &none, 1_000).unwrap();
    two.refresh(&lib, &Mine(&mine), &none, 1_000).unwrap();
    assert_eq!(one.history(), two.history());
    assert_eq!(one.history().iter().map(|p| p.at).collect::<Vec<_>>(), vec![1_000, 2_000, 3_000]);
    assert_eq!(mine.list("music/p/h/").unwrap().len(), 2);
    // paused: no line
    one.set_settings(&Mine(&mine), Settings { history_paused: true, changed: 200, ..Default::default() }).unwrap();
    assert!(!one.played(&Mine(&mine), "laptop", &t1, 5_000, 200).unwrap());
    // the queue: the later word wins on both
    let q = |changed: i64, device: &str, index: usize| Queue { tracks: vec![r(&t1), r(&t2)], index, position_ms: 5, shuffle: true, repeat: Repeat::All, changed, device: device.into() };
    two.set_queue(&Mine(&mine), q(300, "phone", 1)).unwrap();
    one.set_queue(&Mine(&mine), q(250, "laptop", 0)).unwrap();
    one.refresh(&lib, &Mine(&mine), &none, 1_000).unwrap();
    two.refresh(&lib, &Mine(&mine), &none, 1_000).unwrap();
    assert_eq!(one.queue(), two.queue());
    assert_eq!(one.queue().unwrap().device, "phone");
    assert!(two.settings().history_paused);
    assert!(!Queue { index: 2, ..q(1, "x", 0) }.valid());
}

// A person's change stands: twice in one second, and over a device whose
// clock runs ahead. What nobody chose is off, also where an earlier default
// said on, and stays off when something else is changed
#[test]
fn two_devices_changes_of_different_settings_both_stand() {
    let of = |f: &dyn Fn(&mut Settings), at: i64| { let mut s = Settings { cache_cap: Some(5), lookups: true, changed: 100, ..Default::default() }; f(&mut s); s.changed = at; s };
    let was = of(&|_| {}, 100);
    let (paused, capped) = (of(&|s| s.history_paused = true, 200), of(&|s| (s.download_cap, s.lookups) = (Some(9), false), 300));
    let both = Settings::joined(Some(&was), &paused, &capped);
    assert_eq!((both.history_paused, both.download_cap, both.lookups, both.cache_cap, both.changed), (true, Some(9), false, Some(5), 301));
    assert_eq!(Settings::joined(Some(&was), &capped, &paused), both);
    // it stands over each it was made of, and joined with itself is itself
    assert_eq!((both.merge(&paused), both.merge(&capped), Settings::joined(Some(&was), &both, &both)), (both.clone(), both.clone(), both.clone()));
    // the same setting: the later
    let (one, two) = (of(&|s| s.cache_cap = Some(1), 200), of(&|s| s.cache_cap = Some(2), 201));
    assert_eq!(Settings::joined(Some(&was), &one, &two), two);
    // what they were made from is not known: the later, whole
    let first = Settings { history_paused: true, changed: 400, ..Default::default() };
    assert_eq!(Settings::joined(None, &first, &capped), first);
    assert_eq!(Settings::joined(None, &capped, &first), first);
}

// Otherwise: a person who turned the services off has them asked again
#[test]
fn look_ups_turned_off_stay_off_when_the_common_record_is_not_known() {
    for (at_off, at_on) in [(100, 200), (200, 100), (100, 100)] {
        let (off, on) = (Settings { changed: at_off, ..Default::default() }, Settings { lookups: true, cache_cap: Some(7), changed: at_on, ..Default::default() });
        for both in [Settings::joined(None, &off, &on), Settings::joined(None, &on, &off)] {
            assert!(!both.looks_up(), "off at {at_off}, on at {at_on}");
            assert!(!both.merge(&on).looks_up() && !on.merge(&both).looks_up(), "and against the one it came from");
        }
        // and history paused stays paused, the earlier or not
        let (paused, runs) = (Settings { history_paused: true, changed: at_off, ..Default::default() }, Settings { cache_cap: Some(7), changed: at_on, ..Default::default() });
        for both in [Settings::joined(None, &paused, &runs), Settings::joined(None, &runs, &paused)] {
            assert!(both.history_paused && both.merge(&runs).history_paused, "paused at {at_off}, not at {at_on}");
        }
    }
    let on = |at| Settings { lookups: true, changed: at, ..Default::default() };
    assert!(Settings::joined(None, &on(1), &on(2)).looks_up(), "both chose it");
    // known: a change to on is one, however early
    let was = Settings { changed: 50, ..Default::default() };
    let other = Settings { history_paused: true, changed: 300, ..Default::default() };
    for both in [Settings::joined(Some(&was), &on(60), &other), Settings::joined(Some(&was), &other, &on(60))] {
        assert!(both.looks_up() && both.history_paused);
    }
    // and one to off
    let was = on(50);
    let off = Settings { changed: 60, ..Default::default() };
    assert!(!Settings::joined(Some(&was), &off, &Settings { cache_cap: Some(7), ..on(300) }).looks_up());
}

// the person's storage: their settings are there and only on the boxes
// (`away`), or nothing can be saved (`full`)
#[derive(Default)]
struct Theirs { b: Mem, away: AtomicBool, full: AtomicBool }
impl Theirs {
    fn with(s: &Settings) -> Theirs { let t = Theirs::default(); t.set(s); t }
    fn set(&self, s: &Settings) { self.b.put("music/p/settings", &serde_json::to_vec(s).unwrap()).unwrap(); }
    fn settings(&self) -> Settings { serde_json::from_slice(&self.b.get("music/p/settings").unwrap()).unwrap() }
    fn away(&self, on: bool) { self.away.store(on, Ordering::SeqCst); }
    fn full(&self, on: bool) { self.full.store(on, Ordering::SeqCst); }
}
impl Blobs for Theirs {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.b.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { if self.full.load(Ordering::SeqCst) { Err("no room".into()) } else { self.b.put(n, b) } }
    fn delete(&self, n: &str) -> Result<(), String> { self.b.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.b.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
    fn update_if_here(&self, n: &str, join: commonty_storage::merged::Join, change: &mut commonty_storage::merged::Change) -> Result<Option<Vec<u8>>, String> {
        if self.away.load(Ordering::SeqCst) { Ok(None) } else { self.update(n, join, change) }
    }
}

fn looks(on: bool) -> Choices { Choices { lookups: Some(on), ..Default::default() } }
fn pauses(on: bool) -> Choices { Choices { history_paused: Some(on), ..Default::default() } }
fn caches(cap: u64) -> Choices { Choices { cache_cap: Some(Some(cap)), ..Default::default() } }

// this device ends and starts again
fn restarts(m: Music, dir: &std::path::Path) -> Music { drop(m); own(dir, 1) }

// A device that never read the person's settings: a choice shows at once,
// theirs are left alone, and that one is changed in them when they are read
#[test]
fn a_setting_chosen_before_the_settings_are_read_changes_that_one_alone() {
    let theirs = Settings { cache_cap: Some(7), download_cap: Some(9), changed: 5_000, ..Default::default() };
    let mine = Theirs::with(&theirs);
    mine.away(true);
    let dir = tempfile::tempdir().unwrap();
    let mut new = own(dir.path(), 1);
    new.choose(&Mine(&mine), 100, pauses(true)).unwrap();
    new.choose(&Mine(&mine), 101, caches(8)).unwrap();
    new.choose(&Mine(&mine), 102, Choices { download_cap: Some(None), ..Default::default() }).unwrap();
    assert_eq!((new.settings().history_paused, new.settings().cache_cap, mine.settings()), (true, Some(8), theirs));
    let mut new = restarts(new, dir.path());
    mine.away(false);
    new.refresh(&Mem::default(), &Mine(&mine), &none, 200).unwrap();
    let now = mine.settings();
    assert_eq!((now.history_paused, now.cache_cap, now.download_cap, now.lookups, now.changed), (true, Some(8), None, false, 5_001));
    assert_eq!(new.settings(), &now);
}

// Opened and closed again, or closed again as it was: the last word is what
// is stored, whatever another device chose meanwhile. Once stored it is a
// choice no more, and another device's next one stands
#[test]
fn the_last_choice_made_here_is_the_one_stored_and_then_is_done() {
    let stored = |f: &dyn Fn(&mut Settings), at| { let mut s = Settings { cache_cap: Some(7), changed: at, ..Default::default() }; f(&mut s); s };
    for restart in [false, true] {
        for (what, first, chosen, meanwhile, last) in [
            ("on, then off, never read", stored(&|s| s.lookups = true, 50), vec![looks(true), looks(false)], None, looks(false)),
            ("off as it shows, never read", stored(&|s| s.lookups = true, 50), vec![looks(false)], None, looks(false)),
            ("on", stored(&|_| {}, 50), vec![looks(true)], Some(stored(&|s| s.download_cap = Some(9), 5_000)), looks(true)),
            ("paused again as it was", stored(&|s| s.history_paused = true, 50), vec![pauses(true)], Some(stored(&|_| {}, 5_000)), pauses(true)),
            ("run, then paused again", stored(&|s| s.history_paused = true, 50), vec![pauses(false), pauses(true)], Some(stored(&|_| {}, 90)), pauses(true)),
            ("paused, then run", stored(&|_| {}, 50), vec![pauses(true), pauses(false)], None, pauses(false)),
        ] {
            let (lib, dir) = (Mem::default(), tempfile::tempdir().unwrap());
            let mine = Theirs::with(&first);
            let mut m = own(dir.path(), 1);
            if what.contains("never read") { mine.away(true); } else {
                m.refresh(&lib, &Mine(&mine), &none, 60).unwrap();
                mine.full(true);
            }
            let holds = |m: &Music, s: &Settings, when: &str| for s in [m.settings(), s] {
                assert!(last.lookups.is_none_or(|on| s.looks_up() == on) && last.history_paused.is_none_or(|on| s.history_paused == on), "{what}, restart {restart}, {when}: {s:?}");
            };
            for (n, c) in chosen.into_iter().enumerate() { m.choose(&Mine(&mine), 100 + n as i64, c).unwrap(); }
            holds(&m, m.settings(), "chosen");
            if restart { m = restarts(m, dir.path()); }
            holds(&m, m.settings(), "kept");
            if let Some(s) = &meanwhile {
                mine.set(s);
                // read, and nothing can be stored yet
                m.refresh(&lib, &Mine(&mine), &none, 150).unwrap();
                holds(&m, m.settings(), "read");
            }
            mine.away(false);
            mine.full(false);
            m.refresh(&lib, &Mine(&mine), &none, 200).unwrap();
            holds(&m, &mine.settings(), "stored");
            assert_eq!((m.settings(), mine.settings().cache_cap, mine.settings().download_cap), (&mine.settings(), Some(7), meanwhile.and_then(|s| s.download_cap)));
            // the other device chooses the other way
            let mut other = mine.settings();
            (other.lookups, other.history_paused, other.changed) = (!other.lookups, !other.history_paused, other.changed + 1);
            mine.set(&other);
            if restart { m = restarts(m, dir.path()); }
            m.refresh(&lib, &Mine(&mine), &none, 300).unwrap();
            assert_eq!((m.settings(), &mine.settings()), (&other, &other), "{what}: done once stored");
        }
    }
}

// Otherwise: look-ups another device turned on, and off again, are on again
#[test]
fn what_another_device_chose_is_not_taken_for_a_choice_made_here() {
    let (lib, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mine = Theirs::with(&Settings { changed: 50, ..Default::default() });
    let mut m = own(dir.path(), 1);
    m.refresh(&lib, &Mine(&mine), &none, 60).unwrap();
    mine.full(true);
    m.choose(&Mine(&mine), 100, Choices { download_cap: Some(Some(3)), ..Default::default() }).unwrap();
    mine.set(&Settings { lookups: true, changed: 110, ..Default::default() });
    m.refresh(&lib, &Mine(&mine), &none, 120).unwrap();
    assert!(m.settings().looks_up() && m.settings().download_cap == Some(3));
    m.choose(&Mine(&mine), 130, caches(8)).unwrap();
    mine.set(&Settings { changed: 125, ..Default::default() });
    mine.full(false);
    m.refresh(&lib, &Mine(&mine), &none, 200).unwrap();
    let now = mine.settings();
    assert_eq!((now.looks_up(), now.cache_cap, now.download_cap), (false, Some(8), Some(3)));
    assert_eq!(m.settings(), &now);
}

// Whatever becomes of storing it, and of reading what is stored: what the
// person closed on this device stays closed on it. An import, which holds
// this device's saves, does not hold this one
#[test]
fn what_a_person_closes_is_closed_from_that_moment_on() {
    let open = Settings { lookups: true, cache_cap: Some(7), changed: 50, ..Default::default() };
    for how in ["away", "full", "junk"] {
        let mine = Theirs::with(&open);
        let (lib, dir) = (Mem::default(), tempfile::tempdir().unwrap());
        let mut m = own(dir.path(), 1);
        let song = add(&mut m, &lib, &bytes(READ as usize + 9, 5), None, "T");
        if how != "away" { m.refresh(&lib, &Mine(&mine), &none, 90).unwrap(); assert!(m.settings().looks_up()); }
        match how {
            "away" => mine.away(true),
            "full" => mine.full(true),
            _ => mine.b.put("music/p/settings", b"\x00 not the record").unwrap(),
        }
        let kept = mine.b.get("music/p/settings").unwrap();
        m.hold_saves();
        m.choose(&Mine(&mine), 100, Choices { history_paused: Some(true), ..looks(false) }).unwrap();
        let closed = |m: &mut Music, when: &str| {
            assert!(m.settings().history_paused && !m.settings().looks_up(), "{how}, {when}");
            assert!(!m.played(&Mine(&mine), "d", &song, 100, 600).unwrap(), "{how}, {when}");
        };
        closed(&mut m, "chosen");
        let mut m = restarts(m, dir.path());
        closed(&mut m, "after a restart");
        // read, and nothing stored yet
        let got = Music::fetch(m.snapshot(), &lib, &Mine(&mine)).unwrap();
        m.apply(got, &none, 200).unwrap();
        closed(&mut m, "between");
        m.store_choices(&Mine(&mine), 200);
        closed(&mut m, "refreshed");
        assert_eq!(mine.b.get("music/p/settings").unwrap(), kept, "{how}: left as it is");
        mine.away(false);
        mine.full(false);
        if how == "junk" { mine.set(&open); }
        m.refresh(&lib, &Mine(&mine), &none, 300).unwrap();
        closed(&mut m, "stored");
        let now = mine.settings();
        assert_eq!((now.history_paused, now.looks_up(), now.cache_cap), (true, false, Some(7)), "{how}");
    }
}

// Otherwise: one choice of another form empties all this device holds of the library
#[test]
fn a_kept_choice_that_does_not_read_takes_nothing_with_it() {
    let read = |s: &str| serde_json::from_str::<Choices>(s).unwrap();
    assert_eq!(read(r#"{"lookups":"no","history_paused":true,"cache_cap":{"a":1},"download_cap":null,"next":[1]}"#), Choices { download_cap: Some(None), ..pauses(true) });
    for junk in ["7", "null", "[]", r#"[{"changed":1},{"changed":2}]"#, "\"off\""] { assert!(read(junk).is_empty(), "{junk}"); }
    for c in [looks(false), pauses(true), caches(8), Choices { cache_cap: Some(None), original_on_data: Some(false), ..Default::default() }] {
        assert_eq!(read(&serde_json::to_string(&c).unwrap()), c);
    }
}

#[test]
fn a_change_of_the_settings_stands_and_look_ups_are_off_until_chosen() {
    let (lib, mine) = (Mem::default(), Mem::default());
    let store = |b: &Mem| serde_json::from_slice::<Settings>(&b.get("music/p/settings").unwrap()).unwrap();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = own(d1.path(), 1);
    assert!(!one.settings().looks_up());
    for on in [true, false, true, false] {
        one.choose(&Mine(&mine), 100, looks(on)).unwrap();
        assert_eq!((one.settings().looks_up(), store(&mine).looks_up()), (on, on));
    }
    mine.put("music/p/settings", &serde_json::to_vec(&Settings { lookups: true, changed: 9_000, ..Default::default() }).unwrap()).unwrap();
    one.choose(&Mine(&mine), 101, looks(false)).unwrap();
    assert_eq!((one.settings().looks_up(), store(&mine).looks_up(), store(&mine).changed), (false, false, 9_001));

    let old = Mem::default();
    old.put("music/p/settings", br#"{"lookups":true,"changed":0}"#).unwrap();
    let mut two = own(d2.path(), 2);
    two.refresh(&lib, &Mine(&old), &none, 1_000).unwrap();
    assert!(!two.settings().looks_up());
    two.choose(&Mine(&old), 100, pauses(true)).unwrap();
    assert!(!two.settings().looks_up() && !store(&old).lookups && two.settings().history_paused);
}

// A person's own library takes a change however old the view is; only freeing
// for good asks for a fresh one
#[test]
fn an_own_library_is_never_refused_for_an_old_view_but_freeing_is() {
    struct Old<'a>(&'a Mem);
    impl Blobs for Old<'_> {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
        fn age(&self) -> Option<i64> { Some(10 * 86_400) }
    }
    let (d, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let old = Old(&mem);
    let mut m = own(d.path(), 1);
    let id = add(&mut m, &old, &bytes(3000, 3), None, "Late");
    m.remove(&old, &id, 1_000).unwrap();
    m.restore(&old, &id).unwrap();
    m.remove(&old, &id, 1_000).unwrap();
    let e = m.purge(&old, &Mine(&mem), 1_000 + 40 * 86_400, &none).unwrap_err();
    assert!(e.contains("catching up"), "{e}");
}

// What the earlier code wrote opens unchanged under the exact-shape rule: songs,
// lyrics, art, looked-up details, a conflict copy, playlists, stars, history,
// podcasts, servers, the queue, settings, and the Trash mark that frees a song
// a week later. The stores are files that code left (written_by_<commit>.json,
// made by a test run at that commit), each name with its bytes in hex
fn written_by(commit: &str) -> (Mem, Mem, String, String) {
    let path = format!("{}/tests/fixtures/written_by_{commit}.json", env!("CARGO_MANIFEST_DIR"));
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let (lib, mine) = (Mem::default(), Mem::default());
    for (k, h) in v["files"].as_object().unwrap() {
        let (side, name) = k.split_once(':').unwrap();
        let h = h.as_str().unwrap();
        let b: Vec<u8> = (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap()).collect();
        (if side == "lib" { &lib } else { &mine }).put(name, &b).unwrap();
    }
    (lib, mine, v["keep"].as_str().unwrap().into(), v["trashed"].as_str().unwrap().into())
}

#[test]
fn what_the_earlier_code_wrote_opens_unchanged() {
    for commit in ["ff7fcb581", "b5e6fb3dc"] {
        let (lib, mine, keep, trashed) = written_by(commit);
        let before: Vec<(String, Vec<u8>)> = ["music/", ].iter().flat_map(|p| lib.list(p).unwrap().into_iter().chain(mine.list(p).unwrap())).map(|(n, _)| n).map(|n| { let b = lib.get(&n).or_else(|_| mine.get(&n)).unwrap(); (n, b) }).collect();
        // every name it made is of a shape the store takes as its own
        for (n, _) in &before {
            assert!(commonty_music_core::names::parse_copy(n).is_some() || n.starts_with(commonty_music_core::names::PERSONAL_PREFIX) || n == "music/settings", "{commit}: {n}");
        }
        let d = tempfile::tempdir().unwrap();
        let mut m = own(d.path(), 7);
        m.refresh(&lib, &Mine(&mine), &none, 2_000_000_000).unwrap();
        assert_eq!(m.tracks().count(), 1, "{commit}");
        assert_eq!(m.track(&keep).unwrap().title().as_deref(), Some("Kept"), "{commit}");
        assert_eq!(m.trash().len(), 1, "{commit}: the song in Trash");
        assert_eq!(m.lyrics(&keep).and_then(|l| l.plain.as_deref()), Some("la la"), "{commit}");
        assert!(m.details("01234567-89ab-cdef-0123-456789abcdef").is_some(), "{commit}");
        let art = m.track(&keep).unwrap().art.clone().expect("the cover");
        assert_eq!(m.art(&lib, &art).unwrap().len(), 900, "{commit}");
        assert_eq!(m.playlists().count(), 1, "{commit}: the playlist (its copy joined)");
        assert!(m.marks("ann").is_some() || m.marks("me").is_some(), "{commit}: stars");
        assert_eq!(m.history().len(), 1, "{commit}");
        assert_eq!(m.subscriptions().feeds.len(), 1, "{commit}");
        assert_eq!(m.servers().items.len(), 1, "{commit}");
        assert_eq!(m.queue().map(|q| q.tracks.len()), Some(1), "{commit}");
        // the Trash mark is honoured: first seen, then a week on, the song is freed
        let day = 86_400;
        let t = 2_000_000_000;
        m.purge(&lib, &Mine(&mine), t, &none).unwrap();
        m.purge(&lib, &Mine(&mine), t + 8 * day, &none).unwrap();
        m.refresh(&lib, &Mine(&mine), &none, t + 8 * day).unwrap();
        assert!(m.trash().is_empty() && m.tracks().count() == 1, "{commit}: freed");
        // nothing else was changed or removed (what the song's removal frees apart)
        for (n, b) in &before {
            if n.contains(&trashed) || n.starts_with("music/o/") || n.starts_with("music/gone/") || n.starts_with("music/p/") || n.starts_with("music/t/") { continue; }
            assert_eq!(&lib.get(n).unwrap(), b, "{commit}: {n}");
        }
        for (n, b) in before.iter().filter(|(n, _)| n.starts_with("music/p/") && !n.contains("conflict")) { assert!(mine.get(n).is_ok(), "{commit}: {n} kept ({} bytes)", b.len()); }
        assert!(lib.get(&format!("music/t/{keep}")).is_ok() && lib.get(&format!("music/l/{keep}")).is_ok(), "{commit}: the kept song stays");
    }
}

#[test]
fn trash_keeps_thirty_days_then_frees_what_nothing_refers_to() {
    let d = tempfile::tempdir().unwrap();
    let (lib, mine) = (Mem::default(), Mem::default());
    let mut m = own(d.path(), 1);
    let audio = bytes(2000, 5);
    let small = bytes(300, 6);
    let a = m.add_file(&lib, &*opener(&audio), &read("A", "X", "Y", None, Some("la la")), Tags::default(), Some(&*opener(&small)), 100).unwrap();
    let b = add(&mut m, &lib, &audio, None, "B");
    assert_eq!(lib.list("music/l/").unwrap().len(), 1);
    m.remove(&lib, &a, 1_000).unwrap();
    assert_eq!(m.tracks().count(), 1);
    assert_eq!(m.trash().len(), 1);
    m.restore(&lib, &a).unwrap();
    assert!(m.trash().is_empty());
    m.remove(&lib, &a, 1_000).unwrap();
    assert_eq!(m.purge(&lib, &Mine(&mine), 1_000 + 29 * 86_400, &none).unwrap(), 0);
    // due: marked first, freed a week after the mark (the audit's safe clean-up)
    assert_eq!(m.purge(&lib, &Mine(&mine), 1_000 + 30 * 86_400, &none).unwrap(), 0);
    assert_eq!(m.purge(&lib, &Mine(&mine), 1_000 + 36 * 86_400, &none).unwrap(), 0, "six days after the mark is not a week");
    assert_eq!(m.purge(&lib, &Mine(&mine), 1_000 + 37 * 86_400, &none).unwrap(), 1);
    assert!(lib.list("music/l/").unwrap().is_empty(), "its lyrics with it");
    assert_eq!(lib.list("music/o/").unwrap().len(), 1, "the other entry still refers to the bytes");
    m.remove(&lib, &b, 2_000).unwrap();
    assert_eq!(m.purge(&lib, &Mine(&mine), 2_000 + 31 * 86_400, &none).unwrap(), 0);
    assert_eq!(m.purge(&lib, &Mine(&mine), 2_000 + 39 * 86_400, &none).unwrap(), 1);
    // nothing left but the two entries' signed tombstones
    let left: Vec<String> = lib.list("music/").unwrap().into_iter().map(|x| x.0).collect();
    let mut want = vec![format!("music/t/{a}"), format!("music/t/{b}")];
    want.sort();
    assert_eq!(left, want);
    let d2 = tempfile::tempdir().unwrap();
    let mut other = own(d2.path(), 2);
    other.refresh(&lib, &Mine(&mine), &none, 1_000).unwrap();
    assert!(other.tracks().next().is_none() && other.trash().is_empty());
}

#[test]
fn downloads_play_offline_within_their_cap_and_go_with_their_album() {
    let d = tempfile::tempdir().unwrap();
    let mem = Mem::default();
    let mut m = own(d.path(), 1);
    let audio = bytes(9 << 20, 1);
    let id = add(&mut m, &mem, &audio, None, "Long");
    let other = add(&mut m, &mem, &bytes(1 << 20, 2), None, "Short");
    let lib = Seen::new(&mem);
    assert!(m.download_start(&lib, &id, Quality::Original, "album1", 10, 1 << 20).is_err(), "past the cap");
    let o = m.download_start(&lib, &id, Quality::Original, "album1", 10, 64 << 20).unwrap();
    let mut i = 0;
    while !m.download_part(&lib, &o, i).unwrap() { i += 1; }
    m.download_done(&o).unwrap();
    assert_eq!(i, 2);
    for (_, _, at, len) in lib.take() { assert_eq!((at % READ, len), (0, READ)); }
    // offline, from this device's parts alone, after a restart too
    lib.off.store(true, Ordering::SeqCst);
    drop(m);
    let m2 = own(d.path(), 1);
    for (at, len) in [(0u64, 1000u64), ((4 << 20) - 10, 100), ((9 << 20) - 50, 50), (1 << 20, 4 << 20)] {
        let got = m2.track_range(&lib, &id, Quality::Original, at, len).unwrap().0;
        assert_eq!(got, audio[at as usize..at as usize + got.len()]);
        assert!(!got.is_empty());
    }
    assert!(m2.track_range(&lib, &other, Quality::Original, 0, 10).is_err(), "not downloaded");
    let mut m = m2;
    m.download_start(&mem, &id, Quality::Original, "playlist9", 20, 64 << 20).unwrap();
    m.download_remove("album1").unwrap();
    assert!(m.track_range(&lib, &id, Quality::Original, 0, 10).is_ok(), "the playlist still keeps it");
    m.download_remove("playlist9").unwrap();
    assert!(m.downloads().is_empty());
    let m = { drop(m); own(d.path(), 1) };
    assert!(m.track_range(&lib, &id, Quality::Original, 0, 10).is_err(), "gone from this device");
}

#[test]
fn the_smart_cache_evicts_least_recently_played_never_a_download_and_jamendo_only_in_the_queue() {
    let d = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = own(d.path(), 1);
    let ids: Vec<String> = (0..4).map(|i| add(&mut m, &lib, &bytes(READ as usize, 10 + i), None, &format!("T{i}"))).collect();
    // a block of audio behind photos' 45-byte kept header
    let size = READ + 45;
    let cap = 2 * size;
    let ask = CacheAsk::default();
    let kept = |m: &Music| m.cached().values().flat_map(|c| c.tracks.iter().cloned()).collect::<std::collections::BTreeSet<_>>();
    m.cache_start(&lib, &ids[0], Quality::Original, 100, cap, ask).unwrap().unwrap();
    m.cache_start(&lib, &ids[1], Quality::Original, 200, cap, ask).unwrap().unwrap();
    m.cache_played(&ids[0], 300).unwrap();
    // the third makes room from the least recently played: the second
    m.cache_start(&lib, &ids[2], Quality::Original, 400, cap, ask).unwrap().unwrap();
    assert_eq!(kept(&m), [ids[0].clone(), ids[2].clone()].into());
    assert!(m.cached_bytes() <= cap);
    // a download is never evicted, nor counted in the cache
    m.download_start(&lib, &ids[0], Quality::Original, "album", 500, 1 << 30).unwrap();
    m.cache_start(&lib, &ids[3], Quality::Original, 600, cap, ask).unwrap().unwrap();
    m.cache_start(&lib, &ids[1], Quality::Original, 700, cap, ask).unwrap().unwrap();
    assert!(m.downloads().len() == 1 && m.cached_bytes() <= cap);
    assert_eq!(kept(&m), [ids[3].clone(), ids[1].clone()].into());
    // Jamendo: not cached outside the queue; dropped when it leaves it
    m.cache_room(0).unwrap();
    let j = CacheAsk { jamendo: true, in_queue: false };
    assert!(m.cache_start(&lib, &ids[2], Quality::Original, 800, cap, j).unwrap().is_none());
    let o = m.cache_start(&lib, &ids[2], Quality::Original, 800, cap, CacheAsk { jamendo: true, in_queue: true }).unwrap().unwrap();
    while !m.download_part(&lib, &o, 0).unwrap() {}
    m.cache_queue(&[TrackRef::new("me", &ids[2])]).unwrap();
    assert_eq!(m.cached().len(), 1);
    m.cache_queue(&[TrackRef::new("me", &ids[1])]).unwrap();
    assert!(m.cached().is_empty());
}

// T15: once the device's cache is dropped (lock-out) no part opens, not
// even a copy of one taken before
#[test]
fn t15_after_the_cache_is_dropped_no_part_opens() {
    let d = tempfile::tempdir().unwrap();
    let mem = Mem::default();
    let mut m = own(d.path(), 1);
    let audio = bytes(5 << 20, 1);
    let id = add(&mut m, &mem, &audio, None, "Kept");
    let lib = Seen::new(&mem);
    let o = m.download_start(&lib, &id, Quality::Original, "a", 1, 1 << 30).unwrap();
    let mut i = 0;
    while !m.download_part(&lib, &o, i).unwrap() { i += 1; }
    m.download_done(&o).unwrap();
    m.warm(&lib, &id, Quality::Original).unwrap();
    let parts = d.path().join("parts");
    let copies: Vec<(std::path::PathBuf, Vec<u8>)> = std::fs::read_dir(&parts).unwrap().flatten().map(|e| (e.path(), std::fs::read(e.path()).unwrap())).collect();
    assert!(copies.len() >= 3);
    for (_, raw) in &copies { assert!(!raw.windows(64).any(|w| w == &audio[1000..1064]), "sealed on disk"); }
    lib.off.store(true, Ordering::SeqCst);
    assert!(m.track_range(&lib, &id, Quality::Original, 0, 100).is_ok());
    m.drop_cache().unwrap();
    assert_eq!(std::fs::read_dir(&parts).unwrap().count(), 0);
    assert!(m.downloads().is_empty());
    // the copies put back: neither this store (its key moved) nor a fresh
    // one under the device's next cache key opens them
    for (p, raw) in &copies { std::fs::write(p, raw).unwrap(); }
    assert!(m.track_range(&lib, &id, Quality::Original, 0, 100).is_err());
    drop(m);
    let again = Music::open(d.path(), [1; 32], [77; 32], [9; 32], "me", Library::Personal("ann".into()), "ann").unwrap();
    assert!(again.track_range(&lib, &id, Quality::Original, 0, 100).is_err());
    assert!(again.downloads().is_empty());
}

#[test]
fn the_family_library_is_one_thing_per_record() {
    let (a, b) = ([1u8; 32], [2u8; 32]);
    assert_eq!(commonty_music_store::family_thing(&a), commonty_music_store::family_thing(&a));
    assert_ne!(commonty_music_store::family_thing(&a), commonty_music_store::family_thing(&b));
    assert_eq!(commonty_music_store::family_thing(&a).len(), 64);
    let want: String = blake3::derive_key("commonty music family library v1", &a).iter().map(|x| format!("{x:02x}")).collect();
    assert_eq!(commonty_music_store::family_thing(&a), want);
    assert_eq!(commonty_music_store::open_change(), serde_json::json!({"do": "open", "service": "music"}));
}

// Lyrics, look-ups and the library's settings fold by the rights as entries
// do; a missing object is no removal; only an owner's signed tombstone
// frees an entry; a stale view of the access record folds nothing
#[test]
fn every_shared_object_folds_by_the_rights_and_nothing_is_removed_unsigned() {
    use commonty_music_store::{LibrarySettings, Signed, StoredLyrics};
    let rights = Rights { add: Holders::Everyone, edit: Holders::Managers, delete: Holders::Everyone };
    let standing = move |w: &str, _: u64| match w {
        "own" => Standing { role: Some(Role::Owner), rung: Some(Rung::Owner), rights: rights.clone() },
        "ann" => Standing { role: Some(Role::Admin), rung: Some(Rung::Write), rights: rights.clone() },
        _ => Standing { role: Some(Role::Member), rung: Some(Rung::Write), rights: rights.clone() },
    };
    let fam = Mem::default();
    let open = |dir: &std::path::Path, who: &str| {
        let mut m = Music::open(dir, [1; 32], [2; 32], [9; 32], "fam1", Library::Shared("fam1".into()), who).unwrap();
        m.set_standing(10, standing(who, 10), 1_000);
        m
    };
    let (da, dv, dw) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut ann = open(da.path(), "ann");
    // a member's import with the file's own lyrics: taken with the add
    let mut bo = open(dw.path(), "bo");
    let bos = bo.add_file(&fam, &*opener(&bytes(700, 3)), &read("Bo", "B", "C", None, Some("bo's own words")), Tags::default(), None, 100).unwrap();
    let id = add(&mut ann, &fam, &bytes(500, 1), None, "Song");
    let mbid = "0123abcd-0123-4567-89ab-0123456789ab";
    ann.set_lyrics(&fam, &id, StoredLyrics { plain: Some("ann's words".into()), synced: vec![] }).unwrap();
    ann.set_details(&fam, mbid, serde_json::json!({"title": "ann's"})).unwrap();
    ann.set_library_settings(&fam, LibrarySettings { small_copies: false }).unwrap();
    assert!(bo.set_library_settings(&fam, LibrarySettings { small_copies: true }).is_err());
    let mut viewer = open(dv.path(), "dee");
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert_eq!(viewer.lyrics(&bos).unwrap().plain.as_deref(), Some("bo's own words"));
    assert_eq!(viewer.lyrics(&id).unwrap().plain.as_deref(), Some("ann's words"));
    assert!(!viewer.library_settings().small_copies);
    let before = viewer.refused().len();

    // forged, unsigned objects: never taken
    fam.put(&format!("music/l/{id}"), br#"{"plain":"forged"}"#).unwrap();
    fam.put(&format!("music/m/{mbid}"), br#"{"title":"forged"}"#).unwrap();
    fam.put("music/settings", br#"{"small_copies":true}"#).unwrap();
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert_eq!(viewer.lyrics(&id).unwrap().plain.as_deref(), Some("ann's words"));
    assert_eq!(viewer.details(mbid).unwrap()["title"], "ann's");
    assert!(!viewer.library_settings().small_copies);
    // signed by a member without the edit right (or not a manager): ignored and named
    let put = |n: &str, body: serde_json::Value| fam.put(n, &serde_json::to_vec(&serde_json::json!({"body": body, "writer": "bo", "position": 4})).unwrap()).unwrap();
    put(&format!("music/l/{id}"), serde_json::json!({"plain": "bo's change"}));
    put(&format!("music/m/{mbid}"), serde_json::json!({"title": "bo's"}));
    put("music/settings", serde_json::json!({"small_copies": true}));
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert_eq!(viewer.lyrics(&id).unwrap().plain.as_deref(), Some("ann's words"));
    assert_eq!(viewer.details(mbid).unwrap()["title"], "ann's");
    assert!(!viewer.library_settings().small_copies);
    let tried: Vec<_> = viewer.refused()[before..].iter().map(|r| (r.writer.as_str(), r.action)).collect();
    assert_eq!(tried.len(), 3, "{tried:?}");
    assert!(tried.iter().all(|t| t.0 == "bo"));
    // an admin's change is taken
    fam.put("music/settings", &serde_json::to_vec(&Signed { body: LibrarySettings { small_copies: true }, writer: "ann".into(), position: 10 }).unwrap()).unwrap();
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert!(viewer.library_settings().small_copies);

    // a vanished entry object is no removal
    fam.delete(&format!("music/t/{bos}")).unwrap();
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert!(viewer.track(&bos).is_some());
    // a tombstone from a member (even one who may Trash): ignored; an owner's: taken
    let mut tomb = viewer.entry(&id).unwrap().clone();
    (tomb.writer, tomb.position, tomb.freed, tomb.trashed) = ("bo".into(), 10, true, Some(10));
    fam.put(&format!("music/t/{id}"), &serde_json::to_vec(&tomb).unwrap()).unwrap();
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert!(viewer.track(&id).is_some());
    assert_eq!(viewer.refused().last().map(|r| (r.writer.as_str(), r.action)), Some(("bo", Action::Trash)));
    tomb.writer = "own".into();
    fam.put(&format!("music/t/{id}"), &serde_json::to_vec(&tomb).unwrap()).unwrap();
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert!(viewer.track(&id).is_none() && viewer.lyrics(&id).is_none());

    // a view of the access record older than RECORD_LAG folds nothing
    add(&mut ann, &fam, &bytes(800, 4), None, "Third");
    let d4 = tempfile::tempdir().unwrap();
    let mut late = open(d4.path(), "dee");
    late.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000 + commonty_music_store::RECORD_LAG + 1).unwrap();
    assert!(late.stale());
    assert_eq!(late.tracks().count(), 0, "nothing taken on a stale view");
    late.set_standing(10, standing("dee", 10), 200_000);
    late.refresh(&fam, &Mine(&Mem::default()), &standing, 200_000).unwrap();
    assert!(!late.stale());
    assert_eq!(late.tracks().count(), 1, "read again once fresh");
}

// Only the lyrics an add stored come with the add right; a stale view of
// the access record frees nothing
#[test]
fn add_lyrics_are_bound_to_the_add_and_a_stale_view_purges_nothing() {
    use commonty_music_store::Signed;
    let rights = Rights { add: Holders::Everyone, edit: Holders::Managers, delete: Holders::Everyone };
    let standing = move |w: &str, _: u64| match w {
        "own" => Standing { role: Some(Role::Owner), rung: Some(Rung::Owner), rights: rights.clone() },
        _ => Standing { role: Some(Role::Member), rung: Some(Rung::Write), rights: rights.clone() },
    };
    let fam = Mem::default();
    let open = |dir: &std::path::Path, who: &str, seen: i64| {
        let mut m = Music::open(dir, [1; 32], [2; 32], [9; 32], "fam1", Library::Shared("fam1".into()), who).unwrap();
        m.set_standing(10, standing(who, 10), seen);
        m
    };
    let (db, dv, d2, dow) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut bo = open(db.path(), "bo", 1_000);
    let first = bo.add_file(&fam, &*opener(&bytes(700, 3)), &read("Bo", "B", "C", None, Some("the file's words")), Tags::default(), None, 100).unwrap();
    let second = bo.add_file(&fam, &*opener(&bytes(800, 4)), &read("Bo 2", "B", "C", None, Some("more words")), Tags::default(), None, 100).unwrap();
    // the same writer, the same position, other lyrics: an edit, refused
    let other = Signed { body: commonty_music_store::StoredLyrics { plain: Some("swapped in later".into()), synced: vec![] }, writer: "bo".into(), position: 10 };
    fam.put(&format!("music/l/{second}"), &serde_json::to_vec(&other).unwrap()).unwrap();
    let mut viewer = open(dv.path(), "dee", 1_000);
    viewer.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    assert_eq!(viewer.lyrics(&first).unwrap().plain.as_deref(), Some("the file's words"));
    assert!(viewer.lyrics(&second).is_none());
    assert_eq!(viewer.refused().last().map(|r| (r.writer.as_str(), r.action)), Some(("bo", Action::Add)));

    // an owner whose view of the record is old frees nothing and says so
    let mut owner = open(dow.path(), "own", 1_000);
    owner.refresh(&fam, &Mine(&Mem::default()), &standing, 1_000).unwrap();
    owner.remove(&fam, &first, 1_000).unwrap();
    let later = 1_000 + 31 * 86_400;
    let before = fam.list("music/").unwrap();
    assert!(owner.purge(&fam, &Mine(&Mem::default()), later, &standing).is_err());
    assert_eq!(fam.list("music/").unwrap(), before, "nothing written or deleted");
    // with a fresh view it frees
    owner.set_standing(10, standing("own", 10), later);
    // marked on this pass, freed a week on (the record viewed fresh again then)
    assert_eq!(owner.purge(&fam, &Mine(&Mem::default()), later, &standing).unwrap(), 0);
    let week = later + 8 * 86_400;
    owner.set_standing(10, standing("own", 10), week);
    assert_eq!(owner.purge(&fam, &Mine(&Mem::default()), week, &standing).unwrap(), 1);
    let mut fresh = open(d2.path(), "dee", week);
    fresh.refresh(&fam, &Mine(&Mem::default()), &standing, week).unwrap();
    assert!(fresh.track(&first).is_none() && fresh.track(&second).is_some());
}

// T19: a kept file is read by a handle holding that file's own key alone: no
// library, no storage. Another file's parts never open under it, and a
// dropped cache (T15) leaves it nothing.
#[test]
fn t19_a_kept_file_plays_from_its_own_key_alone() {
    use commonty_music_core::source::RangeSource;
    let d = tempfile::tempdir().unwrap();
    let mem = Mem::default();
    let mut m = own(d.path(), 1);
    let (one, two) = (bytes(5 << 20, 1), bytes(5 << 20, 2));
    let (a, b) = (add(&mut m, &mem, &one, None, "One"), add(&mut m, &mem, &two, None, "Two"));
    let lib = Seen::new(&mem);
    // not kept: no offline file
    assert!(m.offline_file(&a, Quality::Original).is_none());
    let mut objects = Vec::new();
    for id in [&a, &b] {
        let o = m.download_start(&lib, id, Quality::Original, "g", 1, 1 << 30).unwrap();
        let mut i = 0;
        // a half-kept file is not offline yet
        assert!(m.offline_file(id, Quality::Original).is_none());
        while !m.download_part(&lib, &o, i).unwrap() { i += 1; }
        m.download_done(&o).unwrap();
        objects.push(o);
    }
    let file = m.offline_file(&a, Quality::Original).expect("whole");
    assert_eq!(file.size(), one.len() as u64);
    // storage cut off and the library gone: the handle still reads, across parts
    lib.off.store(true, Ordering::SeqCst);
    let mut got = vec![0u8; 3000];
    let at = (4 << 20) - 1500;
    assert_eq!(file.read_at(at, &mut got).unwrap(), 3000);
    assert_eq!(got, one[at as usize..at as usize + 3000]);
    let mut end = vec![0u8; 100];
    assert_eq!(file.read_at(one.len() as u64 - 40, &mut end).unwrap(), 40);
    // another object's part put where this one's is does not open under this key
    let flat = |o: &str, i: u64| format!("{}_{i}", o.bytes().map(|c| if c.is_ascii_alphanumeric() || c == b'-' { c as char } else { '_' }).collect::<String>());
    let parts = d.path().join("parts");
    let own_part = parts.join(flat(&objects[0], 1));
    std::fs::copy(parts.join(flat(&objects[1], 1)), &own_part).unwrap();
    let fresh = m.offline_file(&a, Quality::Original).unwrap();
    assert!(fresh.read_at(at, &mut got).is_err(), "another file's part opened under this file's key");
    // the cache dropped: the old handle's key opens nothing, and no new one is made
    m.drop_cache().unwrap();
    assert!(file.read_at(0, &mut got).is_err());
    assert!(m.offline_file(&a, Quality::Original).is_none());
}

// ---- the audit's findings (2026-12-22): conflict copies and a safe Trash clean-up ----

const DAY: i64 = 86_400;

// two devices of one person: their own indexes, one library and one set of records in storage
struct Two { lib: Mem, mine: Mem, d1: tempfile::TempDir, d2: tempfile::TempDir }
impl Two {
    fn new() -> Two { Two { lib: Mem::default(), mine: Mem::default(), d1: tempfile::tempdir().unwrap(), d2: tempfile::tempdir().unwrap() } }
    fn one(&self) -> Music { own(self.d1.path(), 1) }
    fn two(&self) -> Music { own(self.d2.path(), 2) }
    fn look(&self, m: &mut Music, now: i64) { m.refresh(&self.lib, &Mine(&self.mine), &none, now).unwrap(); }
}

fn whole(two: &Two, m: &Music, id: &str) -> bool {
    let (object, _) = m.stored(&two.lib, id, Quality::Original).unwrap();
    two.lib.get_range(&object, 0, 1).is_ok()
}

// A device cleans Trash by what it last read. Another restored the track since: the clean-up reads again
// first, so it frees nothing the other device brought back
#[test]
fn trash_cleanup_never_frees_what_another_device_restored() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let id = add(&mut a, &t.lib, &bytes(4000, 1), None, "Kept");
    t.look(&mut b, 10);
    a.remove(&t.lib, &id, 100).unwrap();
    t.look(&mut b, 101);
    b.restore(&t.lib, &id).unwrap();
    // a has not looked since: it still holds the track in Trash, long enough ago
    let freed = a.purge(&t.lib, &Mine(&t.mine), 100 + 40 * DAY, &none).unwrap();
    assert_eq!(freed, 0);
    assert!(whole(&t, &a, &id), "the original is still there");
    t.look(&mut b, 100 + 40 * DAY);
    assert!(b.entry(&id).is_some_and(|e| e.trashed.is_none() && !e.freed), "the restore stands");
}

// Nothing is freed on the first pass that finds it due: it is marked, and freed only a week after the mark,
// read again then
#[test]
fn trash_cleanup_marks_then_waits_a_week_and_reads_again_before_it_frees() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let id = add(&mut a, &t.lib, &bytes(4000, 2), None, "Gone");
    a.remove(&t.lib, &id, 100).unwrap();
    let due = 100 + 30 * DAY;
    assert_eq!(a.purge(&t.lib, &Mine(&t.mine), due, &none).unwrap(), 0, "first sight: marked, not freed");
    assert!(whole(&t, &a, &id) && a.entry(&id).is_some_and(|e| !e.freed));
    assert!(t.lib.get(&format!("music/gone/{id}")).is_ok(), "the mark is in storage");
    assert_eq!(a.purge(&t.lib, &Mine(&t.mine), due + 3 * DAY, &none).unwrap(), 0, "three days on: still waiting");
    assert!(whole(&t, &a, &id));
    // another device brings it back inside the week: the next pass drops the mark and frees nothing
    t.look(&mut b, due + 4 * DAY);
    b.restore(&t.lib, &id).unwrap();
    assert_eq!(a.purge(&t.lib, &Mine(&t.mine), due + 8 * DAY, &none).unwrap(), 0);
    assert!(whole(&t, &a, &id) && t.lib.get(&format!("music/gone/{id}")).is_err(), "restored: the mark is gone");
}

#[test]
fn trash_cleanup_frees_after_the_week_when_it_is_still_in_trash() {
    let t = Two::new();
    let mut a = t.one();
    let id = add(&mut a, &t.lib, &bytes(4000, 3), None, "Gone");
    let (object, _) = a.stored(&t.lib, &id, Quality::Original).unwrap();
    a.remove(&t.lib, &id, 100).unwrap();
    let due = 100 + 30 * DAY;
    assert_eq!(a.purge(&t.lib, &Mine(&t.mine), due, &none).unwrap(), 0);
    assert_eq!(a.purge(&t.lib, &Mine(&t.mine), due + 8 * DAY, &none).unwrap(), 1);
    assert!(t.lib.get_range(&object, 0, 1).is_err(), "the bytes are freed");
    assert!(a.entry(&id).is_none(), "the entry left");
    // a clock that disagrees (a mark from the future) frees nothing at all
    let id2 = add(&mut a, &t.lib, &bytes(4000, 4), None, "Later");
    a.remove(&t.lib, &id2, due + 9 * DAY).unwrap();
    t.lib.put(&format!("music/gone/{id2}"), format!("{} {}", due + 400 * DAY, due + 9 * DAY).as_bytes()).unwrap();
    assert_eq!(a.purge(&t.lib, &Mine(&t.mine), due + 60 * DAY, &none).unwrap(), 0);
    assert!(whole(&t, &a, &id2));
}

// A person empties Trash: the songs named leave it at once, here and on the other device, and only they
// are freed, a week later
#[test]
fn emptying_trash_takes_the_songs_named_at_once_and_frees_only_them_after_a_month() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let ids: Vec<String> = (0..4).map(|i| add(&mut a, &t.lib, &bytes(4000, 20 + i), None, "Song")).collect();
    let [gone, kept, late, back] = [&ids[0], &ids[1], &ids[2], &ids[3]];
    let object = |m: &Music, id: &str| m.stored(&t.lib, id, Quality::Original).unwrap().0;
    let bytes_of = object(&a, gone);
    a.remove(&t.lib, gone, 100).unwrap();
    a.remove(&t.lib, back, 100).unwrap();
    a.remove(&t.lib, late, 150).unwrap(); // came to Trash after the page was drawn
    t.look(&mut b, 160);
    assert_eq!(b.trash().len(), 3);
    assert_eq!(a.empty_trash(&t.lib, &[gone.clone(), back.clone(), kept.clone()], 200).unwrap(), 2, "one not in Trash is left alone");
    let in_trash = |m: &Music| m.trash().into_iter().map(|(t, _)| t.id.clone()).collect::<Vec<_>>();
    assert_eq!(in_trash(&a), std::slice::from_ref(late));
    t.look(&mut b, 210);
    assert_eq!(in_trash(&b), std::slice::from_ref(late), "the other device's Trash too");
    assert!(whole(&t, &a, gone), "nothing is destroyed at the click");
    assert_eq!(a.finish_emptied(&t.lib, &Mine(&t.mine), 200 + 29 * DAY, &none).unwrap(), 0);
    // the other device puts one back meanwhile: it stays
    b.restore(&t.lib, back).unwrap();
    // read again from disk, as after a restart
    let mut a = t.one();
    assert_eq!(a.finish_emptied(&t.lib, &Mine(&t.mine), 200 + 31 * DAY, &none).unwrap(), 1);
    assert!(t.lib.get_range(&bytes_of, 0, 1).is_err() && a.entry(gone).is_none(), "freed");
    assert!(whole(&t, &a, back) && a.entry(back).unwrap().trashed.is_none(), "put back: kept");
    assert!(whole(&t, &a, kept) && whole(&t, &a, late));
    // what only lies in Trash is never freed by itself, however long
    assert_eq!(a.finish_emptied(&t.lib, &Mine(&t.mine), 200 + 400 * DAY, &none).unwrap(), 0);
    assert_eq!(in_trash(&a), std::slice::from_ref(late));
    assert!(whole(&t, &a, late));
}

// Storage as a device behind by a write sees it: without the entry of the song `1`
struct Late<'a>(&'a Mem, String);
impl Blobs for Late<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { if n.contains(&self.1) { Err(format!("no {n}")) } else { self.0.get(n) } }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { Ok(self.0.list(p)?.into_iter().filter(|(n, _)| !n.contains(&self.1)).collect()) }
    fn age(&self) -> Option<i64> { Some(0) }
}

// The song's file imported again after it was emptied: its bytes are stored anew, so a device that has not
// seen the import and frees the emptied song takes nothing from the new one
#[test]
fn a_file_added_again_after_its_song_was_emptied_has_its_own_original() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let file = bytes(4000, 40);
    let old = add(&mut a, &t.lib, &file, None, "Song");
    let object = |m: &Music, id: &str| m.stored(&t.lib, id, Quality::Original).unwrap().0;
    let was = object(&a, &old);
    a.remove(&t.lib, &old, 100).unwrap();
    a.empty_trash(&t.lib, std::slice::from_ref(&old), 200).unwrap();
    t.look(&mut b, 210);
    let new = add(&mut a, &t.lib, &file, None, "Song");
    assert_ne!(object(&a, &new), was, "another original");
    // the second device is not told of the import
    assert!(b.entry(&new).is_none());
    assert_eq!(b.finish_emptied(&Late(&t.lib, new.clone()), &Mine(&t.mine), 200 + 31 * DAY, &none).unwrap(), 1);
    assert!(t.lib.get_range(&was, 0, 1).is_err(), "the emptied song is freed");
    assert!(whole(&t, &a, &new), "the new one plays");
    // the same for a song only in Trash; one in the library is still stored once
    a.remove(&t.lib, &new, 300).unwrap();
    let third = add(&mut a, &t.lib, &file, None, "Song");
    assert_ne!(object(&a, &third), object(&a, &new));
    let fourth = add(&mut a, &t.lib, &file, None, "Song");
    assert_eq!(object(&a, &fourth), object(&a, &third));
}

// An entry that came but cannot be read may name any file: nothing is freed while it is there, as with one
// that cannot be fetched, and it is read again until it can be
#[test]
fn an_entry_that_cannot_be_read_frees_nothing() {
    let t = Two::new();
    let mut a = t.one();
    let id = add(&mut a, &t.lib, &bytes(4000, 50), None, "Song");
    let was = a.stored(&t.lib, &id, Quality::Original).unwrap().0;
    // another song of the same file, from a device that saw this one before it went to Trash
    let mut second: serde_json::Value = serde_json::from_slice(&t.lib.get(&format!("music/t/{id}")).unwrap()).unwrap();
    let other = "b".repeat(32);
    second["track"]["id"] = serde_json::json!(other);
    let whole_entry = serde_json::to_vec(&second).unwrap();
    a.remove(&t.lib, &id, 100).unwrap();
    a.empty_trash(&t.lib, std::slice::from_ref(&id), 200).unwrap();
    t.lib.put(&format!("music/t/{other}"), &whole_entry[..whole_entry.len() / 2]).unwrap();
    t.look(&mut a, 300);
    // the same after a restart
    let mut a = { drop(a); t.one() };
    for day in [31, 40] {
        assert!(a.finish_emptied(&t.lib, &Mine(&t.mine), 200 + day * DAY, &none).is_err());
        assert!(t.lib.get_range(&was, 0, 1).is_ok() && a.entry(&id).is_some(), "nothing is freed");
    }
    t.lib.put(&format!("music/t/{other}"), &whole_entry).unwrap();
    assert_eq!(a.finish_emptied(&t.lib, &Mine(&t.mine), 200 + 41 * DAY, &none).unwrap(), 1);
    assert!(a.entry(&id).is_none() && whole(&t, &a, &other), "the emptied song goes, the file the other names stays");
}

// Storage as a device away for months had it, and what it wrote meanwhile
struct Away { b: Mem }
impl Blobs for Away {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.b.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.b.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.b.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.b.list(p) }
    fn age(&self) -> Option<i64> { Some(60 * DAY) }
}

// A device away for longer than emptied songs are held put one back, and added another's file again. What it
// holds it stores again; a song whose file nobody holds is not shown as there, on any device
#[test]
fn a_device_long_away_brings_back_its_songs_with_their_files_and_none_without() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let (put_back, again, nowhere) = (bytes(5 << 20, 60), bytes(4000, 61), bytes(4000, 62));
    let ids = [add(&mut a, &t.lib, &put_back, Some(&bytes(3000, 63)), "Put back"), add(&mut b, &t.lib, &again, None, "Added again"), add(&mut a, &t.lib, &nowhere, None, "Nowhere")];
    t.look(&mut a, 10);
    t.look(&mut b, 10);
    // the second device keeps the first song on it, and goes away
    let object = b.download_start(&t.lib, &ids[0], Quality::Original, "g", 10, u64::MAX).unwrap();
    let mut i = 0;
    while !b.download_part(&t.lib, &object, i).unwrap() { i += 1; }
    b.download_done(&object).unwrap();
    for id in &ids { a.remove(&t.lib, id, 100).unwrap(); }
    t.look(&mut b, 110);
    let away = Away { b: Mem(Mutex::new(t.lib.0.lock().unwrap().clone())) };
    a.empty_trash(&t.lib, &ids, 200).unwrap();
    b.restore(&away, &ids[0]).unwrap();
    b.restore(&away, &ids[2]).unwrap();
    b.restore(&away, &ids[1]).unwrap();
    let second = add(&mut b, &away, &again, None, "Added again");
    assert_ne!(b.entry(&second).unwrap().track.original, b.entry(&ids[1]).unwrap().track.original, "its own file: this view is old");
    assert_eq!(a.finish_emptied(&t.lib, &Mine(&t.mine), 200 + 31 * DAY, &none).unwrap(), 3);
    // it is back: what it wrote lies beside what was written meanwhile
    for (n, _) in away.b.list("music/").unwrap() {
        let bytes = away.b.get(&n).unwrap();
        match t.lib.get(&n) {
            Err(_) if ids.iter().any(|id| b.entry(id).is_some_and(|e| n.ends_with(&e.track.original))) => {} // freed there
            Err(_) => t.lib.put(&n, &bytes).unwrap(),
            Ok(there) if there != bytes => t.lib.put(&format!("{n} (conflict from away)"), &bytes).unwrap(),
            Ok(_) => {}
        }
    }
    let shown = |m: &Music| m.tracks().map(|t| t.id.clone()).collect::<std::collections::BTreeSet<_>>();
    for m in [&mut a, &mut b] {
        t.look(m, 200 + 60 * DAY);
        assert_eq!(shown(m), [second.clone()].into(), "nothing is shown whose file is gone");
        assert!(m.trash().is_empty());
    }
    assert!(a.lost_files().is_empty(), "it does not hold the file");
    let held = b.lost_files();
    assert_eq!(held.len(), 1);
    held[0].store(&t.lib).unwrap();
    b.found(&t.lib, &held[0]).unwrap();
    for m in [&mut b, &mut a] {
        t.look(m, 200 + 60 * DAY + 10);
        assert_eq!(shown(m), [second.clone(), ids[0].clone()].into());
        assert!(whole(&t, m, &ids[0]) && whole(&t, m, &second));
        let (_, total) = m.track_range(&t.lib, &ids[0], Quality::Small, 0, 10).unwrap();
        assert_eq!(total, put_back.len() as u64, "without its small copy the original plays");
    }
    // a device that never knew any of it says the same
    let d3 = tempfile::tempdir().unwrap();
    let mut c = own(d3.path(), 3);
    t.look(&mut c, 200 + 60 * DAY + 20);
    assert_eq!(shown(&c), [second, ids[0].clone()].into());
    let (got, _) = c.track_range(&t.lib, &ids[0], Quality::Original, (4 << 20) + 5, 1000).unwrap();
    assert_eq!(got, put_back[(4 << 20) + 5..(4 << 20) + 1005], "the file as it was");
}

// Emptying waits for no other device; what destroys does, and says so to no person
#[test]
fn emptying_trash_works_offline_and_a_song_put_in_trash_again_is_there_again() {
    let (d, lib, mine) = (tempfile::tempdir().unwrap(), Never(Mem::default()), Mem::default());
    let mut a = own(d.path(), 1);
    let there = |m: &Music, id: &str| lib.0.get_range(&m.stored(&lib.0, id, Quality::Original).unwrap().0, 0, 1).is_ok();
    let id = add(&mut a, &lib, &bytes(4000, 30), None, "Song");
    a.remove(&lib, &id, 100).unwrap();
    assert_eq!(a.empty_trash(&lib, std::slice::from_ref(&id), 200).unwrap(), 1);
    assert!(a.trash().is_empty());
    assert!(a.finish_emptied(&lib, &Mine(&mine), 200 + 31 * DAY, &none).is_err());
    assert!(there(&a, &id), "never on what this device alone knows");
    // Undo after emptying, then Trash again: a new time there, so it is not emptied
    a.restore(&lib.0, &id).unwrap();
    a.remove(&lib.0, &id, 300).unwrap();
    assert_eq!(a.trash().len(), 1);
    assert_eq!(a.finish_emptied(&lib.0, &Mine(&mine), 200 + 32 * DAY, &none).unwrap(), 0);
    assert!(there(&a, &id));
}

// A conflict copy of an entry (storage keeps both when two devices changed it at once) is read, and the
// two are merged field by field: one device's tags, the other's Trash
#[test]
fn conflict_copies_of_an_entry_are_merged_field_by_field() {
    let t = Two::new();
    let (mut a, mut c) = (t.one(), t.two());
    let id = add(&mut a, &t.lib, &bytes(4000, 5), None, "Original title");
    a.edit(&t.lib, &id, |tr| tr.edited.title = Some("Edited title".into())).unwrap();
    // the other device, not having seen the edit, put the track in Trash: storage kept its version beside
    let path = format!("music/t/{id}");
    let mut copy: serde_json::Value = serde_json::from_slice(&t.lib.get(&path).unwrap()).unwrap();
    copy["track"]["edited"] = serde_json::json!({});
    copy["edit_rev"] = serde_json::json!(0);
    copy["trashed"] = serde_json::json!(500);
    copy["trash_rev"] = serde_json::json!(1);
    t.lib.put(&format!("{path} (conflict from phone)"), serde_json::to_vec(&copy).unwrap().as_slice()).unwrap();
    t.look(&mut c, 600);
    let e = c.entry(&id).expect("the track is there").clone();
    assert_eq!(e.track.edited.title.as_deref(), Some("Edited title"), "the edit is kept");
    assert_eq!(e.trashed, Some(500), "and so is the Trash");
    // the same on the device that wrote the edit
    t.look(&mut a, 600);
    assert_eq!(a.entry(&id).unwrap().trashed, Some(500));
}

#[test]
fn a_later_restore_beats_an_earlier_trash_in_a_conflict_copy_whichever_is_at_the_path() {
    let t = Two::new();
    let (mut a, mut c) = (t.one(), t.two());
    let id = add(&mut a, &t.lib, &bytes(4000, 6), None, "Song");
    a.remove(&t.lib, &id, 100).unwrap();
    a.restore(&t.lib, &id).unwrap();
    let path = format!("music/t/{id}");
    // the path holds the older state (Trash, revision 1); the copy the newer (restored, revision 2)
    let newer: serde_json::Value = serde_json::from_slice(&t.lib.get(&path).unwrap()).unwrap();
    let mut older = newer.clone();
    older["trashed"] = serde_json::json!(100);
    older["trash_rev"] = serde_json::json!(1);
    t.lib.put(&path, serde_json::to_vec(&older).unwrap().as_slice()).unwrap();
    t.lib.put(&format!("{path} (conflict from laptop)"), serde_json::to_vec(&newer).unwrap().as_slice()).unwrap();
    t.look(&mut c, 600);
    assert_eq!(c.entry(&id).unwrap().trashed, None, "the restore stands");
}

#[test]
fn a_conflict_copy_from_a_writer_without_the_right_changes_nothing() {
    let t = Two::new();
    let (mut a, mut c) = (t.one(), t.two());
    let id = add(&mut a, &t.lib, &bytes(4000, 7), None, "Song");
    let path = format!("music/t/{id}");
    let mut copy: serde_json::Value = serde_json::from_slice(&t.lib.get(&path).unwrap()).unwrap();
    // in a person's own library only the owner writes: a copy signed by anyone else is refused
    copy["writer"] = serde_json::json!("mallory");
    copy["trashed"] = serde_json::json!(500);
    copy["trash_rev"] = serde_json::json!(9);
    t.lib.put(&format!("{path} (conflict from mallory)"), serde_json::to_vec(&copy).unwrap().as_slice()).unwrap();
    t.look(&mut c, 600);
    assert_eq!(c.entry(&id).unwrap().trashed, None);
}

// ---- podcast subscriptions: the person's own, merged across devices ----

#[test]
fn subscriptions_merge_by_the_later_word_and_a_stale_device_cannot_bring_one_back() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let mine = Mine(&t.mine);
    a.subscribe(&mine, "https://example.test/a.xml", "Field Notes", 100).unwrap();
    a.subscribe(&mine, "https://example.test/b.xml", "Tides", 101).unwrap();
    t.look(&mut b, 200);
    assert_eq!(b.subscriptions().feeds.len(), 2);
    // b removes one; a (not having looked) listens to it, which must not bring it back
    b.unsubscribe(&mine, "https://example.test/b.xml", 300).unwrap();
    a.listened(&mine, "https://example.test/b.xml", "ep1", 90_000, false, 250).unwrap();
    t.look(&mut a, 400);
    assert!(a.subscriptions().active().all(|(u, _)| u != "https://example.test/b.xml"), "removed stays removed");
    // listening is kept per episode, the later word each, across devices
    a.listened(&mine, "https://example.test/a.xml", "ep1", 60_000, false, 500).unwrap();
    b.listened(&mine, "https://example.test/a.xml", "ep1", 120_000, true, 600).unwrap();
    b.listened(&mine, "https://example.test/a.xml", "ep2", 5_000, false, 601).unwrap();
    t.look(&mut a, 700);
    t.look(&mut b, 700);
    for m in [&a, &b] {
        let f = &m.subscriptions().feeds["https://example.test/a.xml"];
        assert_eq!((f.played["ep1"].ms, f.played["ep1"].done), (120_000, true));
        assert_eq!(f.played["ep2"].ms, 5_000);
        assert_eq!(f.title, "Field Notes");
    }
    // subscribing again after a removal is a newer word and stands
    a.subscribe(&mine, "https://example.test/b.xml", "Tides", 800).unwrap();
    t.look(&mut b, 900);
    assert!(b.subscriptions().active().any(|(u, _)| u == "https://example.test/b.xml"));
    // what is not a web address, or is far too big, is refused
    assert!(a.subscribe(&mine, "file:///etc/passwd", "x", 1).is_err());
    assert!(a.subscribe(&mine, "https://e.test/x.xml", &"t".repeat(500), 1).is_err());
    assert!(a.listened(&mine, "https://never.test/x.xml", "e", 1, false, 1).is_err(), "only a feed the person has");
}

fn src(name: &str, base: &str, user: &str, password: &str, at: i64) -> commonty_music_store::mine::Source {
    commonty_music_store::mine::Source { name: name.into(), base: base.into(), user: user.into(), password: password.into(), added: 0, at, removed: false }
}

#[test]
fn servers_added_on_one_device_reach_the_other_and_a_removal_cannot_be_undone_by_a_stale_device() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let mine = Mine(&t.mine);
    a.add_server(&mine, "s1", src("Home", "http://192.168.1.5:4533", "anna", "sesame", 100)).unwrap();
    a.add_server(&mine, "s2", src("Friend", "https://music.example.net", "anna", "pw2", 101)).unwrap();
    t.look(&mut b, 200);
    assert_eq!(b.servers().active().count(), 2);
    assert_eq!(b.servers().items["s1"].password, "sesame");
    // b removes one; a, not having looked, renames it (an older word) and must not bring it back
    b.remove_server(&mine, "s2", 300).unwrap();
    a.add_server(&mine, "s2", src("Friend's", "https://music.example.net", "anna", "pw2", 250)).unwrap();
    t.look(&mut a, 400);
    assert!(a.servers().active().all(|(id, _)| id != "s2"), "removed stays removed");
    assert_eq!(a.servers().items["s2"].password, "", "a removed server's password is gone");
    // the debug text of a source never shows the password
    assert!(!format!("{:?}", a.servers().items["s1"]).contains("sesame"));
    // not a web address, a name with a control character, too many: refused
    assert!(a.add_server(&mine, "s3", src("x", "file:///etc", "u", "p", 500)).is_err());
    assert!(a.add_server(&mine, "s3", src("x\u{7}", "https://x.example", "u", "p", 500)).is_err());
    assert!(a.add_server(&mine, "s3", src("x", "https://x.example", "", "p", 500)).is_err());
    for i in 0..30 { let _ = a.add_server(&mine, &format!("n{i}"), src("n", "https://x.example", "u", "p", 600 + i)); }
    assert!(a.servers().items.len() <= 20);
}

// Two devices that each add a server while there is room for one have one too
// many together: all of them are there on both, one can go, and only another
// new one is refused
#[test]
fn more_servers_than_one_device_may_add_are_read_and_changed_like_any() {
    use commonty_music_store::mine::{Servers, MOST_SERVERS};
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let mine = Mine(&t.mine);
    let add = |m: &mut Music, id: &str, at| m.add_server(&mine, id, src("n", "https://x.example", "u", "p", at));
    for i in 0..MOST_SERVERS - 1 { add(&mut a, &format!("n{i}"), 100).unwrap(); }
    t.look(&mut b, 200);
    let before: Servers = serde_json::from_slice(&t.mine.get("music/p/servers").unwrap()).unwrap();
    add(&mut a, "one", 300).unwrap();
    let with_one: Servers = serde_json::from_slice(&t.mine.get("music/p/servers").unwrap()).unwrap();
    t.mine.put("music/p/servers", &serde_json::to_vec(&before).unwrap()).unwrap();
    add(&mut b, "two", 300).unwrap();
    let with_two: Servers = serde_json::from_slice(&t.mine.get("music/p/servers").unwrap()).unwrap();
    // as storage joins the two devices' copies
    t.mine.put("music/p/servers", &serde_json::to_vec(&with_one.merge(&with_two)).unwrap()).unwrap();
    for m in [&mut a, &mut b] {
        t.look(m, 400);
        assert_eq!(m.servers().active().count(), MOST_SERVERS + 1);
    }
    assert!(add(&mut a, "three", 500).unwrap_err().contains("too many"));
    a.remove_server(&mine, "one", 500).unwrap();
    add(&mut b, "two", 600).unwrap();
    t.look(&mut b, 700);
    assert!(b.servers().active().all(|(id, _)| id != "one"));
    assert_eq!(b.servers().items["two"].at, 600);
}

// The last word stands: within one second, and after a word from a device whose
// clock is ahead
#[test]
fn a_star_a_server_and_a_podcast_go_within_the_second_they_came() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let mine = Mine(&t.mine);
    let song = Item::Track("x".into());
    let star = |m: &Music| m.marks("me").and_then(|k| k.items.get(&song.key()).map(|k| k.star));
    for ahead in [0, 5_000] {
        a.mark(&mine, &song, true, None, 100 + ahead).unwrap();
        a.add_server(&mine, "s1", src("n", "https://x.example", "u", "p", 100 + ahead)).unwrap();
        a.subscribe(&mine, "https://x.example/feed", "Boats", 100 + ahead).unwrap();
        t.look(&mut b, 200);
        assert_eq!(star(&b), Some(true));
        b.mark(&mine, &song, false, None, 100).unwrap();
        b.remove_server(&mine, "s1", 100).unwrap();
        b.unsubscribe(&mine, "https://x.example/feed", 100).unwrap();
        for m in [&mut a, &mut b] {
            t.look(m, 300);
            assert_eq!((star(m), m.servers().active().count(), m.subscriptions().active().count()), (Some(false), 0, 0), "{ahead}");
        }
    }
}

fn record(id: &str, title: &str, at: i64, removed: bool) -> commonty_music_store::mine::Record {
    commonty_music_store::mine::Record { source: "archive".into(), id: id.into(), title: title.into(), by: "Kite Assembly".into(), cover: true, at, removed }
}

#[test]
fn records_saved_on_two_devices_are_all_there_and_the_later_word_on_one_stands() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let mine = Mine(&t.mine);
    a.save_record(&mine, record("r1", "Relay", 100, false)).unwrap();
    b.save_record(&mine, record("r2", "Fence Line", 200, false)).unwrap();
    t.look(&mut a, 300);
    t.look(&mut b, 300);
    let ids = |m: &Music| m.saved().active().iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    assert_eq!((ids(&a), ids(&b)), (vec!["r2".into(), "r1".into()], vec!["r2".to_string(), "r1".into()]));
    // taken away and saved again within a second: the word said last
    a.save_record(&mine, record("r1", "Relay", 400, true)).unwrap();
    assert_eq!(ids(&a), ["r2"]);
    a.save_record(&mine, record("r1", "Relay", 400, false)).unwrap();
    assert_eq!(ids(&a), ["r1", "r2"]);
    // what is not a record of a catalogue is refused
    for bad in [record("", "x", 1, false), record("x\u{7}", "x", 1, false), record("x", &"t".repeat(1001), 1, false), commonty_music_store::mine::Record { source: "../x".into(), ..record("x", "x", 1, false) }] {
        assert!(a.save_record(&mine, bad).is_err());
    }
}

fn free(song: &str) -> commonty_music_store::mine::FreeSong {
    commonty_music_store::mine::FreeSong { source: "archive".into(), record: "an-item".into(), song: song.into(), title: "One".into(), by: String::new(), seconds: Some(60), bytes: 4000, mime: "audio/mpeg".into(),
        album: "Ferry songs".into(), maker: "Kite Assembly".into(), cover: true, licence: "CC BY".into(), link: "https://example.org".into(), at: 100 }
}

#[test]
fn catalogue_songs_put_in_playlists_on_two_devices_are_all_there() {
    use commonty_music_store::mine::{FreeSong, FREE};
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let mine = Mine(&t.mine);
    let id = |s: &str| FreeSong::id("archive", "an-item", s);
    a.keep_free(&mine, vec![free("side a/one.mp3")]).unwrap();
    let mut p = Music::new_playlist("Sunday", 100).unwrap();
    p.tracks = vec![TrackRef::new(FREE, &id("side a/one.mp3")), TrackRef::new("me", "x")];
    a.save_playlist(&mine, p.clone()).unwrap();
    // the other device had not looked
    b.keep_free(&mine, vec![free("two.mp3")]).unwrap();
    t.look(&mut a, 300);
    t.look(&mut b, 300);
    assert_eq!((a.free(), a.free().items.len()), (b.free(), 2));
    assert_eq!(b.playlists().next().unwrap().tracks, p.tracks);
    assert!(b.free().items[&id("side a/one.mp3")].title == "One");
    // kept once: a song put in a second list writes nothing
    let before = t.mine.0.lock().unwrap().clone();
    a.keep_free(&mine, vec![free("two.mp3")]).unwrap();
    assert!(before == *t.mine.0.lock().unwrap());
    for bad in [FreeSong { source: "../x".into(), ..free("x") }, FreeSong { record: "a/b".into(), ..free("x") }, free(""), free("x\u{7}"), FreeSong { title: "t".repeat(1001), ..free("x") }] {
        assert!(a.keep_free(&mine, vec![bad]).is_err());
    }
}

#[test]
fn folders_of_playlists_reach_the_other_device_and_removing_one_leaves_its_playlists() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let mine = Mine(&t.mine);
    let p = Music::new_playlist("Sunday", 100).unwrap();
    let id = p.id.clone();
    a.save_playlist(&mine, p).unwrap();
    let (quiet, loud) = (a.add_folder(&mine, "Quiet", 100).unwrap(), a.add_folder(&mine, "Loud", 101).unwrap());
    a.place_playlist(&mine, &id, Some(&quiet), 102).unwrap();
    t.look(&mut b, 200);
    assert_eq!((b.folders().active().count(), b.folders().of(&id)), (2, Some(quiet.as_str())));
    // each device moves or names a different thing without having looked: both words stand
    b.place_playlist(&mine, &id, Some(&loud), 300).unwrap();
    a.name_folder(&mine, &quiet, "Very quiet", false, 301).unwrap();
    t.look(&mut a, 400);
    t.look(&mut b, 400);
    assert_eq!(a.folders(), b.folders());
    assert_eq!((a.folders().of(&id), a.folders().items[&quiet].name.as_str()), (Some(loud.as_str()), "Very quiet"));
    // a folder removed: its playlist is there, in none, and nothing goes into the folder again
    a.name_folder(&mine, &loud, "Loud", true, 500).unwrap();
    assert_eq!((a.folders().of(&id), a.playlists().count()), (None, 1));
    assert!(a.place_playlist(&mine, &id, Some(&loud), 501).is_err());
    // two words in the same second: the second one said stands
    a.place_playlist(&mine, &id, Some(&quiet), 600).unwrap();
    a.place_playlist(&mine, &id, None, 600).unwrap();
    assert_eq!(a.folders().of(&id), None);
    assert!(a.add_folder(&mine, "  ", 1).is_err() && a.add_folder(&mine, "x\u{7}", 1).is_err());
}

// a version from before folders stamps them as read and keeps nothing of them; the one after it
// (an update, or back again) reads them once more
#[test]
fn records_an_older_version_passed_over_are_read_by_the_next_one() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let mine = Mine(&t.mine);
    let p = Music::new_playlist("Sunday", 100).unwrap();
    let id = p.id.clone();
    a.save_playlist(&mine, p).unwrap();
    let quiet = a.add_folder(&mine, "Quiet", 100).unwrap();
    a.place_playlist(&mine, &id, Some(&quiet), 101).unwrap();
    a.save_record(&mine, record("an-item", "Ferry songs", 102, false)).unwrap();
    a.keep_free(&mine, vec![free("one.mp3")]).unwrap();
    add(&mut a, &t.lib, &bytes(4000, 1), None, "One");
    t.look(&mut b, 200);
    drop(b);
    // the state as the older version writes it
    let disk = commonty_storage_media::cache::Disk::new(t.d2.path(), [2; 32]).unwrap();
    let mut state: serde_json::Value = serde_json::from_slice(&disk.get("music/state").unwrap()).unwrap();
    assert!(state["mine_stamps"].as_object().unwrap().contains_key("music/p/folders"));
    state.as_object_mut().unwrap().remove("reads");
    for new in ["folders", "saved", "free"] { state["own"].as_object_mut().unwrap().remove(new); }
    disk.put("music/state", &serde_json::to_vec(&state).unwrap()).unwrap();
    let stored = |m: &Mem| m.0.lock().unwrap().clone();
    let before = (stored(&t.lib), stored(&t.mine));
    // offline too, what the older one had is there from the start
    let mut b = t.two();
    assert_eq!((b.playlists().count(), b.tracks().count()), (1, 1));
    t.look(&mut b, 300);
    assert_eq!((b.folders().of(&id), b.saved().active().len(), b.free().items.len()), (Some(quiet.as_str()), 1, 1));
    assert_eq!((b.playlists().count(), b.tracks().count()), (1, 1));
    assert!(before == (stored(&t.lib), stored(&t.mine)), "nothing stored is written");
    // once, not at each start
    drop(b);
    let b = t.two();
    let seen = Seen::new(&t.mine);
    Music::fetch(b.snapshot(), &t.lib, &Mine(&seen)).map(drop).unwrap();
    assert!(seen.take().iter().all(|(op, ..)| op != "get"), "nothing is read again");
}

// ---- the person's own records under music/p/: copies left by two devices, and a record that cannot be read

// storage as the person's own answers it: a record two devices wrote at once is kept as a
// conflict copy, and `update` folds the copies into it with the caller's join
// (`commonty_storage::merged::update`)
#[derive(Default)]
struct Copies(Mem);
impl Copies {
    fn leave(&self, name: &str, who: &str, bytes: &[u8]) { self.0.put(&format!("{name} (conflict from {who})"), bytes).unwrap(); }
    fn names(&self) -> Vec<String> { self.0.list("music/p/").unwrap().into_iter().map(|x| x.0).collect() }
}
impl Blobs for Copies {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
    fn update(&self, name: &str, join: commonty_storage::merged::Join, change: &mut commonty_storage::merged::Change) -> Result<Option<Vec<u8>>, String> {
        let copies: Vec<String> = self.0.list(&format!("{name} (conflict from ")).unwrap().into_iter().map(|x| x.0).collect();
        let mut now = self.0.get(name).ok();
        let folded = !copies.is_empty();
        for c in copies {
            let theirs = self.0.get(&c)?;
            now = Some(match now { Some(mine) => join(None, &mine, &theirs).ok_or("not the record")?, None => theirs });
            self.0.delete(&c)?;
        }
        if folded { if let Some(n) = &now { self.0.put(name, n)?; } }
        match change(now.as_deref())? {
            Some(new) if Some(&new) != now.as_ref() => { self.0.put(name, &new)?; Ok(Some(new)) }
            _ => Ok(now),
        }
    }
}

#[test]
fn own_records_left_as_conflict_copies_are_joined_and_every_device_gets_them() {
    let (lib, mine) = (Mem::default(), Copies::default());
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (mut a, mut b) = (own(d1.path(), 1), own(d2.path(), 2));
    let r = |id: &str| TrackRef::new("me", id);
    a.save_playlist(&Mine(&mine), Playlist { id: "p1".into(), name: "A".into(), picture: None, tracks: vec![r("x")], changed: 10, deleted: false }).unwrap();
    a.subscribe(&Mine(&mine), "https://f.example/one.xml", "One", 100).unwrap();
    // another device wrote the same records at the same time: storage kept its versions as copies
    let later = Playlist { id: "p1".into(), name: "B".into(), picture: None, tracks: vec![r("y"), r("x")], changed: 12, deleted: false };
    mine.leave("music/p/pl/p1", "phone", &serde_json::to_vec(&later).unwrap());
    let subs = br#"{"feeds":{"https://f.example/two.xml":{"title":"Two","added":150,"at":150}}}"#;
    mine.leave("music/p/podcasts", "phone", subs);
    // a device that has never looked
    b.refresh(&lib, &Mine(&mine), &none, 500).unwrap();
    assert_eq!(b.playlists().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["B"], "the later playlist, from the copy");
    assert_eq!(b.subscriptions().active().count(), 2, "both podcasts, one from the copy");
    // and the copies are folded away, so the one that wrote first gets them too
    assert!(mine.names().iter().all(|n| !n.contains("(conflict from")), "{:?}", mine.names());
    a.refresh(&lib, &Mine(&mine), &none, 600).unwrap();
    assert_eq!(a.playlists().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["B"]);
    assert_eq!(a.subscriptions().active().count(), 2);
    // a copy that cannot be joined is left where it is, and not taken as read: a later look takes it
    a.set_queue(&Mine(&mine), Queue { tracks: vec![r("x")], index: 0, position_ms: 1, shuffle: false, repeat: Repeat::Off, changed: 650, device: "laptop".into() }).unwrap();
    mine.leave("music/p/queue", "phone", b"not a queue");
    b.refresh(&lib, &Mine(&mine), &none, 700).unwrap();
    assert!(mine.names().iter().any(|n| n.contains("(conflict from")), "left as it is");
    mine.0.delete("music/p/queue (conflict from phone)").unwrap();
    let q = Queue { tracks: vec![r("x")], index: 0, position_ms: 5, shuffle: false, repeat: Repeat::Off, changed: 800, device: "phone".into() };
    mine.leave("music/p/queue", "tablet", &serde_json::to_vec(&q).unwrap());
    b.refresh(&lib, &Mine(&mine), &none, 900).unwrap();
    assert_eq!(b.queue().map(|q| q.position_ms), Some(5), "a copy left later is taken");
}

// storage that cannot give a record (it is there, and the read fails), or gives what is not the record
struct Unreadable<'a> { inner: &'a Mem, fail: Mutex<Option<String>> }
impl Blobs for Unreadable<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> {
        if self.fail.lock().unwrap().as_deref() == Some(n) { return Err("storage cannot be reached".into()); }
        self.inner.get(n)
    }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.inner.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.inner.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.inner.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

#[test]
fn a_record_that_cannot_be_read_is_never_written_over() {
    type Op = Box<dyn Fn(&mut Music, &Mine) -> Result<(), String>>;
    let r = |id: &str| TrackRef::new("me", id);
    let ops: Vec<(&str, Op, Op)> = vec![
        ("music/p/podcasts", Box::new(|m, mi| m.subscribe(mi, "https://f.example/a.xml", "A", 10)), Box::new(|m, mi| m.subscribe(mi, "https://f.example/b.xml", "B", 20))),
        ("music/p/servers", Box::new(|m, mi| m.add_server(mi, "s1", commonty_music_store::mine::Source { name: "H".into(), base: "https://x.example".into(), user: "u".into(), password: "p".into(), added: 0, at: 10, removed: false })),
            Box::new(|m, mi| m.add_server(mi, "s2", commonty_music_store::mine::Source { name: "G".into(), base: "https://y.example".into(), user: "u".into(), password: "p".into(), added: 0, at: 20, removed: false }))),
        ("music/p/saved", Box::new(|m, mi| m.save_record(mi, record("r1", "A", 10, false))), Box::new(|m, mi| m.save_record(mi, record("r2", "B", 20, false)))),
        ("music/p/free", Box::new(|m, mi| m.keep_free(mi, vec![free("one.mp3")])), Box::new(|m, mi| m.keep_free(mi, vec![free("two.mp3")]))),
        ("music/p/folders", Box::new(|m, mi| m.name_folder(mi, "f1", "A", false, 10)), Box::new(|m, mi| m.name_folder(mi, "f2", "B", false, 20))),
        ("music/p/pl/p1", Box::new(move |m, mi| m.save_playlist(mi, Playlist { id: "p1".into(), name: "A".into(), picture: None, tracks: vec![r("x")], changed: 10, deleted: false })),
            Box::new(move |m, mi| m.save_playlist(mi, Playlist { id: "p1".into(), name: "B".into(), picture: None, tracks: vec![r("y")], changed: 20, deleted: false }))),
        ("music/p/marks/me", Box::new(|m, mi| m.mark(mi, &Item::Track("t1".into()), true, None, 10)), Box::new(|m, mi| m.mark(mi, &Item::Track("t2".into()), true, Some(4), 20))),
        ("music/p/queue", Box::new(move |m, mi| m.set_queue(mi, Queue { tracks: vec![r("x")], index: 0, position_ms: 1, shuffle: false, repeat: Repeat::Off, changed: 10, device: "d".into() })),
            Box::new(move |m, mi| m.set_queue(mi, Queue { tracks: vec![r("y")], index: 0, position_ms: 2, shuffle: false, repeat: Repeat::Off, changed: 20, device: "d".into() }))),
        ("music/p/settings", Box::new(|m, mi| m.set_settings(mi, Settings { history_paused: true, changed: 10, ..Settings::default() })), Box::new(|m, mi| m.set_settings(mi, Settings { history_paused: false, changed: 20, ..Settings::default() }))),
    ];
    for (name, first, second) in &ops {
        for garbage in [false, true] {
            let (lib, mem) = (Mem::default(), Mem::default());
            let d = tempfile::tempdir().unwrap();
            let mut m = own(d.path(), 1);
            let _ = add(&mut m, &lib, &bytes(READ as usize + 9, 5), None, "T");
            let u = Unreadable { inner: &mem, fail: Mutex::new(None) };
            first(&mut m, &Mine(&u)).unwrap();
            let before = mem.get(name).unwrap();
            if garbage { mem.put(name, b"\x00 not the record").unwrap(); } else { *u.fail.lock().unwrap() = Some((*name).to_string()); }
            let kept = mem.get(name).unwrap();
            assert!(second(&mut m, &Mine(&u)).is_err(), "{name} (garbage: {garbage}): refused");
            assert_eq!(mem.get(name).unwrap(), kept, "{name} (garbage: {garbage}): left as it is");
            assert!(garbage || kept == before);
        }
    }
}

// 10,000 songs: what a person with a big library meets. Each add is one save of
// the library's list (it must not grow quadratic), the list stays well under a
// record's limit, and opening and grouping it again are quick
#[test]
fn an_import_writes_the_device_state_every_so_often_not_after_each_song() {
    let (d, lib) = (tempfile::tempdir().unwrap(), Mem::default());
    let mut m = own(d.path(), 1);
    m.hold_saves();
    for i in 0..450u64 {
        m.add_file(&lib, &*opener(&bytes(64, i)), &read(&format!("S{i}"), "A", "B", None, None), Tags::default(), None, 100).unwrap();
    }
    m.release_saves().unwrap();
    // 450 changes at one write each were 450 writes; held, it is two in the run and one at its end
    assert!(m.state_writes() <= 450 / 200 + 1 + 1, "{}", m.state_writes());
    // and nothing is lost: another open of this device's state has every song
    assert_eq!(own(d.path(), 1).tracks().count(), 450);
}

#[test]
fn a_library_of_ten_thousand_songs_adds_opens_and_groups_within_bounds() {
    let (d, lib) = (tempfile::tempdir().unwrap(), Mem::default());
    let mut m = own(d.path(), 1);
    m.hold_saves();
    let t = std::time::Instant::now();
    for i in 0..10_000u64 {
        let audio = bytes(64, i);
        m.add_file(&lib, &*opener(&audio), &read(&format!("Song {i}"), &format!("Artist {}", i % 400), &format!("Album {}", i % 1000), None, None), Tags::default(), None, 100).unwrap();
    }
    m.release_saves().unwrap();
    let added = t.elapsed();
    assert_eq!(m.tracks().count(), 10_000);
    // the stored list per song: the account's one list is limited (16 MiB), so a song must stay small
    let listed: usize = lib.0.lock().unwrap().iter().filter(|(k, _)| !k.contains("/o/") && !k.contains("/s/")).map(|(_, v)| v.0.len()).sum();
    eprintln!("10,000 songs: added in {added:?}, {} bytes of records", listed);
    assert!(listed / 10_000 < 1_000, "a song's own record should be under 1 kB, was {}", listed / 10_000);
    let t = std::time::Instant::now();
    let m2 = own(d.path(), 1);
    let g = m2.grouped();
    assert!(g.albums.len() >= 1000 && t.elapsed().as_secs() < 5, "reopen and group took {:?}", t.elapsed());
}

// a box that is away: an add fails in words, leaves no half song behind, and the
// same add works when the box is back
#[test]
fn an_add_while_the_box_is_away_fails_cleanly_and_works_when_it_is_back() {
    let (d, mem) = (tempfile::tempdir().unwrap(), Mem::default());
    let lib = Seen { b: &mem, asked: Mutex::new(vec![]), off: AtomicBool::new(false) };
    let mut m = own(d.path(), 1);
    let audio = bytes(5000, 7);
    lib.off.store(true, Ordering::SeqCst);
    let r = m.add_file(&lib, &*opener(&audio), &read("Late", "A", "B", None, None), Tags::default(), None, 100);
    assert!(r.is_err(), "an add with the box away says so");
    assert_eq!(m.tracks().count(), 0, "no half song is listed");
    assert_eq!(own(d.path(), 1).tracks().count(), 0, "nor after a restart");
    lib.off.store(false, Ordering::SeqCst);
    m.add_file(&lib, &*opener(&audio), &read("Late", "A", "B", None, None), Tags::default(), None, 100).unwrap();
    assert_eq!(m.tracks().count(), 1);
}

// storage that this device has not synced with yet
struct Never(Mem);
impl Blobs for Never {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
    fn age(&self) -> Option<i64> { None }
}

#[test]
fn an_own_library_takes_songs_and_playlists_before_any_sync_but_purges_nothing() {
    let d = tempfile::tempdir().unwrap();
    let lib = Never(Mem::default());
    let mut m = own(d.path(), 1);
    add(&mut m, &lib, &bytes(5000, 1), None, "One");
    assert_eq!(lib.list("music/t/").unwrap().len(), 1);
    assert!(m.purge(&lib, &Mine(&Mem::default()), 100, &none).is_err());
}

#[test]
fn a_song_is_stored_with_no_library_held_and_shows_once_added() {
    let d = tempfile::tempdir().unwrap();
    let lib = Mem::default();
    let mut m = own(d.path(), 1);
    let audio = bytes(5000, 1);
    let adder = m.adder(&lib).unwrap();
    let stored = adder.store(&lib, &*opener(&audio), &read("One", "Someone", "An Album", None, None), Tags::default(), None, 100, &|_| None).unwrap();
    // the library answers meanwhile, without the song
    assert_eq!(m.tracks().count(), 0);
    let id = m.added(stored).unwrap();
    assert_eq!(m.tracks().count(), 1);
    assert_eq!(m.track_range(&lib, &id, Quality::Original, 0, 10).unwrap().0, audio[..10]);
}

// A read that this device's change overtook is taken in all the same: what another device added is there at
// once, and the change is kept (the Trash state of the one that changed it more stands)
#[test]
fn a_change_in_the_middle_of_a_refresh_keeps_both_the_change_and_the_other_devices_addition() {
    let (lib, mine) = (Mem::default(), Mem::default());
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (mut me, mut other) = (own(d1.path(), 1), own(d2.path(), 2));
    let had = add(&mut me, &lib, &bytes(3000, 1), None, "Had");
    me.refresh(&lib, &Mine(&mine), &none, 1_000).unwrap();
    // another device adds a song; this device reads storage; then this device trashes a song and adds one
    let theirs = add(&mut other, &lib, &bytes(3000, 2), None, "Theirs");
    let read = Music::fetch(me.snapshot(), &lib, &Mine(&mine)).unwrap();
    me.remove(&lib, &had, 2_000).unwrap();
    let mine_now = add(&mut me, &lib, &bytes(3000, 3), None, "Mine now");
    me.apply(read, &none, 3_000).unwrap();
    assert!(me.track(&theirs).is_some(), "the other device's addition is there now, not at the next refresh");
    assert!(me.track(&mine_now).is_some(), "the change is kept");
    assert!(me.tracks().all(|t| t.id != had) && me.trash().iter().any(|(t, _)| t.id == had), "the older read does not undo the Trash");
    // and the next full read agrees
    me.refresh(&lib, &Mine(&mine), &none, 4_000).unwrap();
    assert_eq!((me.tracks().count(), me.trash().len()), (2, 1));
}

// A read of storage that a change here overtook (#906) is taken in all the same: the folders another
// device made are there at once, and what was said here meanwhile stands
#[test]
fn folders_changed_in_the_middle_of_a_refresh_keep_both_devices_words() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let mine = Mine(&t.mine);
    let quiet = a.add_folder(&mine, "Quiet", 100).unwrap();
    t.look(&mut b, 150);
    b.add_folder(&mine, "Loud", 200).unwrap();
    let read = Music::fetch(a.snapshot(), &t.lib, &mine).unwrap();
    a.name_folder(&mine, &quiet, "Very quiet", false, 300).unwrap();
    a.apply(read, &none, 400).unwrap();
    let names = |m: &Music| { let mut n: Vec<_> = m.folders().active().map(|(_, f)| f.name.clone()).collect(); n.sort(); n };
    assert_eq!(names(&a), ["Loud", "Very quiet"]);
    t.look(&mut a, 500);
    t.look(&mut b, 500);
    assert_eq!((names(&a), a.folders()), (names(&b), b.folders()));
    assert_eq!(names(&a), ["Loud", "Very quiet"], "and the next read agrees");
}

// The same of records saved: one saved elsewhere shows, one taken away here meanwhile stays away
#[test]
fn records_changed_in_the_middle_of_a_refresh_keep_both_devices_words() {
    let t = Two::new();
    let (mut a, mut b) = (t.one(), t.two());
    let mine = Mine(&t.mine);
    a.save_record(&mine, record("r1", "Relay", 100, false)).unwrap();
    t.look(&mut b, 150);
    b.save_record(&mine, record("r2", "Fence Line", 200, false)).unwrap();
    let read = Music::fetch(a.snapshot(), &t.lib, &mine).unwrap();
    a.save_record(&mine, record("r1", "Relay", 300, true)).unwrap();
    a.apply(read, &none, 400).unwrap();
    let ids = |m: &Music| m.saved().active().iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&a), ["r2"]);
    t.look(&mut a, 500);
    t.look(&mut b, 500);
    assert_eq!((ids(&a), ids(&b)), (vec!["r2".to_string()], vec!["r2".to_string()]), "and the next read agrees");
}
