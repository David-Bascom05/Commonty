//! Movies in the app (docs/design/movies.md): the person's own library over
//! their storage (commonty-movies-store), the `movies` command for the
//! window, and the parts of the `photo:` scheme it reads pictures and video
//! bytes from ("/<token>/ma/<art>", "/<token>/mv/<video>"), served from
//! memory or this device's sealed copy so nothing waits on the network. The
//! page never holds a key or a path; it names titles and videos by their
//! random ids. TMDB is asked from here, with the title and year alone.
//!
//! A library is the person's own ("me") or an organisation's (its record's
//! id in hex): the family library, a shared-content namespace "movies" of
//! that record (movies.md, Shared libraries). Its objects are the shared
//! namespace's files; what each person watched stays in their own storage.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use commonty_movies_core::library::{self, Incoming, Kind, Planned};
use commonty_movies_core::meta::{self, Details};
use commonty_movies_core::progress::Place;
use commonty_accounts_keys::content::{Content, SharedFile};
use commonty_accounts_worker::content::Namespace;
use commonty_movies_store::{Adding, Blobs, Mine, Movies};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// The person's own library's space.
const ME: &str = "me";
const RECENT: usize = 12;

#[derive(Clone)]
struct Opened {
    lib: Arc<RwLock<Movies>>,
    token: String,
    space: String,
}
type Spaced = (PathBuf, String);
fn open() -> &'static Mutex<HashMap<Spaced, Opened>> {
    static OPEN: OnceLock<Mutex<HashMap<Spaced, Opened>>> = OnceLock::new();
    OPEN.get_or_init(Default::default)
}
// the space the window shows now, per device: converting and the scheme follow it
fn shown() -> &'static Mutex<HashMap<PathBuf, String>> {
    static S: OnceLock<Mutex<HashMap<PathBuf, String>>> = OnceLock::new();
    S.get_or_init(Default::default)
}
// a shared library's files read by range (a film playing), per device and
// space, while unlocked: opening the namespace for every read would stall
type Files = HashMap<(PathBuf, String, String), Arc<SharedFile>>;
fn files() -> &'static Mutex<Files> {
    static F: OnceLock<Mutex<Files>> = OnceLock::new();
    F.get_or_init(Default::default)
}
// what the person may do in each shared library, as last read
fn rights() -> &'static Mutex<HashMap<Spaced, Value>> {
    static R: OnceLock<Mutex<HashMap<Spaced, Value>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// The space an action names: the person's own, or an organisation's record.
fn space_of(action: &Value) -> Result<String, String> {
    match action["space"].as_str() {
        None | Some(ME) => Ok(ME.into()),
        Some(s) if commonty_app_core::org::key_ok(s) => Ok(s.to_string()),
        Some(_) => Err("not a space".into()),
    }
}

/// An organisation's family library: one per record, the same for everyone
/// in it, so nobody has to list namespaces to find it.
pub fn family(record: &str) -> Result<Namespace, String> {
    let r = commonty_accounts::users::hex32(record)?;
    Ok(Namespace { record: record.to_string(), service: "movies".into(), thing: hex::encode(blake3::derive_key("commonty movies family library v1", &r)) })
}

// a file being added, its reads counted as they go (movies_import_state)
struct Counted<R> { r: R, dir: PathBuf }
impl<R: std::io::Read> std::io::Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.r.read(buf)?;
        if let Some(st) = importing().lock().unwrap_or_else(|e| e.into_inner()).get_mut(&self.dir) { st.reading.2 += n as u64; }
        Ok(n)
    }
}

// files dropped on the window, and when (lib.rs, window_event; a phone's
// window has none)
#[cfg(not(target_os = "android"))]
static DROPPED: Mutex<Option<(Vec<PathBuf>, std::time::Instant)>> = Mutex::new(None);
#[cfg(not(target_os = "android"))]
pub fn dropped(paths: Vec<PathBuf>) {
    *DROPPED.lock().unwrap_or_else(|e| e.into_inner()) = Some((paths, std::time::Instant::now()));
}

/// What the Import screen picked and how far adding has got, per device.
#[derive(Default)]
pub struct Importing {
    files: Vec<(PathBuf, Incoming)>,
    plan: Vec<Planned>,
    done: usize,
    total: usize,
    bytes: u64,
    of: u64,
    current: String,
    errors: Vec<String>,
    running: bool,
    // each title being added: its name, its files' bytes, how many are up;
    // what the library shows on its cover until it is in
    adding: Vec<(String, u64, u64)>,
    // the file going up now: its title, its length, what of it was read
    reading: (String, u64, u64),
}
fn importing() -> &'static Mutex<HashMap<PathBuf, Importing>> {
    static I: OnceLock<Mutex<HashMap<PathBuf, Importing>>> = OnceLock::new();
    I.get_or_init(Default::default)
}

/// Forget the open library and what Import held (the device locked).
pub fn forget(device: &Device) {
    forget_keys(&device.dir);
    crate::movies_convert::forget();
    crate::movies_cast::locked();
    open().lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| k.0 != device.dir);
    files().lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| k.0 != device.dir);
    rights().lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| k.0 != device.dir);
    shown().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
    importing().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
}

struct Store<'a>(&'a Device);
impl Blobs for Store<'_> {
    // read with no client held while the boxes answer (plans.rs)
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { commonty_app_device::plans::read(self.0, name, 0, u64::MAX) }
    // a small file by Device::save_file (plain screen state into the inbox
    // while a sync runs, anything else into the client), larger ones as the
    // uploader does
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
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        self.0.with_client(|c| Ok(c.list().into_iter().filter(|l| l.name.starts_with(prefix))
            .map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect()))
    }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.0.with_client_mut_bg(|c| c.put_reader(name, r).map(|_| ()).map_err(|e| e.to_string()))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> { commonty_app_device::plans::read(self.0, name, offset, len) }
    fn age(&self) -> Option<i64> {
        let synced = self.0.inner().synced;
        (synced > 0).then(|| commonty_app_device::device::now().saturating_sub(synced) as i64)
    }
}

fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }

// A shared library within one opened session of its namespace: its writes
// are committed together when the session ends.
struct InShared<'c, 'a> {
    c: Mutex<&'c mut Content<'a>>,
    dirty: std::sync::atomic::AtomicBool,
}
impl InShared<'_, '_> {
    fn wrote(&self) { self.dirty.store(true, std::sync::atomic::Ordering::SeqCst); }
}
impl Blobs for InShared<'_, '_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.c.lock().unwrap_or_else(|e| e.into_inner()).get(name) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.c.lock().unwrap_or_else(|e| e.into_inner()).put(name, bytes, now_ms())?;
        self.wrote();
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        let mut c = self.c.lock().unwrap_or_else(|e| e.into_inner());
        if !c.entries().iter().any(|e| e.name == name) { return Ok(()); }
        c.remove(name)?;
        self.wrote();
        Ok(())
    }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.c.lock().unwrap_or_else(|e| e.into_inner()).entries().into_iter().filter(|e| e.name.starts_with(prefix))
            .map(|e| (e.name, format!("{}.{}", e.size, e.time))).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        self.c.lock().unwrap_or_else(|e| e.into_inner()).put_reader(name, r, now_ms())?;
        self.wrote();
        Ok(())
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        self.c.lock().unwrap_or_else(|e| e.into_inner()).range_file(name)?.read_range(offset, len)
    }
}

// The person's own storage beside a shared session (progress, their
// subtitle choice): the session holds the client, so it is reached here.
struct Own<'c> {
    c: Mutex<&'c mut commonty_storage::Client>,
    age: Option<i64>,
}
impl Blobs for Own<'_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.c.lock().unwrap_or_else(|e| e.into_inner()).get(name).map_err(|e| e.to_string()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.c.lock().unwrap_or_else(|e| e.into_inner()).put(name, bytes).map(|_| ()).map_err(|e| e.to_string()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.c.lock().unwrap_or_else(|e| e.into_inner()).delete(name).map(|_| ()).map_err(|e| e.to_string()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.c.lock().unwrap_or_else(|e| e.into_inner()).list().into_iter().filter(|l| l.name.starts_with(prefix))
            .map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect())
    }
    fn age(&self) -> Option<i64> { self.age }
}

// A shared library read outside a session (pictures, a film's bytes, a
// subtitle): each read opens the namespace, but a file read by range is
// opened once and then read from its boxes alone.
struct Lazy<'d> {
    d: &'d Device,
    space: String,
}
impl Blobs for Lazy<'_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.d.with_shared(family(&self.space)?, false, |c| c.get(name)) }
    fn put(&self, _: &str, _: &[u8]) -> Result<(), String> { Err("not written from here".into()) }
    fn delete(&self, _: &str) -> Result<(), String> { Err("not written from here".into()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        self.d.with_shared(family(&self.space)?, false, |c| Ok(c.entries().into_iter().filter(|e| e.name.starts_with(prefix)).map(|e| (e.name, format!("{}.{}", e.size, e.time))).collect()))
    }
    fn age(&self) -> Option<i64> { Some(0) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        let k = (self.d.dir.clone(), self.space.clone(), name.to_string());
        let held = files().lock().unwrap_or_else(|e| e.into_inner()).get(&k).cloned();
        let f = match held {
            Some(f) => f,
            None => {
                let f = Arc::new(self.d.with_shared(family(&self.space)?, false, |c| c.range_file(name))?);
                files().lock().unwrap_or_else(|e| e.into_inner()).insert(k, f.clone());
                f
            }
        };
        f.read_range(offset, len)
    }
}

/// What movies.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait MoviesExt {
    fn movies_reader(&self, space: &str) -> Box<dyn Blobs + '_>;
    fn with_movies<T>(&self, space: &str, writing: bool, f: impl FnOnce(&dyn Blobs, &Mine) -> Result<T, String>) -> Result<T, String>;
    fn movies_rights(&self, space: &str) -> Result<Value, String>;
    fn movies_rights_held(&self, space: &str) -> Value;
    fn movies_space(&self) -> String;
    fn movies_unlocked(&self) -> Result<(), String>;
    fn movies(&self, action: &Value) -> Result<Value, String>;
    fn movies_warm(&self, action: &Value);
    fn movie_art(&self, path: &str) -> Result<Vec<u8>, String>;
    fn movie_bytes(&self, path: &str, start: u64, len: u64) -> Result<commonty_app_device::played::Played, String>;
    fn movie_copy(&self, video: &str, how: Option<&str>) -> Option<(commonty_movies_convert::plan::Copy, String)>;
    fn movie_stored(&self, video: &str) -> Result<(String, u64, u64, String), String>;
    fn movie_file(&self, video: &str) -> Result<(u64, String), String>;
    fn movie_range(&self, video: &str, at: u64, len: u64) -> Result<Vec<u8>, String>;
    fn movie_cast_info(&self, video: &str) -> Result<(u64, String, Option<String>, f64), String>;
    fn movies_token(&self) -> Result<String, String>;
    fn movie_make_subtitles(&self, app: &tauri::AppHandle, action: &Value) -> Result<Value, String>;
    #[cfg(not(target_os = "android"))]
    fn movies_import_picked(&self, picked: Vec<PathBuf>, show: bool) -> Result<Value, String>;
    #[cfg(not(target_os = "android"))]
    fn movies_import_dropped(&self) -> Result<Value, String>;
    fn movies_import_state(&self) -> Value;
    fn movies_import_run(&self, action: &Value) -> Result<(), String>;
    fn movies_import_note(&self, f: impl FnOnce(&mut Importing));
    fn movies_lookup(&self, action: &Value);
    fn tmdb_token(&self) -> Option<String>;
    fn forget_tmdb_token(&self);
    fn movies_download(&self, action: &Value);
}

impl MoviesExt for Device {
    /// The library of `space` to read from outside a session.
    fn movies_reader(&self, space: &str) -> Box<dyn Blobs + '_> {
        if space == ME { Box::new(Store(self)) } else { Box::new(Lazy { d: self, space: space.to_string() }) }
    }

    /// One session of `space`'s library and the person's own storage: for a
    /// shared library, its namespace opened once, every write in it
    /// committed together at the end.
    fn with_movies<T>(&self, space: &str, writing: bool, f: impl FnOnce(&dyn Blobs, &Mine) -> Result<T, String>) -> Result<T, String> {
        if space == ME {
            let b = Store(self);
            return f(&b, &Mine(&b));
        }
        let age = Store(self).age();
        self.with_shared_client(family(space)?, writing, |content, client, _| {
            let shared = InShared { c: Mutex::new(content), dirty: Default::default() };
            let own = Own { c: Mutex::new(client), age };
            let out = f(&shared, &Mine(&own));
            if shared.dirty.load(std::sync::atomic::Ordering::SeqCst) {
                shared.c.into_inner().unwrap_or_else(|e| e.into_inner()).commit()?;
            }
            out
        })
    }

    /// What the person may do in an organisation's library: whether it is
    /// set up (its keys made, `Op::Open`), and whether they may add to it.
    fn movies_rights(&self, space: &str) -> Result<Value, String> {
        use commonty_accounts_core::access::{allows, same_where, Rung, Service, Where};
        let users = self.users()?;
        let account = self.account_key()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let record = commonty_accounts::users::hex32(space)?;
        let chain = users.access_read(&record, &account, &commonty_app_device::signin::Speak(device.as_ref()))?;
        let a = &chain.access;
        let thing = commonty_accounts::users::hex32(&family(space)?.thing)?;
        let at = Where::Thing(Service::Movies, thing);
        let ready = a.keys.iter().any(|k| same_where(&k.at, &Where::Service(Service::Movies)));
        let write = allows(a, &account, &at, Rung::Write);
        let v = json!({ "shared": true, "ready": ready, "read": allows(a, &account, &at, Rung::Read), "write": ready && write,
            "canSetUp": !ready && allows(a, &account, &Where::Service(Service::Movies), Rung::Write) });
        rights().lock().unwrap_or_else(|e| e.into_inner()).insert((self.dir.clone(), space.to_string()), v.clone());
        Ok(v)
    }

    fn movies_rights_held(&self, space: &str) -> Value {
        if space == ME { return json!({ "shared": false, "ready": true, "read": true, "write": true }); }
        rights().lock().unwrap_or_else(|e| e.into_inner()).get(&(self.dir.clone(), space.to_string())).cloned()
            .unwrap_or_else(|| json!({ "shared": true, "ready": true, "read": true, "write": false }))
    }

    /// The space the window shows now.
    fn movies_space(&self) -> String {
        shown().lock().unwrap_or_else(|e| e.into_inner()).get(&self.dir).cloned().unwrap_or_else(|| ME.into())
    }
    fn movies_unlocked(&self) -> Result<(), String> { self.with_client(|_| Ok(())) }

    fn movies(&self, action: &Value) -> Result<Value, String> {
        // never waits for a client out on the network: the library's first
        // screen is this device's copy, and what needs the client waits there
        self.unlocked_here()?;
        let space = space_of(action)?;
        shown().lock().unwrap_or_else(|e| e.into_inner()).insert(self.dir.clone(), space.clone());
        let o = opened(self, &space)?;
        // the person's own storage: progress, ratings, their list and choices
        let own = Store(self);
        let mine = Mine(&own);
        let now = commonty_app_device::device::now() as i64;
        let what = action["do"].as_str().ok_or("say what to do")?;
        let held = || self.movies_rights_held(&space);
        let home_now = |converts: bool, rights: Value| home(&o.lib.read().unwrap_or_else(|e| e.into_inner()), &o.token, now, converts, rights);
        match what {
            "open" => {
                let home = home_now(self.movies_converts(false), held());
                // this version opened and answered: what an older one kept may go now
                o.lib.read().unwrap_or_else(|e| e.into_inner()).settle();
                Ok(home)
            }
            "refresh" => {
                let rights = if space == ME { held() } else { self.movies_rights(&space).unwrap_or_else(|_| held()) };
                // a shared library nobody has added to yet has no namespace: nothing to read
                let read = self.with_movies(&space, false, |b, mine| {
                    refresh(&o, b, mine)?;
                    fetch_art(&o, b);
                    // videos added before tracks were read at import
                    let found = o.lib.read().unwrap_or_else(|e| e.into_inner()).probe_unread(b, 20);
                    let _ = o.lib.write().unwrap_or_else(|e| e.into_inner()).set_probed(b, found);
                    Ok(())
                });
                if let Err(e) = read { if space == ME { return Err(e); } eprintln!("movies: the family library not read: {e}"); }
                // the boxes that convert are asked behind (commands.rs)
                Ok(home_now(self.movies_converts(false), rights))
            }
            // an organisation's library made ready: its keys, by someone who may write there
            "setUp" => {
                if space == ME { return Err("your own library is always ready".into()); }
                self.org(&commonty_app_core::org::Org::Open { id: space.clone(), service: "movies".into() })?;
                let rights = self.movies_rights(&space)?;
                Ok(home_now(self.movies_converts(false), rights))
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
                let (lang, vtt) = o.lib.read().unwrap_or_else(|e| e.into_inner()).subtitle(self.movies_reader(&space).as_ref(), id_of(action, "video")?, n)?;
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
                    lookup: action["lookup"].as_bool().unwrap_or(was.lookup),
                    volume: action["volume"].as_u64().map_or(was.volume, |v| v.min(100) as u8),
                    muted: action["muted"].as_bool().unwrap_or(was.muted),
                };
                // kept here at once; the person's own storage written with the library free
                o.lib.write().unwrap_or_else(|e| e.into_inner()).prefs_here(p.clone())?;
                Movies::store_prefs(&mine, &p)?;
                Ok(json!({ "ok": true }))
            }
            "place" => {
                let v = id_of(action, "video")?;
                let at = action["at"].as_u64().and_then(|x| u32::try_from(x).ok()).ok_or("say where")?;
                let of = action["of"].as_u64().and_then(|x| u32::try_from(x).ok());
                let store = action["store"].as_bool().unwrap_or(false);
                // kept here at once; the person's own storage written with the
                // library free, so pictures and the player never wait on it
                let title = o.lib.write().unwrap_or_else(|e| e.into_inner()).place_here(v, Place::new(at, of, now, &this_device()))?;
                if store {
                    let (name, record) = o.lib.read().unwrap_or_else(|e| e.into_inner()).record_of(&title)?;
                    Movies::store_record_as(&mine, &name, record)?;
                }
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
            "trash" => {
                let id = id_of(action, "id")?;
                self.with_movies(&space, true, |b, _| o.lib.write().unwrap_or_else(|e| e.into_inner()).trash(b, id, now))?;
                Ok(json!({ "ok": true }))
            }
            "restore" => {
                let id = id_of(action, "id")?;
                self.with_movies(&space, true, |b, _| o.lib.write().unwrap_or_else(|e| e.into_inner()).restore(b, id))?;
                Ok(json!({ "ok": true }))
            }
            "rename" => {
                let name = action["name"].as_str().map(str::trim).filter(|n| !n.is_empty() && n.len() < 200).ok_or("say the name")?.to_string();
                let year = action["year"].as_u64().and_then(|y| u32::try_from(y).ok());
                let unmatched = action["unmatched"].as_bool().unwrap_or(false);
                let id = id_of(action, "id")?.to_string();
                self.with_movies(&space, true, |b, _| {
                    let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                    m.change_title(b, &id, |t| { t.name = name; t.year = year; t.unmatched = unmatched; t.tmdb = None; })?;
                    // asked again with the new name
                    m.set_details(b, &id, Details { looked: 0, found: None })
                })?;
                Ok(json!({ "ok": true }))
            }
            "still" => {
                // a frame the window took from the film, for a title TMDB does not know
                let id = id_of(action, "id")?.to_string();
                let jpeg = action["jpeg"].as_array().ok_or("no picture")?.iter().filter_map(|x| x.as_u64().and_then(|x| u8::try_from(x).ok())).collect::<Vec<u8>>();
                if jpeg.len() < 4 || jpeg[..3] != [0xFF, 0xD8, 0xFF] || jpeg.len() > 2 << 20 { return Err("not a picture".into()); }
                self.with_movies(&space, true, |b, _| {
                    let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                    let name = m.put_art(b, &format!("still {id}"), &jpeg)?;
                    m.change_title(b, &id, |t| t.still = Some(name))
                })?;
                Ok(json!({ "ok": true }))
            }
            "importState" => Ok(self.movies_import_state()),
            _ => Err("not a Movies request".into()),
        }
    }

    /// The opening bytes of these videos (from where each stopped), kept on
    /// this device ahead of Play (slow: called off the window's call).
    fn movies_warm(&self, action: &Value) {
        let Ok(space) = space_of(action) else { return };
        let Ok(o) = opened(self, &space) else { return };
        let b = self.movies_reader(&space);
        let b = b.as_ref();
        for w in action["videos"].as_array().into_iter().flatten().take(16) {
            if self.unlocked_here().is_err() { return; }
            let Some(v) = w["id"].as_str() else { continue };
            let from = w["from"].as_u64().unwrap_or(0);
            // read with the library free
            let Ok(Err(r)) = o.lib.read().unwrap_or_else(|e| e.into_inner()).warm_plan(v, from) else { continue };
            if let Ok(bytes) = b.get_range(&r.object, r.at, r.len) { o.lib.read().unwrap_or_else(|e| e.into_inner()).keep_head(&r, bytes); }
        }
    }

    /// A picture or part of a video for the `photo:` scheme, under this
    /// opening's token: "/<token>/ma/<art>" or "/<token>/mv/<video>".
    // Neither waits for the storage client (a sync holds it for minutes)
    // nor reads the network with the library held: a picture this device
    // has is drawn at once (movies.md, Instant).
    fn movie_art(&self, path: &str) -> Result<Vec<u8>, String> {
        self.unlocked_here()?;
        let mut parts = path.trim_start_matches('/').splitn(3, '/');
        let o = by_token(self, parts.next().unwrap_or_default())?;
        if parts.next() != Some("ma") { return Err("no such picture".into()); }
        let name = parts.next().unwrap_or_default();
        if let Some(a) = o.lib.read().unwrap_or_else(|e| e.into_inner()).art_local(name) { return Ok(a.to_vec()); }
        let bytes = self.movies_reader(&o.space).get(&Movies::art_object(name)?)?;
        let kept = o.lib.read().unwrap_or_else(|e| e.into_inner()).keep_art(name, bytes);
        Ok(kept.to_vec())
    }

    fn movie_bytes(&self, path: &str, start: u64, len: u64) -> Result<commonty_app_device::played::Played, String> {
        self.unlocked_here()?;
        let mut parts = path.trim_start_matches('/').splitn(3, '/');
        let o = by_token(self, parts.next().unwrap_or_default())?;
        if parts.next() != Some("mv") { return Err("no such video".into()); }
        let v = parts.next().unwrap_or_default();
        let (bytes, total) = range(&o, self.movies_reader(&o.space).as_ref(), v, start, len)?;
        if bytes.is_empty() { return Err("nothing there".into()); }
        Ok(commonty_app_device::played::Played { bytes, start, total })
    }

    /// A video's length in bytes and container, and a range of it, for converting here.
    /// What is copied rather than encoded for `video` ("all": its video and
    /// sound, "video": its video, the sound made AAC), with the MediaSource
    /// type of the result; None to convert it whole.
    fn movie_copy(&self, video: &str, how: Option<&str>) -> Option<(commonty_movies_convert::plan::Copy, String)> {
        let o = opened(self, &self.movies_space()).ok()?;
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        copy_of(&m.library().videos.get(video)?.tracks, how?)
    }

    /// The video's stored object: its name, the header before the video,
    /// the video's length and container (for a box converting it).
    fn movie_stored(&self, video: &str) -> Result<(String, u64, u64, String), String> {
        let space = self.movies_space();
        // a family library's films are in its namespace, which no box is handed
        if space != ME { return Err("a shared library converts on this device".into()); }
        opened(self, &space)?.lib.read().unwrap_or_else(|e| e.into_inner()).stored(video)
    }
    fn movie_file(&self, video: &str) -> Result<(u64, String), String> {
        opened(self, &self.movies_space())?.lib.read().unwrap_or_else(|e| e.into_inner()).library().videos.get(video).map(|v| (v.size, v.container.clone())).ok_or_else(|| "no such video".into())
    }
    fn movie_range(&self, video: &str, at: u64, len: u64) -> Result<Vec<u8>, String> {
        self.unlocked_here()?;
        let space = self.movies_space();
        let o = opened(self, &space)?;
        Ok(range(&o, self.movies_reader(&space).as_ref(), video, at, len)?.0)
    }
    /// A video's length in bytes, container, MediaSource type and seconds, for casting it.
    fn movie_cast_info(&self, video: &str) -> Result<(u64, String, Option<String>, f64), String> {
        let o = opened(self, &self.movies_space())?;
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        let v = m.library().videos.get(video).ok_or("no such video")?;
        Ok((v.size, v.container.clone(), commonty_movies_core::probe::mime(&v.tracks, v.container == "webm"), v.duration_ms as f64 / 1000.0))
    }
    fn movies_token(&self) -> Result<String, String> { Ok(opened(self, &self.movies_space())?.token) }

    /// Subtitles made on this computer for a video that has none (docs/design/dictation.md,
    /// Subtitles for Movies): its sound decoded in ffmpeg's containment, recognised, kept with it
    fn movie_make_subtitles(&self, app: &tauri::AppHandle, action: &Value) -> Result<Value, String> {
        use commonty_app_dictation::prelude::*;
        self.unlocked_here()?;
        let space = self.movies_space();
        let o = opened(self, &space)?;
        let video = id_of(action, "video")?.to_string();
        let anyway = action["anyway"].as_bool().unwrap_or(false);
        let (size, container, name, text_tracks, sidecars) = {
            let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
            let v = m.library().videos.get(&video).ok_or("no such video")?;
            (v.size, v.container.clone(), v.name.clone(), v.tracks.iter().filter(|t| t.kind == "text").count(), v.subtitles.len())
        };
        if !commonty_voice::transcript::needs_subtitles(text_tracks, sidecars, anyway) {
            return Err("That video already has subtitles".into());
        }
        let handle = app.clone();
        let v2 = video.clone();
        let read: commonty_movies_convert::serve::Ranges = Arc::new(move |at, len| tauri::Manager::state::<Device>(&handle).movie_range(&v2, at, len));
        let pcm = commonty_movies_convert::audio::pcm_of(&container, size, read, std::time::Duration::from_secs(4 * 3600))
            .ok_or("This computer cannot decode that video safely")?;
        let t = self.dictation_transcribe(&pcm)?;
        let s = commonty_voice::recording::subtitles(&name, text_tracks, sidecars, anyway, &t).ok_or("That video already has subtitles")?;
        let lang = commonty_voice::recording::language_code(&t);
        self.with_movies(&space, true, |b, _| o.lib.write().unwrap_or_else(|e| e.into_inner()).add_subtitle(b, &video, &lang, &s.vtt))?;
        Ok(json!({ "lang": lang }))
    }


    /// Files and folders the person picked, read for the Import screen:
    /// parsed and grouped here; the window sees names, never paths.
    #[cfg(not(target_os = "android"))]
    fn movies_import_picked(&self, picked: Vec<PathBuf>, show: bool) -> Result<Value, String> {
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

    /// What was last dropped on the window, for Add to Movies: only paths
    /// the system's own drop gave, never ones the page names, and only once.
    #[cfg(not(target_os = "android"))]
    fn movies_import_dropped(&self) -> Result<Value, String> {
        self.movies_unlocked()?;
        let paths = DROPPED.lock().unwrap_or_else(|e| e.into_inner()).take()
            .filter(|(_, at)| at.elapsed() < std::time::Duration::from_secs(60)).map(|(p, _)| p).ok_or("nothing was dropped")?;
        // a folder dropped is a show's, as Add a show picks one
        let show = paths.len() == 1 && paths[0].is_dir();
        self.movies_import_picked(paths, show)
    }

    fn movies_import_state(&self) -> Value {
        let all = importing().lock().unwrap_or_else(|e| e.into_inner());
        let Some(st) = all.get(&self.dir) else { return json!({ "plan": [], "running": false, "adding": [] }) };
        let adding: Vec<Value> = st.adding.iter().map(|(name, of, done)| {
            let now = if st.reading.0 == *name { st.reading.2.min(st.reading.1) } else { 0 };
            json!({ "name": name, "of": of, "done": done + now })
        }).collect();
        let plan: Vec<Value> = st.plan.iter().enumerate().map(|(i, t)| json!({ "at": i, "kind": t.kind, "name": t.name, "year": t.year,
            "files": t.files.iter().zip(&t.parsed).map(|(f, p)| json!({ "name": st.files[*f].1.name, "season": p.season, "episode": p.episode, "size": std::fs::metadata(&st.files[*f].0).map_or(0, |m| m.len()) })).collect::<Vec<_>>() })).collect();
        json!({ "plan": plan, "running": st.running, "done": st.done, "total": st.total, "bytes": st.bytes, "of": st.of, "current": st.current, "errors": st.errors, "adding": adding })
    }

    /// Add what the screen settled on: `titles` [{ at, name, year, kind, skip }].
    /// Runs on its own thread; the screen reads `importState`.
    fn movies_import_run(&self, action: &Value) -> Result<(), String> {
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
            st.adding.clear();
            for j in &jobs {
                let len = std::fs::metadata(&j.3).map_or(0, |m| m.len());
                match st.adding.iter_mut().find(|a| a.0 == j.1) { Some(a) => a.1 += len, None => st.adding.push((j.1.clone(), len, 0)) }
            }
            jobs
        };
        // into the library the window showed when Import ran
        let space = space_of(action)?;
        let o = opened(self, &space)?;
        let now = commonty_app_device::device::now() as i64;
        for (kind, name, year, path, parsed) in jobs {
            let file = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
            self.movies_import_note(|st| st.current = file.clone());
            // each file its own session of a shared library, committed when it is in
            let res = self.with_movies(&space, true, |b, _| {
                let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                let title = m.title_for(b, kind, &name, year, now)?;
                let p = path.clone();
                // each read counted on its title's cover as it goes up
                let (dir, at) = (self.dir.clone(), name.clone());
                let opener = move || -> std::io::Result<Box<dyn std::io::Read>> {
                    let f = std::fs::File::open(&p)?;
                    if let Some(st) = importing().lock().unwrap_or_else(|e| e.into_inner()).get_mut(&dir) { st.reading = (at.clone(), size, 0); }
                    Ok(Box::new(Counted { r: std::io::BufReader::new(f), dir: dir.clone() }))
                };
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
                m.add_file(b, &opener, adding, &title, now)?;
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
                            let name = m.put_art(b, &format!("still {title}"), &jpeg)?;
                            m.change_title(b, &title, |t| t.still = Some(name))?;
                        }
                    }
                }
                Ok::<_, String>(())
            });
            self.movies_import_note(|st| {
                st.done += 1;
                st.bytes += size;
                st.reading = Default::default();
                if let Some(a) = st.adding.iter_mut().find(|a| a.0 == name) { a.2 += size; }
                if let Err(e) = &res { st.errors.push(format!("{file}: {e}")); }
            });
        }
        self.movies_import_note(|st| { st.running = false; st.current.clear(); });
        self.movies_lookup(&json!({ "space": space }));
        Ok(())
    }

    fn movies_import_note(&self, f: impl FnOnce(&mut Importing)) {
        if let Some(st) = importing().lock().unwrap_or_else(|e| e.into_inner()).get_mut(&self.dir) { f(st); }
    }

    /// Ask TMDB about every title due (movies.md, Metadata): the title and
    /// year only, from this device, with the fleet's read token (from the
    /// users Worker). Pictures
    /// are kept in the library. Nothing is asked without a token.
    fn movies_lookup(&self, action: &Value) {
        let Ok(space) = space_of(action) else { return };
        let Some(key) = self.tmdb_token() else { return };
        let Ok(o) = opened(self, &space) else { return };
        // off in Settings, Movies: nothing is asked of TMDB
        if !o.lib.read().unwrap_or_else(|e| e.into_inner()).prefs().lookup { return; }
        // someone who only reads a shared library does not write what TMDB says
        if space != ME && self.movies_rights_held(&space)["write"] != json!(true) { return; }
        let now = commonty_app_device::device::now() as i64;
        let due: Vec<(String, Kind, String, Option<u32>)> = o.lib.read().unwrap_or_else(|e| e.into_inner()).due(now).iter().map(|t| (t.id.clone(), t.kind, t.name.clone(), t.year)).collect();
        for (id, kind, name, year) in due {
            if self.movies_unlocked().is_err() { return; }
            let body = match get_json(&meta::search(kind, &name, year), &key) {
                Ok(b) => b,
                // the token was changed at the users Worker: asked again next time
                Err(e) if e == REFUSED => { self.forget_tmdb_token(); return; }
                Err(_) => continue,
            };
            // everything fetched first; then kept in one session of the library
            let hit = meta::first_hit(kind, &body, year);
            let pictures = hit.as_ref().map(|h| {
                let poster = h.poster_path.as_deref().and_then(|p| meta::image(p, "w780")).and_then(|u| get_bytes(&u).ok());
                let backdrop = h.backdrop_path.as_deref().and_then(|p| meta::image(p, "w1280")).and_then(|u| get_bytes(&u).ok());
                (poster, backdrop)
            });
            let mut seasons = Vec::new();
            if let (Some(h), Kind::Show) = (&hit, kind) {
                for s in o.lib.read().unwrap_or_else(|e| e.into_inner()).library().seasons(&id) {
                    let Ok(sb) = get_json(&meta::season(h.found.tmdb, s), &key) else { continue };
                    let eps: Vec<_> = meta::episodes(&sb).into_iter().map(|(n, (e, still))| {
                        let jpeg = still.as_deref().and_then(|p| meta::image(p, "w300")).and_then(|u| get_bytes(&u).ok());
                        (n, e, jpeg)
                    }).collect();
                    seasons.push((s, eps));
                }
            }
            let _ = self.with_movies(&space, true, |b, _| {
                let mut d = Details { looked: now, found: None };
                if let Some(hit) = hit {
                    let mut f = hit.found;
                    let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                    // the sizes they are drawn at: cards and the ribbon, the hero
                    let (poster, backdrop) = pictures.unwrap_or_default();
                    f.poster = poster.and_then(|j| m.put_art(b, &format!("poster {id}"), &j).ok());
                    f.backdrop = backdrop.and_then(|j| m.put_art(b, &format!("backdrop {id}"), &j).ok());
                    for (s, eps) in seasons {
                        let eps = eps.into_iter().map(|(n, mut e, jpeg)| {
                            e.still = jpeg.and_then(|j| m.put_art(b, &format!("still {id} {s}x{n}"), &j).ok());
                            (n, e)
                        }).collect();
                        f.seasons.insert(s, eps);
                    }
                    drop(m);
                    d.found = Some(f);
                }
                o.lib.write().unwrap_or_else(|e| e.into_inner()).set_details(b, &id, d)
            });
        }
    }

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
        let t = match self.users().and_then(|u| u.tmdb_token(&account, &commonty_app_device::signin::Speak(key.as_ref()), commonty_app_device::device::now())) {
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

    /// Keep a video on this device (movies.md, Downloads): the phone-friendly
    /// copy on a phone when there is one, else the original, in parts sealed
    /// under the device's own key, within a quarter of the free space (the
    /// oldest watched downloads make room). A download stopped part-way goes
    /// on from its last part.
    fn movies_download(&self, action: &Value) {
        let Some(video) = action["video"].as_str().filter(|v| commonty_movies_core::progress::ok_id(v)).map(str::to_string) else { return };
        if downloading().lock().unwrap_or_else(|e| e.into_inner()).insert(video.clone(), 0).is_some() { return; }
        let res = (|| -> Result<(), String> {
            let space = space_of(action)?;
            let o = opened(self, &space)?;
            let b = self.movies_reader(&space);
            let b = b.as_ref();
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
            o.lib.write().unwrap_or_else(|e| e.into_inner()).download_start(&video, phone, commonty_app_device::device::now() as i64)?;
            let mut i = 0;
            loop {
                self.movies_unlocked()?;
                if !o.lib.read().unwrap_or_else(|e| e.into_inner()).downloads().contains_key(&video) { return Ok(()); }
                let last = o.lib.read().unwrap_or_else(|e| e.into_inner()).download_part(b, &video, i)?;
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

// Movies' share of "Keep recently viewed" (one budget with Photos and the map)
fn recent_cap(device: &Device) -> u64 {
    device.settings().cache_mb.saturating_mul(1 << 20).saturating_sub(commonty_app_device::hooks::held_except(device, &["movies"]))
}

/// What Movies' recent caches hold now, every library open here.
pub fn recent_held(device: &Device) -> u64 {
    let libs: Vec<_> = open().lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(k, _)| k.0 == device.dir).map(|(_, o)| o.lib.clone()).collect();
    libs.iter().map(|l| l.read().unwrap_or_else(|e| e.into_inner()).recent_bytes()).sum()
}

/// "Keep recently viewed" changed: every open library's cache follows.
pub fn recap(device: &Device) {
    let libs: Vec<_> = open().lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(k, _)| k.0 == device.dir).map(|(_, o)| o.lib.clone()).collect();
    for l in libs { l.read().unwrap_or_else(|e| e.into_inner()).set_recent(recent_cap(device)); }
}

// What opening a library needs, made ready at an unlock so the first
// screen never waits for the client (a sync holds it for minutes): this
// device's Movies cache key and the account's fingerprint key, for that
// sitting alone (its lock epoch). Wiped at every lock
struct Kept {
    epoch: u64,
    key: zeroize::Zeroizing<[u8; 32]>,
    fp: zeroize::Zeroizing<[u8; 32]>,
}
fn kept() -> &'static Mutex<(HashMap<PathBuf, Kept>, u64)> {
    static K: OnceLock<Mutex<(HashMap<PathBuf, Kept>, u64)>> = OnceLock::new();
    K.get_or_init(Default::default)
}
// one key made, one library opened, at a time
static OPENING: Mutex<()> = Mutex::new(());

// this device's Movies cache key, sealed to its device key: made the first time
fn cache_key(dir: &std::path::Path, device_key: &dyn commonty_storage::keys::DeviceKey) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    Ok(zeroize::Zeroizing::new(match std::fs::read(dir.join("key.sealed")) {
        Ok(b) => {
            let open = zeroize::Zeroizing::new(device_key.unseal(&b).map_err(|e| e.to_string())?);
            open.as_slice().try_into().map_err(|_| "a damaged movies key")?
        }
        Err(_) => {
            let k: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
            let s = commonty_storage::keys::seal_to(&device_key.seal_public(), &k).map_err(|e| e.to_string())?;
            commonty_storage::boxes::atomic_write(dir, "key.sealed", &s, None).map_err(|e| e.to_string())?;
            k
        }
    }))
}

fn fingerprint_key(c: &commonty_storage::client::Client) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    let gen0 = c.ring().gen(0).map_err(|e| e.to_string())?;
    Ok(zeroize::Zeroizing::new(blake3::derive_key("commonty movies fingerprint v1", &gen0.data)))
}

/// At an unlock, for the sitting `epoch`: Movies' keys made ready on a
/// thread of their own, for a person who has used Movies here.
pub fn keep_keys(dir: &std::path::Path, c: &commonty_storage::client::Client, epoch: u64) {
    let movies = dir.join("movies");
    if !movies.join("key.sealed").exists() { return; }
    let Ok(fp) = fingerprint_key(c) else { return };
    let device_key = c.device_key();
    let at = kept().lock().unwrap_or_else(|e| e.into_inner()).1;
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        let key = {
            let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
            cache_key(&movies, device_key.as_ref())
        };
        drop(device_key);
        let Ok(key) = key else { return };
        let mut k = kept().lock().unwrap_or_else(|e| e.into_inner());
        if k.1 == at { k.0.insert(dir, Kept { epoch, key, fp }); }
    });
}

/// The device locked, by any way: the kept keys go.
pub fn forget_keys(dir: &std::path::Path) {
    let mut k = kept().lock().unwrap_or_else(|e| e.into_inner());
    k.0.remove(dir);
    k.1 += 1;
}

// for the end-to-end tests (e2e.rs, Photos')
#[cfg(all(any(test, feature = "testing"), unix))]
pub fn keys_kept(dir: &std::path::Path) -> bool {
    kept().lock().unwrap_or_else(|e| e.into_inner()).0.contains_key(dir)
}

/// The libraries closed as at a restart, the keys kept as an unlock keeps them.
#[cfg(all(any(test, feature = "testing"), unix))]
pub fn close_libraries(device: &Device) {
    open().lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| k.0 != device.dir);
}

fn opened(device: &Device, space: &str) -> Result<Opened, String> {
    let k = (device.dir.clone(), space.to_string());
    if let Some(o) = open().lock().unwrap_or_else(|e| e.into_inner()).get(&k) { return Ok(o.clone()); }
    let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(o) = open().lock().unwrap_or_else(|e| e.into_inner()).get(&k) { return Ok(o.clone()); }
    let dir = device.dir.join("movies");
    // the keys kept from this sitting's unlock: a sync holding the client
    // never holds the library up. Else the client's (the first time here)
    let epoch = device.session().ok_or("locked")?;
    let ready = kept().lock().unwrap_or_else(|e| e.into_inner()).0.get(&device.dir)
        .filter(|k| k.epoch == epoch).map(|k| (k.key.clone(), k.fp.clone()));
    let (key, fp_key) = match ready {
        Some(k) => k,
        None => {
            let (device_key, fp) = device.with_client(|c| Ok((c.device_key(), fingerprint_key(c)?)))?;
            (cache_key(&dir, device_key.as_ref())?, fp)
        }
    };
    // the person's own library where it always was; each organisation's beside it
    let cache = if space == ME { dir.join("cache") } else { dir.join("s").join(space) };
    let lib = Arc::new(RwLock::new(Movies::open_with(&cache, *key, *fp_key, space, recent_cap(device))?));
    // a picture here goes only once its other copy is Stored on the boxes
    lib.read().unwrap_or_else(|e| e.into_inner()).set_safe(commonty_app_device::plans::safe(device.dir.clone()));
    let token = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let o = Opened { lib, token, space: space.to_string() };
    open().lock().unwrap_or_else(|e| e.into_inner()).insert(k, o.clone());
    Ok(o)
}

// the opening a `photo:` path's token names, of this device
fn by_token(device: &Device, token: &str) -> Result<Opened, String> {
    open().lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, o)| k.0 == device.dir && o.token == token)
        .map(|(_, o)| o.clone()).ok_or_else(|| "no such picture".into())
}

/// What of a file with `tracks` is copied as it is ("all": its picture and
/// sound, "video": its picture, the sound made AAC), and the MediaSource
/// type of the result.
pub fn copy_of(tracks: &[library::Track], how: &str) -> Option<(commonty_movies_convert::plan::Copy, String)> {
    let audio = match how { "all" => true, "video" => false, _ => return None };
    let picture = tracks.iter().find(|t| t.kind == "video")?;
    let mut out = vec![picture.clone()];
    let sound = tracks.iter().find(|t| t.kind == "audio");
    match (sound, audio) {
        (Some(s), true) => out.push(s.clone()),
        (Some(_), false) => out.push(library::Track { kind: "audio".into(), codec: "mp4a.40.2".into(), ..Default::default() }),
        (None, _) => {}
    }
    let mime = commonty_movies_core::probe::mime(&out, false)?;
    let hevc = picture.codec.starts_with("hvc1") || picture.codec.starts_with("hev1");
    Some((commonty_movies_convert::plan::Copy { video: true, audio: audio && sound.is_some(), hevc }, mime))
}

// Part of a video: what this device holds, else a range of storage read
// with the library free (a place being saved never waits behind the read,
// and the next read never waits behind the save)
fn range(o: &Opened, b: &dyn Blobs, video: &str, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
    let plan = o.lib.read().unwrap_or_else(|e| e.into_inner()).video_plan(video, start, len)?;
    match plan {
        commonty_movies_store::Range::Here(bytes, total) => Ok((bytes, total)),
        commonty_movies_store::Range::Stored { name, at, len, total } => Ok((b.get_range(&name, at, len)?, total)),
    }
}

// The library read from storage with nothing held, then taken in; read
// again when this device changed it meanwhile (a few times, then held)
fn refresh(o: &Opened, b: &dyn Blobs, mine: &Mine) -> Result<(), String> {
    for _ in 0..3 {
        let from = o.lib.read().unwrap_or_else(|e| e.into_inner()).snapshot();
        let got = Movies::fetch(from, b, mine)?;
        if o.lib.write().unwrap_or_else(|e| e.into_inner()).apply(got)? { return Ok(()); }
    }
    o.lib.write().unwrap_or_else(|e| e.into_inner()).refresh(b, mine)
}

// Every picture the screens draw, kept on this device, read with the library free
fn fetch_art(o: &Opened, b: &dyn Blobs) {
    let missing = o.lib.read().unwrap_or_else(|e| e.into_inner()).art_missing();
    for name in missing {
        let Ok(obj) = Movies::art_object(&name) else { continue };
        if let Ok(bytes) = b.get(&obj) { o.lib.read().unwrap_or_else(|e| e.into_inner()).keep_art(&name, bytes); }
    }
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
        // its picture's height in words, as read at import
        "quality": v.tracks.iter().find(|t| t.kind == "video").map(|t| t.width.max(t.height * 16 / 9)).and_then(|w| match w {
            w if w >= 3800 => Some("4K"), w if w >= 1900 => Some("1080p"), w if w >= 1260 => Some("720p"), w if w > 0 => Some("SD"), _ => None }),
        "mime": commonty_movies_core::probe::mime(&v.tracks, v.container == "webm"),
        "subs": v.subtitles.iter().map(|(lang, _)| lang).collect::<Vec<_>>(),
        // picture subtitles inside the file, burned in by a converter
        "burn": v.tracks.iter().filter(|t| t.kind == "text").enumerate()
            .filter(|(_, t)| commonty_movies_core::subtitles::is_image(&t.codec)).map(|(i, t)| json!({ "n": i, "lang": t.language })).collect::<Vec<_>>() })
}

/// The library's first screen in one call, from this device alone.
fn home(m: &Movies, token: &str, now: i64, converts: bool, space: Value) -> Value {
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
        "space": space,
        "subtitles": { "language": m.prefs().language, "size": m.prefs().size },
        "sound": { "volume": m.prefs().volume, "muted": m.prefs().muted },
        "lookup": m.prefs().lookup,
        "downloads": { "autoRemove": m.prefs().auto_remove, "ahead": m.prefs().ahead,
            "videos": m.downloads().iter().map(|(v, d)| (v.clone(), json!(d.done))).collect::<serde_json::Map<String, Value>>() },
    })
}



// files under a picked path, at most a few folders deep, with the folders
// between the picked path's parent and each file
#[cfg(not(target_os = "android"))]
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



// videos downloading now, and the parts each has
fn downloading() -> &'static Mutex<HashMap<String, u64>> {
    static D: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    D.get_or_init(Default::default)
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
pub struct LocalFile(std::fs::File, u64);
impl LocalFile {
    pub fn open(p: &std::path::Path) -> Option<LocalFile> {
        let f = std::fs::File::open(p).ok()?;
        let n = f.metadata().ok()?.len();
        Some(LocalFile(f, n))
    }
    pub fn try_clone(&self) -> Option<LocalFile> { Some(LocalFile(self.0.try_clone().ok()?, self.1)) }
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
