//! Music's look-ups in the app (docs/design/music.md, Metadata and lyrics):
//! lyrics from LRCLIB for songs with none, a front cover from the Cover Art
//! Archive (by the MusicBrainz release) for albums with none. Asked from this
//! device only, when the person's Music settings have look-ups on; each miss
//! remembered, so a service is not asked again for it. What a service is
//! sent is in `commonty_music_core::lookup`.
use commonty_music_core::lookup::{self, Pace};
use commonty_music_store::{Blobs, Music, StoredLyrics};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::RwLock;
use std::time::{Duration, Instant};

/// The most one run asks about: a library of some hundred albums has its covers in one visit.
const MOST_ALBUMS: usize = 150;
const MOST_SONGS: usize = 40;

/// The services, as the runner reaches them (the app's is HTTP; a test's is a table). None: it answered
/// that it has nothing; an error: it did not answer.
pub(crate) trait Fetch {
    fn json(&self, url: &str) -> Result<Option<Value>, String>;
    fn bytes(&self, url: &str) -> Result<Option<Vec<u8>>, String>;
}

pub(crate) struct Http;
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).user_agent(lookup::USER_AGENT).build().into()
}
fn get(url: &str, most: u64) -> Result<Option<Vec<u8>>, String> {
    match agent().get(url).call() {
        Ok(mut a) => a.body_mut().with_config().limit(most).read_to_vec().map(Some).map_err(|e| e.to_string()),
        Err(ureq::Error::StatusCode(400 | 404 | 410)) => Ok(None),
        Err(e) => Err(commonty_app_device::away::asking("the music service did not answer", &e)),
    }
}
impl Fetch for Http {
    fn json(&self, url: &str) -> Result<Option<Value>, String> {
        get(url, lookup::MOST_ANSWER as u64)?.map(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())).transpose()
    }
    fn bytes(&self, url: &str) -> Result<Option<Vec<u8>>, String> { get(url, 8 << 20) }
}

/// What was asked and found, for the window.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Report {
    pub lyrics: usize,
    pub covers: usize,
    pub asked: usize,
}

/// One run: albums without a cover, then songs without lyrics, each if the
/// person chose it. `tried` holds what a service said it has nothing for
/// ("l:<song>", "a:<album>"); one that did not answer is asked again at the
/// next run. `sleep` is how it waits for the pace, by the clock `now`;
/// `told` hears how far it is before each question and says whether to go on.
/// The library is locked only to read what is wanted and to write what is
/// found, never while a service is asked or the pace waited for.
pub(crate) fn run(lib: &RwLock<Music>, b: &dyn Blobs, fetch: &dyn Fetch, tried: &mut BTreeSet<String>, now: &dyn Fn() -> Instant, sleep: &dyn Fn(Duration), told: &dyn Fn(&Report) -> bool) -> Report {
    let mut rep = Report::default();
    let read = || lib.read().unwrap_or_else(|e| e.into_inner());
    let write = || lib.write().unwrap_or_else(|e| e.into_inner());
    let (for_covers, for_lyrics) = { let m = read(); (m.covers_chosen() == Some(true), m.settings().looks_up()) };
    let mut pace = Pace::default();
    let mut ask = |rep: &mut Report| { let wait = pace.wait(now()); sleep(wait); rep.asked += 1; told(rep) };
    // covers
    let albums: Vec<(String, String, String, usize, Vec<String>)> = if !for_covers { Vec::new() } else { read().grouped().albums.values()
        .filter(|a| a.art.is_none() && !tried.contains(&format!("a:{}", a.key.id())))
        .map(|a| (a.key.id(), a.artist.clone(), a.title.clone(), a.tracks.len(), a.tracks.clone())).take(MOST_ALBUMS).collect() };
    for (key, artist, title, count, tracks) in albums {
        if !ask(&mut rep) { return rep; }
        let count = u16::try_from(count).ok();
        // nobody answers: not this album's fault, nor the next one's to find out
        let Ok(found) = fetch.json(&lookup::release_url(&artist, &title, count)) else { break };
        let mut cover = None;
        if let Some(u) = found.and_then(|v| lookup::pick_release(&v, &artist, &title, count)).and_then(|r| lookup::cover_url(&r.mbid, false)) {
            if !ask(&mut rep) { return rep; }
            let Ok(picture) = fetch.bytes(&u) else { break };
            cover = picture.filter(|p| lookup::is_picture(p));
        }
        let Some(bytes) = cover else { tried.insert(format!("a:{key}")); continue };
        let mut m = write();
        let Ok(name) = m.put_art(b, &bytes) else { continue };
        let mut set = 0;
        for t in &tracks {
            if m.edit(b, t, |tr| tr.art = Some(name.clone())).is_ok() { set += 1; }
        }
        if set > 0 { rep.covers += 1; }
    }
    // lyrics
    let wanted: Vec<(String, String, String, String, Option<u64>)> = if !for_lyrics { Vec::new() } else { read().tracks().filter(|t| !t.lyrics).filter_map(|t| {
        let tags = t.tags();
        let (artist, title) = (tags.artists.first().cloned()?, tags.title.clone()?);
        (!tried.contains(&format!("l:{}", t.id))).then(|| (t.id.clone(), artist, title, tags.album.clone().unwrap_or_default(), t.length_ms))
    }).take(MOST_SONGS).collect() };
    for (id, artist, title, album, ms) in wanted {
        if !ask(&mut rep) { return rep; }
        let Ok(found) = fetch.json(&lookup::lyrics_url(&artist, &title, &album, ms)) else { break };
        match found.and_then(|v| lookup::take_lyrics(&v)) {
            Some(f) => {
                if write().set_lyrics(b, &id, StoredLyrics { plain: f.plain, synced: f.synced }).is_ok() { rep.lyrics += 1; }
            }
            None => { tried.insert(format!("l:{id}")); }
        }
    }
    rep
}

// ---- what the window asks ---------------------------------------------

/// Where the last run stands, in the sitting's memory: a lock lets it go
#[derive(Default, Clone, Copy)]
struct Looking { running: bool, lyrics: usize, covers: usize, asked: usize }
impl commonty_app_device::sitting::OfSitting for Looking {
    const APP: &'static str = "music";
}

pub(crate) fn state(on: &commonty_app_device::device::Device) -> Value {
    let l = on.this_sitting().and_then(|s| s.memory(|l: &mut Looking| *l)).unwrap_or_default();
    serde_json::json!({ "running": l.running, "lyrics": l.lyrics, "covers": l.covers, "asked": l.asked })
}

fn tried_path(dir: &std::path::Path) -> std::path::PathBuf { dir.join("music").join("lookups.json") }

/// A run on a thread of its own: only when none is under way here.
pub(crate) fn start(on: &commonty_app_device::device::Device, lib: std::sync::Arc<RwLock<Music>>, retry: bool) -> Value {
    let dir = on.dir.clone();
    let Some(sitting) = on.this_sitting() else { return state(on) };
    let running = sitting.memory(|l: &mut Looking| {
        let was = l.running;
        if !was { *l = Looking { running: true, ..Default::default() }; }
        was
    });
    if running != Some(false) { return state(on); }
    let began = on.behind("music", move |s| {
        let device = s.device();
        let store = crate::music::Store(device);
        // what was tried before: no file is nothing, one that cannot be read stops the run (and is not written over)
        let read = if retry { Ok(Some(BTreeSet::new())) } else {
            commonty_storage::kept::read(&tried_path(&dir)).map(|b| b.map(|b| serde_json::from_slice(&b).unwrap_or_default()))
        };
        let Ok(was) = read else {
            s.memory(|l: &mut Looking| *l = Looking::default());
            return;
        };
        let mut tried: BTreeSet<String> = was.unwrap_or_default();
        let rep = if device.unlocked_here().is_ok() {
            run(&lib, &store, &Http, &mut tried, &Instant::now, &std::thread::sleep, &|r| {
                s.memory(|l: &mut Looking| *l = Looking { running: true, lyrics: r.lyrics, covers: r.covers, asked: r.asked });
                s.now()
            })
        } else { Report::default() };
        // the same file, written the way a device keeps files (never half written)
        let _ = std::fs::create_dir_all(dir.join("music"));
        let _ = commonty_storage::kept::write(&tried_path(&dir), &serde_json::to_vec(&tried).unwrap_or_default());
        s.memory(|l: &mut Looking| *l = Looking { running: false, lyrics: rep.lyrics, covers: rep.covers, asked: rep.asked });
    });
    if !began {
        sitting.memory(|l: &mut Looking| *l = Looking::default());
    }
    state(on)
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_music_core::access::Library as Whose;
    use commonty_music_core::tags::Tags;
    use serde_json::json;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
    impl Blobs for Mem {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).cloned().ok_or_else(|| format!("no {n}")) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(n.into(), b.to_vec()); Ok(()) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().remove(n); Ok(()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
            Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(p)).map(|(k, v)| (k.clone(), v.len().to_string())).collect())
        }
        fn age(&self) -> Option<i64> { Some(0) }
    }

    // answers by what the URL starts with; every URL asked, in order; `away`: nobody answers
    #[derive(Default)]
    struct Table { asked: RefCell<Vec<String>>, lyrics: bool, release: bool, away: std::cell::Cell<bool> }
    impl Fetch for Table {
        fn json(&self, url: &str) -> Result<Option<Value>, String> {
            self.asked.borrow_mut().push(url.to_string());
            if self.away.get() { return Err("nobody answers".into()); }
            if url.starts_with("https://lrclib.net/") {
                return Ok(self.lyrics.then(|| json!({ "plainLyrics": "la", "syncedLyrics": "[00:02.00]la" })));
            }
            Ok((url.starts_with("https://musicbrainz.org/") && self.release).then(|| json!({ "releases": [{ "id": "11111111-2222-3333-4444-555555555555", "score": 100, "title": "Night Ferry", "track-count": 1,
                "artist-credit": [{ "name": "The Low Tide Choir" }] }] })))
        }
        fn bytes(&self, url: &str) -> Result<Option<Vec<u8>>, String> {
            self.asked.borrow_mut().push(url.to_string());
            Ok(url.starts_with("https://coverartarchive.org/").then(|| b"\xff\xd8\xff\xe0cover".to_vec()))
        }
    }

    fn library(mem: &Mem) -> RwLock<Music> {
        let d = tempfile::tempdir().unwrap();
        let mut m = Music::open(d.keep().as_path(), [1; 32], [2; 32], [3; 32], "me", Whose::Personal("me".into()), "me").unwrap();
        let read = commonty_music_core::tags::Read {
            container: commonty_music_core::tags::Container::Flac, codec: commonty_music_core::tags::Codec::Flac, rate: 44100, channels: 2, depth: Some(16),
            length_ms: Some(180_000), bitrate: None, delay: 0, padding: 0,
            tags: Tags { title: Some("Harbour Lights".into()), artists: vec!["The Low Tide Choir".into()], album: Some("Night Ferry".into()), track: Some(1), ..Default::default() },
            pictures: vec![], lyrics: Default::default(),
        };
        let audio = vec![7u8; 5000];
        let open = || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(audio.clone()))) };
        m.add_file(mem, &open, &read, Tags::default(), None, 100).unwrap();
        assert!(!m.settings().lookups, "off until the person turns them on");
        let s = commonty_music_store::mine::Settings { lookups: true, changed: 1, ..m.settings().clone() };
        m.set_settings(&commonty_music_store::Mine(mem), s).unwrap();
        m.choose_covers(&commonty_music_store::Mine(mem), true, 1).unwrap();
        RwLock::new(m)
    }

    #[test]
    fn a_song_with_no_lyrics_and_an_album_with_no_cover_are_looked_up_once_and_paced() {
        let mem = Mem::default();
        let lib = library(&mem);
        let fetch = Table { lyrics: true, release: true, ..Default::default() };
        let waits = RefCell::new(Vec::new());
        let mut tried = BTreeSet::new();
        let t0 = Instant::now();
        let r = run(&lib, &mem, &fetch, &mut tried, &|| t0, &|d| waits.borrow_mut().push(d), &|_| true);
        assert_eq!(r, Report { lyrics: 1, covers: 1, asked: 3 });
        {
            let g = lib.read().unwrap();
            let id = g.tracks().next().unwrap().id.clone();
            assert_eq!(g.lyrics(&id).map(|l| l.synced.clone()), Some(vec![(2000, "la".to_string())]));
            assert!(g.track(&id).unwrap().art.is_some() && g.art_local(g.track(&id).unwrap().art.as_ref().unwrap()).is_some());
        }
        // what was asked: MusicBrainz, the cover, LRCLIB; each a second after the last
        let asked = fetch.asked.borrow();
        assert!(asked[0].starts_with("https://musicbrainz.org/") && asked[1].starts_with("https://coverartarchive.org/") && asked[2].starts_with("https://lrclib.net/"), "{asked:?}");
        assert_eq!(&waits.borrow()[..], &[Duration::ZERO, Duration::from_secs(1), Duration::from_secs(2)]);
        // a second run asks of nothing it has: song has lyrics, album has art
        let before = asked.len();
        drop(asked);
        let r = run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {}, &|_| true);
        assert_eq!(r, Report::default());
        assert_eq!(fetch.asked.borrow().len(), before);
    }

    #[test]
    fn a_miss_is_remembered_and_look_ups_off_ask_nothing() {
        let mem = Mem::default();
        let lib = library(&mem);
        let fetch = Table::default();
        let mut tried = BTreeSet::new();
        let r = run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {}, &|_| true);
        assert_eq!((r.lyrics, r.covers, r.asked), (0, 0, 2));
        assert_eq!(tried.len(), 2);
        // not asked again for what found nothing
        run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {}, &|_| true);
        assert_eq!(fetch.asked.borrow().len(), 2);
        // look-ups off: no service is asked, whatever is missing
        let mine = commonty_music_store::Mine(&mem);
        let mut s = lib.read().unwrap().settings().clone();
        s.lookups = false;
        s.changed = 5;
        lib.write().unwrap().set_settings(&mine, s).unwrap();
        lib.write().unwrap().choose_covers(&mine, false, 5).unwrap();
        tried.clear();
        assert_eq!(run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {}, &|_| true), Report::default());
        assert_eq!(fetch.asked.borrow().len(), 2);
    }

    // the question on Home is about covers alone: no song's name goes to the lyrics' service for a Yes there
    #[test]
    fn covers_alone_ask_for_no_lyrics_and_lyrics_alone_for_no_cover() {
        for (covers, asked_of) in [(true, ["https://musicbrainz.org/", "https://coverartarchive.org/"].as_slice()), (false, &["https://lrclib.net/"])] {
            let mem = Mem::default();
            let lib = library(&mem);
            let s = commonty_music_store::mine::Settings { lookups: !covers, changed: 9, ..lib.read().unwrap().settings().clone() };
            lib.write().unwrap().set_settings(&commonty_music_store::Mine(&mem), s).unwrap();
            lib.write().unwrap().choose_covers(&commonty_music_store::Mine(&mem), covers, 9).unwrap();
            let fetch = Table { lyrics: true, release: true, ..Default::default() };
            run(&lib, &mem, &fetch, &mut BTreeSet::new(), &Instant::now, &|_| {}, &|_| true);
            let asked = fetch.asked.borrow();
            assert!(asked.len() == asked_of.len() && asked.iter().zip(asked_of).all(|(a, of)| a.starts_with(of)), "{asked:?}");
        }
    }

    // the network away, or Commonty locked meanwhile: nothing is remembered as not there, so the next run finds it
    #[test]
    fn a_service_that_does_not_answer_is_asked_again_and_a_lock_ends_the_run() {
        let mem = Mem::default();
        let lib = library(&mem);
        let fetch = Table { lyrics: true, release: true, ..Default::default() };
        fetch.away.set(true);
        let mut tried = BTreeSet::new();
        assert_eq!(run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {}, &|_| true), Report { asked: 2, ..Default::default() });
        assert!(tried.is_empty(), "{tried:?}");
        fetch.away.set(false);
        fetch.asked.borrow_mut().clear();
        run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {}, &|_| false);
        assert!(fetch.asked.borrow().is_empty(), "locked: nobody is asked");
        let heard = RefCell::new(Vec::new());
        assert_eq!(run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {}, &|r| { heard.borrow_mut().push(r.covers); true }), Report { lyrics: 1, covers: 1, asked: 3 });
        assert_eq!(*heard.borrow(), [0, 0, 1], "a cover is told of while the run goes on");
    }
}
