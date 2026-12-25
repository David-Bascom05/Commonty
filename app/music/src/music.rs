//! Music in the app (docs/design/music.md): the person's own library over
//! their storage (commonty-music-store), the `music` command for the
//! window, Import from the system's file dialog, the player on the
//! system's output (commonty-music-play) and the `photo:` scheme's
//! "/<token>/mu/<picture>" for covers, served from this device's sealed
//! copy. The page never holds a key or a path; it names tracks by their
//! random ids.
//!
//! Built here: the person's own library ("me"), importing files and
//! folders (tags, covers, lyrics, the small Opus copy), playing it. Not yet
//! (docs/design/music.md, Built and not yet): a family library, playing
//! while locked (the player is stopped and its queue dropped at a lock),
//! metered detection, downloads and the smart cache from the window, history.
use commonty_app_core::apps::own_file;
use commonty_app_device::device::{now, Device};
use commonty_music_core::access::Library as Whose;
use commonty_music_core::entry::{Track, TrackRef};
use commonty_music_core::rights::Standing;
use commonty_music_core::tags::{self, Tags};
use crate::music_servers::Ask as _;
use commonty_music_play::{Error as PlayError, FileHandle, Item, Library as Items, LockedQueue, Player, RangeSource, Refused, Repeat};
use commonty_music_store::mine::{Item as Starred, Playlist};
use commonty_music_store::{Blobs, CacheAsk, Mine, Music, OfflineFile, Quality};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// The person's own library's space.
const ME: &str = "me";
/// Most files one Import takes, and how deep a folder is walked.
#[cfg_attr(target_os = "android", allow(dead_code))] // the file dialog (Import) is not on Android
const MOST_FILES: usize = 20_000;
#[cfg_attr(target_os = "android", allow(dead_code))] // the file dialog (Import) is not on Android
const MOST_DEPTH: usize = 8;
#[cfg_attr(target_os = "android", allow(dead_code))] // the file dialog (Import) is not on Android
const AUDIO: [&str; 10] = ["mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "wav", "aif", "aiff"];

#[derive(Clone)]
pub(crate) struct Opened {
    pub(crate) lib: Arc<RwLock<Music>>,
    token: String,
    // the group being downloaded (name, songs done, songs in all), when one is
    downloading: Arc<Mutex<Option<(String, usize, usize)>>>,
    // what is being listened to, for the history
    heard: Arc<Mutex<crate::music_heard::Heard>>,
}
fn open() -> &'static Mutex<HashMap<PathBuf, Opened>> {
    static OPEN: OnceLock<Mutex<HashMap<PathBuf, Opened>>> = OnceLock::new();
    OPEN.get_or_init(Default::default)
}
// one library opened at a time
static OPENING: Mutex<()> = Mutex::new(());

// ---- what the player reads through -------------------------------------

/// Part of a track's audio and its whole length (the store's `track_range`,
/// with the device's storage behind it).
pub(crate) trait Backend: Send + Sync {
    fn range(&self, track: &str, q: Quality, start: u64, len: u64) -> Result<(Vec<u8>, u64), String>;
}

struct Bytes {
    backend: Arc<dyn Backend>,
    track: String,
    q: Quality,
    size: u64,
}
impl RangeSource for Bytes {
    fn size(&self) -> u64 { self.size }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut done = 0;
        while done < buf.len() && at + (done as u64) < self.size {
            let (got, _) = self.backend.range(&self.track, self.q, at + done as u64, (buf.len() - done) as u64).map_err(std::io::Error::other)?;
            if got.is_empty() { break; }
            buf[done..done + got.len()].copy_from_slice(&got);
            done += got.len();
        }
        Ok(done)
    }
}

struct Handle {
    backend: Arc<dyn Backend>,
    track: String,
    q: Quality,
}
impl FileHandle for Handle {
    fn open(&self) -> std::io::Result<Arc<dyn RangeSource>> {
        let (_, size) = self.backend.range(&self.track, self.q, 0, 1).map_err(std::io::Error::other)?;
        Ok(Arc::new(Bytes { backend: self.backend.clone(), track: self.track.clone(), q: self.q, size }))
    }
}

/// A file kept whole on this device, read with its own key alone: it plays
/// with storage out of reach and with Commonty locked (T19).
struct Kept(Arc<OfflineFile>);
impl FileHandle for Kept {
    fn open(&self) -> std::io::Result<Arc<dyn RangeSource>> { Ok(self.0.clone()) }
}

/// What a locked device has in place of storage: nothing.
struct NoStorage;
impl Backend for NoStorage {
    fn range(&self, _: &str, _: Quality, _: u64, _: u64) -> Result<(Vec<u8>, u64), String> { Err("Commonty is locked".into()) }
}

/// The open library as the player's maker of queue items. A track kept
/// whole here plays from its kept parts; `offline_only` makes no item of
/// any other (what a lock leaves the player).
pub(crate) struct Maker {
    pub(crate) lib: Arc<RwLock<Music>>,
    pub(crate) backend: Arc<dyn Backend>,
    pub(crate) offline_only: bool,
}
impl Items for Maker {
    fn item(&self, r: &TrackRef) -> Result<Item, PlayError> {
        // a podcast episode: from the web by ranges, nothing of the library in it
        if r.space == crate::music_podcast::SPACE { return crate::music_podcast::item(r).ok_or_else(|| PlayError::Broken("that episode is not ready".into())); }
        let lib = self.lib.read().unwrap_or_else(|e| e.into_inner());
        if r.space != lib.space() { return Err(PlayError::Unsupported("a track of another library".into())); }
        let track: Track = lib.track(&r.id).cloned().ok_or_else(|| PlayError::Broken("no such track".into()))?;
        let handle = |q| -> Option<Arc<dyn FileHandle>> {
            match lib.offline_file(&r.id, q) {
                Some(f) => Some(Arc::new(Kept(Arc::new(f)))),
                None if self.offline_only => None,
                None => Some(Arc::new(Handle { backend: self.backend.clone(), track: r.id.clone(), q })),
            }
        };
        let original = handle(Quality::Original).ok_or_else(|| PlayError::Unsupported("not kept on this device".into()))?;
        let small = if track.small.is_some() { handle(Quality::Small) } else { None };
        Ok(Item { track_ref: r.clone(), original, small, track })
    }
}

struct DeviceBackend {
    app: tauri::AppHandle,
    lib: Arc<RwLock<Music>>,
}
impl Backend for DeviceBackend {
    fn range(&self, track: &str, q: Quality, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
        use tauri::Manager;
        let device = self.app.state::<Device>();
        device.unlocked_here()?;
        let got = self.lib.read().unwrap_or_else(|e| e.into_inner()).track_range(&Store(&device), track, q, start, len);
        got
    }
}

// ---- the player ---------------------------------------------------------

/// What is cast now and the speakers last found (by id).
struct Casting { cast: Option<crate::music_cast::Cast>, found: Vec<commonty_music_cast::found::Renderer> }
fn casting() -> &'static Mutex<Casting> {
    static C: OnceLock<Mutex<Casting>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Casting { cast: None, found: Vec::new() }))
}

fn cast_json(c: &Casting) -> Value {
    json!({ "found": c.found.iter().map(|r| json!({ "id": r.id, "name": r.name, "model": r.model, "sonos": r.sonos })).collect::<Vec<_>>(),
        "to": c.cast.as_ref().map(|k| k.renderer.id.clone()) })
}

fn hex_id() -> Result<String, String> { Ok(hex::encode(commonty_storage::crypto::random_bytes::<8>().map_err(|e| e.to_string())?)) }

fn player_slot() -> &'static Mutex<Option<Arc<Player>>> {
    static P: OnceLock<Mutex<Option<Arc<Player>>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// Why nothing plays, in the words the player shows when no sound output opened.
fn no_output(detail: &str) -> String {
    let how = if cfg!(target_os = "linux") { " Music plays through ALSA: with PipeWire or PulseAudio the ALSA plug-in has to be installed (pipewire-alsa, or pulseaudio's ALSA plug-in) and a sound device present." } else { "" };
    format!("Music could not open a sound output on this computer, so nothing can play.{how} ({detail})")
}

/// How loud this device plays (0 to 100): what the window last said, kept for
/// a player that is opened later
static VOLUME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(100);

fn set_volume(percent: u64) {
    let v = percent.min(100) as u8;
    VOLUME.store(v, std::sync::atomic::Ordering::Relaxed);
    if let Some(p) = player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref() { p.set_volume(v); }
}

fn player() -> Result<Arc<Player>, String> {
    let mut slot = player_slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = slot.as_ref() { return Ok(p.clone()); }
    let out = commonty_music_play::CpalOutput::open_default().map_err(|e| no_output(&e.to_string()))?;
    let p = Arc::new(Player::new(Box::new(out), now()).map_err(|e| no_output(&e.to_string()))?);
    p.set_volume(VOLUME.load(std::sync::atomic::Ordering::Relaxed));
    *slot = Some(p.clone());
    Ok(p)
}

fn refused(r: Refused) -> String {
    match r {
        Refused::Locked => "Commonty is locked".into(),
        Refused::NotInQueue => "that track is not in the queue".into(),
        Refused::Empty => "nothing is queued".into(),
        Refused::Mismatch => "that queue does not fit".into(),
    }
}

/// The device locked: nothing plays and no key stays in the player. (Playing
/// on while locked, within the queue, is not wired in the app yet.)
pub fn forget(device: &Device) {
    let lib = open().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir).map(|o| o.lib);
    // the Subsonic server keeps the queue's tracks kept whole, and lets the library go
    let queued: Vec<String> = player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| p.snapshot().queue.into_iter().map(|t| t.id).collect()).unwrap_or_default();
    crate::music_server::locked(device, &queued);
    // what is cast stops with its address, and what a lock must not keep is let go
    crate::music_cast::Cast::lock(&mut casting().lock().unwrap_or_else(|e| e.into_inner()).cast);
    importing().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
    crate::music_lookup::forget(&device.dir);
    crate::music_podcast::forget();
    crate::music_radio::forget();
    if let Some(p) = player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref() { lock_player(p, lib); }
}

/// Commonty locked. A queue whose every track is kept whole on this device
/// is given offline handles (each holds one file's key) and plays on, within
/// the queue; any other queue is dropped with its keys and the player stops.
pub(crate) fn lock_player(p: &Player, lib: Option<Arc<RwLock<Music>>>) {
    if p.status().locked { return; }
    let snap = p.snapshot();
    let kept = lib.filter(|_| !snap.queue.is_empty()).and_then(|lib| {
        let q = LockedQueue::build(&Maker { lib, backend: Arc::new(NoStorage), offline_only: true }, &snap.queue).ok()?;
        p.restore(q, &snap).ok()
    });
    if kept.is_some() { p.lock(); } else { p.lock_out(); }
}

/// The smart cache keeps what is queued (the playing track first), behind
/// the window: each in turn, within the cap, so a lock finds it whole.
fn keep_queue(on: &Device, lib: Arc<RwLock<Music>>, ids: Vec<String>) {
    on.behind("music", move |s| {
        let device = s.device();
        let store = Store(device);
        let refs: Vec<TrackRef> = ids.iter().map(|id| TrackRef::new(ME, id)).collect();
        let _ = lib.write().unwrap_or_else(|e| e.into_inner()).cache_queue(&refs);
        for id in &ids {
            if device.unlocked_here().is_err() { return; }
            let now = now() as i64;
            let object = lib.write().unwrap_or_else(|e| e.into_inner())
                .cache_start(&store, id, Quality::Original, now, commonty_music_store::CACHE_PHONE, CacheAsk { jamendo: false, in_queue: true });
            let Ok(Some(object)) = object else { continue };
            let mut i = 0;
            loop {
                if device.unlocked_here().is_err() { return; }
                match lib.read().unwrap_or_else(|e| e.into_inner()).download_part(&store, &object, i) {
                    Ok(false) => i += 1,
                    _ => break,
                }
            }
        }
    });
}

// ---- what the window sees ----------------------------------------------

fn text_of(t: &Tags) -> (String, String, String) {
    (t.title.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "Untitled".into()), t.artists.join(", "), t.album.clone().unwrap_or_default())
}

fn song(t: &Track) -> Value {
    let (title, artist, album) = text_of(&t.tags());
    json!({ "id": t.id, "title": title, "artist": artist, "album": album, "ms": t.length_ms, "art": t.art, "lyrics": t.lyrics, "added": t.added })
}

fn status_json(p: &Player) -> Value {
    let s = p.status();
    let snap = p.snapshot();
    // a podcast episode playing: what the bar shows of it
    let podcast = s.track.as_ref().filter(|t| t.space == crate::music_podcast::SPACE).and_then(|t| crate::music_podcast::who(&t.id))
        .map(|w| json!({ "title": w.title, "show": w.show, "feed": w.feed, "episode": w.episode }));
    json!({
        "podcast": podcast,
        "track": s.track.map(|t| t.id), "at": s.at, "ms": s.position_ms, "length": s.length_ms, "playing": s.playing,
        "locked": s.locked, "shuffle": snap.shuffle, "repeat": format!("{:?}", snap.repeat).to_lowercase(),
        "queue": snap.queue.iter().map(|t| &t.id).collect::<Vec<_>>(), "order": snap.order,
        "error": s.last_error.map(|(_, e)| e), "volume": s.volume,
    })
}

/// A playlist from pasted or picked text: each line matched to a song of
/// this library, with how it was matched and how sure, for the person to
/// look over before anything is saved.
pub(crate) fn read_playlist(m: &Music, text: &str) -> Result<Value, String> {
    let got = commonty_music_core::import::read(text)?;
    let matcher = commonty_music_core::matching::Matcher::new(m.tracks().map(|t| (TrackRef::new(ME, &t.id), t)));
    let lines: Vec<Value> = got.lines.iter().map(|w| {
        let hit = matcher.find(w);
        let (title, by, _) = hit.as_ref().and_then(|h| m.track(&h.track.id)).map_or_else(Default::default, |t| text_of(&t.tags()));
        json!({
            "title": w.title, "artist": w.artist,
            "match": hit.as_ref().map(|h| json!({ "id": h.track.id, "how": format!("{:?}", h.how).to_lowercase(), "sure": h.sure, "title": title, "by": by })),
        })
    }).collect();
    Ok(json!({ "name": got.name, "lines": lines }))
}

/// The songs the person kept (those this library has, in the order given),
/// saved as a playlist of their own.
pub(crate) fn save_playlist(m: &mut Music, mine: &Mine, name: &str, ids: &[&str], now: i64) -> Result<Value, String> {
    if name.trim().is_empty() { return Err("name the playlist".into()); }
    let mut p = Music::new_playlist(name.trim(), now)?;
    p.tracks = ids.iter().filter(|id| m.track(id).is_some()).map(|id| TrackRef::new(ME, id)).collect();
    let (id, kept) = (p.id.clone(), p.tracks.len());
    m.save_playlist(mine, p)?;
    Ok(json!({ "id": id, "songs": kept }))
}

/// The library as the window draws it: every song, the albums and artists
/// they group into, the person's playlists.
pub(crate) fn library_json(lib: &Music, token: &str) -> Value {
    let g = lib.grouped();
    let mut songs: Vec<Value> = lib.tracks().map(song).collect();
    songs.sort_by_key(|s| s["title"].as_str().unwrap_or_default().to_lowercase());
    let albums: Vec<Value> = g.albums.values().map(|a| json!({
        "id": a.key.id(), "title": a.title, "artist": a.artist, "year": a.year, "art": a.art, "ms": a.length_ms,
        "tracks": a.tracks, "added": a.added,
    })).collect();
    let artists: Vec<Value> = g.artists.values().map(|a| json!({ "id": a.key, "name": a.name, "albums": a.albums.len(), "tracks": a.tracks })).collect();
    let playlists: Vec<Value> = lib.playlists().map(|p| json!({
        "id": p.id, "name": p.name, "tracks": p.tracks.iter().filter(|t| t.space == lib.space()).map(|t| &t.id).collect::<Vec<_>>(),
    })).collect();
    // what the person starred: "t:<song>", "al:<album>", "ar:<artist>"
    let stars: Vec<&String> = lib.marks(lib.space()).map(|m| m.items.iter().filter(|(_, m)| m.star).map(|(k, _)| k).collect()).unwrap_or_default();
    json!({ "token": token, "songs": songs, "albums": albums, "artists": artists, "playlists": playlists, "stars": stars, "loose": g.loose, "trash": lib.trash().len() })
}

/// A playlist made, renamed, given songs in an order, or deleted, as the
/// window asks: `tracks` is the whole list wanted (songs this library has,
/// repeats allowed), `deleted` kept as such. No `id` makes a new one; an id
/// the library does not know (a deleted one the person took back) is made
/// again under that id. Saved with a time after any earlier save of it, so
/// two changes in one second both stand.
pub(crate) fn edit_playlist(m: &mut Music, mine: &Mine, id: Option<&str>, name: Option<&str>, tracks: Option<&[&str]>, deleted: bool, now: i64) -> Result<Value, String> {
    let mut p = match id {
        Some(id) => m.playlist_entry(id).cloned().unwrap_or(Playlist { id: id.into(), name: String::new(), picture: None, tracks: Vec::new(), changed: 0, deleted: false }),
        None => Music::new_playlist("", now)?,
    };
    if let Some(n) = name {
        let n = n.trim();
        if n.is_empty() || n.chars().count() > 100 { return Err("a playlist's name is 1 to 100 letters".into()); }
        p.name = n.into();
    }
    if p.name.is_empty() { return Err("name the playlist".into()); }
    if let Some(ids) = tracks { p.tracks = ids.iter().filter(|t| m.track(t).is_some()).map(|t| TrackRef::new(ME, t)).collect(); }
    p.deleted = deleted;
    p.changed = now.max(p.changed.saturating_add(1));
    let (id, kept) = (p.id.clone(), p.tracks.len());
    m.save_playlist(mine, p)?;
    Ok(json!({ "id": id, "songs": kept }))
}

/// A star put on or taken off a song, an album or an artist, with a time
/// after the one before it, so two taps in one second both stand.
pub(crate) fn set_star(m: &mut Music, mine: &Mine, kind: &str, id: &str, on: bool, now: i64) -> Result<Value, String> {
    let item = match kind { "track" => Starred::Track(id.into()), "album" => Starred::Album(id.into()), "artist" => Starred::Artist(id.into()), _ => return Err("not something to star".into()) };
    let before = m.marks(m.space()).and_then(|k| k.items.get(&item.key())).map_or(0, |k| k.at);
    m.mark(mine, &item, on, None, now.max(before.saturating_add(1)))?;
    Ok(json!({ "ok": true }))
}

// ---- Import --------------------------------------------------------------

#[cfg_attr(target_os = "android", allow(dead_code))] // the file dialog (Import) is not on Android
struct FileSource(Mutex<std::fs::File>, u64);
#[cfg_attr(target_os = "android", allow(dead_code))] // the file dialog (Import) is not on Android
impl FileSource {
    fn new(p: &Path) -> std::io::Result<FileSource> {
        let f = std::fs::File::open(p)?;
        let n = f.metadata()?.len();
        Ok(FileSource(Mutex::new(f), n))
    }
    fn at(&self, at: u64, len: usize) -> std::io::Result<Vec<u8>> {
        use std::io::{Seek, SeekFrom};
        let mut f = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f.seek(SeekFrom::Start(at))?;
        let mut out = Vec::with_capacity(len.min(1 << 20));
        std::io::Read::take(&mut *f, len as u64).read_to_end(&mut out)?;
        Ok(out)
    }
}
impl tags::Source for FileSource {
    fn size(&self) -> u64 { self.1 }
    fn read(&self, at: u64, len: usize) -> Option<Vec<u8>> { self.at(at, len).ok() }
}
impl RangeSource for FileSource {
    fn size(&self) -> u64 { self.1 }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let got = self.at(at, buf.len())?;
        buf[..got.len()].copy_from_slice(&got);
        Ok(got.len())
    }
}

#[cfg_attr(target_os = "android", allow(dead_code))] // the file dialog (Import) is not on Android
fn is_audio(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO.contains(&e.to_ascii_lowercase().as_str()))
}

/// The audio files under what the person picked (folders walked, at most
/// `MOST_DEPTH` deep and `MOST_FILES` found, links not followed).
#[cfg_attr(target_os = "android", allow(dead_code))] // the file dialog (Import) is not on Android
pub(crate) fn audio_files(picked: &[PathBuf]) -> Vec<PathBuf> { walk_audio(picked).0 }

/// The same, and what could not be read on the way (a folder, an entry of one,
/// a file's kind), each with why: Import says it, never skips it unsaid.
#[cfg_attr(target_os = "android", allow(dead_code))] // the file dialog (Import) is not on Android
pub(crate) fn walk_audio(picked: &[PathBuf]) -> (Vec<PathBuf>, Vec<(String, String)>) {
    fn walk(p: &Path, depth: usize, out: &mut Vec<PathBuf>, unread: &mut Vec<(String, String)>) {
        if out.len() >= MOST_FILES { return; }
        let meta = match std::fs::symlink_metadata(p) {
            Ok(m) => m,
            Err(e) => { unread.push((p.display().to_string(), e.to_string())); return; }
        };
        if meta.is_dir() && depth < MOST_DEPTH {
            let rd = match std::fs::read_dir(p) {
                Ok(rd) => rd,
                Err(e) => { unread.push((p.display().to_string(), e.to_string())); return; }
            };
            let mut kids: Vec<PathBuf> = Vec::new();
            for e in rd {
                match e {
                    Ok(e) => kids.push(e.path()),
                    Err(e) => unread.push((p.display().to_string(), e.to_string())),
                }
            }
            kids.sort();
            for k in kids { walk(&k, depth + 1, out, unread); }
        } else if meta.is_file() && is_audio(p) {
            out.push(p.to_path_buf());
        }
    }
    let (mut out, mut unread) = (Vec::new(), Vec::new());
    for p in picked { walk(p, 0, &mut out, &mut unread); }
    (out, unread)
}

/// What Import did: the tracks added and each file it could not take, with why.
#[cfg_attr(target_os = "android", allow(dead_code))] // the file dialog (Import) is not on Android
#[derive(Default, Debug)]
pub(crate) struct Imported {
    pub added: Vec<String>,
    pub failed: Vec<(String, String)>,
}

/// Add each file to `lib`: tags and cover read, the original streamed in,
/// the small Opus copy made here when the library wants one.
#[cfg_attr(target_os = "android", allow(dead_code))] // the file dialog (Import) is not on Android
pub(crate) fn import_files(lib: &mut Music, b: &dyn Blobs, files: &[PathBuf], now: i64, progress: &dyn Fn(usize)) -> Imported {
    let mut out = Imported::default();
    // a big folder writes this device's state every so often, not after each song
    lib.hold_saves();
    for (i, path) in files.iter().enumerate() {
        progress(i);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut one = || -> Result<String, String> {
            let src = FileSource::new(path).map_err(|e| e.to_string())?;
            let read = tags::read(&src).map_err(|e| match e { tags::Error::Unknown => "not a song file we play".to_string(), tags::Error::Broken => "a damaged file".to_string() })?;
            let want = Track::from_read("import", "0000000000000000", src.1, &read, now);
            let small = if lib.library_settings().small_copies && want.wants_small() {
                let mut bytes = Vec::new();
                let made = commonty_music_play::encode_small(&want, Arc::new(FileSource::new(path).map_err(|e| e.to_string())?), &mut bytes);
                // a file the player cannot decode is still kept, as it came
                made.ok().map(|_| bytes)
            } else { None };
            let open = || -> std::io::Result<Box<dyn Read>> { Ok(Box::new(std::fs::File::open(path)?)) };
            let small_open = small.map(|bytes| move || -> std::io::Result<Box<dyn Read>> { Ok(Box::new(Cursor::new(bytes.clone()))) });
            lib.add_file(b, &open, &read, Tags::default(), small_open.as_ref().map(|f| f as &dyn Fn() -> std::io::Result<Box<dyn Read>>), now)
        };
        match one() {
            Ok(id) => out.added.push(id),
            Err(e) => out.failed.push((name, e)),
        }
    }
    if let Err(e) = lib.release_saves() { out.failed.push(("this device's list of songs".into(), e)); }
    out
}

/// Where Import has got to, per device.
#[derive(Default, Clone)]
struct Importing { running: bool, done: usize, total: usize, added: usize, failed: Vec<(String, String)> }
fn importing() -> &'static Mutex<HashMap<PathBuf, Importing>> {
    static I: OnceLock<Mutex<HashMap<PathBuf, Importing>>> = OnceLock::new();
    I.get_or_init(Default::default)
}

// ---- the library on this device ------------------------------------------

fn fingerprint_key(c: &commonty_storage::client::Client) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    let gen0 = c.ring().gen(0).map_err(|e| e.to_string())?;
    Ok(zeroize::Zeroizing::new(blake3::derive_key("commonty music fingerprint v1", &gen0.data)))
}

fn opened(device: &Device) -> Result<Opened, String> {
    if let Some(o) = open().lock().unwrap_or_else(|e| e.into_inner()).get(&device.dir) { return Ok(o.clone()); }
    let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(o) = open().lock().unwrap_or_else(|e| e.into_inner()).get(&device.dir) { return Ok(o.clone()); }
    let dir = device.dir.join("music");
    let (device_key, fp) = device.with_client(|c| Ok((c.device_key(), fingerprint_key(c)?)))?;
    let key = cache_key(&dir, device_key.as_ref())?;
    // the index and covers sealed under this device's key; downloads and the cache under a second
    let index_key = blake3::derive_key("commonty music index v1", &*key);
    let lib = Music::open(&dir.join("cache"), index_key, *key, *fp, ME, Whose::Personal(ME.into()), ME)?;
    let token = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let o = Opened { lib: Arc::new(RwLock::new(lib)), token, heard: Default::default(), downloading: Default::default() };
    open().lock().unwrap_or_else(|e| e.into_inner()).insert(device.dir.clone(), o.clone());
    Ok(o)
}

/// The history: what the player plays now is seen, and a listen that ended is a line of it
fn note_listening(device: &Device, o: &Opened, s: &commonty_music_play::Status) {
    let playing = s.track.as_ref().filter(|t| t.space == ME).map(|t| t.id.as_str());
    let (ended, counted) = {
        let mut h = o.heard.lock().unwrap_or_else(|e| e.into_inner());
        let ended = h.see(playing, s.position_ms);
        let len_s = (s.length_ms.unwrap_or(0) / 1000) as u32;
        (ended, h.counted(|secs| commonty_music_core::history::counts(len_s, secs)))
    };
    let store = Store(device);
    let id = hex::encode(&blake3::hash(device.dir.to_string_lossy().as_bytes()).as_bytes()[..8]);
    // a play too short, a track no longer here or history paused is no line: nothing to say
    for (track, secs) in ended.into_iter().chain(counted) {
        let _ = o.lib.write().unwrap_or_else(|e| e.into_inner()).played(&Mine(&store), &id, &track, now() as i64, secs);
    }
}

/// The downloads' size when the person has set none: what a phone can spare
const DOWNLOAD_CAP: u64 = 10 << 30;

/// Keep `ids` on this device under `group` (an album or a playlist), each song's parts fetched in turn; `alive` is
/// asked before each part, and the run ends when it says no (a lock). How many songs are kept whole.
fn download_group(lib: &RwLock<Music>, b: &dyn Blobs, ids: &[String], group: &str, now: i64, alive: &dyn Fn() -> bool,
    progress: &dyn Fn(usize)) -> Result<usize, String> {
    let cap = lib.read().unwrap_or_else(|e| e.into_inner()).settings().download_cap.unwrap_or(DOWNLOAD_CAP);
    let mut kept = 0;
    for (n, id) in ids.iter().enumerate() {
        progress(n);
        if !alive() { return Ok(kept); }
        let object = lib.write().unwrap_or_else(|e| e.into_inner()).download_start(b, id, Quality::Original, group, now, cap)?;
        let mut i = 0;
        loop {
            if !alive() { return Ok(kept); }
            match lib.read().unwrap_or_else(|e| e.into_inner()).download_part(b, &object, i) {
                Ok(false) => i += 1,
                Ok(true) => break,
                Err(e) => return Err(e),
            }
        }
        lib.write().unwrap_or_else(|e| e.into_inner()).download_done(&object)?;
        kept += 1;
    }
    progress(ids.len());
    Ok(kept)
}

/// What is kept here for offline: each album or playlist with its bytes, and the cap
fn downloads_json(lib: &Music) -> Value {
    let mut groups: std::collections::BTreeMap<&str, (u64, usize, usize)> = Default::default();
    for d in lib.downloads().values() {
        for g in &d.groups {
            let e = groups.entry(g.as_str()).or_default();
            e.0 += d.size;
            e.1 += 1;
            e.2 += usize::from(d.done);
        }
    }
    json!({
        "groups": groups.into_iter().map(|(g, (bytes, songs, whole))| json!({ "group": g, "bytes": bytes, "songs": songs, "whole": whole })).collect::<Vec<_>>(),
        "bytes": lib.downloaded_bytes(), "cap": lib.settings().download_cap.unwrap_or(DOWNLOAD_CAP),
    })
}

/// What the person listened to, for the window: the songs played lately, the most played of the last
/// 30 days, and the year's recap (the library's names for each; a song since removed has none)
fn history_json(lib: &Music, at: i64) -> Value {
    use commonty_music_core::history;
    let plays = lib.history();
    let name = |r: &TrackRef| lib.track(&r.id).filter(|_| r.space == ME).map(song);
    let recent: Vec<Value> = history::recent(&plays, 30).iter().filter_map(name).collect();
    let most: Vec<Value> = history::most_played(&plays, at - 30 * 86_400, at + 1, 30).iter()
        .filter_map(|(r, n)| name(r).map(|mut s| { s["plays"] = json!(n); s })).collect();
    let tracks: HashMap<TrackRef, &Track> = lib.tracks().map(|t| (TrackRef::new(ME, &t.id), t)).collect();
    let year = history::year_of(at);
    let r = history::recap(&plays, year, &tracks);
    let pairs = |v: &[(String, u32)]| v.iter().map(|(n, c)| json!({ "name": n, "plays": c })).collect::<Vec<_>>();
    json!({
        "recent": recent, "most": most, "paused": lib.settings().history_paused,
        "recap": { "year": r.year, "plays": r.plays, "minutes": r.minutes, "days": r.days,
            "tracks": r.tracks.iter().filter_map(|(t, c)| name(t).map(|mut s| { s["plays"] = json!(c); s })).collect::<Vec<_>>(),
            "artists": pairs(&r.artists), "albums": pairs(&r.albums), "genres": pairs(&r.genres) },
    })
}

fn nobody(_: &str, _: u64) -> Standing { Standing { role: None, rung: None, rights: Default::default() } }

/// What Music adds to the device: the window's `music` command, Import
/// from the file dialog's picks, and the covers the `photo:` scheme serves
pub trait MusicExt {
    fn music_unlocked(&self) -> Result<(), String>;
    fn music(&self, app: &tauri::AppHandle, action: &Value, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String>;
    fn music_import_picked(&self, _app: &tauri::AppHandle, picked: Vec<PathBuf>) -> Result<Value, String>;
    fn music_import_state(&self) -> Value;
    fn music_art(&self, path: &str) -> Result<Vec<u8>, String>;
}

// ---- this device's storage, as the library reads and writes it -----------

pub(crate) struct Store<'a>(pub(crate) &'a Device);
impl Blobs for Store<'_> {
    // read with no client held while the boxes answer (plans.rs)
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { commonty_app_device::plans::read(self.0, name, 0, u64::MAX) }
    // a small file by Device::save_file, larger ones as the uploader does
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        if bytes.len() <= commonty_app_device::reads::SAVE_FILE_MAX {
            return self.0.save_file(name, bytes);
        }
        self.0.with_client_mut_bg(|c| c.put(name, bytes).map(|_| ()).map_err(|e| e.to_string()))
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.0.with_client_mut(|c| c.delete(name).map_err(|e| e.to_string()))
    }
    // read as every device left it (conflict copies joined in), changed and written with the
    // client held, so nothing arrives between (commonty_storage::merged::update)
    fn update(&self, name: &str, join: commonty_storage::merged::Join, change: &mut commonty_storage::merged::Change) -> Result<Option<Vec<u8>>, String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.0.with_client_mut(|c| {
            let now = commonty_storage::merged::update(c, name, join, change)?;
            c.save().map_err(|e| e.to_string())?;
            Ok(now)
        })
    }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        // the app's own names only: any other file under music/ is the person's,
        // and is never read, joined or freed as Music's
        self.0.with_client(|c| Ok(c.list().into_iter().filter(|l| l.name.starts_with(prefix) && own_file(&l.name))
            .map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect()))
    }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.0.with_client_mut_bg(|c| c.put_reader(name, r).map(|_| ()).map_err(|e| e.to_string()))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> { commonty_app_device::plans::read(self.0, name, offset, len) }
    fn age(&self) -> Option<i64> {
        let synced = self.0.inner().synced;
        (synced > 0).then(|| now().saturating_sub(synced) as i64)
    }
}

// this device's Music cache key, sealed to its device key: made the first time
fn cache_key(dir: &Path, device_key: &dyn commonty_storage::keys::DeviceKey) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    Ok(zeroize::Zeroizing::new(match std::fs::read(dir.join("key.sealed")) {
        Ok(b) => {
            let open = zeroize::Zeroizing::new(device_key.unseal(&b).map_err(|e| e.to_string())?);
            open.as_slice().try_into().map_err(|_| "a damaged music key")?
        }
        Err(_) => {
            let k: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
            let s = commonty_storage::keys::seal_to(&device_key.seal_public(), &k).map_err(|e| e.to_string())?;
            commonty_storage::boxes::atomic_write(dir, "key.sealed", &s, None).map_err(|e| e.to_string())?;
            k
        }
    }))
}

impl MusicExt for Device {
    fn music_unlocked(&self) -> Result<(), String> { self.with_client(|_| Ok(())) }

    /// What the window asks of Music. Never waits for a client out on the
    /// network: the library's first screen is this device's copy.
    fn music(&self, app: &tauri::AppHandle, action: &Value, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String> {
        self.unlocked_here()?;
        let o = opened(self)?;
        // unlocked again: the player takes every control, the open library the proof
        if let Some(p) = player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if p.status().locked { p.unlock(&Maker { lib: o.lib.clone(), backend: Arc::new(NoStorage), offline_only: true }); }
        }
        // a Subsonic server the person turned on runs, and reads the open library
        crate::music_server::resume(self, app, &o);
        let backend = || -> Arc<dyn Backend> { Arc::new(DeviceBackend { app: app.clone(), lib: o.lib.clone() }) };
        match action["do"].as_str() {
            Some("open") => {
                // this device's own loudness, kept by the window and told when it opens
                if let Some(v) = action["volume"].as_u64() { set_volume(v); }
                let mut v = library_json(&o.lib.read().unwrap_or_else(|e| e.into_inner()), &o.token);
                v["import"] = self.music_import_state();
                v["player"] = player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(Value::Null, |p| status_json(p));
                Ok(v)
            }
            // behind the first screen: what other devices added
            Some("refresh") => {
                let store = Store(self);
                let mine = Mine(&store);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).refresh(&store, &mine, &nobody, now() as i64)?;
                Ok(json!({ "ok": true }))
            }
            Some("status") => {
                let p = player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(p) = &p { note_listening(self, &o, &p.status()); }
                Ok(p.map_or(Value::Null, |p| status_json(&p)))
            }
            // keep an album or playlist on this device for offline: begun behind the window, `downloads` says how far
            Some("downloadStart") => {
                let group = action["group"].as_str().filter(|g| !g.is_empty() && g.len() <= 80).ok_or("no album or playlist")?.to_string();
                let ids: Vec<String> = action["tracks"].as_array().ok_or("no songs")?.iter().filter_map(|t| t.as_str().map(str::to_string)).collect();
                if ids.is_empty() { return Err("no songs to keep".into()); }
                {
                    let mut now_doing = o.downloading.lock().unwrap_or_else(|e| e.into_inner());
                    if now_doing.is_some() { return Err("another album is being kept on this device".into()); }
                    *now_doing = Some((group.clone(), 0, ids.len()));
                }
                let (lib, doing) = (o.lib.clone(), o.downloading.clone());
                let began = self.behind("music", move |s| {
                    let device = s.device();
                    let (store, total) = (Store(device), ids.len());
                    let (g, d2) = (group.clone(), doing.clone());
                    let r = download_group(&lib, &store, &ids, &group, now() as i64, &|| s.now(), &|n| *d2.lock().unwrap_or_else(|e| e.into_inner()) = Some((g.clone(), n, total)));
                    if let Err(e) = r { eprintln!("music: keeping {group}: {e}"); *doing.lock().unwrap_or_else(|e| e.into_inner()) = Some((format!("{group}\n{e}"), 0, 0)); return; }
                    *doing.lock().unwrap_or_else(|e| e.into_inner()) = None;
                });
                if !began { *o.downloading.lock().unwrap_or_else(|e| e.into_inner()) = None; return Err("Commonty is locked".into()); }
                Ok(json!({ "ok": true }))
            }
            Some("downloads") => {
                let mut v = downloads_json(&o.lib.read().unwrap_or_else(|e| e.into_inner()));
                v["doing"] = match o.downloading.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    Some((g, done, of)) if of > 0 => json!({ "group": g, "done": done, "of": of }),
                    Some((g, _, _)) => { let (g, why) = g.split_once('\n').unwrap_or((&g, "")); json!({ "group": g, "failed": why }) }
                    None => Value::Null,
                };
                Ok(v)
            }
            Some("downloadRemove") => {
                o.lib.write().unwrap_or_else(|e| e.into_inner()).download_remove(action["group"].as_str().ok_or("no album or playlist")?)?;
                // a failure shown is cleared once the person has seen it removed
                let mut d = o.downloading.lock().unwrap_or_else(|e| e.into_inner());
                if d.as_ref().is_some_and(|(g, _, n)| *n == 0 && g.contains('\n')) { *d = None; }
                Ok(json!({ "ok": true }))
            }
            Some("history") => Ok(history_json(&o.lib.read().unwrap_or_else(|e| e.into_inner()), now() as i64)),
            Some("play") => {
                let ids: Vec<&str> = action["tracks"].as_array().ok_or("no tracks")?.iter().filter_map(Value::as_str).collect();
                let refs: Vec<TrackRef> = ids.iter().map(|id| TrackRef::new(ME, id)).collect();
                let queue = LockedQueue::build(&Maker { lib: o.lib.clone(), backend: backend(), offline_only: false }, &refs).map_err(|e| e.to_string())?;
                let p = player()?;
                p.set_queue(queue, action["start"].as_u64().unwrap_or(0) as usize).map_err(refused)?;
                keep_queue(self, o.lib.clone(), ids.iter().map(|s| s.to_string()).collect());
                Ok(status_json(&p))
            }
            Some("control") => {
                // loudness is this device's, and needs no player (none is opened for it)
                if action["op"] == "volume" {
                    set_volume(action["value"].as_u64().unwrap_or(100));
                    return Ok(player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(Value::Null, |p| status_json(p)));
                }
                let p = player()?;
                match action["op"].as_str() {
                    Some("play") => p.play(),
                    Some("pause") => { p.pause(); Ok(()) }
                    Some("toggle") => p.toggle(),
                    Some("next") => p.next(),
                    Some("previous") => p.previous(),
                    Some("seek") => p.seek(action["ms"].as_u64().unwrap_or(0)),
                    Some("shuffle") => p.set_shuffle(action["on"].as_bool().unwrap_or(false)),
                    Some("repeat") => p.set_repeat(match action["mode"].as_str() { Some("all") => Repeat::All, Some("one") => Repeat::One, _ => Repeat::Off }),
                    _ => return Err("no such control".into()),
                }.map_err(refused)?;
                Ok(status_json(&p))
            }
            // songs to Trash (a song, or an album's), and back from it: each its own change, none waiting for a sync
            Some("remove") | Some("restore") => {
                let store = Store(self);
                let ids: Vec<&str> = match action["tracks"].as_array() {
                    Some(a) => a.iter().filter_map(Value::as_str).collect(),
                    None => vec![action["track"].as_str().ok_or("no track")?],
                };
                let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                let mut failed = Vec::new();
                for id in ids {
                    let done = if action["do"] == "remove" { m.remove(&store, id, now() as i64) } else { m.restore(&store, id) };
                    if let Err(e) = done { failed.push(json!({ "track": id, "why": e })); }
                }
                Ok(json!({ "ok": failed.is_empty(), "failed": failed }))
            }
            // a playlist by hand: made, named, its songs added, moved and taken out, deleted
            Some("playlistSet") => {
                let store = Store(self);
                let ids: Option<Vec<&str>> = action["tracks"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect());
                edit_playlist(&mut o.lib.write().unwrap_or_else(|e| e.into_inner()), &Mine(&store), action["id"].as_str(), action["name"].as_str(), ids.as_deref(), action["deleted"].as_bool().unwrap_or(false), now() as i64)
            }
            Some("star") => {
                let store = Store(self);
                set_star(&mut o.lib.write().unwrap_or_else(|e| e.into_inner()), &Mine(&store), action["kind"].as_str().unwrap_or_default(), action["id"].as_str().ok_or("no id")?, action["on"].as_bool().unwrap_or(false), now() as i64)
            }
            // the library's own settings (the small copies Import makes) and what it holds
            Some("prefs") => {
                if let Some(on) = action["smallCopies"].as_bool() {
                    let store = Store(self);
                    let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                    let mut s = m.library_settings();
                    s.small_copies = on;
                    m.set_library_settings(&store, s)?;
                }
                if let Some(on) = action["lookups"].as_bool() {
                    let store = Store(self);
                    let mine = Mine(&store);
                    let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                    m.change_settings(&mine, now() as i64, &|s| s.lookups = on)?;
                }
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                Ok(json!({ "smallCopies": m.library_settings().small_copies, "lookups": m.settings().looks_up(), "songs": m.tracks().count(), "trash": m.trash().len() }))
            }
            Some("lyrics") => {
                let id = action["track"].as_str().ok_or("no track")?;
                let lib = o.lib.read().unwrap_or_else(|e| e.into_inner());
                Ok(lib.lyrics(id).map_or(json!({ "plain": null, "synced": [] }), |l| json!({ "plain": l.plain, "synced": l.synced })))
            }
            // lyrics and covers from outside, when the person has look-ups on
            Some("lookup") => Ok(crate::music_lookup::start(self, o.lib.clone(), action["retry"].as_bool().unwrap_or(false))),
            Some("lookupState") => Ok(crate::music_lookup::state(&self.dir)),
            // a playlist from a file or pasted text: each line matched to a song of this library, for the person to look over
            Some("playlistRead") => read_playlist(&o.lib.read().unwrap_or_else(|e| e.into_inner()), action["text"].as_str().ok_or("no text")?),
            // the ones the person kept, as a playlist of their own
            Some("playlistSave") => {
                let store = Store(self);
                let ids: Vec<&str> = action["tracks"].as_array().ok_or("no songs")?.iter().filter_map(Value::as_str).collect();
                save_playlist(&mut o.lib.write().unwrap_or_else(|e| e.into_inner()), &Mine(&store), action["name"].as_str().unwrap_or_default(), &ids, now() as i64)
            }
            // podcasts: followed in the person's own storage, listed and played from the web
            // speakers on this network: asked for by the person opening the picker, never in the background
            Some("outputs") => {
                let found = crate::music_cast::discover(None, std::time::Duration::from_secs(3), false);
                let mut c = casting().lock().unwrap_or_else(|e| e.into_inner());
                c.found = found;
                Ok(cast_json(&c))
            }
            // play what is playing on a speaker, from where it is; this device goes quiet
            Some("castStart") => {
                let current = casting().lock().unwrap_or_else(|e| e.into_inner()).cast.as_ref().map(|k| k.renderer.id.clone());
                let id = action["id"].as_str().map(str::to_string).or(current).ok_or("no speaker")?;
                let id = id.as_str();
                let renderer = casting().lock().unwrap_or_else(|e| e.into_inner()).found.iter().find(|r| r.id == id).cloned().ok_or("that speaker was not found")?;
                let p = player()?;
                // to the next or the previous song of the queue, from its start; this device stays quiet
                match action["advance"].as_str() { Some("next") => { p.pause(); p.next().map_err(refused)?; } Some("previous") => { p.pause(); p.previous().map_err(refused)?; } _ => {} }
                let (track, at) = { let s = p.status(); (s.track.ok_or("nothing is playing")?, s.position_ms) };
                let item = Maker { lib: o.lib.clone(), backend: backend(), offline_only: false }.item(&track).map_err(|e| e.to_string())?;
                p.pause();
                let cast = crate::music_cast::Cast::start(renderer, &item, false)?;
                if at > 1000 { let _ = cast.seek(at); }
                let mut c = casting().lock().unwrap_or_else(|e| e.into_inner());
                if let Some(old) = c.cast.replace(cast) { old.stop(); }
                Ok(cast_json(&c))
            }
            Some("castDo") => {
                let c = casting().lock().unwrap_or_else(|e| e.into_inner());
                let k = c.cast.as_ref().ok_or("nothing is cast")?;
                match action["op"].as_str() {
                    Some("play") => k.play(), Some("pause") => k.pause(),
                    Some("seek") => k.seek(action["ms"].as_u64().unwrap_or(0)),
                    _ => Err("no such control".into()),
                }?;
                Ok(json!({ "ok": true }))
            }
            Some("castStatus") => {
                let c = casting().lock().unwrap_or_else(|e| e.into_inner());
                let Some(k) = c.cast.as_ref() else { return Ok(Value::Null) };
                let w = k.status()?;
                Ok(json!({ "to": k.renderer.name, "state": w.state, "ms": w.ms, "length": w.length }))
            }
            // back to this device
            Some("castStop") => {
                let mut c = casting().lock().unwrap_or_else(|e| e.into_inner());
                if let Some(k) = c.cast.take() { k.stop(); }
                Ok(cast_json(&c))
            }
            // other Subsonic servers: added with a check that the account works, listed without their passwords
            Some("servers") => {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                Ok(json!({ "servers": m.servers().active().map(|(id, s)| json!({ "id": id, "name": s.name, "http": s.base.starts_with("http://") })).collect::<Vec<_>>() }))
            }
            Some("serverAdd") => {
                let (base, user, password) = (action["base"].as_str().ok_or("no address")?, action["user"].as_str().ok_or("no account")?, action["password"].as_str().unwrap_or_default());
                let srv = commonty_music_subsonic::client::Server::new(base, user, password)?;
                // asked once, so a wrong address or password is said now and not at the first song
                let salt = hex_id()?;
                commonty_music_subsonic::client::response(&crate::music_servers::Web.get(&srv.url("ping", &salt, &[]))?)?;
                let name = action["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(base).chars().take(100).collect::<String>();
                let id = hex_id()?;
                let store = Store(self);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).add_server(&Mine(&store), &id, commonty_music_store::mine::Source { name, base: base.trim().trim_end_matches('/').into(), user: user.into(), password: password.into(), added: 0, at: now() as i64, removed: false })?;
                Ok(json!({ "id": id }))
            }
            Some("serverRemove") => {
                let store = Store(self);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).remove_server(&Mine(&store), action["id"].as_str().ok_or("no server")?, now() as i64)?;
                Ok(json!({ "ok": true }))
            }
            Some("serverBrowse") | Some("serverAlbum") | Some("serverPlay") => {
                use crate::music_servers as sv;
                let id = action["id"].as_str().ok_or("no server")?;
                let src = o.lib.read().unwrap_or_else(|e| e.into_inner()).servers().active().find(|(k, _)| k.as_str() == id).map(|(_, s)| s.clone()).ok_or("that server is not one of yours")?;
                let srv = sv::server_of(&src)?;
                match action["do"].as_str() {
                    Some("serverBrowse") => sv::browse(&sv::Web, &srv, action["query"].as_str()),
                    Some("serverAlbum") => sv::album(&sv::Web, &srv, action["album"].as_str().ok_or("no album")?),
                    _ => {
                        let (a, song) = sv::song_of(&sv::Web, &srv, action["album"].as_str().ok_or("no album")?, action["song"].as_str().ok_or("no song")?)?;
                        let (r, _) = sv::prepare(id, &srv, &song, &a.name, &|u| crate::music_remote::Remote::open_with(u, true))?;
                        let queue = LockedQueue::build(&Maker { lib: o.lib.clone(), backend: backend(), offline_only: false }, std::slice::from_ref(&r)).map_err(|e| e.to_string())?;
                        let p = player()?;
                        p.set_queue(queue, 0).map_err(refused)?;
                        Ok(status_json(&p))
                    }
                }
            }
            // a directory search, only when the person searches: the words are all it is told
            Some("podcastSearch") => {
                use crate::music_podcast::Feeds as _;
                let url = commonty_music_core::podcast::directory_url(action["term"].as_str().ok_or("no words")?);
                let found = commonty_music_core::podcast::read_search(&crate::music_podcast::Web.text(&url)?)?;
                Ok(json!({ "found": found.iter().map(|f| json!({ "feed": f.feed, "title": f.title, "author": f.author })).collect::<Vec<_>>() }))
            }
            // the Internet Archive's audio: searched by the words alone, played by ranges
            Some("archiveSearch") => crate::music_archive::search(&crate::music_podcast::Web, action["words"].as_str().ok_or("no words")?),
            Some("archiveItem") => crate::music_archive::item(&crate::music_podcast::Web, action["id"].as_str().ok_or("no item")?),
            Some("archivePlay") => {
                let (r, _) = crate::music_archive::prepare(&crate::music_podcast::Web, action["id"].as_str().ok_or("no item")?, action["file"].as_str().ok_or("no file")?, &crate::music_remote::Remote::open)?;
                let queue = LockedQueue::build(&Maker { lib: o.lib.clone(), backend: backend(), offline_only: false }, std::slice::from_ref(&r)).map_err(|e| e.to_string())?;
                let p = player()?;
                p.set_queue(queue, 0).map_err(refused)?;
                Ok(status_json(&p))
            }
            // internet radio: searched by the words typed, a station played by its id from the last search
            Some("radioSearch") => crate::music_radio::search(&crate::music_podcast::Web, &crate::music_radio::SERVERS, action["name"].as_str().unwrap_or_default(), action["tag"].as_str()),
            Some("radioPlay") => {
                let r = crate::music_radio::prepare(action["id"].as_str().ok_or("no station")?, false)?;
                let queue = LockedQueue::build(&Maker { lib: o.lib.clone(), backend: backend(), offline_only: false }, std::slice::from_ref(&r)).map_err(|e| e.to_string())?;
                let p = player()?;
                p.set_queue(queue, 0).map_err(refused)?;
                Ok(status_json(&p))
            }
            Some("podcasts") => {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                Ok(json!({ "feeds": m.subscriptions().active().map(|(u, s)| json!({ "feed": u, "title": s.title })).collect::<Vec<_>>() }))
            }
            Some("podcastShow") | Some("podcastFollow") => {
                let url = action["url"].as_str().ok_or("no address")?.trim().to_string();
                let show = crate::music_podcast::read(&crate::music_podcast::Web, &url)?;
                let store = Store(self);
                if action["do"] == "podcastFollow" {
                    o.lib.write().unwrap_or_else(|e| e.into_inner()).subscribe(&Mine(&store), &url, &show.title, now() as i64)?;
                }
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                let played = m.subscriptions().feeds.get(&url).map(|s| s.played.clone()).unwrap_or_default();
                let mut v = crate::music_podcast::show_json(&url, &show, &played);
                v["followed"] = json!(m.subscriptions().active().any(|(u, _)| *u == url));
                Ok(v)
            }
            Some("podcastUnfollow") => {
                let store = Store(self);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).unsubscribe(&Mine(&store), action["url"].as_str().ok_or("no address")?, now() as i64)?;
                Ok(json!({ "ok": true }))
            }
            // an OPML list read, for the person to choose from: nothing is followed by reading it
            Some("podcastList") => {
                let list = commonty_music_core::podcast::read_opml(action["text"].as_str().ok_or("no text")?)?;
                Ok(json!({ "feeds": list.iter().map(|(u, n)| json!({ "feed": u, "title": n })).collect::<Vec<_>>() }))
            }
            Some("podcastPlay") => {
                let (url, episode) = (action["url"].as_str().ok_or("no address")?, action["episode"].as_str().ok_or("no episode")?);
                let show = crate::music_podcast::read(&crate::music_podcast::Web, url)?;
                let (r, _) = crate::music_podcast::prepare(url, &show, episode, &crate::music_remote::Remote::open)?;
                // from where the person left it, when they did
                let at = o.lib.read().unwrap_or_else(|e| e.into_inner()).subscriptions().feeds.get(url).and_then(|s| s.played.get(episode)).filter(|p| !p.done).map(|p| p.ms);
                let queue = LockedQueue::build(&Maker { lib: o.lib.clone(), backend: backend(), offline_only: false }, std::slice::from_ref(&r)).map_err(|e| e.to_string())?;
                let p = player()?;
                p.set_queue(queue, 0).map_err(refused)?;
                if let Some(ms) = at.filter(|ms| *ms > 5_000) { let _ = p.seek(ms); }
                Ok(status_json(&p))
            }
            // where the person has got to in the episode playing, kept in their storage
            Some("podcastPlace") => {
                let p = player()?;
                let s = p.status();
                let Some(t) = s.track.filter(|t| t.space == crate::music_podcast::SPACE) else { return Ok(json!({ "ok": false })) };
                let Some(w) = crate::music_podcast::who(&t.id).filter(|w| !w.feed.is_empty()) else { return Ok(json!({ "ok": false })) };
                let done = s.length_ms.is_some_and(|l| s.position_ms + 30_000 >= l);
                let store = Store(self);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).listened(&Mine(&store), &w.feed, &w.episode, s.position_ms, done, now() as i64)?;
                Ok(json!({ "ok": true }))
            }
            Some("subsonic") => crate::music_server::act(self, app, &o, action, pin),
            Some("importState") => Ok(self.music_import_state()),
            _ => Err("no such action".into()),
        }
    }

    /// The person picked files or folders in the system's dialog: Import
    /// runs on a thread of its own and `importState` says how far it is.
    fn music_import_picked(&self, _app: &tauri::AppHandle, picked: Vec<PathBuf>) -> Result<Value, String> {
        self.unlocked_here()?;
        let o = opened(self)?;
        let (files, unread) = walk_audio(&picked);
        {
            let mut all = importing().lock().unwrap_or_else(|e| e.into_inner());
            let st = all.entry(self.dir.clone()).or_default();
            if st.running { return Err("Import is running already".into()); }
            *st = Importing { running: true, total: files.len(), ..Default::default() };
        }
        let began = self.behind("music", move |s| {
            let device = s.device();
            let store = Store(device);
            let dir = device.dir.clone();
            let progress = |i: usize| { if let Some(s) = importing().lock().unwrap_or_else(|e| e.into_inner()).get_mut(&dir) { s.done = i; } };
            let done = import_files(&mut o.lib.write().unwrap_or_else(|e| e.into_inner()), &store, &files, now() as i64, &progress);
            let mut all = importing().lock().unwrap_or_else(|e| e.into_inner());
            let failed = unread.into_iter().chain(done.failed).collect();
            all.insert(dir, Importing { running: false, done: files.len(), total: files.len(), added: done.added.len(), failed });
        });
        if !began {
            importing().lock().unwrap_or_else(|e| e.into_inner()).insert(self.dir.clone(), Importing::default());
            return Err("Commonty is locked".into());
        }
        Ok(self.music_import_state())
    }

    fn music_import_state(&self) -> Value {
        let s = importing().lock().unwrap_or_else(|e| e.into_inner()).get(&self.dir).cloned().unwrap_or_default();
        json!({ "running": s.running, "done": s.done, "total": s.total, "added": s.added,
            "failed": s.failed.iter().map(|(n, e)| json!({ "file": n, "why": e })).collect::<Vec<_>>() })
    }

    /// A cover for the `photo:` scheme: "/<token>/mu/<picture>", this
    /// device's copy first, else storage.
    fn music_art(&self, path: &str) -> Result<Vec<u8>, String> {
        self.unlocked_here()?;
        let mut parts = path.trim_start_matches('/').splitn(3, '/');
        let token = parts.next().unwrap_or_default();
        let o = open().lock().unwrap_or_else(|e| e.into_inner()).get(&self.dir).filter(|o| o.token == token).cloned().ok_or("not open")?;
        if parts.next() != Some("mu") { return Err("no such picture".into()); }
        let name = parts.next().unwrap_or_default();
        let lib = o.lib.read().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = lib.art_local(name) { return Ok(a.to_vec()); }
        Ok(lib.art(&Store(self), name)?.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_music_play::{NullOutput, OutFormat};
    use std::collections::BTreeMap;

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

    struct Through { lib: Arc<RwLock<Music>>, mem: Arc<Mem> }
    impl Backend for Through {
        fn range(&self, track: &str, q: Quality, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
            self.lib.read().unwrap().track_range(&*self.mem, track, q, start, len)
        }
    }

    // a one-second mono tone as a WAV file
    fn wav(rate: u32, seconds: u32, pitch: f64) -> Vec<u8> {
        let n = rate * seconds;
        let mut d = Vec::new();
        for i in 0..n { d.extend_from_slice(&(((i as f64 * pitch).sin() * 8000.0) as i16).to_le_bytes()); }
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + d.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * 2).to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(d.len() as u32).to_le_bytes());
        w.extend_from_slice(&d);
        w
    }

    #[test]
    fn folders_are_walked_for_songs_only_and_a_picked_file_is_taken_as_it_is() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        for f in ["a/one.flac", "a/b/two.MP3", "a/notes.txt", "a/cover.jpg", "three.opus"] { std::fs::write(d.path().join(f), b"x").unwrap(); }
        let got = audio_files(&[d.path().to_path_buf()]);
        let names: Vec<_> = got.iter().map(|p| p.strip_prefix(d.path()).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(names, ["a/b/two.MP3", "a/one.flac", "three.opus"]);
        // a file picked by name that is not a song is not taken
        assert!(audio_files(&[d.path().join("a/notes.txt")]).is_empty());
        // a folder that is not there is said, not skipped
        let (none, said) = walk_audio(&[d.path().join("no/such/folder")]);
        assert!(none.is_empty() && said.len() == 1 && said[0].0.ends_with("no/such/folder"), "{said:?}");
    }

    // every name Music makes is hidden from Files, and what Files shows Music does not take as its own
    #[test]
    fn files_and_music_agree_on_whose_a_file_is() {
        use commonty_music_core::names::{Library, Personal};
        let id = "0123456789abcdef0123456789abcdef";
        let mbid = "01234567-89ab-cdef-0123-456789abcdef";
        let lib = [Library::track(id), Library::lyrics(id), Library::looked_up(mbid), Library::art(&id[..24]), Library::original(id), Library::small(id), Library::gone(id), Some(Library::settings())];
        let own = [Personal::playlist(id), Personal::marks(ME), Personal::history("desk", "2026-12"), Some(Personal::podcasts()), Some(Personal::servers()), Some(Personal::stations()), Some(Personal::settings()), Some(Personal::queue())];
        assert!(lib.iter().all(Option::is_some) && own.iter().all(Option::is_some));
        for n in lib.iter().flatten().map(|n| n.as_str()).chain(own.iter().flatten().map(|n| n.as_str())) {
            assert!(own_file(n) && own_file(&format!("{n} (conflict from desk)")), "{n}");
        }
        for theirs in ["music/song.mp3", "music/t/notes.txt", "music/gone/list", "music/o/x", "music/p/party.mp3", "music/p/pl/party"] {
            assert!(!own_file(theirs) && Library::parse(theirs).is_none() && Personal::parse_copy(theirs).is_none(), "{theirs}");
        }
    }

    // a person who had folders of these names before the app keeps them as they were
    #[test]
    fn a_persons_own_music_folder_is_left_to_them() {
        let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        let theirs = ["music/gone/list", "music/o/x", "music/p/party.mp3", "music/p/pl/party", "music/song.mp3", "music/t/notes", "music/t/notes.txt"];
        let put = |n: &str| d.with_client_mut(|c| { c.put(n, n.as_bytes()).map_err(|e| e.to_string())?; c.save().map_err(|e| e.to_string()) }).unwrap();
        // one is made only once the app has been used
        for n in &theirs[1..] { put(n); }
        let seen = || { let mut v: Vec<String> = d.personal_things().unwrap().into_iter().map(|t| t.name).collect(); v.sort(); v };
        assert_eq!(seen(), theirs[1..]);
        std::fs::write(src.path().join("tone.wav"), wav(8000, 2, 0.05)).unwrap();
        let mut lib = Music::open(&tmp.path().join("m"), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap();
        let store = Store(&d);
        let done = import_files(&mut lib, &store, &[src.path().join("tone.wav")], 100, &|_| {});
        assert_eq!((done.added.len(), done.failed.len()), (1, 0), "{done:?}");
        put(theirs[0]);
        let standing = |_: &str, _: u64| Standing { role: None, rung: None, rights: Default::default() };
        lib.refresh(&store, &Mine(&store), &standing, 100).unwrap();
        assert!(d.with_client(|c| Ok(c.list().len())).unwrap() > theirs.len() + 1, "the song is in storage");
        for p in ["music/", "music/p/", "music/gone/", "music/t/", "music/o/"] {
            assert!(store.list(p).unwrap().iter().all(|(n, _)| !theirs.contains(&n.as_str())), "{p}");
        }
        assert_eq!(seen(), theirs, "theirs all listed, the app's own not");
        for n in theirs { assert_eq!(d.with_client(|c| c.get(n).map_err(|e| e.to_string())).unwrap(), n.as_bytes(), "{n} unchanged"); }
    }

    #[test]
    fn an_imported_file_is_in_the_library_and_plays_through_the_player() {
        let d = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("tone.wav"), wav(8000, 2, 0.05)).unwrap();
        std::fs::write(src.path().join("broken.mp3"), b"not music at all, not a bit of it").unwrap();
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let files = audio_files(&[src.path().to_path_buf()]);
        let done = import_files(&mut lib.write().unwrap(), &*mem, &files, 100, &|_| {});
        // the song is added; the damaged file is named with why, and nothing else is lost
        assert_eq!(done.added.len(), 1, "{done:?}");
        assert_eq!(done.failed.len(), 1);
        assert_eq!(done.failed[0].0, "broken.mp3");
        let v = library_json(&lib.read().unwrap(), "tok");
        assert_eq!(v["songs"].as_array().unwrap().len(), 1);
        assert_eq!(v["songs"][0]["title"], "Untitled");
        // the player reads it by range through the same path the app uses
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem: mem.clone() });
        let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let p = Player::new(Box::new(out), 7).unwrap();
        let refs = vec![TrackRef::new(ME, &done.added[0])];
        let q = LockedQueue::build(&Maker { lib: lib.clone(), backend, offline_only: false }, &refs).unwrap();
        p.set_queue(q, 0).unwrap();
        clock.run_ms(500);
        let s = p.status();
        assert!(s.playing && s.position_ms > 0 && s.track.as_ref().is_some_and(|t| t.id == done.added[0]), "{s:?}");
        assert_eq!(status_json(&p)["queue"][0], done.added[0].as_str());
        // another library's track is never made into an item
        let other = TrackRef::new("someone", "x");
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem });
        assert!(Maker { lib, backend, offline_only: false }.item(&other).is_err());
        // a lock drops the queue and its keys
        p.lock_out();
        assert!(p.status().locked && p.status().track.is_none());
    }

    // T19: a queue kept whole on this device plays on, within the queue, once
    // Commonty locks; a queue with anything else in it stops and holds no key
    #[test]
    fn a_queue_kept_whole_plays_on_when_locked_and_any_other_stops() {
        use commonty_music_store::CacheAsk;
        let d = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("a.wav"), wav(8000, 8, 0.05)).unwrap();
        std::fs::write(src.path().join("b.wav"), wav(8000, 8, 0.09)).unwrap();
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let done = import_files(&mut lib.write().unwrap(), &*mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {});
        assert_eq!(done.added.len(), 2, "{done:?}");
        let keep = |id: &str| {
            let mut m = lib.write().unwrap();
            let o = m.cache_start(&*mem, id, Quality::Original, 1, 1 << 30, CacheAsk::default()).unwrap().unwrap();
            let mut i = 0;
            while !m.download_part(&*mem, &o, i).unwrap() { i += 1; }
        };
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem: mem.clone() });
        let queue = |ids: &[String]| {
            let refs: Vec<TrackRef> = ids.iter().map(|i| TrackRef::new(ME, i)).collect();
            LockedQueue::build(&Maker { lib: lib.clone(), backend: backend.clone(), offline_only: false }, &refs).unwrap()
        };
        // both kept: the lock leaves the player playing, with the controls a lock allows
        keep(&done.added[0]);
        keep(&done.added[1]);
        let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let p = Player::new(Box::new(out), 7).unwrap();
        p.set_queue(queue(&done.added), 0).unwrap();
        clock.run_ms(300);
        let before = p.status().position_ms;
        lock_player(&p, Some(lib.clone()));
        // storage is gone from here on: the handles read their own parts
        let s = p.status();
        assert!(s.locked && s.playing && s.track.is_some(), "{s:?}");
        clock.run_ms(500);
        assert!(p.status().position_ms > before, "playing on while locked");
        assert!(p.next().is_ok() && p.seek(100).is_ok());
        p.pause();
        assert!(!p.status().playing);
        assert_eq!(p.set_shuffle(true), Err(Refused::Locked));
        assert_eq!(p.set_queue(queue(&done.added), 0).err(), Some(Refused::Locked));
        // another queue, one track of it not kept: the lock drops it
        std::fs::write(src.path().join("c.wav"), wav(8000, 8, 0.2)).unwrap();
        let more = import_files(&mut lib.write().unwrap(), &*mem, &[src.path().join("c.wav")], 100, &|_| {});
        let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let q = Player::new(Box::new(out), 7).unwrap();
        q.set_queue(queue(&[done.added[0].clone(), more.added[0].clone()]), 0).unwrap();
        clock.run_ms(100);
        lock_player(&q, Some(lib.clone()));
        let s = q.status();
        assert!(s.locked && s.track.is_none() && !s.playing, "{s:?}");
        // and a lock with no library open drops everything too
        let (out, _clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let r = Player::new(Box::new(out), 7).unwrap();
        r.set_queue(queue(&done.added), 0).unwrap();
        lock_player(&r, None);
        assert!(r.status().locked && r.status().track.is_none());
    }

    #[test]
    fn a_pasted_playlist_is_matched_to_the_library_and_saved_with_what_the_person_kept() {
        let d = tempfile::tempdir().unwrap();
        let mem = Mem::default();
        let mut lib = Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap();
        let mut add = |title: &str, artist: &str, seed: u8| {
            let read = tags::Read {
                container: tags::Container::Flac, codec: tags::Codec::Flac, rate: 44100, channels: 2, depth: Some(16), length_ms: Some(180_000),
                bitrate: None, delay: 0, padding: 0, pictures: vec![], lyrics: Default::default(),
                tags: Tags { title: Some(title.into()), artists: vec![artist.into()], album: Some("Night Ferry".into()), ..Default::default() },
            };
            let audio = vec![seed; 4000];
            let open = || -> std::io::Result<Box<dyn Read>> { Ok(Box::new(Cursor::new(audio.clone()))) };
            lib.add_file(&mem, &open, &read, Tags::default(), None, 100).unwrap()
        };
        let (a, _b) = (add("Harbour Lights", "The Low Tide Choir", 1), add("Rope and Rail", "The Low Tide Choir", 2));
        let r = read_playlist(&lib, "The Low Tide Choir - Harbour Lights\nSomebody - A Song Nobody Has\nlow tide choir - harbour lights (remastered)\n").unwrap();
        let lines = r["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!((lines[0]["match"]["id"].as_str(), lines[0]["match"]["how"].as_str(), lines[0]["match"]["sure"].as_u64()), (Some(a.as_str()), Some("exact"), Some(950)));
        assert!(lines[1]["match"].is_null(), "an unmatched line stays unmatched: {r}");
        assert_eq!(lines[2]["match"]["id"], a.as_str());
        // saving keeps what the person chose, drops an id the library does not have, and needs a name
        let mine = Mine(&mem);
        let saved = save_playlist(&mut lib, &mine, " Sunday ", &[a.as_str(), "nope"], 200).unwrap();
        assert_eq!(saved["songs"], 1);
        let p = lib.playlists().next().unwrap();
        assert_eq!((p.name.as_str(), p.tracks.len()), ("Sunday", 1));
        assert!(save_playlist(&mut lib, &mine, "  ", &[a.as_str()], 200).is_err());
        assert!(read_playlist(&lib, "").is_err());
    }

    #[test]
    fn what_is_listened_to_becomes_history_only_when_it_counts() {
        let d = tempfile::tempdir().unwrap();
        let mem = Mem::default();
        let mut lib = Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap();
        let read = tags::Read {
            container: tags::Container::Flac, codec: tags::Codec::Flac, rate: 44100, channels: 2, depth: Some(16), length_ms: Some(180_000),
            bitrate: None, delay: 0, padding: 0, pictures: vec![], lyrics: Default::default(),
            tags: Tags { title: Some("Harbour Lights".into()), ..Default::default() },
        };
        let audio = vec![5u8; 4000];
        let open = || -> std::io::Result<Box<dyn Read>> { Ok(Box::new(Cursor::new(audio.clone()))) };
        let id = lib.add_file(&mem, &open, &read, Tags::default(), None, 100).unwrap();
        let mine = Mine(&mem);
        let mut heard = crate::music_heard::Heard::default();
        // a listen of 3 seconds is a skip; one of over half the song is a line
        heard.see(Some(&id), 0);
        heard.see(Some(&id), 3_000);
        let skipped = heard.see(None, 0).unwrap();
        assert!(!lib.played(&mine, "dev1", &skipped.0, 1_000, skipped.1).unwrap());
        heard.see(Some(&id), 0);
        heard.see(Some(&id), 100_000);
        let heard_it = heard.see(None, 0).unwrap();
        assert!(lib.played(&mine, "dev1", &heard_it.0, 2_000, heard_it.1).unwrap());
        let h = lib.history();
        assert_eq!((h.len(), h[0].track.id.as_str(), h[0].secs), (1, id.as_str(), 100));
        // and the window's view of it: this song, recently and in the year's recap, by its names
        let v = history_json(&lib, 2_500);
        assert_eq!(v["recent"][0]["id"], id.as_str());
        assert_eq!(v["most"][0]["plays"], 1);
        assert_eq!((v["recap"]["plays"].as_u64(), v["recap"]["tracks"][0]["title"].as_str()), (Some(1), Some("Harbour Lights")));
    }

    #[test]
    fn an_album_is_kept_for_offline_counted_and_removed_and_the_cap_is_said() {
        let d = tempfile::tempdir().unwrap();
        let mem = Mem::default();
        let lib = RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap());
        let mut ids = Vec::new();
        for seed in 1..=3u8 {
            let read = tags::Read {
                container: tags::Container::Flac, codec: tags::Codec::Flac, rate: 44100, channels: 2, depth: Some(16), length_ms: Some(180_000),
                bitrate: None, delay: 0, padding: 0, pictures: vec![], lyrics: Default::default(),
                tags: Tags { title: Some(format!("Song {seed}")), album: Some("Night Ferry".into()), ..Default::default() },
            };
            let audio = vec![seed; 5000];
            let open = || -> std::io::Result<Box<dyn Read>> { Ok(Box::new(Cursor::new(audio.clone()))) };
            ids.push(lib.write().unwrap().add_file(&mem, &open, &read, Tags::default(), None, 100).unwrap());
        }
        let steps = Mutex::new(Vec::new());
        let n = download_group(&lib, &mem, &ids[..2], "album:a1", 200, &|| true, &|n| steps.lock().unwrap().push(n)).unwrap();
        assert_eq!((n, steps.into_inner().unwrap()), (2, vec![0, 1, 2]));
        let v = downloads_json(&lib.read().unwrap());
        assert_eq!((v["groups"][0]["group"].as_str(), v["groups"][0]["songs"].as_u64(), v["groups"][0]["whole"].as_u64()), (Some("album:a1"), Some(2), Some(2)));
        assert!(v["bytes"].as_u64().unwrap() > 10_000);
        // a lock ends the run before the next part, and says how many are whole
        assert_eq!(download_group(&lib, &mem, &ids[..2], "album:a2", 300, &|| false, &|_| {}).unwrap(), 0);
        // past the cap it is refused, in words
        {
            let mut set = lib.read().unwrap().settings().clone();
            (set.download_cap, set.changed) = (Some(1), 500);
            lib.write().unwrap().set_settings(&Mine(&mem), set).unwrap();
        }
        let e = download_group(&lib, &mem, &ids[2..], "album:a3", 400, &|| true, &|_| {}).unwrap_err();
        assert!(e.contains("cap"), "{e}");
        lib.write().unwrap().download_remove("album:a1").unwrap();
        assert_eq!(downloads_json(&lib.read().unwrap())["bytes"], 0);
    }

    // what a person does by hand, each a change of its own that stands: playlists
    // made, named, given songs in an order and taken back out, deleted and put
    // back; stars on and off, twice in one second; Trash and back; the library
    // the window is told of
    #[test]
    fn playlists_stars_and_trash_by_hand_each_stand_at_once() {
        let d = tempfile::tempdir().unwrap();
        let mem = Mem::default();
        let mine = Mine(&mem);
        let mut lib = Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap();
        let mut add = |title: &str, seed: u8| {
            let read = tags::Read {
                container: tags::Container::Flac, codec: tags::Codec::Flac, rate: 44100, channels: 2, depth: Some(16), length_ms: Some(180_000),
                bitrate: None, delay: 0, padding: 0, pictures: vec![], lyrics: Default::default(),
                tags: Tags { title: Some(title.into()), artists: vec!["Choir".into()], album: Some("Night Ferry".into()), ..Default::default() },
            };
            let audio = vec![seed; 4000];
            let open = || -> std::io::Result<Box<dyn Read>> { Ok(Box::new(Cursor::new(audio.clone()))) };
            lib.add_file(&mem, &open, &read, Tags::default(), None, 100).unwrap()
        };
        let (a, b, c) = (add("One", 1), add("Two", 2), add("Three", 3));
        // made with a name, then renamed, given songs, reordered, one taken out: each in the same second
        let made = edit_playlist(&mut lib, &mine, None, Some("Road"), None, false, 500).unwrap();
        let id = made["id"].as_str().unwrap().to_string();
        let ids = |l: &Music| l.playlists().next().unwrap().tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        edit_playlist(&mut lib, &mine, Some(&id), Some(" Road trip "), None, false, 500).unwrap();
        edit_playlist(&mut lib, &mine, Some(&id), None, Some(&[a.as_str(), b.as_str(), c.as_str(), "not a song"]), false, 500).unwrap();
        assert_eq!((lib.playlists().next().unwrap().name.as_str(), ids(&lib)), ("Road trip", vec![a.clone(), b.clone(), c.clone()]));
        edit_playlist(&mut lib, &mine, Some(&id), None, Some(&[c.as_str(), a.as_str(), b.as_str()]), false, 500).unwrap();
        edit_playlist(&mut lib, &mine, Some(&id), None, Some(&[c.as_str(), b.as_str()]), false, 500).unwrap();
        assert_eq!(ids(&lib), vec![c.clone(), b.clone()], "the later of two changes in a second stands");
        assert!(edit_playlist(&mut lib, &mine, Some(&id), Some("  "), None, false, 501).is_err());
        assert!(edit_playlist(&mut lib, &mine, None, None, None, false, 501).is_err(), "a new one is named");
        // deleted, and taken back under the same id with what it held
        edit_playlist(&mut lib, &mine, Some(&id), None, None, true, 600).unwrap();
        assert_eq!(lib.playlists().count(), 0);
        edit_playlist(&mut lib, &mine, Some(&id), Some("Road trip"), Some(&[c.as_str(), b.as_str()]), false, 600).unwrap();
        assert_eq!((lib.playlists().count(), ids(&lib)), (1, vec![c.clone(), b.clone()]));
        // stars, on and off and on in one second, on a song, an album and an artist
        for on in [true, false, true] { set_star(&mut lib, &mine, "track", &a, on, 700).unwrap(); }
        let g = lib.grouped();
        let (album, artist) = (g.albums.values().next().unwrap().key.id(), g.artists.values().next().unwrap().key.clone());
        set_star(&mut lib, &mine, "album", &album, true, 700).unwrap();
        set_star(&mut lib, &mine, "artist", &artist, true, 700).unwrap();
        let stars = |l: &Music| library_json(l, "t")["stars"].as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(stars(&lib), [format!("t:{a}"), format!("al:{album}"), format!("ar:{artist}")].into_iter().collect());
        set_star(&mut lib, &mine, "track", &a, false, 700).unwrap();
        assert!(!stars(&lib).contains(&format!("t:{a}")));
        assert!(set_star(&mut lib, &mine, "playlist", &a, true, 700).is_err());
        // Trash and back
        lib.remove(&mem, &b, 800).unwrap();
        assert_eq!(library_json(&lib, "t")["songs"].as_array().unwrap().len(), 2);
        lib.restore(&mem, &b).unwrap();
        assert_eq!(library_json(&lib, "t")["songs"].as_array().unwrap().len(), 3);
    }
}
