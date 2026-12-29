//! Music's OpenSubsonic server in the app (docs/design/music.md, The in-app
//! Subsonic server): off until the person turns it on with their PIN, HTTPS
//! on 127.0.0.1 with the device's local certificate (core/loopback, shared
//! with Passwords), every address under a secret of its own, a user name and
//! a second random secret as the password, an API key beside them. What is
//! answered is the open library's (`commonty-music-subsonic`); locked, only
//! a stream of what the player has queued and kept whole on this device.
use crate::music::{Opened, Store};
use commonty_app_device::device::Device;
use commonty_loopback::kept;
use commonty_loopback::server::{new_secret, Server, Service, EXTENSION_ORIGINS};
use commonty_loopback::Certificate;
use commonty_music_core::entry::Track;
use commonty_music_core::tags::{Codec, Container};
use commonty_music_core::source::RangeSource;
use commonty_music_store::{Music, OfflineFile, Quality};
use commonty_music_subsonic::{Library, Login, Playlist, Song, Subsonic, MOST_STREAM};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// The user name a client logs in with.
const USER: &str = "commonty";
const SERVICE: &str = "music";

/// What a Subsonic client's login needs, kept on this device.
#[derive(Serialize, Deserialize, Clone)]
struct Kept {
    on: bool,
    password: String,
    api_key: String,
}

fn kept_path(dir: &Path) -> PathBuf { dir.join("music").join("subsonic.json") }

/// What was kept: none when there is no file; a file that cannot be read is an
/// error, never "off" (and never written over)
fn read_kept_checked(dir: &Path) -> Result<Option<Kept>, String> {
    match commonty_storage::kept::read(&kept_path(dir)).map_err(|e| e.to_string())? {
        None => Ok(None),
        Some(b) => serde_json::from_slice(&b).map(Some).map_err(|e| format!("the server's login on this device does not read: {e}")),
    }
}

#[cfg(test)]
fn read_kept(dir: &Path) -> Option<Kept> { read_kept_checked(dir).ok().flatten() }

fn write_kept(dir: &Path, k: &Kept) -> Result<(), String> {
    use std::io::Write;
    let p = kept_path(dir);
    std::fs::create_dir_all(p.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("new");
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(&tmp).map_err(|e| e.to_string())?;
    f.write_all(&serde_json::to_vec(k).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}

/// How the server reaches the device: whether it is unlocked, and the bytes
/// and pictures of the open library.
pub(crate) trait Reach: Send + Sync {
    fn unlocked(&self) -> bool;
    fn range(&self, lib: &Music, track: &str, start: u64, len: u64) -> Result<(Vec<u8>, u64), String>;
    fn art(&self, lib: &Music, name: &str) -> Option<Vec<u8>>;
}

struct DeviceReach(tauri::AppHandle);
impl Reach for DeviceReach {
    fn unlocked(&self) -> bool {
        use tauri::Manager;
        self.0.state::<Device>().unlocked_here().is_ok()
    }
    fn range(&self, lib: &Music, track: &str, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
        use tauri::Manager;
        let d = self.0.state::<Device>();
        d.unlocked_here()?;
        lib.track_range(&Store(&d), track, Quality::Original, start, len)
    }
    fn art(&self, lib: &Music, name: &str) -> Option<Vec<u8>> {
        use tauri::Manager;
        if let Some(a) = lib.art_local(name) { return Some(a.to_vec()); }
        let d = self.0.state::<Device>();
        d.unlocked_here().ok()?;
        lib.art(&Store(&d), name).ok().map(|a| a.to_vec())
    }
}

/// What the server's `Library` stands on: the open library while unlocked,
/// and while locked only the files kept whole for the queue, each read with
/// its own key (T19).
pub(crate) struct Handle {
    reach: Arc<dyn Reach>,
    lib: Mutex<Option<Arc<RwLock<Music>>>>,
    // what a lock leaves: each queued file kept whole, and what it is, while
    // the player's queue is alive (one holder of the truth: the player)
    locked: Mutex<HashMap<String, (Arc<OfflineFile>, String)>>,
    alive: Mutex<Option<commonty_music_play::Alive>>,
}

impl Handle {
    pub(crate) fn new(reach: Arc<dyn Reach>) -> Arc<Handle> {
        Arc::new(Handle { reach, lib: Mutex::new(None), locked: Mutex::new(HashMap::new()), alive: Mutex::new(None) })
    }
    pub(crate) fn attach(&self, lib: Arc<RwLock<Music>>) {
        *self.lib.lock().unwrap_or_else(|e| e.into_inner()) = Some(lib);
        self.locked.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    /// Commonty locked: the library is let go; the queued tracks kept whole
    /// stay readable while the player's queue is `alive`, and no longer
    pub(crate) fn lock(&self, queued: &[String], alive: Option<commonty_music_play::Alive>) {
        let lib = self.lib.lock().unwrap_or_else(|e| e.into_inner()).take();
        *self.alive.lock().unwrap_or_else(|e| e.into_inner()) = alive;
        let mut kept = self.locked.lock().unwrap_or_else(|e| e.into_inner());
        kept.clear();
        if let Some(lib) = lib {
            let m = lib.read().unwrap_or_else(|e| e.into_inner());
            for id in queued {
                let (Some(f), Some(t)) = (m.offline_file(id, Quality::Original), m.track(id)) else { continue };
                kept.insert(id.clone(), (Arc::new(f), kind(t).1.to_string()));
            }
        }
    }
    /// A queued file kept whole, while the player's queue is alive; once it
    /// is not, every file and its key is let go
    fn kept(&self, id: &str) -> Option<(Arc<OfflineFile>, String)> {
        let mut kept = self.locked.lock().unwrap_or_else(|e| e.into_inner());
        if !self.alive.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|a| a.is()) {
            kept.clear();
            return None;
        }
        kept.get(id).cloned()
    }

    fn open(&self) -> Option<Arc<RwLock<Music>>> {
        if !self.reach.unlocked() { return None; }
        self.lib.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

fn kind(t: &Track) -> (&'static str, &'static str) {
    match (t.codec, t.container) {
        (Codec::Mp3, _) => ("mp3", "audio/mpeg"),
        (Codec::Flac, _) => ("flac", "audio/flac"),
        (Codec::Opus, _) => ("opus", "audio/ogg"),
        (Codec::Vorbis, _) => ("ogg", "audio/ogg"),
        (Codec::Aac, Container::Unknown) => ("aac", "audio/aac"), // with no container (tags/adts.rs)
        (Codec::Aac | Codec::Alac, _) => ("m4a", "audio/mp4"),
        (_, Container::Wav) => ("wav", "audio/wav"),
        (_, Container::Aiff) => ("aif", "audio/aiff"),
        _ => ("bin", "application/octet-stream"),
    }
}

impl Library for Handle {
    fn available(&self) -> bool { self.open().is_some() }

    fn may_stream_locked(&self, song: &str) -> bool {
        self.kept(song).is_some()
    }

    fn song(&self, id: &str) -> Option<Song> {
        if self.open().is_some() { return self.songs().into_iter().find(|s| s.id == id); }
        // locked: only what is queued and kept, with what a stream needs of it
        let (f, content_type) = self.kept(id)?;
        Some(Song {
            id: id.into(), title: String::new(), artist: String::new(), artist_id: String::new(), album: String::new(), album_id: String::new(),
            track: None, disc: None, year: None, genre: None, ms: 0, size: f.size(), content_type, suffix: String::new(), art: None, added: 0, starred: false,
        })
    }

    fn songs(&self) -> Vec<Song> {
        let Some(lib) = self.open() else { return Vec::new() };
        let m = lib.read().unwrap_or_else(|e| e.into_inner());
        let g = m.grouped();
        let mut artist: HashMap<&str, (&str, &str)> = HashMap::new();
        for a in g.artists.values() { for t in &a.tracks { artist.insert(t.as_str(), (a.key.as_str(), a.name.as_str())); } }
        let mut album: HashMap<String, (String, String)> = HashMap::new();
        for a in g.albums.values() { for t in &a.tracks { album.insert(t.clone(), (a.key.id(), a.title.clone())); } }
        m.tracks().map(|t| {
            let tags = t.tags();
            let (aid, aname) = artist.get(t.id.as_str()).copied().unwrap_or(("none", ""));
            let (alid, alname) = album.get(&t.id).cloned().unwrap_or_else(|| ("none".into(), String::new()));
            let (suffix, content_type) = kind(t);
            Song {
                id: t.id.clone(), title: tags.title.clone().unwrap_or_else(|| "Untitled".into()),
                artist: if aname.is_empty() { tags.artists.join(", ") } else { aname.to_string() }, artist_id: aid.to_string(),
                album: alname, album_id: alid, track: tags.track.map(u32::from), disc: tags.disc.map(u32::from), year: tags.year,
                genre: tags.genres.first().cloned(), ms: t.length_ms.unwrap_or(0), size: t.size,
                content_type: content_type.into(), suffix: suffix.into(), art: t.art.clone(), added: t.added,
                starred: m.marks("me").and_then(|k| k.items.get(&format!("t:{}", t.id))).is_some_and(|k| k.star),
            }
        }).collect()
    }

    fn playlists(&self) -> Vec<Playlist> {
        let Some(lib) = self.open() else { return Vec::new() };
        let m = lib.read().unwrap_or_else(|e| e.into_inner());
        m.playlists().map(|p| Playlist {
            id: p.id.clone(), name: p.name.clone(), changed: p.changed,
            songs: p.tracks.iter().filter(|t| t.space == m.space()).map(|t| t.id.clone()).collect(),
        }).collect()
    }

    fn read(&self, song: &str, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
        if let Some(lib) = self.open() {
            return self.reach.range(&lib.read().unwrap_or_else(|e| e.into_inner()), song, start, len);
        }
        // locked: only a file kept whole for the queue, from its own parts
        let (f, _) = self.kept(song).ok_or("locked")?;
        let total = f.size();
        if start >= total { return Ok((Vec::new(), total)); }
        let mut buf = vec![0u8; len.min(MOST_STREAM).min(total - start) as usize];
        let n = f.read_at(start, &mut buf).map_err(|e| e.to_string())?;
        buf.truncate(n);
        Ok((buf, total))
    }

    fn art(&self, name: &str) -> Option<(Vec<u8>, String)> {
        let lib = self.open()?;
        let bytes = self.reach.art(&lib.read().unwrap_or_else(|e| e.into_inner()), name)?;
        Some((bytes, "image/jpeg".into()))
    }
}

// ---- the running server -----------------------------------------------

struct Running {
    server: Server,
    handle: Arc<Handle>,
}

fn running() -> &'static Mutex<HashMap<PathBuf, Running>> {
    static R: OnceLock<Mutex<HashMap<PathBuf, Running>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

fn certificate(dir: &Path) -> Certificate {
    Certificate::new(dir, std::env::var_os("HOME").map(PathBuf::from))
}

fn start(dir: &Path, handle: &Arc<Handle>, k: &Kept) -> Result<Server, String> {
    if !commonty_loopback::SUPPORTED { return Err("the Subsonic server is not built for this system yet".into()); }
    let made = certificate(dir).ensure()?;
    let service = match kept::read_service(dir, SERVICE).filter(|s| s.valid()) {
        Some(s) => s,
        None => {
            let s = Service::new()?;
            kept::write_service(dir, SERVICE, &s)?;
            s
        }
    };
    let login = Login { user: USER.into(), password: k.password.clone(), api_key: Some(k.api_key.clone()) };
    Server::start(service, &made, EXTENSION_ORIGINS, Box::new(Subsonic::new(login, handle.clone())))
}

fn state_json(device: &Device) -> Value {
    let k = read_kept_checked(&device.dir);
    let unreadable = k.as_ref().err().cloned();
    let k = k.ok().flatten();
    let up = running().lock().unwrap_or_else(|e| e.into_inner()).get(&device.dir).map(|r| r.server.address());
    let mut v = json!({
        "supported": commonty_loopback::SUPPORTED,
        "on": up.is_some(),
        "trust": certificate(&device.dir).status(),
        "hasCertificate": kept::read_cert(&device.dir).is_some(),
    });
    // a login that cannot be read is said, not shown as off
    if let Some(why) = unreadable { v["unreadable"] = json!(why); }
    // the address and the login are shown only while it runs
    if let (Some(address), Some(k)) = (up, k) {
        v["address"] = json!(address);
        v["user"] = json!(USER);
        v["password"] = json!(k.password);
        v["apiKey"] = json!(k.api_key);
    }
    v
}

/// The server's own actions for the window (Settings, Music): turning it
/// on and replacing its login ask the PIN, as Hidden does.
pub(crate) fn act(device: &Device, app: &tauri::AppHandle, o: &Opened, action: &Value,
    pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String> {
    let handle_for = || -> Arc<Handle> {
        let mut all = running().lock().unwrap_or_else(|e| e.into_inner());
        match all.get(&device.dir) {
            Some(r) => r.handle.clone(),
            None => { drop(all.drain().next()); Handle::new(Arc::new(DeviceReach(app.clone()))) }
        }
    };
    match action["op"].as_str().unwrap_or("state") {
        "state" => Ok(state_json(device)),
        "enable" | "replace" => {
            device.ask_again(pin)?;
            let replace = action["op"] == "replace";
            let mut k = read_kept_checked(&device.dir)?.filter(|_| !replace).unwrap_or(Kept { on: true, password: new_secret(), api_key: new_secret() });
            k.on = true;
            // a replacement is a new address too: every client's access ends
            if replace { kept::forget_service(&device.dir, SERVICE)?; }
            // the old server is stopped before the new one takes its place
            running().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
            let handle = handle_for();
            handle.attach(o.lib.clone());
            let server = start(&device.dir, &handle, &k)?;
            write_kept(&device.dir, &k)?;
            running().lock().unwrap_or_else(|e| e.into_inner()).insert(device.dir.clone(), Running { server, handle });
            Ok(state_json(device))
        }
        "disable" => {
            running().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
            if let Some(mut k) = read_kept_checked(&device.dir)? { k.on = false; write_kept(&device.dir, &k)?; }
            Ok(state_json(device))
        }
        // the authority put in this device's trust stores: the one step the person takes
        "trust" => {
            device.ask_again(pin)?;
            certificate(&device.dir).trust()?;
            Ok(state_json(device))
        }
        _ => Err("no such Subsonic action".into()),
    }
}

/// Unlocked again (or first call): a server the person turned on runs, and
/// reads the open library.
pub(crate) fn resume(device: &Device, app: &tauri::AppHandle, o: &Opened) {
    let mut all = running().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = all.get(&device.dir) { r.handle.attach(o.lib.clone()); return; }
    // a login that cannot be read is not "off": the server stays down and the person is told in Settings
    let Some(k) = read_kept_checked(&device.dir).ok().flatten().filter(|k| k.on) else { return };
    let handle = Handle::new(Arc::new(DeviceReach(app.clone())));
    handle.attach(o.lib.clone());
    match start(&device.dir, &handle, &k) {
        Ok(server) => { all.insert(device.dir.clone(), Running { server, handle }); }
        Err(e) => eprintln!("music: the Subsonic server did not start: {e}"),
    }
}

/// Commonty locked: the server lets the library go; the queue's kept files stay.
pub(crate) fn locked(device: &Device, queued: &[String], alive: Option<commonty_music_play::Alive>) {
    if let Some(r) = running().lock().unwrap_or_else(|e| e.into_inner()).get(&device.dir) { r.handle.lock(queued, alive); }
}

/// No longer a member: no server streams anything, not even a queue
pub(crate) fn revoked() {
    for r in running().lock().unwrap_or_else(|e| e.into_inner()).values() { r.handle.lock(&[], None); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_loopback::http::Request;
    use commonty_loopback::server::{Ctx, Handler, State};
    use commonty_music_core::access::Library as Whose;
    use commonty_music_store::Blobs;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, Ordering};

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

    struct TestReach { mem: Arc<Mem>, unlocked: AtomicBool }
    impl Reach for TestReach {
        fn unlocked(&self) -> bool { self.unlocked.load(Ordering::SeqCst) }
        fn range(&self, lib: &Music, t: &str, s: u64, l: u64) -> Result<(Vec<u8>, u64), String> { lib.track_range(&*self.mem, t, Quality::Original, s, l) }
        fn art(&self, lib: &Music, n: &str) -> Option<Vec<u8>> { lib.art_local(n).map(|a| a.to_vec()) }
    }

    fn wav(seconds: u32, pitch: f64) -> Vec<u8> {
        let rate = 8000u32;
        let mut d = Vec::new();
        for i in 0..rate * seconds { d.extend_from_slice(&(((i as f64 * pitch).sin() * 8000.0) as i16).to_le_bytes()); }
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + d.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        for v in [16u32, 0x0001_0001, rate, rate * 2, 0x0010_0002] { w.extend_from_slice(&v.to_le_bytes()); }
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(d.len() as u32).to_le_bytes());
        w.extend_from_slice(&d);
        w
    }

    fn call(h: &Subsonic, path: &str, query: &str, range: Option<&str>) -> commonty_loopback::http::Response {
        let req = Request {
            method: "GET".into(), path: format!("/s/rest/{path}"), query: query.into(), close: false, body: vec![],
            headers: range.map(|r| vec![("range".to_string(), r.to_string())]).unwrap_or_default(),
        };
        h.handle(&req, &Ctx { state: State::Closed, path: format!("/rest/{path}"), base: String::new() })
    }

    // the library an app has, behind the Subsonic API, and what a lock leaves
    #[test]
    fn the_open_library_is_served_and_a_lock_leaves_only_the_queue_kept_whole() {
        let d = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("a.wav"), wav(4, 0.05)).unwrap();
        std::fs::write(src.path().join("b.wav"), wav(4, 0.09)).unwrap();
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], "me", Whose::Personal("me".into()), "me").unwrap()));
        let done = crate::music::import_files(&lib, &*mem, &crate::music::audio_files(&[src.path().to_path_buf()]), 100, &|_| {});
        assert_eq!(done.added.len(), 2, "{done:?}");
        // one of the two kept whole, as the smart cache keeps a queue
        {
            let mut m = lib.write().unwrap();
            let o = m.cache_start(&*mem, &done.added[0], Quality::Original, 1, 1 << 30, Default::default()).unwrap().unwrap();
            let mut i = 0;
            while !m.download_part(&*mem, &o, i).unwrap() { i += 1; }
        }
        let reach = Arc::new(TestReach { mem: mem.clone(), unlocked: AtomicBool::new(true) });
        let handle = Handle::new(reach.clone());
        handle.attach(lib.clone());
        let server = Subsonic::new(Login { user: USER.into(), password: "pw".into(), api_key: None }, handle.clone());
        let auth = "u=commonty&p=pw&f=json";
        let songs = call(&server, "search3", &format!("{auth}&query="), None);
        let v: Value = serde_json::from_slice(&songs.body).unwrap();
        let found = v["subsonic-response"]["searchResult3"]["song"].as_array().unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0]["contentType"], "audio/wav");
        let id = &done.added[0];
        let all = call(&server, "stream", &format!("u=commonty&p=pw&id={id}"), Some("bytes=40-139"));
        assert_eq!((all.status, all.body.len()), (206, 100));
        // the player, with a queue of the kept file, locked as the device is
        use commonty_music_play::{LockedQueue, NullOutput, OutFormat, Player};
        let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 1 });
        let p = Player::new(Box::new(out), 7).unwrap();
        let maker = crate::music::Maker { lib: lib.clone(), backend: Arc::new(crate::music::NoStorage), offline_only: true, ready: None };
        p.set_queue(LockedQueue::build(&maker, &[commonty_music_core::entry::TrackRef::new("me", id)]).unwrap(), 0).unwrap();
        p.pause();
        p.lock();
        // locked: the library is gone, the queued, kept file still streams, any other is refused
        reach.unlocked.store(false, Ordering::SeqCst);
        handle.lock(std::slice::from_ref(id), Some(p.alive()));
        assert_eq!(call(&server, "search3", auth, None).status, 401);
        let kept = call(&server, "stream", &format!("u=commonty&p=pw&id={id}"), Some("bytes=40-139"));
        assert_eq!((kept.status, kept.body.len()), (206, 100));
        assert_eq!(kept.body, all.body, "the same bytes from the kept parts");
        assert_eq!(call(&server, "stream", &format!("u=commonty&p=pw&id={}", done.added[1]), None).status, 401);
        // the queued file only to the client signed in with the server's login
        let stranger = call(&server, "stream", &format!("u=commonty&p=guess&id={id}"), Some("bytes=40-139"));
        assert!(stranger.status != 206 && stranger.body != all.body, "{}", stranger.status);
        // the player's queue plays out, locked: the server gives no more of it either
        p.play().unwrap();
        for _ in 0..400 {
            clock.run_ms(1000);
            if !p.status().playing { break; }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!p.status().playing && p.status().track.is_none(), "played out and cleared");
        assert_eq!(call(&server, "stream", &format!("u=commonty&p=pw&id={id}"), Some("bytes=40-139")).status, 401);
        // a day after the lock the same, paused or playing: a queue that never ends by itself
        // the clock at a real time (0 is a clock that cannot be read, which ends a locked queue)
        let at = 1_766_000_000_000u64;
        let now = Arc::new(std::sync::atomic::AtomicU64::new(at));
        let n = now.clone();
        let (out, _clock) = NullOutput::new(OutFormat { rate: 8000, channels: 1 });
        let q = Player::new(Box::new(out), 7).unwrap();
        q.set_clock(Arc::new(move || n.load(Ordering::SeqCst)));
        q.set_repeat(commonty_music_play::Repeat::All).unwrap();
        q.set_queue(LockedQueue::build(&maker, &[commonty_music_core::entry::TrackRef::new("me", id)]).unwrap(), 0).unwrap();
        handle.attach(lib.clone());
        q.lock();
        handle.lock(std::slice::from_ref(id), Some(q.alive()));
        now.store(at + commonty_music_play::LOCKED_MOST_MS - 1, Ordering::SeqCst);
        assert_eq!(call(&server, "stream", &format!("u=commonty&p=pw&id={id}"), Some("bytes=40-139")).status, 206);
        now.store(at + commonty_music_play::LOCKED_MOST_MS, Ordering::SeqCst);
        assert_eq!(call(&server, "stream", &format!("u=commonty&p=pw&id={id}"), Some("bytes=40-139")).status, 401);
        // not queued at all: nothing, even with the right login
        handle.lock(&[], Some(q.alive()));
        assert_eq!(call(&server, "stream", &format!("u=commonty&p=pw&id={id}"), None).status, 401);
    }

    #[test]
    fn what_the_login_keeps_is_private_to_its_owner_and_read_back() {
        let d = tempfile::tempdir().unwrap();
        assert!(read_kept(d.path()).is_none());
        write_kept(d.path(), &Kept { on: true, password: "a".into(), api_key: "b".into() }).unwrap();
        assert_eq!(read_kept(d.path()).map(|k| (k.on, k.password, k.api_key)), Some((true, "a".into(), "b".into())));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(kept_path(d.path())).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
