//! Movies in the app (docs/design/movies.md): the person's own library over
//! their storage (commonty-movies-store), the `movies` command for the
//! window, and the parts of the `photo:` scheme it reads pictures and video
//! bytes from ("/<token>/ma/<art>", "/<token>/mv/<video>"), served from
//! memory or this device's sealed copy so nothing waits on the network. The
//! page never holds a key or a path; it names titles and videos by their
//! random ids. TMDB is asked from here, with the title and year alone.
use crate::device::Device;
use commonty_movies_core::library::{self, Incoming, Kind, Planned};
use commonty_movies_core::meta::{self, Details};
use commonty_movies_core::progress::Place;
use commonty_movies_store::{Adding, Blobs, Mine, Movies};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// The library's space: for now the person's own (shared libraries come
/// with organisations' Movies things).
const SPACE: &str = "me";
const RECENT: usize = 12;

#[derive(Clone)]
struct Opened {
    lib: Arc<RwLock<Movies>>,
    token: String,
}
fn open() -> &'static Mutex<HashMap<PathBuf, Opened>> {
    static OPEN: OnceLock<Mutex<HashMap<PathBuf, Opened>>> = OnceLock::new();
    OPEN.get_or_init(Default::default)
}

/// What the Import screen picked and how far adding has got, per device.
#[derive(Default)]
struct Importing {
    files: Vec<(PathBuf, Incoming)>,
    plan: Vec<Planned>,
    done: usize,
    total: usize,
    bytes: u64,
    of: u64,
    current: String,
    errors: Vec<String>,
    running: bool,
}
fn importing() -> &'static Mutex<HashMap<PathBuf, Importing>> {
    static I: OnceLock<Mutex<HashMap<PathBuf, Importing>>> = OnceLock::new();
    I.get_or_init(Default::default)
}

/// Forget the open library and what Import held (the device locked).
pub(crate) fn forget(device: &Device) {
    crate::movies_convert::forget();
    open().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
    importing().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
}

struct Store<'a>(&'a Device);
impl Blobs for Store<'_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.with_client(|c| c.get(name).map_err(|e| e.to_string())) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.with_client_mut(|c| c.put(name, bytes).map(|_| ()).map_err(|e| e.to_string())) }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.with_client_mut(|c| c.delete(name).map_err(|e| e.to_string())) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        self.0.with_client(|c| Ok(c.list().into_iter().filter(|l| l.name.starts_with(prefix))
            .map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect()))
    }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        self.0.with_client_mut(|c| c.put_reader(name, r).map(|_| ()).map_err(|e| e.to_string()))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        use std::io::{Read, Seek, SeekFrom};
        self.0.with_client(|c| {
            let mut r = c.reader(name).map_err(|e| e.to_string())?;
            r.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            r.take(len).read_to_end(&mut out).map_err(|e| e.to_string())?;
            Ok(out)
        })
    }
    fn age(&self) -> Option<i64> {
        let synced = self.0.inner().synced;
        (synced > 0).then(|| crate::device::now().saturating_sub(synced) as i64)
    }
}

fn opened(device: &Device) -> Result<Opened, String> {
    if let Some(o) = open().lock().unwrap_or_else(|e| e.into_inner()).get(&device.dir) { return Ok(o.clone()); }
    let dir = device.dir.join("movies");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // this device's cache key, sealed to its device key; the account's
    // fingerprint key, the same on every device of the account
    let (key, fp_key) = device.with_client(|c| {
        let device_key = c.device_key();
        let sealed = dir.join("key.sealed");
        let key: [u8; 32] = match std::fs::read(&sealed) {
            Ok(b) => device_key.unseal(&b).map_err(|e| e.to_string())?.try_into().map_err(|_| "a damaged movies key")?,
            Err(_) => {
                let k: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
                let s = commonty_storage::keys::seal_to(&device_key.seal_public(), &k).map_err(|e| e.to_string())?;
                commonty_storage::boxes::atomic_write(&dir, "key.sealed", &s, None).map_err(|e| e.to_string())?;
                k
            }
        };
        let gen0 = c.ring().gen(0).map_err(|e| e.to_string())?;
        Ok((key, blake3::derive_key("commonty movies fingerprint v1", &gen0.data)))
    })?;
    let lib = Arc::new(RwLock::new(Movies::open(&dir.join("cache"), key, fp_key, SPACE)?));
    let token = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let o = Opened { lib, token };
    open().lock().unwrap_or_else(|e| e.into_inner()).insert(device.dir.clone(), o.clone());
    Ok(o)
}

fn id_of<'a>(v: &'a Value, k: &str) -> Result<&'a str, String> {
    v[k].as_str().filter(|s| commonty_movies_core::progress::ok_id(s)).ok_or_else(|| format!("say which {k}"))
}

/// The device's own name, for "stopped on the app on Linux".
fn this_device() -> String {
    let os = if cfg!(target_os = "android") { "Android" } else if cfg!(windows) { "Windows" } else if cfg!(target_os = "macos") { "a Mac" } else { "Linux" };
    format!("the app on {os}")
}

/// A title as the screens draw it: what TMDB said while it may be shown,
/// else ours.
fn title_json(m: &Movies, t: &library::Title, now: i64) -> Value {
    let found = meta::shown(m.details(&t.id), now);
    let lib = m.library();
    let count = lib.videos_of(&t.id).count();
    json!({
        "id": t.id, "kind": t.kind, "name": found.map_or(t.name.as_str(), |f| f.title.as_str()), "year": found.and_then(|f| f.year).or(t.year),
        "overview": found.map_or("", |f| f.overview.as_str()), "poster": found.and_then(|f| f.poster.clone()), "backdrop": found.and_then(|f| f.backdrop.clone()),
        "still": t.still, "count": count, "added": lib.videos_of(&t.id).map(|v| v.added).max().unwrap_or(t.added),
        "rating": m.records().get(&t.id).and_then(|r| r.rating), "listed": m.records().get(&t.id).is_some_and(|r| r.listed),
        "size": lib.videos_of(&t.id).map(|v| v.size).sum::<u64>(),
    })
}

fn place_json(p: Option<&Place>) -> Value {
    p.map_or(Value::Null, |p| json!({ "at": p.at, "of": p.of, "when": p.when, "device": p.device, "done": p.done, "started": p.started() }))
}

fn video_json(m: &Movies, v: &library::Video, now: i64) -> Value {
    let rec = m.records().get(&v.title);
    let ep = v.season.zip(v.episode).and_then(|(s, e)| meta::shown(m.details(&v.title), now)?.seasons.get(&s)?.get(&e).cloned());
    json!({ "id": v.id, "title": v.title, "season": v.season, "episode": v.episode, "size": v.size,
        "name": ep.as_ref().map_or(v.parsed.episode_title.as_str(), |e| e.name.as_str()), "file": v.name,
        "overview": ep.as_ref().map_or("", |e| e.overview.as_str()), "runtime": ep.as_ref().and_then(|e| e.runtime),
        "still": ep.and_then(|e| e.still), "place": place_json(rec.and_then(|r| r.places.get(&v.id))),
        // its length and what MediaSource would be asked for it, as read at import
        "ms": (v.duration_ms > 0).then_some(v.duration_ms), "container": v.container,
        "mime": commonty_movies_core::probe::mime(&v.tracks, v.container == "webm"),
        "subs": v.subtitles.iter().map(|(lang, _)| lang).collect::<Vec<_>>(),
        // picture subtitles inside the file, burned in by a converter
        "burn": v.tracks.iter().filter(|t| t.kind == "text").enumerate()
            .filter(|(_, t)| commonty_movies_core::subtitles::is_image(&t.codec)).map(|(i, t)| json!({ "n": i, "lang": t.language })).collect::<Vec<_>>() })
}

/// The library's first screen in one call, from this device alone.
fn home(m: &Movies, token: &str, now: i64, converts: bool) -> Value {
    let lib = m.library();
    let titles: serde_json::Map<String, Value> = lib.titles().map(|t| (t.id.clone(), title_json(m, t, now))).collect();
    let continuing: Vec<Value> = lib.continuing(m.records()).iter().map(|s| json!({ "title": s.title.id, "video": s.video.map(|v| video_json(m, v, now)) })).collect();
    let next: serde_json::Map<String, Value> = lib.shows().iter().filter_map(|s| lib.next_episode(&s.id, &m.records().get(&s.id).map(|r| r.places.clone()).unwrap_or_default()).map(|v| (s.id.clone(), video_json(m, v, now)))).collect();
    let films: serde_json::Map<String, Value> = lib.films().iter().filter_map(|f| lib.film_file(&f.id).map(|v| (f.id.clone(), video_json(m, v, now)))).collect();
    json!({
        "token": token, "titles": titles, "continuing": continuing,
        "recent": lib.recent(RECENT).iter().map(|t| &t.id).collect::<Vec<_>>(),
        "shows": lib.shows().iter().map(|t| &t.id).collect::<Vec<_>>(),
        "films": lib.films().iter().map(|t| &t.id).collect::<Vec<_>>(),
        "listed": commonty_movies_core::progress::listed(m.records()),
        "next": next, "film": films,
        "credit": meta::credit(lib.titles().filter_map(|t| m.details(&t.id)), now),
        "converts": converts,
        "subtitles": { "language": m.prefs().language, "size": m.prefs().size },
        "downloads": { "autoRemove": m.prefs().auto_remove, "ahead": m.prefs().ahead,
            "videos": m.downloads().iter().map(|(v, d)| (v.clone(), json!(d.done))).collect::<serde_json::Map<String, Value>>() },
    })
}

impl Device {
    pub(crate) fn movies_unlocked(&self) -> Result<(), String> { self.with_client(|_| Ok(())) }

    pub fn movies(&self, action: &Value) -> Result<Value, String> {
        self.movies_unlocked()?;
        let o = opened(self)?;
        let b = Store(self);
        let mine = Mine(&b);
        let now = crate::device::now() as i64;
        let what = action["do"].as_str().ok_or("say what to do")?;
        match what {
            "open" => Ok(home(&o.lib.read().unwrap_or_else(|e| e.into_inner()), &o.token, now, self.movies_converts(false))),
            "refresh" => {
                o.lib.write().unwrap_or_else(|e| e.into_inner()).refresh(&b, &mine)?;
                o.lib.read().unwrap_or_else(|e| e.into_inner()).fetch_art(&b);
                // videos added before tracks were read at import
                let found = o.lib.read().unwrap_or_else(|e| e.into_inner()).probe_unread(&b, 20);
                let _ = o.lib.write().unwrap_or_else(|e| e.into_inner()).set_probed(&b, found);
                let converts = self.movies_converts(true);
                Ok(home(&o.lib.read().unwrap_or_else(|e| e.into_inner()), &o.token, now, converts))
            }
            "title" => {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                let id = id_of(action, "id")?;
                let t = m.library().titles.get(id).filter(|t| t.trashed.is_none()).ok_or("no such title")?;
                let places = m.records().get(id).map(|r| r.places.clone()).unwrap_or_default();
                let lib = m.library();
                let (videos, next) = match t.kind {
                    Kind::Show => (lib.episodes(id), lib.next_episode(id, &places)),
                    Kind::Film => (lib.videos_of(id).collect(), lib.film_file(id)),
                };
                Ok(json!({ "title": title_json(&m, t, now), "seasons": lib.seasons(id),
                    "videos": videos.iter().map(|v| video_json(&m, v, now)).collect::<Vec<_>>(), "next": next.map(|v| &v.id) }))
            }
            "subtitle" => {
                let n = action["n"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("say which subtitle")?;
                let (lang, vtt) = o.lib.read().unwrap_or_else(|e| e.into_inner()).subtitle(&b, id_of(action, "video")?, n)?;
                Ok(json!({ "lang": lang, "vtt": vtt }))
            }
            "downloadRemove" => {
                o.lib.write().unwrap_or_else(|e| e.into_inner()).download_remove(id_of(action, "video")?)?;
                Ok(json!({ "ok": true }))
            }
            "downloads" => {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                let going = downloading().lock().unwrap_or_else(|e| e.into_inner()).clone();
                Ok(json!({ "bytes": m.downloaded_bytes(), "videos": m.downloads().iter().map(|(v, d)| json!({ "video": v, "done": d.done, "size": d.size,
                    "got": going.get(v).copied() })).collect::<Vec<_>>() }))
            }
            "prefs" => {
                let was = o.lib.read().unwrap_or_else(|e| e.into_inner()).prefs().clone();
                let p = commonty_movies_store::Prefs {
                    language: action["language"].as_str().map_or(was.language, str::to_string),
                    size: action["size"].as_str().map_or(was.size, str::to_string),
                    auto_remove: action["autoRemove"].as_bool().unwrap_or(was.auto_remove),
                    ahead: action["ahead"].as_u64().map_or(was.ahead, |a| a.min(20) as u8),
                };
                o.lib.write().unwrap_or_else(|e| e.into_inner()).set_prefs(&mine, p)?;
                Ok(json!({ "ok": true }))
            }
            "place" => {
                let v = id_of(action, "video")?;
                let at = action["at"].as_u64().and_then(|x| u32::try_from(x).ok()).ok_or("say where")?;
                let of = action["of"].as_u64().and_then(|x| u32::try_from(x).ok());
                let store = action["store"].as_bool().unwrap_or(false);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).set_place(&mine, v, Place::new(at, of, now, &this_device()), store)?;
                // watched to the end, with auto-remove: its download goes, and
                // the window asks for the next episodes
                let want = if store && o.lib.read().unwrap_or_else(|e| e.into_inner()).prefs().auto_remove {
                    o.lib.write().unwrap_or_else(|e| e.into_inner()).download_rounds()?
                } else { Vec::new() };
                Ok(json!({ "ok": true, "download": want }))
            }
            "rate" => {
                let stars = action["stars"].as_u64().and_then(|s| u8::try_from(s).ok());
                o.lib.write().unwrap_or_else(|e| e.into_inner()).rate(&mine, id_of(action, "id")?, stars, now)?;
                Ok(json!({ "ok": true }))
            }
            "list" => {
                o.lib.write().unwrap_or_else(|e| e.into_inner()).list(&mine, id_of(action, "id")?, action["on"].as_bool().unwrap_or(true), now)?;
                Ok(json!({ "ok": true }))
            }
            "trash" => { o.lib.write().unwrap_or_else(|e| e.into_inner()).trash(&b, id_of(action, "id")?, now)?; Ok(json!({ "ok": true })) }
            "restore" => { o.lib.write().unwrap_or_else(|e| e.into_inner()).restore(&b, id_of(action, "id")?)?; Ok(json!({ "ok": true })) }
            "rename" => {
                let name = action["name"].as_str().map(str::trim).filter(|n| !n.is_empty() && n.len() < 200).ok_or("say the name")?.to_string();
                let year = action["year"].as_u64().and_then(|y| u32::try_from(y).ok());
                let unmatched = action["unmatched"].as_bool().unwrap_or(false);
                let id = id_of(action, "id")?.to_string();
                let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                m.change_title(&b, &id, |t| { t.name = name; t.year = year; t.unmatched = unmatched; t.tmdb = None; })?;
                // asked again with the new name
                m.set_details(&b, &id, Details { looked: 0, found: None })?;
                Ok(json!({ "ok": true }))
            }
            "still" => {
                // a frame the window took from the film, for a title TMDB does not know
                let id = id_of(action, "id")?.to_string();
                let jpeg = action["jpeg"].as_array().ok_or("no picture")?.iter().filter_map(|x| x.as_u64().and_then(|x| u8::try_from(x).ok())).collect::<Vec<u8>>();
                if jpeg.len() < 4 || jpeg[..3] != [0xFF, 0xD8, 0xFF] || jpeg.len() > 2 << 20 { return Err("not a picture".into()); }
                let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                let name = m.put_art(&b, &format!("still {id}"), &jpeg)?;
                m.change_title(&b, &id, |t| t.still = Some(name))?;
                Ok(json!({ "ok": true }))
            }
            "importState" => Ok(self.movies_import_state()),
            _ => Err("not a Movies request".into()),
        }
    }

    /// The opening bytes of these videos (from where each stopped), kept on
    /// this device ahead of Play (slow: called off the window's call).
    pub(crate) fn movies_warm(&self, action: &Value) {
        let Ok(o) = opened(self) else { return };
        let b = Store(self);
        for w in action["videos"].as_array().into_iter().flatten().take(16) {
            if self.movies_unlocked().is_err() { return; }
            let Some(v) = w["id"].as_str() else { continue };
            let from = w["from"].as_u64().unwrap_or(0);
            let _ = o.lib.read().unwrap_or_else(|e| e.into_inner()).warm(&b, v, from);
        }
    }

    /// A picture or part of a video for the `photo:` scheme, under this
    /// opening's token: "/<token>/ma/<art>" or "/<token>/mv/<video>".
    pub(crate) fn movie_art(&self, path: &str) -> Result<Vec<u8>, String> {
        self.movies_unlocked()?;
        let mut parts = path.trim_start_matches('/').splitn(3, '/');
        let o = opened(self)?;
        if parts.next() != Some(o.token.as_str()) || parts.next() != Some("ma") { return Err("no such picture".into()); }
        let name = parts.next().unwrap_or_default();
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        m.art_local(name).map_or_else(|| m.art(&Store(self), name).map(|a| a.to_vec()), |a| Ok(a.to_vec()))
    }

    pub(crate) fn movie_bytes(&self, path: &str, start: u64, len: u64) -> Result<crate::photos::Played, String> {
        self.movies_unlocked()?;
        let mut parts = path.trim_start_matches('/').splitn(3, '/');
        let o = opened(self)?;
        if parts.next() != Some(o.token.as_str()) || parts.next() != Some("mv") { return Err("no such video".into()); }
        let v = parts.next().unwrap_or_default();
        let (bytes, total) = o.lib.read().unwrap_or_else(|e| e.into_inner()).video_range(&Store(self), v, start, len)?;
        if bytes.is_empty() { return Err("nothing there".into()); }
        Ok(crate::photos::Played { bytes, start, total, keep: true })
    }

    /// A video's length in bytes and container, and a range of it, for converting here.
    /// What is copied rather than encoded for `video` ("all": its video and
    /// sound, "video": its video, the sound made AAC), with the MediaSource
    /// type of the result; None to convert it whole.
    pub(crate) fn movie_copy(&self, video: &str, how: Option<&str>) -> Option<(commonty_movies_convert::plan::Copy, String)> {
        let audio = match how? { "all" => true, "video" => false, _ => return None };
        let o = opened(self).ok()?;
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        let v = m.library().videos.get(video)?;
        let picture = v.tracks.iter().find(|t| t.kind == "video")?;
        let mut tracks = vec![picture.clone()];
        let sound = v.tracks.iter().find(|t| t.kind == "audio");
        match (sound, audio) {
            (Some(s), true) => tracks.push(s.clone()),
            (Some(_), false) => tracks.push(library::Track { kind: "audio".into(), codec: "mp4a.40.2".into(), ..Default::default() }),
            (None, _) => {}
        }
        let mime = commonty_movies_core::probe::mime(&tracks, false)?;
        let hevc = picture.codec.starts_with("hvc1") || picture.codec.starts_with("hev1");
        Some((commonty_movies_convert::plan::Copy { video: true, audio: audio && sound.is_some(), hevc }, mime))
    }

    /// The video's stored object: its name, the header before the video,
    /// the video's length and container (for a box converting it).
    pub(crate) fn movie_stored(&self, video: &str) -> Result<(String, u64, u64, String), String> {
        opened(self)?.lib.read().unwrap_or_else(|e| e.into_inner()).stored(video)
    }
    pub(crate) fn movie_file(&self, video: &str) -> Result<(u64, String), String> {
        opened(self)?.lib.read().unwrap_or_else(|e| e.into_inner()).library().videos.get(video).map(|v| (v.size, v.container.clone())).ok_or_else(|| "no such video".into())
    }
    pub(crate) fn movie_range(&self, video: &str, at: u64, len: u64) -> Result<Vec<u8>, String> {
        self.movies_unlocked()?;
        let o = opened(self)?;
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        Ok(m.video_range(&Store(self), video, at, len)?.0)
    }
    pub(crate) fn movies_token(&self) -> Result<String, String> { Ok(opened(self)?.token) }

    /// Files and folders the person picked, read for the Import screen:
    /// parsed and grouped here; the window sees names, never paths.
    pub(crate) fn movies_import_picked(&self, picked: Vec<PathBuf>, show: bool) -> Result<Value, String> {
        self.movies_unlocked()?;
        let mut files = Vec::new();
        for p in picked {
            let base = p.parent().map(PathBuf::from).unwrap_or_default();
            walk(&base, &p, 0, &mut files);
        }
        let incoming: Vec<Incoming> = files.iter().map(|(_, i)| i.clone()).collect();
        let plan = library::plan(&incoming, show);
        let mut all = importing().lock().unwrap_or_else(|e| e.into_inner());
        let st = all.entry(self.dir.clone()).or_default();
        if st.running { return Err("an import is still adding files".into()); }
        *st = Importing { files, plan, ..Default::default() };
        drop(all);
        Ok(self.movies_import_state())
    }

    pub(crate) fn movies_import_state(&self) -> Value {
        let all = importing().lock().unwrap_or_else(|e| e.into_inner());
        let Some(st) = all.get(&self.dir) else { return json!({ "plan": [], "running": false }) };
        let plan: Vec<Value> = st.plan.iter().enumerate().map(|(i, t)| json!({ "at": i, "kind": t.kind, "name": t.name, "year": t.year,
            "files": t.files.iter().zip(&t.parsed).map(|(f, p)| json!({ "name": st.files[*f].1.name, "season": p.season, "episode": p.episode })).collect::<Vec<_>>() })).collect();
        json!({ "plan": plan, "running": st.running, "done": st.done, "total": st.total, "bytes": st.bytes, "of": st.of, "current": st.current, "errors": st.errors })
    }

    /// Add what the screen settled on: `titles` [{ at, name, year, kind, skip }].
    /// Runs on its own thread; the screen reads `importState`.
    pub(crate) fn movies_import_run(&self, action: &Value) -> Result<(), String> {
        self.movies_unlocked()?;
        let jobs = {
            let mut all = importing().lock().unwrap_or_else(|e| e.into_inner());
            let st = all.get_mut(&self.dir).ok_or("pick files first")?;
            if st.running { return Err("already adding".into()); }
            let mut jobs = Vec::new();
            for e in action["titles"].as_array().into_iter().flatten() {
                let Some(t) = e["at"].as_u64().and_then(|i| st.plan.get(i as usize)) else { continue };
                if e["skip"].as_bool() == Some(true) { continue; }
                let name = e["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&t.name).to_string();
                let year = e["year"].as_u64().and_then(|y| u32::try_from(y).ok()).or(t.year);
                for (f, p) in t.files.iter().zip(&t.parsed) { jobs.push((t.kind, name.clone(), year, st.files[*f].0.clone(), p.clone())); }
            }
            st.running = true;
            st.total = jobs.len();
            st.done = 0;
            st.of = jobs.iter().map(|j| std::fs::metadata(&j.3).map_or(0, |m| m.len())).sum();
            st.bytes = 0;
            st.errors.clear();
            jobs
        };
        let o = opened(self)?;
        let b = Store(self);
        let now = crate::device::now() as i64;
        for (kind, name, year, path, parsed) in jobs {
            let file = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
            self.movies_import_note(|st| st.current = file.clone());
            let res = (|| {
                let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                let title = m.title_for(&b, kind, &name, year, now)?;
                let p = path.clone();
                let opener = move || -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::BufReader::new(std::fs::File::open(&p)?))) };
                let container = file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
                // its length and tracks, from its index alone (probe.rs)
                let local = LocalFile::open(&path);
                let found = local.as_ref().and_then(|f| commonty_movies_core::probe::probe(&container, f)).unwrap_or_default();
                // its subtitles: sidecar files beside it, and a Matroska file's text tracks
                let mut subtitles = sidecars(&path);
                if matches!(container.as_str(), "mkv" | "webm") {
                    if let Some(f) = &local {
                        for t in commonty_movies_core::subtitles::mkv_text(f) {
                            if !t.cues.is_empty() { subtitles.push((t.language, commonty_movies_core::subtitles::vtt(&t.cues))); }
                        }
                    }
                }
                let adding = Adding { name: file.clone(), size, parsed, kind, title: name.clone(), year, container, tracks: found.tracks, duration_ms: found.duration_ms, subtitles };
                let ms = adding.duration_ms;
                m.add_file(&b, &opener, adding, &title, now)?;
                let wants_still = m.library().titles.get(&title).is_some_and(|t| t.still.is_none());
                drop(m);
                // a still from its own frames, for a title with no picture yet
                // (a tenth of the way in, not past five minutes), where this
                // computer can decode it, made with the library unlocked;
                // else a minute into its first playing
                if wants_still {
                    if let Some(jpeg) = local.as_ref().and_then(|f| crate::movies_convert::still_of(f, &container_of(&file), ms)) {
                        let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                        if m.library().titles.get(&title).is_some_and(|t| t.still.is_none()) {
                            let name = m.put_art(&b, &format!("still {title}"), &jpeg)?;
                            m.change_title(&b, &title, |t| t.still = Some(name))?;
                        }
                    }
                }
                Ok::<_, String>(())
            })();
            self.movies_import_note(|st| {
                st.done += 1;
                st.bytes += size;
                if let Err(e) = &res { st.errors.push(format!("{file}: {e}")); }
            });
        }
        self.movies_import_note(|st| { st.running = false; st.current.clear(); });
        self.movies_lookup();
        Ok(())
    }

    fn movies_import_note(&self, f: impl FnOnce(&mut Importing)) {
        if let Some(st) = importing().lock().unwrap_or_else(|e| e.into_inner()).get_mut(&self.dir) { f(st); }
    }

    /// Ask TMDB about every title due (movies.md, Metadata): the title and
    /// year only, from this device, with the fleet's read token (from the
    /// users Worker). Pictures
    /// are kept in the library. Nothing is asked without a token.
    pub(crate) fn movies_lookup(&self) {
        let Some(key) = self.tmdb_token() else { return };
        let Ok(o) = opened(self) else { return };
        let b = Store(self);
        let now = crate::device::now() as i64;
        let due: Vec<(String, Kind, String, Option<u32>)> = o.lib.read().unwrap_or_else(|e| e.into_inner()).due(now).iter().map(|t| (t.id.clone(), t.kind, t.name.clone(), t.year)).collect();
        for (id, kind, name, year) in due {
            if self.movies_unlocked().is_err() { return; }
            let body = match get_json(&meta::search(kind, &name, year), &key) {
                Ok(b) => b,
                // the token was changed at the users Worker: asked again next time
                Err(e) if e == REFUSED => { self.forget_tmdb_token(); return; }
                Err(_) => continue,
            };
            let mut d = Details { looked: now, found: None };
            if let Some(hit) = meta::first_hit(kind, &body, year) {
                let mut f = hit.found;
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                // the sizes they are drawn at: cards and the ribbon, the hero
                f.poster = hit.poster_path.as_deref().and_then(|p| meta::image(p, "w780")).and_then(|u| get_bytes(&u).ok()).and_then(|j| m.put_art(&b, &format!("poster {id}"), &j).ok());
                f.backdrop = hit.backdrop_path.as_deref().and_then(|p| meta::image(p, "w1280")).and_then(|u| get_bytes(&u).ok()).and_then(|j| m.put_art(&b, &format!("backdrop {id}"), &j).ok());
                drop(m);
                if kind == Kind::Show {
                    let seasons = o.lib.read().unwrap_or_else(|e| e.into_inner()).library().seasons(&id);
                    for s in seasons {
                        let Ok(sb) = get_json(&meta::season(f.tmdb, s), &key) else { continue };
                        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                        let eps = meta::episodes(&sb).into_iter().map(|(n, (mut e, still))| {
                            e.still = still.as_deref().and_then(|p| meta::image(p, "w300")).and_then(|u| get_bytes(&u).ok()).and_then(|j| m.put_art(&b, &format!("still {id} {s}x{n}"), &j).ok());
                            (n, e)
                        }).collect();
                        f.seasons.insert(s, eps);
                    }
                }
                d.found = Some(f);
            }
            let _ = o.lib.write().unwrap_or_else(|e| e.into_inner()).set_details(&b, &id, d);
        }
    }
}

// files under a picked path, at most a few folders deep, with the folders
// between the picked path's parent and each file
fn walk(base: &std::path::Path, p: &std::path::Path, depth: usize, files: &mut Vec<(PathBuf, Incoming)>) {
    if depth > 4 || files.len() > 5000 { return; }
    if p.is_dir() {
        let Ok(rd) = std::fs::read_dir(p) else { return };
        let mut kids: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        kids.sort();
        for k in kids { walk(base, &k, depth + 1, files); }
        return;
    }
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if !library::is_video(&name) { return; }
    let folders = p.parent().and_then(|d| d.strip_prefix(base).ok()).map(|r| r.iter().map(|c| c.to_string_lossy().to_string()).collect()).unwrap_or_default();
    files.push((p.to_path_buf(), Incoming { folders, name }));
}

const TMDB_SEALED: &str = "tmdb.sealed";
const REFUSED: &str = "TMDB refused the token";

impl Device {
    /// The fleet's TMDB read token: the users Worker hands it to a signed-in
    /// device (movies.md, Metadata), which keeps it sealed to its own key and
    /// asks TMDB itself, so no Worker or box sees a title.
    fn tmdb_token(&self) -> Option<String> {
        let dir = self.dir.join("movies");
        let key = self.with_client(|c| Ok(c.device_key())).ok()?;
        if let Some(t) = std::fs::read(dir.join(TMDB_SEALED)).ok().and_then(|b| key.unseal(&b).ok()).and_then(|t| String::from_utf8(t).ok()) {
            return Some(t);
        }
        let b = self.bound().filter(|b| !b.joining)?;
        let account = b.key()?;
        let t = match self.users().and_then(|u| u.tmdb_token(&account, &crate::signin::Speak(key.as_ref()), crate::device::now())) {
            Ok(t) => t?,
            Err(e) => { eprintln!("movies: no TMDB token from the users service: {e}"); return None; }
        };
        let sealed = commonty_storage::keys::seal_to(&key.seal_public(), t.as_bytes()).ok()?;
        std::fs::create_dir_all(&dir).ok()?;
        commonty_storage::boxes::atomic_write(&dir, TMDB_SEALED, &sealed, None).ok()?;
        Some(t)
    }

    fn forget_tmdb_token(&self) {
        let _ = std::fs::remove_file(self.dir.join("movies").join(TMDB_SEALED));
    }
}

// videos downloading now, and the parts each has
fn downloading() -> &'static Mutex<HashMap<String, u64>> {
    static D: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    D.get_or_init(Default::default)
}

impl Device {
    /// Keep a video on this device (movies.md, Downloads): the phone-friendly
    /// copy on a phone when there is one, else the original, in parts sealed
    /// under the device's own key, within a quarter of the free space (the
    /// oldest watched downloads make room). A download stopped part-way goes
    /// on from its last part.
    pub(crate) fn movies_download(&self, action: &Value) {
        let Some(video) = action["video"].as_str().filter(|v| commonty_movies_core::progress::ok_id(v)).map(str::to_string) else { return };
        if downloading().lock().unwrap_or_else(|e| e.into_inner()).insert(video.clone(), 0).is_some() { return; }
        let res = (|| -> Result<(), String> {
            let o = opened(self)?;
            let b = Store(self);
            let phone = cfg!(any(target_os = "android", target_os = "ios"));
            let (size, held) = {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                (m.library().videos.get(&video).ok_or("no such video")?.size, m.downloaded_bytes())
            };
            let free = commonty_storage::boxes::disk_space(&self.dir).map(|f| f.0).unwrap_or(u64::MAX / 4);
            let limit = (free + held) / 4;
            if !o.lib.write().unwrap_or_else(|e| e.into_inner()).download_room(size, limit)? {
                return Err("not enough room on this device".into());
            }
            o.lib.write().unwrap_or_else(|e| e.into_inner()).download_start(&video, phone, crate::device::now() as i64)?;
            let mut i = 0;
            loop {
                self.movies_unlocked()?;
                if !o.lib.read().unwrap_or_else(|e| e.into_inner()).downloads().contains_key(&video) { return Ok(()); }
                let last = o.lib.read().unwrap_or_else(|e| e.into_inner()).download_part(&b, &video, i)?;
                i += 1;
                downloading().lock().unwrap_or_else(|e| e.into_inner()).insert(video.clone(), i);
                if last { break; }
            }
            let done = o.lib.write().unwrap_or_else(|e| e.into_inner()).download_done(&video);
            done
        })();
        downloading().lock().unwrap_or_else(|e| e.into_inner()).remove(&video);
        if let Err(e) = res { eprintln!("movies: a download stopped: {e}"); }
    }
}

fn container_of(file: &str) -> String { file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default() }

// the subtitle files beside a video ("Film.en.srt", "Film.vtt"), as WebVTT
fn sidecars(video: &std::path::Path) -> Vec<(String, String)> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem().map(|s| s.to_string_lossy().to_string())) else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    names.into_iter().take(10_000)
        .filter_map(|n| library::sidecar(&n).filter(|(s, _)| *s == stem).map(|(_, lang)| (n, lang)))
        .filter_map(|(n, lang)| {
            let p = dir.join(&n);
            if std::fs::metadata(&p).ok()?.len() > commonty_movies_core::subtitles::MOST_FILE as u64 { return None; }
            let cues = commonty_movies_core::subtitles::parse_text(&std::fs::read(&p).ok()?);
            (!cues.is_empty()).then(|| (lang, commonty_movies_core::subtitles::vtt(&cues)))
        })
        .take(16)
        .collect()
}

// a file picked for import, read by range for its index
pub(crate) struct LocalFile(std::fs::File, u64);
impl LocalFile {
    fn open(p: &std::path::Path) -> Option<LocalFile> {
        let f = std::fs::File::open(p).ok()?;
        let n = f.metadata().ok()?.len();
        Some(LocalFile(f, n))
    }
    pub(crate) fn try_clone(&self) -> Option<LocalFile> { Some(LocalFile(self.0.try_clone().ok()?, self.1)) }
}
impl commonty_movies_core::probe::At for LocalFile {
    fn size(&self) -> u64 { self.1 }
    fn read_at(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = &self.0;
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut out = Vec::with_capacity(len.min(1 << 20));
        f.take(len as u64).read_to_end(&mut out).ok()?;
        Some(out)
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(20))).build().into()
}

fn get_json(url: &str, key: &str) -> Result<Value, String> {
    let (url, auth) = meta::with_key(url, key);
    let mut req = agent().get(&url);
    if let Some(a) = auth { req = req.header("authorization", &a); }
    let b = req.call().map_err(|e| match e { ureq::Error::StatusCode(401) => REFUSED.to_string(), e => e.to_string() })?.body_mut().with_config().limit(2 << 20).read_to_vec().map_err(|e| e.to_string())?;
    serde_json::from_slice(&b).map_err(|e| e.to_string())
}

fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let b = agent().get(url).call().map_err(|e| e.to_string())?.body_mut().with_config().limit(8 << 20).read_to_vec().map_err(|e| e.to_string())?;
    if b.len() < 3 || b[..3] != [0xFF, 0xD8, 0xFF] { return Err("not a JPEG".into()); }
    Ok(b)
}
