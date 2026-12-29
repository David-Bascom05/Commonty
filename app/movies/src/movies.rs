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
use commonty_storage::merged;
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use commonty_movies_core::library::{self, Incoming, Kind, Planned};
use commonty_movies_core::meta::{self, Details};
use commonty_movies_core::progress::Place;
use commonty_accounts_keys::content::{Content, SharedFile};
use commonty_accounts_worker::content::Namespace;
use commonty_movies_store::waits::Change;
use commonty_movies_store::{Adding, Blobs, Mine, Movies};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use commonty_app_device::sitting::{OfSitting, Sitting};
use std::sync::{Arc, Mutex, RwLock};

/// The person's own library's space.
pub(crate) const ME: &str = "me";
const RECENT: usize = 12;

#[derive(Clone)]
pub(crate) struct Opened {
    pub(crate) lib: Arc<RwLock<Movies>>,
    token: String,
    space: String,
}
// what Movies holds while unlocked
#[derive(Default)]
pub(crate) struct Mem {
    // the libraries open, by space
    open: HashMap<String, Opened>,
    // the space the window shows now: converting and the scheme follow it
    shown: Option<String>,
    // a shared library's files read by range (a film playing), by space and
    // name: opening the namespace for every read would stall
    files: HashMap<(String, String), Arc<SharedFile>>,
    // what the person may do in each shared library, as last read
    pub(crate) rights: HashMap<String, Value>,
    // files dropped on the window (a phone's has none), and when
    #[cfg(not(target_os = "android"))]
    dropped: Option<(Vec<PathBuf>, std::time::Instant)>,
    importing: Importing,
    // videos downloading now, and the parts each has
    downloading: HashMap<String, u64>,
    keys: Option<(Secret, Secret)>,
    pub(crate) waits: crate::movies_waits::Going,
}
type Secret = zeroize::Zeroizing<[u8; 32]>;
impl OfSitting for Mem {
    const APP: &'static str = "movies";
}
// `f` with what Movies holds now
pub(crate) fn mem<R>(device: &Device, f: impl FnOnce(&mut Mem) -> R) -> Option<R> { device.this_sitting()?.memory(f) }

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
struct Counted<R> { r: R, sitting: Sitting }
impl<R: std::io::Read> std::io::Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.r.read(buf)?;
        self.sitting.memory(|m: &mut Mem| m.importing.reading.2 += n as u64);
        Ok(n)
    }
}

/// Files dropped on the window (a phone's has none)
#[cfg(not(target_os = "android"))]
pub fn dropped(device: &Device, paths: Vec<PathBuf>) {
    mem(device, |m| m.dropped = Some((paths, std::time::Instant::now())));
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
    // files passed over: in the library already, byte for byte
    already: Vec<String>,
    running: bool,
    // each title being added: its name, its files' bytes, how many are up;
    // what the library shows on its cover until it is in
    adding: Vec<(String, u64, u64)>,
    // an import that went on by itself ended, and no page has said how yet
    unsaid: bool,
    // the file going up now: its title, its length, what of it was read
    reading: (String, u64, u64),
}

/// A file an import still has to add, kept on this device until it is in: a
/// lock or the app closed stops an import, and the next unlock goes on with it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Job {
    space: String,
    kind: Kind,
    name: String,
    year: Option<u32>,
    path: PathBuf,
    parsed: commonty_movies_core::name::Parsed,
    // how many starts of the app began on it with its library reached, and the
    // last of them: one the app ended at each time is left out, or it would be
    // tried at every start
    #[serde(default)]
    starts: u32,
    #[serde(default)]
    begun: u64,
}
impl Job {
    pub(crate) fn space(&self) -> &str { &self.space }
}
const MOST_STARTS: u32 = 5;
// this start of the app: a lock and an unlock are within one
fn this_start() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    static START: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64).max(1);
    START.compare_exchange(0, now, SeqCst, SeqCst).map_or_else(|was| was, |_| now)
}
const PENDING: &str = "import-pending";
// what the person may do in a shared library, as last read (movies_rights)
const RIGHTS: &str = "rights";
pub(crate) fn pending(o: &Opened) -> Result<Vec<Job>, String> {
    let kept = o.lib.read().unwrap_or_else(|e| e.into_inner()).local(PENDING)?;
    kept.map_or(Ok(Vec::new()), |b| serde_json::from_slice(&b).map_err(|e| format!("the list of films still to add does not read: {e}")))
}
fn keep_pending(o: &Opened, list: &[Job]) {
    let kept = serde_json::to_vec(list).map_err(|e| e.to_string()).and_then(|b| o.lib.read().unwrap_or_else(|e| e.into_inner()).put_local(PENDING, &b));
    if let Err(e) = kept { eprintln!("movies: the import's list was not kept: {e}"); }
}

// a list as that many starts of the app left it (its tests are unix-only, lib.rs)
#[cfg(all(test, unix))]
pub(crate) fn left_by_starts(device: &Device, space: &str, files: &[(&std::path::Path, u32)]) {
    let jobs: Vec<Job> = files.iter().map(|(p, starts)| Job { space: space.into(), kind: Kind::Film, name: "Test".into(), year: None, path: p.to_path_buf(), parsed: Default::default(), starts: *starts, begun: 1 }).collect();
    keep_pending(&opened(device, ME).unwrap(), &jobs);
}

// the app closed and started again, for the list of films still to add
#[cfg(all(test, unix))]
pub(crate) fn another_start(device: &Device) {
    let o = opened(device, ME).unwrap();
    let mut jobs = pending(&o).unwrap();
    for j in &mut jobs { j.begun = 1; }
    keep_pending(&o, &jobs);
}

/// The device locked: what is not in its memory yet (sitting.rs).
pub fn forget() {
    crate::movies_convert::forget();
    crate::movies_cast::locked();
}

pub(crate) struct Store<'a>(pub(crate) &'a Device);
impl Store<'_> {
    fn saves(&self) -> commonty_app_device::saves::Saves { self.0.saves("movies") }
    // one of its own names, about to be written
    fn changes(&self, name: &str) -> Result<(), String> {
        commonty_app_core::apps::declared("movies", name)?;
        commonty_app_device::plans::changed(&self.0.dir, name);
        Ok(())
    }
}
impl Blobs for Store<'_> {
    // read with no client held while the boxes answer (plans.rs)
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.saves().range(name, 0, u64::MAX) }
    // a small file by core's saves, larger ones as the uploader does
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        commonty_app_core::apps::declared("movies", name)?;
        commonty_app_device::plans::changed(&self.0.dir, name);
        if bytes.len() <= commonty_app_device::reads::SAVE_FILE_MAX {
            return self.saves().write(name, bytes);
        }
        self.0.by("movies").with_client_mut_bg(|c| c.put(name, bytes).map(|_| ()).map_err(|e| e.to_string()))
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.saves().delete(name)
    }
    // on this device's disk when it returns, a sync under way or not, and
    // what a person changes with no box asked (saves.rs)
    fn update(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        self.changes(name)?;
        self.saves().update_joined(name, join, change)
    }
    fn update_here(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        self.changes(name)?;
        self.saves().update_here(name, join, change)
    }
    fn change(&self, name: &str, join: merged::Join, seen: Option<&str>, before: &[u8], mine: &[u8], person: bool) -> Result<(Option<String>, Vec<u8>), String> {
        self.changes(name)?;
        self.saves().change_on(name, join, seen, before, mine, person)
    }
    fn put_stamped(&self, name: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.changes(name)?;
        self.saves().put_stamped(name, bytes)
    }
    fn outlived(&self, prefix: &str) -> Result<Vec<merged::Outlived>, String> { self.saves().outlived(prefix) }
    fn stands(&self, name: &str) -> Result<bool, String> { self.saves().stands(name) }
    fn deleted(&self, prefix: &str) -> Result<Vec<String>, String> { self.0.with_client(|c| Ok(c.deleted_under(prefix).into_iter().collect())) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        let mut all = self.0.with_client(|c| Ok(c.list_under(prefix).into_iter()
            .map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect()))?;
        self.saves().overlay(prefix, &mut all)?;
        // its own names only: any other file there is the person's, never read,
        // joined or freed as the app's
        all.retain(|(n, _): &(String, String)| commonty_app_core::apps::own_file(n));
        Ok(all)
    }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        commonty_app_core::apps::declared("movies", name)?;
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.0.by("movies").take_file(name, r)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> { self.saves().range(name, offset, len) }
    fn age(&self) -> Option<i64> {
        self.0.change_age().map(|a| a as i64)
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
        commonty_app_core::apps::declared("movies", name)?;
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
        Ok(self.c.lock().unwrap_or_else(|e| e.into_inner()).entries().into_iter().filter(|e| e.name.starts_with(prefix) && commonty_app_core::apps::own_file(&e.name))
            .map(|e| (e.name, format!("{}.{}", e.size, e.time))).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        commonty_app_core::apps::declared("movies", name)?;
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
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { commonty_app_core::apps::declared("movies", name)?; self.c.lock().unwrap_or_else(|e| e.into_inner()).put(name, bytes).map(|_| ()).map_err(|e| e.to_string()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.c.lock().unwrap_or_else(|e| e.into_inner()).delete(name).map(|_| ()).map_err(|e| e.to_string()) }
    fn update(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        commonty_app_core::apps::declared("movies", name)?;
        merged::update(&mut self.c.lock().unwrap_or_else(|e| e.into_inner()), name, join, change)
    }
    fn update_here(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        commonty_app_core::apps::declared("movies", name)?;
        merged::update_here(&mut self.c.lock().unwrap_or_else(|e| e.into_inner()), name, join, change)
    }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.c.lock().unwrap_or_else(|e| e.into_inner()).list_under(prefix).into_iter().filter(|l| commonty_app_core::apps::own_file(&l.name))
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
        self.d.with_shared(family(&self.space)?, false, |c| Ok(c.entries().into_iter().filter(|e| e.name.starts_with(prefix) && commonty_app_core::apps::own_file(&e.name)).map(|e| (e.name, format!("{}.{}", e.size, e.time))).collect()))
    }
    fn age(&self) -> Option<i64> { Some(0) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        let s = self.d.this_sitting().ok_or("locked")?;
        let k = (self.space.clone(), name.to_string());
        let held = s.memory(|m: &mut Mem| m.files.get(&k).cloned()).ok_or("locked")?;
        let f = match held {
            Some(f) => f,
            None => {
                let f = Arc::new(self.d.with_shared(family(&self.space)?, false, |c| c.range_file(name))?);
                s.memory(|m: &mut Mem| m.files.insert(k, f.clone()));
                f
            }
        };
        f.read_range(offset, len)
    }
}

// the Import screen's words for how far it has got
fn import_state(st: &Importing) -> Value {
    let adding: Vec<Value> = st.adding.iter().map(|(name, of, done)| {
        let now = if st.reading.0 == *name { st.reading.2.min(st.reading.1) } else { 0 };
        json!({ "name": name, "of": of, "done": done + now })
    }).collect();
    let plan: Vec<Value> = st.plan.iter().enumerate().map(|(i, t)| json!({ "at": i, "kind": t.kind, "name": t.name, "year": t.year,
        "files": t.files.iter().zip(&t.parsed).map(|(f, p)| json!({ "name": st.files[*f].1.name, "season": p.season, "episode": p.episode, "size": std::fs::metadata(&st.files[*f].0).map_or(0, |m| m.len()) })).collect::<Vec<_>>() })).collect();
    json!({ "plan": plan, "running": st.running, "done": st.done, "total": st.total, "bytes": st.bytes, "of": st.of, "current": st.current, "errors": st.errors, "already": st.already, "adding": adding, "unsaid": st.unsaid })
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
    fn movie_copy(&self, video: &str, how: Option<&str>, sound: u32) -> Option<(commonty_movies_convert::plan::Copy, String)>;
    fn movie_stored(&self, video: &str) -> Result<(String, u64, u64, String), String>;
    fn movie_file(&self, video: &str) -> Result<(u64, String), String>;
    fn movie_range(&self, video: &str, at: u64, len: u64) -> Result<Vec<u8>, String>;
    fn movie_cast_info(&self, video: &str) -> Result<library::Video, String>;
    fn movies_token(&self) -> Result<String, String>;
    #[cfg(not(target_os = "android"))]
    fn movies_import_picked(&self, picked: Vec<PathBuf>, show: bool) -> Result<Value, String>;
    #[cfg(not(target_os = "android"))]
    fn movies_import_dropped(&self) -> Result<Value, String>;
    fn movies_import_state(&self) -> Value;
    fn movies_import_run(&self, action: &Value) -> Result<(), String>;
    fn movies_import_jobs(&self, fresh: Vec<Job>) -> Result<(), String>;
    fn movies_resume(&self);
    fn movies_lookup(&self, action: &Value);
    fn movies_words(&self, space: &str);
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
        let run = |content: &mut Content<'_>, client: &mut commonty_storage::Client, _: &Arc<dyn commonty_storage::keys::DeviceKey>| {
            let shared = InShared { c: Mutex::new(content), dirty: Default::default() };
            let own = Own { c: Mutex::new(client), age };
            let out = f(&shared, &Mine(&own));
            if shared.dirty.load(std::sync::atomic::Ordering::SeqCst) {
                shared.c.into_inner().unwrap_or_else(|e| e.into_inner()).commit()?;
            }
            out
        };
        self.with_shared_client(family(space)?, writing, run)
    }

    /// What the person may do in an organisation's library: whether it is
    /// set up (its keys made, `Op::Open`), and whether they may add to it.
    fn movies_rights(&self, space: &str) -> Result<Value, String> {
        use commonty_accounts_core::access::{allows, same_where, Rung, Service, Where};
        let s = self.this_sitting().ok_or("locked")?;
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
        s.memory(|m: &mut Mem| m.rights.insert(space.to_string(), v.clone()));
        // for the next start of the app, also with no connection
        if let Err(e) = opened(self, space).and_then(|o| o.lib.read().unwrap_or_else(|e| e.into_inner()).put_local(RIGHTS, v.to_string().as_bytes())) { eprintln!("movies: what one may do there was not kept: {e}"); }
        Ok(v)
    }

    fn movies_rights_held(&self, space: &str) -> Value {
        if space == ME { return json!({ "shared": false, "ready": true, "read": true, "write": true }); }
        mem(self, |m| m.rights.get(space).cloned()).flatten()
            .or_else(|| match opened(self, space).and_then(|o| o.lib.read().unwrap_or_else(|e| e.into_inner()).local(RIGHTS)) {
                Ok(b) => b.and_then(|b| serde_json::from_slice(&b).ok()),
                Err(e) => { eprintln!("movies: what one may do there does not read: {e}"); None }
            })
            .unwrap_or_else(|| json!({ "shared": true, "ready": true, "read": true, "write": false }))
    }

    /// The space the window shows now.
    fn movies_space(&self) -> String {
        mem(self, |m| m.shown.clone()).flatten().unwrap_or_else(|| ME.into())
    }
    fn movies_unlocked(&self) -> Result<(), String> { self.with_client(|_| Ok(())) }

    fn movies(&self, action: &Value) -> Result<Value, String> {
        // never waits for a client out on the network: the library's first
        // screen is this device's copy, and what needs the client waits there
        self.unlocked_here()?;
        let space = space_of(action)?;
        // for Home's search, of what this device knows of a library. Movies shows
        // the space it did
        if action["do"] == "find" {
            if !self.dir.join("movies").exists() { return Ok(json!({ "hits": [] })); }
            let o = opened(self, &space)?;
            let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
            let now = commonty_app_device::device::now() as i64;
            let name = |v: &str| m.library().videos.get(v).map_or(String::new(), |v| video_json(&m, v, now)["name"].as_str().unwrap_or_default().to_string());
            let hits = commonty_movies_core::find::find(m.library(), action["query"].as_str().unwrap_or_default(), |t| shown_as(&m, t, now), name);
            return Ok(json!({ "hits": hits.into_iter().map(|h| {
                let (called, year) = shown_as(&m, h.title, now);
                let v = h.video.and_then(|v| m.library().videos.get(v));
                json!({ "id": h.title.id, "kind": h.title.kind, "name": called, "year": year,
                    "video": v.map(|v| json!({ "id": v.id, "season": v.season, "episode": v.episode, "name": name(&v.id) })) })
            }).collect::<Vec<_>>() }));
        }
        // for Files: every film and episode by a name a person reads. Movies shows
        // the space it did
        if action["do"] == "named" {
            let o = opened(self, &space)?;
            let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
            let now = commonty_app_device::device::now() as i64;
            return Ok(json!(crate::movies_named::named(m.library(), |t| shown_as(&m, t, now)).into_iter()
                .map(|(name, v)| json!({ "id": v.id, "title": v.title, "name": name, "size": v.size, "time": v.added })).collect::<Vec<_>>()));
        }
        mem(self, |m| m.shown = Some(space.clone()));
        let o = opened(self, &space)?;
        // the person's own storage: progress, ratings, their list and choices
        let own = Store(self);
        let mine = Mine(&own);
        let now = commonty_app_device::device::now() as i64;
        let what = action["do"].as_str().ok_or("say what to do")?;
        let held = || self.movies_rights_held(&space);
        let home_now = |converts: bool, rights: Value| {
            let mut h = home(&o.lib.read().unwrap_or_else(|e| e.into_inner()), &o.token, now, converts, rights);
            // changes to a shared library that were not made: said once
            h["refused"] = json!(crate::movies_waits::refused(self));
            h
        };
        // straight into the person's own library; not into a shared one, nor
        // while storage is not known here yet
        let straight = || Ok::<_, String>(space == ME && !crate::movies_waits::late(self)?);
        // else: here at once, there as soon as can be
        let waits = |c: Change| crate::movies_waits::change(self, &space, &o, c);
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
                if space == ME { if let Err(e) = crate::movies_here::take_over(self) { eprintln!("movies: downloads not taken over yet: {e}"); } }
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
                    "apart": lib.apart(id).iter().map(|v| json!({ "id": v.id, "season": v.season, "episode": v.episode, "file": v.name })).collect::<Vec<_>>(),
                    "videos": videos.iter().map(|v| video_json(&m, v, now)).collect::<Vec<_>>(), "next": next.map(|v| &v.id) }))
            }
            "subtitle" => {
                let n = action["n"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("say which subtitle")?;
                let (lang, vtt) = o.lib.read().unwrap_or_else(|e| e.into_inner()).subtitle(self.movies_reader(&space).as_ref(), id_of(action, "video")?, n)?;
                Ok(json!({ "lang": lang, "vtt": vtt }))
            }
            // the subtitles of the film being watched, added before they could be
            // read: here at once, and kept when this device may write now
            "words" => {
                let id = id_of(action, "video")?;
                let due = o.lib.read().unwrap_or_else(|e| e.into_inner()).wordless_one(id);
                let mut words = None;
                if let Some(due) = due {
                    let w = commonty_movies_store::read_words(self.movies_reader(&space).as_ref(), &due).ok_or("its subtitles could not be reached")?;
                    if space == ME || held()["write"] == json!(true) { keep_words(self, &space, &o, id, w.clone()); }
                    words = Some(w);
                }
                // what it has now: also when they were read since the page was drawn
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                let v = m.library().videos.get(id).ok_or("no such video")?;
                let kept = !commonty_movies_store::is_wordless(v);
                let (read, unread) = words.filter(|_| !kept).map_or_else(|| (Vec::new(), v.unread.clone()), |w| (w.read, w.unread));
                Ok(json!({ "subs": v.subtitles.iter().map(|(lang, _)| lang).collect::<Vec<_>>(), "kept": kept,
                    "read": read.iter().map(|(lang, vtt)| json!({ "lang": lang, "vtt": vtt })).collect::<Vec<_>>(),
                    "unread": unread.iter().map(|(lang, why)| json!({ "lang": lang, "why": why })).collect::<Vec<_>>() }))
            }
            "downloadRemove" => {
                o.lib.write().unwrap_or_else(|e| e.into_inner()).download_remove(id_of(action, "video")?)?;
                Ok(json!({ "ok": true }))
            }
            "downloads" => {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                let going = mem(self, |m| m.downloading.clone()).unwrap_or_default();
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
                    sound: action["sound"].as_str().map_or(was.sound, str::to_string),
                };
                // kept here at once; the person's own storage written with the library free
                o.lib.write().unwrap_or_else(|e| e.into_inner()).prefs_here(p.clone())?;
                // what is kept follows how many are kept ahead
                self.here_soon();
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
                o.lib.write().unwrap_or_else(|e| e.into_inner()).place_here(v, Place::new(at, of, now, &this_device()), store)?;
                // this title's, and any whose save failed before: one that
                // fails stays marked, and nothing is said
                if store { send_unsent(&o, &mine)?; }
                // watched to the end, with auto-remove: its download goes, and
                // the window asks for the next episodes
                // (a person's own is kept as every app's things are: movies_here.rs)
                if store && space == ME { crate::movies_here::watched(self, v)?; }
                let want = if store && space != ME && o.lib.read().unwrap_or_else(|e| e.into_inner()).prefs().auto_remove {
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
                if straight()? { o.lib.write().unwrap_or_else(|e| e.into_inner()).trash(&own, id, now)?; } else { waits(Change::Trash { id: id.into(), at: now })?; }
                Ok(json!({ "ok": true }))
            }
            // what was removed from this library, by name and when
            "trashed" => {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                let titles: Vec<Value> = m.library().trashed().iter().map(|t| {
                    let found = meta::shown(m.details(&t.id), now);
                    json!({ "id": t.id, "kind": t.kind, "name": found.map_or(t.name.as_str(), |f| f.title.as_str()), "year": found.and_then(|f| f.year).or(t.year), "trashed": t.trashed })
                }).collect();
                Ok(json!({ "titles": titles }))
            }
            "restore" => {
                let id = id_of(action, "id")?;
                if straight()? { o.lib.write().unwrap_or_else(|e| e.into_inner()).restore(&own, id)?; } else {
                    let when = o.lib.read().unwrap_or_else(|e| e.into_inner()).library().titles.get(id).and_then(|t| t.trashed);
                    waits(Change::Restore { id: id.into(), when })?;
                }
                Ok(json!({ "ok": true }))
            }
            "rename" => {
                let name = action["name"].as_str().map(str::trim).filter(|n| !n.is_empty() && n.len() < 200).ok_or("say the name")?.to_string();
                let year = action["year"].as_u64().and_then(|y| u32::try_from(y).ok());
                let unmatched = action["unmatched"].as_bool().unwrap_or(false);
                let id = id_of(action, "id")?.to_string();
                if straight()? {
                    let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                    m.change_title(&own, &id, |t| { t.name.clone_from(&name); t.year = year; t.unmatched = unmatched; t.tmdb = None; })?;
                    // asked again with the new name
                    m.set_details(&own, &id, Details { looked: 0, found: None })?;
                } else { waits(Change::Rename { id, name, year, unmatched })?; }
                Ok(json!({ "ok": true }))
            }
            // episodes that came in as a show each, put under the one name
            "together" => {
                let name = action["name"].as_str().map(str::trim).filter(|n| !n.is_empty() && n.len() < 200).ok_or("say the name")?.to_string();
                let videos: Vec<String> = action["videos"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
                let show = if straight()? { o.lib.write().unwrap_or_else(|e| e.into_inner()).together(&own, &videos, &name)? } else {
                    let (show, named) = o.lib.read().unwrap_or_else(|e| e.into_inner()).joins(&videos, &name)?;
                    waits(Change::Together { show: show.clone(), named, name, videos })?;
                    show
                };
                Ok(json!({ "id": show }))
            }
            "still" => {
                // a frame the window took from the film, for a title TMDB does not know
                let id = id_of(action, "id")?.to_string();
                let jpeg = action["jpeg"].as_array().ok_or("no picture")?.iter().filter_map(|x| x.as_u64().and_then(|x| u8::try_from(x).ok())).collect::<Vec<u8>>();
                if jpeg.len() < 4 || jpeg[..3] != [0xFF, 0xD8, 0xFF] || jpeg.len() > 2 << 20 { return Err("not a picture".into()); }
                let what = format!("still {id}");
                if straight()? {
                    let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                    let name = m.put_art(&own, &what, &jpeg)?;
                    m.set_still(&own, &id, &name)?;
                } else {
                    let art = o.lib.read().unwrap_or_else(|e| e.into_inner()).art_here(&what, &jpeg)?;
                    waits(Change::Still { id, art })?;
                }
                Ok(json!({ "ok": true }))
            }
            "goneSaid" => { o.lib.write().unwrap_or_else(|e| e.into_inner()).gone_said()?; Ok(json!({ "ok": true })) }
            "refusedSaid" => { crate::movies_waits::said(self, action["n"].as_u64().map_or(0, |n| n as usize))?; Ok(json!({ "ok": true })) }
            "importState" => Ok(self.movies_import_state()),
            // a page said how the import ended
            "importSaid" => { mem(self, |m| m.importing.unsaid = false); Ok(json!({})) }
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
    fn movie_copy(&self, video: &str, how: Option<&str>, sound: u32) -> Option<(commonty_movies_convert::plan::Copy, String)> {
        let o = opened(self, &self.movies_space()).ok()?;
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        copy_of(&m.library().videos.get(video)?.tracks, how?, sound)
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
    /// A video as the library knows it, for casting it.
    fn movie_cast_info(&self, video: &str) -> Result<library::Video, String> {
        let o = opened(self, &self.movies_space())?;
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        m.library().videos.get(video).cloned().ok_or_else(|| "no such video".into())
    }
    fn movies_token(&self) -> Result<String, String> { Ok(opened(self, &self.movies_space())?.token) }

    /// Files and folders the person picked, read for the Import screen:
    /// parsed and grouped here; the window sees names, never paths.
    #[cfg(not(target_os = "android"))]
    fn movies_import_picked(&self, picked: Vec<PathBuf>, show: bool) -> Result<Value, String> {
        self.movies_unlocked()?;
        let mut files = Vec::new();
        for p in picked {
            walk(&above(&p, std::env::home_dir().as_deref()), &p, 0, &mut files);
        }
        let incoming: Vec<Incoming> = files.iter().map(|(_, i)| i.clone()).collect();
        let plan = library::plan(&incoming, show);
        mem(self, |m| {
            if m.importing.running { return Err("an import is still adding files".to_string()); }
            m.importing = Importing { files, plan, ..Default::default() };
            Ok(())
        }).ok_or("locked")??;
        Ok(self.movies_import_state())
    }

    /// What was last dropped on the window, for Add to Movies: only paths
    /// the system's own drop gave, never ones the page names, and only once.
    #[cfg(not(target_os = "android"))]
    fn movies_import_dropped(&self) -> Result<Value, String> {
        self.movies_unlocked()?;
        let paths = mem(self, |m| m.dropped.take()).flatten()
            .filter(|(_, at)| at.elapsed() < std::time::Duration::from_secs(60)).map(|(p, _)| p).ok_or("nothing was dropped")?;
        // a folder dropped is a show's, as Add a show picks one
        let show = paths.len() == 1 && paths[0].is_dir();
        self.movies_import_picked(paths, show)
    }

    fn movies_import_state(&self) -> Value {
        let Some(mut st) = mem(self, |m| import_state(&m.importing)) else { return json!({ "plan": [], "running": false, "adding": [] }) };
        // files an import a lock stopped still has to add
        let waits = st["running"] == json!(false) && self.dir.join("movies").exists() && opened(self, ME).and_then(|o| pending(&o)).is_ok_and(|l| !l.is_empty());
        st["waiting"] = json!(waits);
        // those of a library that is not reached yet are on their covers too
        if waits {
            let mut covers: Vec<(String, u64)> = Vec::new();
            for j in opened(self, ME).and_then(|o| pending(&o)).unwrap_or_default() {
                let len = std::fs::metadata(&j.path).map_or(0, |m| m.len());
                match covers.iter_mut().find(|c| c.0 == j.name) { Some(c) => c.1 += len, None => covers.push((j.name, len)) }
            }
            st["adding"] = covers.into_iter().map(|(name, of)| json!({ "name": name, "of": of, "done": 0 })).collect();
        }
        st
    }

    /// Add what the screen settled on: `titles` [{ at, name, year, kind, skip }].
    /// Runs on its own thread; the screen reads `importState`.
    fn movies_import_run(&self, action: &Value) -> Result<(), String> {
        self.movies_unlocked()?;
        // into the library the window showed when Import ran
        let space = space_of(action)?;
        let jobs = mem(self, |m| {
            let st = &m.importing;
            let mut jobs = Vec::new();
            for e in action["titles"].as_array().into_iter().flatten() {
                let Some(t) = e["at"].as_u64().and_then(|i| st.plan.get(i as usize)) else { continue };
                if e["skip"].as_bool() == Some(true) { continue; }
                let name = e["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&t.name).to_string();
                let year = e["year"].as_u64().and_then(|y| u32::try_from(y).ok()).or(t.year);
                for (f, p) in t.files.iter().zip(&t.parsed) {
                    jobs.push(Job { space: space.clone(), kind: t.kind, name: name.clone(), year, path: st.files[*f].0.clone(), parsed: p.clone(), starts: 0, begun: 0 });
                }
            }
            jobs
        }).ok_or("locked")?;
        self.movies_import_jobs(jobs)
    }

    /// An import a lock or the app's end stopped goes on, after the unlock.
    /// Not while the person is choosing another: that one takes these along.
    fn movies_resume(&self) {
        if !self.dir.join("movies").exists() || mem(self, |m| m.importing.running || !m.importing.plan.is_empty()) != Some(false) { return; }
        match opened(self, ME).and_then(|o| pending(&o)) {
            Ok(list) if list.is_empty() => {}
            Ok(_) => if let Err(e) = self.movies_import_jobs(Vec::new()) { eprintln!("movies: the import did not go on: {e}"); },
            Err(e) => eprintln!("movies: {e}"),
        }
    }

    // `fresh`, after what an import before it left
    fn movies_import_jobs(&self, fresh: Vec<Job>) -> Result<(), String> {
        let s = self.this_sitting().ok_or("locked")?;
        let note = |f: &dyn Fn(&mut Importing)| { s.memory(|m: &mut Mem| f(&mut m.importing)); };
        let mine = opened(self, ME)?;
        let by_itself = fresh.is_empty();
        // a list that does not read is left as it is, and this import not kept
        let (mut left, keeps) = match pending(&mine) { Ok(l) => (l, true), Err(e) => { eprintln!("movies: {e}"); (Vec::new(), false) } };
        // one of them may have come in just before the stop: nothing to say of it
        let first = left.first().map(|j| j.path.clone());
        s.memory(|m: &mut Mem| {
            let st = &mut m.importing;
            if st.running { return Err("already adding".to_string()); }
            left.retain(|l| fresh.iter().all(|f| (&f.path, &f.space) != (&l.path, &l.space)));
            left.extend(fresh);
            st.running = true;
            // what was chosen is taken: nobody is choosing now (movies_resume)
            if !by_itself { (st.plan, st.files) = Default::default(); }
            st.unsaid = false;
            st.total = left.len();
            st.done = 0;
            st.of = 0;
            st.bytes = 0;
            st.errors.clear();
            st.already.clear();
            st.adding.clear();
            for j in &left {
                let len = std::fs::metadata(&j.path).map_or(0, |m| m.len());
                st.of += len;
                match st.adding.iter_mut().find(|a| a.0 == j.name) { Some(a) => a.1 += len, None => st.adding.push((j.name.clone(), len, 0)) }
            }
            Ok(())
        }).ok_or("locked")??;
        if keeps { keep_pending(&mine, &left); }
        let now = commonty_app_device::device::now() as i64;
        let mut spaces = std::collections::BTreeSet::new();
        // of a library that is not reached now: they go on by themselves (movies_waits.rs)
        let mut later: Vec<Job> = Vec::new();
        let keep = |later: &[Job], left: &[Job]| if keeps { keep_pending(&mine, &[later, left].concat()); };
        while !left.is_empty() {
            // locked: it goes on after the next unlock
            if !s.now() || self.movies_unlocked().is_err() { return Ok(()); }
            // storage is not known here yet: not begun, and no try of it
            if left[0].space == ME && !crate::movies_waits::current(self) {
                let j = left.remove(0);
                note(&|st| { st.total -= 1; st.adding.retain(|a| a.0 != j.name); });
                later.push(j);
                continue;
            }
            let Job { space, kind, name, year, path, parsed, starts, begun } = left[0].clone();
            let over = begun != this_start() && starts >= MOST_STARTS;
            let file = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
            note(&|st| st.current = file.clone());
            let o = if over { Err(format!("not added in {MOST_STARTS} tries; import it again")) } else { opened(self, &space) };
            let reached = std::cell::Cell::new(over);
            // each file its own session of a shared library, committed when it is in
            let res = o.and_then(|o| self.with_movies(&space, true, |b, _| {
                reached.set(true);
                // only now is it a try: a library not reached says nothing of the file
                if begun != this_start() {
                    left[0].begun = this_start();
                    left[0].starts += 1;
                    keep(&later, &left);
                }
                let p = path.clone();
                // each read counted on its title's cover as it goes up
                let (sitting, at) = (s.clone(), name.clone());
                let opener = move || -> std::io::Result<Box<dyn std::io::Read>> {
                    let f = std::fs::File::open(&p)?;
                    sitting.memory(|m: &mut Mem| m.importing.reading = (at.clone(), size, 0));
                    Ok(Box::new(Counted { r: std::io::BufReader::new(f), sitting: sitting.clone() }))
                };
                let container = file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
                // its length and tracks, from its index alone (probe.rs)
                let local = LocalFile::open(&path);
                let found = local.as_ref().and_then(|f| commonty_movies_core::probe::probe(&container, f)).unwrap_or_default();
                // its subtitles: sidecar files beside it, and the text tracks of a Matroska file or an MP4
                let mut subtitles = sidecars(&path);
                // text tracks the file holds that this cannot read, each said (the player's
                // Subtitles menu shows them as unreadable, never leaves them out)
                let mut unread: Vec<(String, String)> = Vec::new();
                for t in local.as_ref().map(|f| commonty_movies_core::subtitles::texts(&container, f)).unwrap_or_default() {
                    if let Some(why) = t.unread { unread.push((t.language, why)); }
                    else if !t.cues.is_empty() { subtitles.push((t.language, commonty_movies_core::subtitles::vtt(&t.cues))); }
                }
                let adding = Adding { name: file.clone(), size, parsed, kind, title: name.clone(), year, container, tracks: found.tracks, duration_ms: found.duration_ms, subtitles, unread };
                let ms = adding.duration_ms;
                let added = commonty_movies_store::add(&o.lib, b, &opener, adding, now)?;
                if added.already { return Ok(true); }
                let title = added.title;
                let wants_still = o.lib.read().unwrap_or_else(|e| e.into_inner()).library().titles.get(&title).is_some_and(|t| t.still.is_none());
                // a still from its own frames, for a title with no picture yet
                // (a tenth of the way in, not past five minutes), where this
                // computer can decode it, made with the library unlocked;
                // else a minute into its first playing
                if wants_still {
                    if let Some(jpeg) = local.as_ref().and_then(|f| crate::movies_convert::still_of(f, &container_of(&file), ms)) {
                        let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                        if m.library().titles.get(&title).is_some_and(|t| t.still.is_none()) {
                            let name = m.put_art(b, &format!("still {title}"), &jpeg)?;
                            m.set_still(b, &title, &name)?;
                        }
                    }
                }
                Ok::<_, String>(false)
            }));
            if res.is_err() && (!s.now() || self.movies_unlocked().is_err()) { return Ok(()); }
            // a shared library that nobody answers for is not the film's fault,
            // and one that is no longer theirs is said in plain words
            let theirs = if res.is_err() && space != ME && !over { Some(crate::movies_waits::may(self, &space)) } else { None };
            let passes = res.as_ref().is_err_and(|e| commonty_app_device::away::for_now(e));
            let waits = match &theirs { Some(Ok(true)) => passes || !reached.get(), Some(Err(_)) => true,
                // storage was known when it began, and is not now
                None => res.is_err() && space == ME && !over && !crate::movies_waits::current(self), _ => false };
            let res = if matches!(theirs, Some(Ok(false))) { Err("you can no longer add films to this library".into()) } else { res };
            if waits || res.is_err() && by_itself && space == ME && !reached.get() {
                // the app did not end at it: this was no try either
                later.push(Job { starts, begun, ..left.remove(0) });
                keep(&later, &left);
                note(&|st| { st.total -= 1; st.adding.retain(|a| a.0 != name); });
                continue;
            }
            left.remove(0);
            keep(&later, &left);
            spaces.insert(space);
            note(&|st| {
                st.done += 1;
                st.bytes += size;
                st.reading = Default::default();
                if let Some(a) = st.adding.iter_mut().find(|a| a.0 == name) { a.2 += size; }
                match &res {
                    Ok(true) if first.as_ref() == Some(&path) => {}
                    Ok(true) => st.already.push(file.clone()),
                    Ok(false) => {}
                    Err(e) => st.errors.push(format!("{file}: {e}")),
                }
            });
        }
        note(&|st| { st.running = false; st.current.clear(); st.unsaid = by_itself && st.done > 0; });
        if by_itself { self.tell_page("movies"); }
        if !later.is_empty() { crate::movies_waits::soon(self); }
        for space in spaces { self.movies_lookup(&json!({ "space": space })); }
        Ok(())
    }

    /// The subtitles of films added before an MP4's were read, a film at a
    /// time from its stored original, with nothing held while they are read.
    fn movies_words(&self, space: &str) {
        let Ok(o) = opened(self, space) else { return };
        if space != ME && self.movies_rights_held(space)["write"] != json!(true) { return; }
        let due = o.lib.read().unwrap_or_else(|e| e.into_inner()).wordless(20);
        for v in due {
            if self.movies_unlocked().is_err() { return; }
            let Some(words) = commonty_movies_store::read_words(self.movies_reader(space).as_ref(), &v) else { continue };
            keep_words(self, space, &o, &v.id, words);
        }
    }

    /// Ask TMDB about every title due (movies.md, Metadata): the title and
    /// year only, from this device, with the fleet's read token (from the
    /// users Worker). Pictures
    /// are kept in the library. Nothing is asked without a token.
    fn movies_lookup(&self, action: &Value) {
        let Ok(space) = space_of(action) else { return };
        self.movies_words(&space);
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
        if !matches!(space_of(action), Ok(s) if s != ME) {
            if let Err(e) = crate::movies_here::keep_one(self, &video) { eprintln!("movies: not kept on this device: {e}"); }
            return;
        }
        let Some(s) = self.this_sitting() else { return };
        if s.memory(|m: &mut Mem| m.downloading.insert(video.clone(), 0)) != Some(None) { return; }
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
                s.memory(|m: &mut Mem| m.downloading.insert(video.clone(), i)).ok_or("locked")?;
                if last { break; }
            }
            let done = o.lib.write().unwrap_or_else(|e| e.into_inner()).download_done(&video);
            done
        })();
        s.memory(|m: &mut Mem| m.downloading.remove(&video));
        if let Err(e) = res { eprintln!("movies: a download stopped: {e}"); }
    }
}

// Movies' share of "Keep recently viewed" (one budget with Photos and the map)
fn recent_cap(device: &Device) -> u64 {
    device.settings().cache_mb.saturating_mul(1 << 20).saturating_sub(commonty_app_device::hooks::held_except(device, &["movies"]))
}

/// What Movies' recent caches hold now, every library open here.
pub fn recent_held(device: &Device) -> u64 {
    let libs: Vec<_> = mem(device, |m| m.open.values().map(|o| o.lib.clone()).collect()).unwrap_or_default();
    libs.iter().map(|l| l.read().unwrap_or_else(|e| e.into_inner()).recent_bytes()).sum()
}

/// "Keep recently viewed" changed: every open library's cache follows.
pub fn recap(device: &Device) {
    let libs: Vec<_> = mem(device, |m| m.open.values().map(|o| o.lib.clone()).collect()).unwrap_or_default();
    for l in libs { l.read().unwrap_or_else(|e| e.into_inner()).set_recent(recent_cap(device)); }
}

// one key made, one library opened, at a time
static OPENING: Mutex<()> = Mutex::new(());

// this device's Movies cache key, sealed to its device key: made the first time
fn cache_key(dir: &std::path::Path, device_key: &dyn commonty_storage::keys::DeviceKey) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    commonty_storage::keys::key_in(dir, device_key).map_err(|e| e.to_string())
}

fn fingerprint_key(c: &commonty_storage::client::Client) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    let gen0 = c.ring().gen(0).map_err(|e| e.to_string())?;
    Ok(zeroize::Zeroizing::new(blake3::derive_key("commonty movies fingerprint v1", &gen0.data)))
}

/// At an unlock: what opening a library needs, made ready behind it for a
/// person who has used Movies here, so the first screen never waits for the
/// client (a sync holds it for minutes): this device's Movies cache key and
/// the account's fingerprint key, for that sitting alone, wiped at every lock.
pub fn keep_keys(sitting: &Sitting, c: &commonty_storage::client::Client) {
    let movies = sitting.device().dir.join("movies");
    if !movies.join("key.sealed").exists() { return; }
    let Ok(fp) = fingerprint_key(c) else { return };
    let device_key = c.device_key();
    sitting.device().behind("movies", move |s| {
        let key = {
            let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
            cache_key(&movies, device_key.as_ref())
        };
        drop(device_key);
        if let Ok(key) = key { s.memory(|m: &mut Mem| m.keys = Some((key, fp))); }
    });
}

// for the end-to-end tests (e2e.rs, Photos')
#[cfg(all(any(test, feature = "testing"), unix))]
pub fn keys_kept(device: &Device) -> bool {
    mem(device, |m| m.keys.is_some()).unwrap_or(false)
}

/// The libraries closed as at a restart, the keys kept as an unlock keeps them.
#[cfg(all(any(test, feature = "testing"), unix))]
pub fn close_libraries(device: &Device) {
    mem(device, |m| m.open.clear());
}

/// The titles of `space` whose place has not reached storage.
// only the Linux test of a place not yet saved uses it (e2e.rs)
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn unsent(device: &Device, space: &str) -> Vec<String> {
    opened(device, space).unwrap().lib.read().unwrap_or_else(|e| e.into_inner()).unsent()
}

// a film's subtitles read later than it was added: not kept now, they are read again
fn keep_words(device: &Device, space: &str, o: &Opened, id: &str, words: commonty_movies_store::Words) {
    let kept = device.with_movies(space, true, |b, _| o.lib.write().unwrap_or_else(|e| e.into_inner()).set_words(b, id, words));
    if let Err(e) = kept { eprintln!("movies: a film's subtitles not kept: {e}"); }
}

pub(crate) fn opened(device: &Device, space: &str) -> Result<Opened, String> {
    let s = device.this_sitting().ok_or("locked")?;
    let open = || s.memory(|m: &mut Mem| m.open.get(space).cloned()).ok_or("locked");
    if let Some(o) = open()? { return Ok(o); }
    let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(o) = open()? { return Ok(o); }
    let dir = device.dir.join("movies");
    // the keys kept from this sitting's unlock: a sync holding the client
    // never holds the library up. Else the client's (the first time here)
    let ready = s.memory(|m: &mut Mem| m.keys.clone()).ok_or("locked")?;
    let (key, fp_key) = match ready {
        Some(k) => k,
        None => {
            let (device_key, fp) = device.with_client(|c| Ok((c.device_key(), fingerprint_key(c)?)))?;
            (cache_key(&dir, device_key.as_ref())?, fp)
        }
    };
    // the person's own library where it always was; each organisation's beside it
    let cache = if space == ME { dir.join("cache") } else { dir.join("s").join(space) };
    let mut lib = Movies::open_with(&cache, *key, *fp_key, space, recent_cap(device))?;
    // what was changed here and is not there yet is shown as it was changed
    if let Err(e) = crate::movies_waits::of(device, space).and_then(|w| lib.set_waiting(w)) { eprintln!("movies: what waits for a library does not read: {e}"); }
    let lib = Arc::new(RwLock::new(lib));
    // a picture here goes only once its other copy is Stored on the boxes
    lib.read().unwrap_or_else(|e| e.into_inner()).set_safe(commonty_app_device::plans::safe(device.dir.clone()));
    let token = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let o = Opened { lib, token, space: space.to_string() };
    s.memory(|m: &mut Mem| m.open.insert(space.to_string(), o.clone())).ok_or("locked")?;
    Ok(o)
}

// the opening a `photo:` path's token names, of this device
fn by_token(device: &Device, token: &str) -> Result<Opened, String> {
    mem(device, |m| m.open.values().find(|o| o.token == token).cloned()).flatten().ok_or_else(|| "no such picture".into())
}

/// What of a file with `tracks` is copied as it is ("all": its picture and
/// soundtrack `nth`, "video": its picture, the sound made AAC), and the
/// MediaSource type of the result.
pub fn copy_of(tracks: &[library::Track], how: &str, nth: u32) -> Option<(commonty_movies_convert::plan::Copy, String)> {
    let audio = match how { "all" => true, "video" => false, _ => return None };
    let picture = tracks.iter().find(|t| t.kind == "video")?;
    let mut out = vec![picture.clone()];
    let sound = tracks.iter().filter(|t| t.kind == "audio").nth(nth as usize);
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
        commonty_movies_store::Range::Stored { name, at, len, total } => Ok((b.get_range(&name, at, len).map_err(unanswered)?, total)),
    }
}

// A part of a film the library has, of which no box gave a piece: nobody
// answered, so its player waits for it and goes on (away.rs)
fn unanswered(e: String) -> String {
    if e.contains("pieces could be read") { commonty_app_device::away::no_answer(e) } else { e }
}

// The library read from storage with nothing held, then taken in; read
// again when this device changed it meanwhile (a few times). If it was
// changed each time, what was read last is gone over once more where it
// stands, with nothing asked of storage and the library never held while
// storage is asked: what another device added is there, the change is kept
pub(crate) fn refresh(o: &Opened, b: &dyn Blobs, mine: &Mine) -> Result<(), String> {
    // what a person changed of a film deleted elsewhere stays or goes first
    let settled = commonty_movies_store::outlived::settle(b, &|v| o.lib.read().unwrap_or_else(|e| e.into_inner()).file_of(v)).unwrap_or_else(|e| {
        eprintln!("movies: what outlived a deletion is looked at again: {e}");
        Default::default()
    });
    if !settled.gone.is_empty() { o.lib.write().unwrap_or_else(|e| e.into_inner()).say_gone(settled.gone)?; }
    let mut over = None;
    for _ in 0..3 {
        let from = o.lib.read().unwrap_or_else(|e| e.into_inner()).snapshot();
        let mut got = Movies::fetch(from, b, mine)?;
        got.without(&settled.hidden);
        over = o.lib.write().unwrap_or_else(|e| e.into_inner()).apply(got)?;
        if over.is_none() { break; }
    }
    if let Some(read) = over { o.lib.write().unwrap_or_else(|e| e.into_inner()).apply_over(read)?; }
    send_unsent(o, mine)
}

// A place, rating or list mark kept here whose save to the person's own storage
// failed is sent with the next save or sync, with the library free
pub(crate) fn send_unsent(o: &Opened, mine: &Mine) -> Result<(), String> {
    let titles = o.lib.read().unwrap_or_else(|e| e.into_inner()).unsent();
    for title in titles {
        let (name, record) = o.lib.read().unwrap_or_else(|e| e.into_inner()).record_of(&title)?;
        match Movies::store_record_as(mine, &name, record.clone()) {
            Ok(()) => o.lib.write().unwrap_or_else(|e| e.into_inner()).sent(&title, &record)?,
            Err(e) => eprintln!("movies: the record of {title} not sent yet: {e}"),
        }
    }
    Ok(())
}

// Every picture the screens draw, kept on this device, read with the library free
pub(crate) fn fetch_art(o: &Opened, b: &dyn Blobs) {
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
// a title's name and year: as looked up, else as it came
fn shown_as(m: &Movies, t: &library::Title, now: i64) -> (String, Option<u32>) {
    let found = meta::shown(m.details(&t.id), now);
    (found.map_or(&t.name, |f| &f.title).clone(), found.and_then(|f| f.year).or(t.year))
}

fn title_json(m: &Movies, t: &library::Title, now: i64) -> Value {
    let found = meta::shown(m.details(&t.id), now);
    let (name, year) = shown_as(m, t, now);
    let lib = m.library();
    let count = lib.videos_of(&t.id).count();
    json!({
        "id": t.id, "kind": t.kind, "name": name, "year": year,
        "overview": found.map_or("", |f| f.overview.as_str()), "poster": found.and_then(|f| f.poster.clone()), "backdrop": found.and_then(|f| f.backdrop.clone()),
        "still": t.still, "count": count, "added": lib.videos_of(&t.id).map(|v| v.added).max().unwrap_or(t.added),
        "rating": m.records().get(&t.id).and_then(|r| r.rating), "listed": m.records().get(&t.id).is_some_and(|r| r.listed),
        "size": lib.videos_of(&t.id).map(|v| v.size).sum::<u64>(),
    })
}

fn place_json(p: Option<&Place>) -> Value {
    p.map_or(Value::Null, |p| json!({ "at": p.at, "of": p.of, "when": p.when, "device": p.device, "done": p.done, "started": p.started() }))
}

/// The languages of a file's soundtracks, in the file's order.
pub fn sounds_of(tracks: &[library::Track]) -> Vec<&str> {
    tracks.iter().filter(|t| t.kind == "audio").take(commonty_movies_convert::plan::MOST_SOUNDS as usize).map(|t| t.language.as_str()).collect()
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
        // its soundtracks, each by its language ("" where the file names none)
        "sounds": sounds_of(&v.tracks),
        "subs": v.subtitles.iter().map(|(lang, _)| lang).collect::<Vec<_>>(),
        // text tracks in it this could not read: language and why
        "unread": v.unread.iter().map(|(lang, why)| json!({ "lang": lang, "why": why })).collect::<Vec<_>>(),
        // added before they could be read: the player asks for them ("words")
        "wordless": commonty_movies_store::is_wordless(v),
        // picture subtitles inside the file, burned in by a converter
        "burn": v.tracks.iter().filter(|t| t.kind == "text").enumerate()
            .filter(|(_, t)| commonty_movies_core::subtitles::is_image(&t.codec)).map(|(i, t)| json!({ "n": i, "lang": t.language })).collect::<Vec<_>>() })
}

/// A recording's or film's sound as 16 kHz mono samples, decoded in the containment
/// conversions run in: what the window hands to Dictation for the recordings it transcribes.
pub fn decode_audio(extension: &str, total: u64, read: Arc<dyn Fn(u64, u64) -> Result<Vec<u8>, String> + Send + Sync>) -> Option<Vec<f32>> {
    commonty_movies_convert::audio::pcm_of(extension, total, read, std::time::Duration::from_secs(3600))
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
        "listed": commonty_movies_core::progress::listed(m.records()).into_iter().filter(|t| lib.videos_of(t).next().is_some()).collect::<Vec<_>>(),
        "next": next, "film": films,
        "credit": meta::credit(lib.titles().filter_map(|t| m.details(&t.id)), now),
        "converts": converts,
        // entries the last refresh could not read (tried again by the page)
        "unread": m.unread(),
        // changed here, and deleted on another device: said once
        "gone": m.gone(),
        "space": space,
        "subtitles": { "language": m.prefs().language, "size": m.prefs().size },
        "sound": { "volume": m.prefs().volume, "muted": m.prefs().muted, "language": m.prefs().sound },
        "lookup": m.prefs().lookup,
        "downloads": { "autoRemove": m.prefs().auto_remove, "ahead": m.prefs().ahead,
            "videos": m.downloads().iter().map(|(v, d)| (v.clone(), json!(d.done))).collect::<serde_json::Map<String, Value>>() },
    })
}



// Where the folders a picked path lies in are counted from: a few up, as a
// season's folder or an episode picked alone is of the show those name, and
// not the person's home or what holds it
#[cfg(not(target_os = "android"))]
fn above(p: &std::path::Path, home: Option<&std::path::Path>) -> PathBuf {
    let up = p.ancestors().skip(1).take(4).last().unwrap_or(p);
    match home { Some(h) if h.starts_with(up) && p.starts_with(h) => h.into(), _ => up.into() }
}

// files under a picked path, at most a few folders deep, with the folders
// between `base` and each file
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
    let b = req.call().map_err(|e| match e { ureq::Error::StatusCode(401) => REFUSED.to_string(), e => commonty_app_device::away::asking("TMDB did not answer", &e) })?.body_mut().with_config().limit(2 << 20).read_to_vec().map_err(|e| e.to_string())?;
    serde_json::from_slice(&b).map_err(|e| e.to_string())
}

fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let b = agent().get(url).call().map_err(|e| commonty_app_device::away::asking("TMDB did not answer", &e))?.body_mut().with_config().limit(8 << 20).read_to_vec().map_err(|e| e.to_string())?;
    if b.len() < 3 || b[..3] != [0xFF, 0xD8, 0xFF] { return Err("not a JPEG".into()); }
    Ok(b)
}

// What a sync holding the storage would have refused is kept by core's saves
#[cfg(all(test, unix))]
mod kept_when_busy {
    use super::*;
    use commonty_app_device::testing::{alone, hold_client, PIN};

    // The release and this version wrote files and records in turn in one folder
    #[test]
    fn a_folder_two_versions_worked_in_has_every_change() {
        crate::register();
        commonty_app_device::testing::between(|d| {
            let s = Store(d);
            let mut all: Vec<_> = d.with_client(|c| Ok(c.list_under("movies/x/"))).unwrap().into_iter().map(|l| l.name).map(|n| (n.clone(), String::from_utf8(s.get(&n).unwrap()).unwrap())).collect();
            all.sort();
            let all: Vec<_> = all.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
            assert_eq!(all, [("movies/x/file", "two"), ("movies/x/made", "changed"), ("movies/x/record", "three")]);
        });
    }

    // A file changed, made and deleted, and a record changed, by an app that
    // ends at every step; the change also while a sync has the storage
    #[test]
    fn a_change_is_there_whichever_step_the_app_ends_at() {
        use commonty_app_device::testing::{ended_at_every_step, hold_client};
        crate::register();
        let (one, gone, new) = (format!("movies/m/{}", "1".repeat(32)), format!("movies/m/{}", "2".repeat(32)), format!("movies/m/{}", "3".repeat(32)));
        let shows = |d: &Device| {
            let s = Store(d);
            let all: Vec<String> = s.list("movies/m/").unwrap().into_iter().map(|(n, _)| format!("{n} {}", String::from_utf8(s.get(&n).unwrap()).unwrap())).collect();
            format!("{all:?}")
        };
        let before = |d: &Device| {
            Store(d).put(&one, b"one").unwrap();
            Store(d).put(&gone, b"old").unwrap();
        };
        let newest: commonty_storage::merged::Join = |_, b, _| Some(b.to_vec());
        let mine: commonty_storage::merged::Join = |_, _, b| Some(b.to_vec());
        type Step<'a> = &'a (dyn Fn(&Device) -> Result<(), String> + Sync);
        let changes: [Step; 9] = [
            &|d| Store(d).put(&one, b"two"),
            &|d| { let _sync = hold_client(d); Store(d).put(&one, b"two") },
            &|d| Store(d).put(&new, b"new"),
            &|d| Store(d).delete(&gone),
            &|d| Store(d).update(&one, newest, &mut |_| Ok(Some(b"joined".to_vec()))).map(drop),
            &|d| Store(d).change(&one, mine, None, b"one", b"two", true).map(drop),
            &|d| { let _sync = hold_client(d); Store(d).change(&one, mine, None, b"one", b"two", true).map(drop) },
            &|d| { let _sync = hold_client(d); Store(d).update_here(&one, newest, &mut |_| Ok(Some(b"joined".to_vec()))).map(drop) },
            &|d| { let _sync = hold_client(d); Store(d).put_stamped(&new, b"new").map(drop) },
        ];
        for change in changes {
            ended_at_every_step(&before, change, &shows);
        }
    }

    // another device's version of a file this one writes whole is never let
    // go unread, a sync under way or not
    #[cfg(unix)]
    #[test]
    fn a_copy_beside_a_file_stays_when_it_is_written() {
        crate::register();
        let (one, other) = (format!("movies/m/{}", "1".repeat(32)), format!("movies/m/{}", "2".repeat(32)));
        commonty_app_device::testing::a_copy_stays_beside_a_write("movies", &one, &other, &|d, n, b| Store(d).put(n, b), &|d, n| Store(d).get(n));
    }

    #[test]
    fn a_write_and_a_delete_are_kept_while_a_sync_holds_the_storage() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let s = Store(&d);
        let (changed, gone) = (format!("movies/m/{}", "c".repeat(32)), format!("movies/m/{}", "d".repeat(32)));
        let listed = || s.list("movies/m/").unwrap().into_iter().map(|l| l.0).collect::<Vec<_>>();
        s.put(&changed, b"one").unwrap();
        s.put(&gone, b"old").unwrap();
        assert_eq!(s.get(&changed).unwrap(), b"one");

        let sync = hold_client(&d);
        s.put(&changed, b"two").unwrap();
        s.delete(&gone).unwrap();
        assert_eq!(s.get(&changed).unwrap(), b"two", "read back at once");
        assert_eq!(s.get_range(&changed, 1, 9).unwrap(), b"wo", "a part of it too, to its end");
        assert!(s.get_range(&gone, 0, 1).is_err());
        assert!(s.get(&gone).is_err(), "deleted at once");
        assert_eq!(listed(), [changed.as_str()]);
        drop(sync);

        // given to storage before the next change there
        d.with_client_mut(|c| {
            assert_eq!(c.get(&changed).map_err(|e| e.to_string())?, b"two");
            assert!(c.heads_of(&gone).is_empty(), "the delete reached storage");
            Ok(())
        })
        .unwrap();
        assert_eq!(s.get(&changed).unwrap(), b"two");
        assert!(s.get(&gone).is_err());
        assert_eq!(listed(), [changed.as_str()]);
    }

    #[test]
    fn a_later_write_is_not_undone_by_one_still_kept() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let s = Store(&d);
        let f = format!("movies/m/{}", "f".repeat(32));
        s.put(&f, b"one").unwrap();
        let sync = hold_client(&d);
        s.put(&f, b"two").unwrap();
        drop(sync);
        // the storage is free again, and what was kept still waits
        s.put(&f, b"three").unwrap();
        assert_eq!(s.get(&f).unwrap(), b"three");
        d.with_client_mut(|c| {
            assert_eq!(c.get(&f).map_err(|e| e.to_string())?, b"three");
            assert_eq!(c.heads_of(&f).len(), 1, "no copy beside it");
            Ok(())
        })
        .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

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

    // Storage that changes this device's library while each of the first three reads is under way (the
    // reads are overtaken), and answers a fourth read only when `release` is set
    struct Overtaking<'a> {
        inner: &'a Mem,
        lib: Arc<RwLock<Movies>>,
        reads: AtomicUsize,
        fourth: AtomicBool,
        release: AtomicBool,
    }
    impl Blobs for Overtaking<'_> {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.inner.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.inner.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.inner.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
            if p == "movies/t/" {
                let n = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
                if n <= 3 {
                    let name = format!("Mine {n}");
                    self.lib.write().unwrap().title_for(self.inner, library::Kind::Film, &name, None, 100 + n as i64).unwrap();
                } else {
                    self.fourth.store(true, Ordering::SeqCst);
                    let t = Instant::now();
                    while !self.release.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(20) { std::thread::sleep(Duration::from_millis(5)); }
                }
            }
            self.inner.list(p)
        }
        fn age(&self) -> Option<i64> { Some(0) }
    }

    fn within(what: &str, f: impl Fn() -> bool) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(2) { if f() { return true; } std::thread::sleep(Duration::from_millis(5)); }
        eprintln!("not within 2 s: {what}");
        false
    }

    fn opened(dir: &std::path::Path, key: u8) -> Opened {
        let lib = Arc::new(RwLock::new(Movies::open(dir, [key; 32], [key + 100; 32], "me").unwrap()));
        Opened { lib, token: "t".into(), space: "me".into() }
    }

    // A refresh that this device's changes overtake three times goes over what it read once more, where it stands: it never
    // holds the library while it asks storage, so the library opens, is played from, changed and saved meanwhile
    #[test]
    fn a_refresh_that_keeps_being_overtaken_never_holds_the_library_and_loses_nothing() {
        let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mem, own) = (Mem::default(), Mem::default());
        // another device's title is in storage
        let mut other = Movies::open(d2.path(), [2; 32], [102; 32], "me").unwrap();
        let theirs = other.title_for(&mem, library::Kind::Film, "Theirs", None, 50).unwrap();
        let o = opened(d1.path(), 1);
        let b = Overtaking { inner: &mem, lib: o.lib.clone(), reads: AtomicUsize::new(0), fourth: AtomicBool::new(false), release: AtomicBool::new(false) };
        std::thread::scope(|s| {
            let done = s.spawn(|| refresh(&o, &b, &Mine(&own)));
            // until the refresh is at its fourth read (if it makes one) or is over
            let t = Instant::now();
            while !b.fourth.load(Ordering::SeqCst) && !done.is_finished() && t.elapsed() < Duration::from_secs(10) { std::thread::sleep(Duration::from_millis(5)); }
            // the library is free to be opened, played from, changed and saved while the refresh is under way
            let free = within("the library is read", || o.lib.try_read().is_ok())
                && within("the library is changed and saved", || match o.lib.try_write() {
                    Ok(mut m) => { m.title_for(&mem, library::Kind::Film, "Meanwhile", None, 200).is_ok() }
                    Err(_) => false,
                })
                && within("a place is asked for", || o.lib.try_read().is_ok_and(|m| m.video_plan("nothing", 0, 1).is_err()));
            b.release.store(true, Ordering::SeqCst);
            done.join().unwrap().unwrap();
            assert!(free, "the library was held while storage was asked");
        });
        assert!(!b.fourth.load(Ordering::SeqCst), "a fourth read of storage was begun");
        let m = o.lib.read().unwrap();
        let names: Vec<&str> = m.library().titles.values().map(|t| t.name.as_str()).collect();
        for want in ["Mine 1", "Mine 2", "Mine 3", "Meanwhile", "Theirs"] { assert!(names.contains(&want), "{want} is not in {names:?}"); }
        assert!(m.library().titles.contains_key(&theirs));
    }
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod whose {
    use super::*;

    // a person may have a folder called movies: what is in it is no concern of
    // the app's, which reads, joins and frees what it lists
    #[test]
    fn an_app_lists_its_own_files_alone() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some("654321")).unwrap();
        let own = format!("movies/o/{id}", id = "a".repeat(32));
        for n in [own.as_str(), "movies/o/film.mkv", "movies/film.mkv", "movies/s/one/1"] {
            d.save_file(n, b"1").unwrap();
        }
        let names: Vec<String> = Store(&d).list("movies/").unwrap().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, [own]);
    }

    #[test]
    fn a_season_or_an_episode_picked_alone_is_of_its_show_and_never_of_the_home() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("me");
        let named = |lies: &str, picked: &str| {
            let f = home.join(lies);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, b"x").unwrap();
            let (p, mut files) = (home.join(picked), vec![]);
            walk(&above(&p, Some(&home)), &p, 0, &mut files);
            let files: Vec<Incoming> = files.into_iter().map(|f| f.1).collect();
            library::plan(&files, false)[0].name.clone()
        };
        assert_eq!(named("Films/Bonanza/Season 1/S01E01.mkv", "Films/Bonanza/Season 1"), "Bonanza");
        assert_eq!(named("Films/Maverick/S01E01.mkv", "Films/Maverick/S01E01.mkv"), "Maverick");
        assert_eq!(named("S01E01.mkv", "S01E01.mkv"), "S01E01");
    }
}
