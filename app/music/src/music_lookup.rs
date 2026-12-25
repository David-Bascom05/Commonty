//! Music's look-ups in the app (docs/design/music.md, Metadata and lyrics):
//! lyrics from LRCLIB for songs with none, a front cover from the Cover Art
//! Archive (by the MusicBrainz release) for albums with none. Asked from this
//! device only, when the person's Settings, Music has look-ups on; each miss
//! remembered, so a service is not asked again for it. What a service is
//! sent is in `commonty_music_core::lookup`.
use commonty_music_core::lookup::{self, Pace};
use commonty_music_store::{Blobs, Music, StoredLyrics};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::RwLock;
use std::time::{Duration, Instant};

/// Most things one run asks about.
pub(crate) const MOST_PER_RUN: usize = 40;

/// The services, as the runner reaches them (the app's is HTTP; a test's is a table).
pub(crate) trait Fetch {
    fn json(&self, url: &str) -> Result<Value, String>;
    fn bytes(&self, url: &str) -> Result<Vec<u8>, String>;
}

pub(crate) struct Http;
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).user_agent(lookup::USER_AGENT).build().into()
}
impl Fetch for Http {
    fn json(&self, url: &str) -> Result<Value, String> {
        let b = agent().get(url).call().map_err(|e| e.to_string())?.body_mut().with_config().limit(lookup::MOST_ANSWER as u64).read_to_vec().map_err(|e| e.to_string())?;
        serde_json::from_slice(&b).map_err(|e| e.to_string())
    }
    fn bytes(&self, url: &str) -> Result<Vec<u8>, String> {
        agent().get(url).call().map_err(|e| e.to_string())?.body_mut().with_config().limit(8 << 20).read_to_vec().map_err(|e| e.to_string())
    }
}

/// What was asked and found, for the window.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Report {
    pub lyrics: usize,
    pub covers: usize,
    pub asked: usize,
}

/// One run: songs without lyrics, then albums without a cover. `tried` holds
/// what an earlier run found nothing for ("l:<song>", "a:<album>"); `sleep`
/// is how it waits for the pace, by the clock `now`. The library is locked
/// only to read what is wanted and to write what is found, never while a
/// service is asked or the pace waited for.
pub(crate) fn run(lib: &RwLock<Music>, b: &dyn Blobs, fetch: &dyn Fetch, tried: &mut BTreeSet<String>, now: &dyn Fn() -> Instant, sleep: &dyn Fn(Duration)) -> Report {
    let mut rep = Report::default();
    let read = || lib.read().unwrap_or_else(|e| e.into_inner());
    let write = || lib.write().unwrap_or_else(|e| e.into_inner());
    if !read().settings().looks_up() { return rep; }
    let mut pace = Pace::default();
    let mut ask = |rep: &mut Report| { sleep(pace.wait(now())); rep.asked += 1; };
    // lyrics
    let wanted: Vec<(String, String, String, String, Option<u64>)> = read().tracks().filter(|t| !t.lyrics).filter_map(|t| {
        let tags = t.tags();
        let (artist, title) = (tags.artists.first().cloned()?, tags.title.clone()?);
        (!tried.contains(&format!("l:{}", t.id))).then(|| (t.id.clone(), artist, title, tags.album.clone().unwrap_or_default(), t.length_ms))
    }).collect();
    for (id, artist, title, album, ms) in wanted {
        if rep.asked >= MOST_PER_RUN { return rep; }
        ask(&mut rep);
        let found = fetch.json(&lookup::lyrics_url(&artist, &title, &album, ms)).ok().and_then(|v| lookup::take_lyrics(&v));
        match found {
            Some(f) => {
                if write().set_lyrics(b, &id, StoredLyrics { plain: f.plain, synced: f.synced }).is_ok() { rep.lyrics += 1; }
            }
            None => { tried.insert(format!("l:{id}")); }
        }
    }
    // covers
    let albums: Vec<(String, String, String, usize, Vec<String>)> = read().grouped().albums.values()
        .filter(|a| a.art.is_none() && !tried.contains(&format!("a:{}", a.key.id())))
        .map(|a| (a.key.id(), a.artist.clone(), a.title.clone(), a.tracks.len(), a.tracks.clone())).collect();
    for (key, artist, title, count, tracks) in albums {
        if rep.asked >= MOST_PER_RUN { return rep; }
        ask(&mut rep);
        let release = fetch.json(&lookup::release_url(&artist, &title, u16::try_from(count).ok())).ok().and_then(|v| lookup::pick_release(&v, &artist, &title, u16::try_from(count).ok()));
        let cover = release.and_then(|r| lookup::cover_url(&r.mbid, false)).and_then(|u| { ask(&mut rep); fetch.bytes(&u).ok() }).filter(|p| lookup::is_picture(p));
        let Some(bytes) = cover else { tried.insert(format!("a:{key}")); continue };
        let mut m = write();
        let Ok(name) = m.put_art(b, &bytes) else { continue };
        let mut set = 0;
        for t in &tracks {
            if m.edit(b, t, |tr| tr.art = Some(name.clone())).is_ok() { set += 1; }
        }
        if set > 0 { rep.covers += 1; }
    }
    rep
}

// ---- what the window asks ---------------------------------------------

/// Where the last run stands, per device.
#[derive(Default, Clone, Copy)]
struct Looking { running: bool, lyrics: usize, covers: usize, asked: usize }
fn looking() -> &'static std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, Looking>> {
    static L: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, Looking>>> = std::sync::OnceLock::new();
    L.get_or_init(Default::default)
}

pub(crate) fn state(dir: &std::path::Path) -> Value {
    let l = looking().lock().unwrap_or_else(|e| e.into_inner()).get(dir).copied().unwrap_or_default();
    serde_json::json!({ "running": l.running, "lyrics": l.lyrics, "covers": l.covers, "asked": l.asked })
}

fn tried_path(dir: &std::path::Path) -> std::path::PathBuf { dir.join("music").join("lookups.json") }

/// Locked: what the last run found is let go (the run itself ends at its next step)
pub(crate) fn forget(dir: &std::path::Path) {
    looking().lock().unwrap_or_else(|e| e.into_inner()).remove(dir);
}

/// A run on a thread of its own: only when none is under way here.
pub(crate) fn start(on: &commonty_app_device::device::Device, lib: std::sync::Arc<RwLock<Music>>, retry: bool) -> Value {
    let dir = on.dir.clone();
    {
        let mut all = looking().lock().unwrap_or_else(|e| e.into_inner());
        let l = all.entry(dir.clone()).or_default();
        if l.running { return state(&dir); }
        *l = Looking { running: true, ..Default::default() };
    }
    let again = dir.clone();
    let began = on.behind("music", move |s| {
        let device = s.device();
        let store = crate::music::Store(device);
        // what was tried before: no file is nothing, one that cannot be read stops the run (and is not written over)
        let read = if retry { Ok(Some(BTreeSet::new())) } else {
            commonty_storage::kept::read(&tried_path(&dir)).map(|b| b.map(|b| serde_json::from_slice(&b).unwrap_or_default()))
        };
        let Ok(was) = read else {
            looking().lock().unwrap_or_else(|e| e.into_inner()).insert(dir, Looking { running: false, ..Default::default() });
            return;
        };
        let mut tried: BTreeSet<String> = was.unwrap_or_default();
        let rep = if device.unlocked_here().is_ok() {
            run(&lib, &store, &Http, &mut tried, &Instant::now, &std::thread::sleep)
        } else { Report::default() };
        // the same file, written the way a device keeps files (never half written)
        let _ = std::fs::create_dir_all(dir.join("music"));
        let _ = commonty_storage::kept::write(&tried_path(&dir), &serde_json::to_vec(&tried).unwrap_or_default());
        looking().lock().unwrap_or_else(|e| e.into_inner()).insert(dir, Looking { running: false, lyrics: rep.lyrics, covers: rep.covers, asked: rep.asked });
    });
    if !began {
        looking().lock().unwrap_or_else(|e| e.into_inner()).insert(again.clone(), Looking::default());
    }
    state(&again)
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

    // answers by what the URL starts with; every URL asked, in order
    struct Table { asked: RefCell<Vec<String>>, lyrics: bool, release: bool }
    impl Fetch for Table {
        fn json(&self, url: &str) -> Result<Value, String> {
            self.asked.borrow_mut().push(url.to_string());
            if url.starts_with("https://lrclib.net/") {
                return if self.lyrics { Ok(json!({ "plainLyrics": "la", "syncedLyrics": "[00:02.00]la" })) } else { Err("404".into()) };
            }
            if url.starts_with("https://musicbrainz.org/") && self.release {
                return Ok(json!({ "releases": [{ "id": "11111111-2222-3333-4444-555555555555", "score": 100, "title": "Night Ferry", "track-count": 1,
                    "artist-credit": [{ "name": "The Low Tide Choir" }] }] }));
            }
            Err("404".into())
        }
        fn bytes(&self, url: &str) -> Result<Vec<u8>, String> {
            self.asked.borrow_mut().push(url.to_string());
            if url.starts_with("https://coverartarchive.org/") { Ok(b"\xff\xd8\xff\xe0cover".to_vec()) } else { Err("404".into()) }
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
        RwLock::new(m)
    }

    #[test]
    fn a_song_with_no_lyrics_and_an_album_with_no_cover_are_looked_up_once_and_paced() {
        let mem = Mem::default();
        let lib = library(&mem);
        let fetch = Table { asked: RefCell::new(vec![]), lyrics: true, release: true };
        let waits = RefCell::new(Vec::new());
        let mut tried = BTreeSet::new();
        let t0 = Instant::now();
        let r = run(&lib, &mem, &fetch, &mut tried, &|| t0, &|d| waits.borrow_mut().push(d));
        assert_eq!(r, Report { lyrics: 1, covers: 1, asked: 3 });
        {
            let g = lib.read().unwrap();
            let id = g.tracks().next().unwrap().id.clone();
            assert_eq!(g.lyrics(&id).map(|l| l.synced.clone()), Some(vec![(2000, "la".to_string())]));
            assert!(g.track(&id).unwrap().art.is_some() && g.art_local(g.track(&id).unwrap().art.as_ref().unwrap()).is_some());
        }
        // what was asked: LRCLIB, MusicBrainz, the cover; each a second after the last
        let asked = fetch.asked.borrow();
        assert!(asked[0].starts_with("https://lrclib.net/") && asked[1].starts_with("https://musicbrainz.org/") && asked[2].starts_with("https://coverartarchive.org/"), "{asked:?}");
        assert_eq!(&waits.borrow()[..], &[Duration::ZERO, Duration::from_secs(1), Duration::from_secs(2)]);
        // a second run asks of nothing it has: song has lyrics, album has art
        let before = asked.len();
        drop(asked);
        let r = run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {});
        assert_eq!(r, Report::default());
        assert_eq!(fetch.asked.borrow().len(), before);
    }

    #[test]
    fn a_miss_is_remembered_and_look_ups_off_ask_nothing() {
        let mem = Mem::default();
        let lib = library(&mem);
        let fetch = Table { asked: RefCell::new(vec![]), lyrics: false, release: false };
        let mut tried = BTreeSet::new();
        let r = run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {});
        assert_eq!((r.lyrics, r.covers, r.asked), (0, 0, 2));
        assert_eq!(tried.len(), 2);
        // not asked again for what found nothing
        run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {});
        assert_eq!(fetch.asked.borrow().len(), 2);
        // look-ups off: no service is asked, whatever is missing
        let mine = commonty_music_store::Mine(&mem);
        let mut s = lib.read().unwrap().settings().clone();
        s.lookups = false;
        s.changed = 5;
        lib.write().unwrap().set_settings(&mine, s).unwrap();
        tried.clear();
        assert_eq!(run(&lib, &mem, &fetch, &mut tried, &Instant::now, &|_| {}), Report::default());
        assert_eq!(fetch.asked.borrow().len(), 2);
    }
}
