//! The Files drive in the app (docs/design/files-drive.md): "Keep on this
//! device" and what is kept, on the drive core's pins, kept sealed in this
//! device's folder with a key sealed to the device key; the drive's share of
//! "Space for recent things" (recent.rs); what the Files screen asks of it
//! (what each name is on this device, renames, deletions, new folders,
//! Trash) and the drive's notes (drive_notes.rs); and each system's layer
//! (Linux: FUSE at ~/Commonty, `linux.rs`; Windows: Cloud Files at
//! %USERPROFILE%\Commonty, `windows.rs`; Android: a DocumentsProvider,
//! `android.rs`), with the worker they share (`worker.rs`).
use commonty_app_device::device::Device;
use commonty_app_org::prelude::*;
use commonty_drive::cache::{Cache, Pins, Room};
use commonty_drive::names::System;
use commonty_drive::tree::{self, File, Id, Kind, Sources, Space, Tree};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "linux")]
mod bookmarks;
mod content;
#[cfg(windows)]
mod cf;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod fs;
#[cfg(target_os = "linux")]
mod fuse;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", target_os = "android", windows))]
mod local;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod posix;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod provider;
#[cfg(any(target_os = "linux", target_os = "android", windows))]
mod read;
#[cfg(any(target_os = "linux", target_os = "android", windows))]
mod scratch;
#[cfg(target_os = "linux")]
mod walk_load;
#[cfg(any(windows, all(test, target_os = "linux")))]
mod win;
#[cfg(windows)]
mod windows;
#[cfg(any(target_os = "linux", target_os = "android", windows))]
mod worker;
#[cfg(all(test, target_os = "linux"))]
mod fs_tests;
#[cfg(all(test, target_os = "linux"))]
mod provider_tests;
#[cfg(all(test, target_os = "linux"))]
mod provider_model;
#[cfg(all(test, windows))]
mod win_tests;

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Action {
    /// what is kept on this device, of every space, and the room it takes
    Kept,
    /// "Keep on this device" on a file or folder, or off ("Free up space"):
    /// of `root` ("" the person's own, else a space's record), or the
    /// space shown
    Keep {
        name: String,
        folder: bool,
        on: bool,
        #[serde(default)]
        root: Option<String>,
    },
    /// the folder in the file manager: on, mounted, why not, and whether
    /// its first run is still to be said
    Status,
    /// what the drive tells the window (drive_notes.rs); answered locked too
    Notes,
    /// the person's answer to one of them
    Answer { answer: String, space: Option<String>, name: Option<String> },
    /// a file or folder of the space shown renamed or moved
    Rename { name: String, to: String, folder: bool },
    /// a file or folder of the space shown deleted (one's own: kept in Trash)
    Delete { name: String, folder: bool },
    /// a new, empty folder in the space shown
    NewFolder { name: String },
    /// what was deleted, newest first
    Trash,
    /// put back from Trash
    PutBack { name: String },
}

// the pins by device directory, read once a sitting and gone at the lock,
// with the key that seals them
struct Held {
    key: zeroize::Zeroizing<[u8; 32]>,
    cache: Cache,
}
fn held() -> &'static Mutex<HashMap<PathBuf, Held>> {
    static H: OnceLock<Mutex<HashMap<PathBuf, Held>>> = OnceLock::new();
    H.get_or_init(Default::default)
}

// how many times each device locked: a key read before a lock is never
// held after it
fn locks() -> &'static Mutex<HashMap<PathBuf, u64>> {
    static L: OnceLock<Mutex<HashMap<PathBuf, u64>>> = OnceLock::new();
    L.get_or_init(Default::default)
}
fn locks_of(dir: &Path) -> u64 {
    locks().lock().unwrap_or_else(|e| e.into_inner()).get(dir).copied().unwrap_or(0)
}

// the pins and their key, read with no lock held, kept only when no lock
// came meanwhile; otherwise dropped (the key zeroized) and the call is locked
fn admit(dir: &Path, read_at: u64, h: Held) -> Result<(), String> {
    let mut all = held().lock().unwrap_or_else(|e| e.into_inner());
    if locks_of(dir) != read_at {
        return Err("locked".into());
    }
    all.entry(dir.to_path_buf()).or_insert(h);
    Ok(())
}

const PINS: &str = "pins";

// this device's drive key, sealed to its device key: made the first time
fn drive_key(dir: &Path, device_key: &dyn commonty_storage::keys::DeviceKey) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    Ok(zeroize::Zeroizing::new(match std::fs::read(dir.join("key.sealed")) {
        Ok(b) => {
            let open = zeroize::Zeroizing::new(device_key.unseal(&b).map_err(|e| e.to_string())?);
            open.as_slice().try_into().map_err(|_| "a damaged drive key")?
        }
        Err(_) => {
            let k: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
            let s = commonty_storage::keys::seal_to(&device_key.seal_public(), &k).map_err(|e| e.to_string())?;
            commonty_storage::boxes::atomic_write(dir, "key.sealed", &s, None).map_err(|e| e.to_string())?;
            k
        }
    }))
}

pub(crate) fn room(device: &Device) -> Room {
    let (free, total) = commonty_storage::boxes::disk_space(&device.dir).unwrap_or((0, 0));
    Room { free, total }
}

fn with_cache<T>(device: &Device, f: impl FnOnce(&mut Cache) -> T, save: bool) -> Result<T, String> {
    let dir = device.dir.join("drive");
    // read with no lock of the drive's held: the client, and the other
    // recent caches, may be waiting on it (recent.rs asks what it holds)
    if !held().lock().unwrap_or_else(|e| e.into_inner()).contains_key(&device.dir) {
        let read_at = locks_of(&device.dir);
        let device_key = device.with_client(|c| Ok(c.device_key()))?;
        let key = drive_key(&dir, device_key.as_ref())?;
        let pins: Pins = match std::fs::read(dir.join(PINS)) {
            Ok(sealed) => {
                let plain = commonty_storage::crypto::open(&key, PINS.as_bytes(), &sealed).map_err(|e| e.to_string())?;
                serde_json::from_slice(&plain).map_err(|e| e.to_string())?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Pins::default(),
            Err(e) => return Err(e.to_string()),
        };
        let mut cache = Cache::new(commonty_app_device::recent::budget(device), pins);
        cache.set_others(commonty_app_device::recent::others(device, "drive"));
        admit(&device.dir, read_at, Held { key, cache })?;
    }
    let mut h = held().lock().unwrap_or_else(|e| e.into_inner());
    let held = h.get_mut(&device.dir).ok_or("locked")?;
    let out = f(&mut held.cache);
    if save {
        save_pins(&dir, held)?;
    }
    Ok(out)
}

fn save_pins(dir: &Path, held: &Held) -> Result<(), String> {
    let plain = serde_json::to_vec(held.cache.pins()).map_err(|e| e.to_string())?;
    let sealed = commonty_storage::crypto::seal(&held.key, PINS.as_bytes(), &plain).map_err(|e| e.to_string())?;
    commonty_storage::boxes::atomic_write(dir, PINS, &sealed, None).map_err(|e| e.to_string())
}

/// Something of the drive's kept in its folder sealed under the drive's
/// key (Android's document ids): only while the key is held (unlocked)
#[cfg(target_os = "android")]
pub(crate) fn keep_sealed(dir: &Path, name: &str, plain: &[u8]) -> Result<(), String> {
    let h = held().lock().unwrap_or_else(|e| e.into_inner());
    let held = h.get(dir).ok_or("locked")?;
    let sealed = commonty_storage::crypto::seal(&held.key, name.as_bytes(), plain).map_err(|e| e.to_string())?;
    commonty_storage::boxes::atomic_write(&dir.join("drive"), name, &sealed, None).map_err(|e| e.to_string())
}

/// The same read back: None when nothing was kept, an error while locked or
/// when what was kept does not open
#[cfg(target_os = "android")]
pub(crate) fn read_sealed(dir: &Path, name: &str) -> Result<Option<Vec<u8>>, String> {
    let sealed = match std::fs::read(dir.join("drive").join(name)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let h = held().lock().unwrap_or_else(|e| e.into_inner());
    let held = h.get(dir).ok_or("locked")?;
    commonty_storage::crypto::open(&held.key, name.as_bytes(), &sealed).map(Some).map_err(|e| e.to_string())
}

/// The same with the pins already held, never read in (that needs the
/// client): what the drive's callbacks use. None while locked
#[cfg_attr(not(any(target_os = "linux", target_os = "android", windows)), allow(dead_code))]
pub(crate) fn held_cache<T>(dir: &Path, f: impl FnOnce(&mut Cache) -> T, save: bool) -> Option<T> {
    let mut h = held().lock().unwrap_or_else(|e| e.into_inner());
    let held = h.get_mut(dir)?;
    let out = f(&mut held.cache);
    if save {
        if let Err(e) = save_pins(&dir.join("drive"), held) {
            eprintln!("drive: pins not saved: {e}");
        }
    }
    Some(out)
}

/// The drive started with the app, where this system has its layer
pub(crate) fn start(app: &tauri::AppHandle) {
    #[cfg(target_os = "linux")]
    linux::start(app);
    #[cfg(target_os = "android")]
    android::start(app);
    #[cfg(windows)]
    windows::start(app);
    #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
    let _ = app;
}

/// The switch "Files in the file manager" moved: the worker mounts or
/// unmounts at once
pub(crate) fn switched(device: &Device) {
    #[cfg(target_os = "linux")]
    let _ = linux::status(device);
    #[cfg(target_os = "android")]
    let _ = android::status(device);
    #[cfg(windows)]
    let _ = windows::status(device);
    #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
    let _ = device;
}

/// This device was removed from the account: the drive's kept chunks go
pub(crate) fn revoked() {
    #[cfg(any(target_os = "linux", target_os = "android", windows))]
    worker::revoked();
}

/// At an unlock: staged saves left from before (a quit, a crash) taken in;
/// the drive's own from this sitting wait for its worker, which commits
/// them in order with the renames and deletions around them
pub(crate) fn take_staged(client: &mut commonty_storage::client::Client) {
    #[cfg(any(target_os = "linux", target_os = "android", windows))]
    if worker::take_leftovers_now(client) {
        return;
    }
    if let Err(e) = client.take_staged() {
        eprintln!("staged saves not taken in yet: {e}");
    }
}

/// The folder in the file manager: on, mounted, and why not
fn status(device: &Device) -> Value {
    #[cfg(target_os = "linux")]
    return linux::status(device);
    #[cfg(target_os = "android")]
    return android::status(device);
    #[cfg(windows)]
    return windows::status(device);
    #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
    json!({ "on": device.settings().drive, "mounted": false, "problem": Value::Null })
}

/// The mass deletion held: "Delete them" or "Put them back", up to the
/// question's last deletion (those after are asked about anew)
pub(crate) fn mass_answer(program: &str, delete: bool, upto: u64) -> Result<Value, String> {
    #[cfg(any(target_os = "linux", target_os = "android", windows))]
    return worker::answer(program, delete, upto);
    #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
    {
        let _ = (program, delete, upto);
        Err("the drive's layer is not on this system yet".into())
    }
}

/// The folder shown in the file manager (the first run's Open folder)
pub(crate) fn open_folder(app: &tauri::AppHandle) {
    #[cfg(target_os = "linux")]
    let at = linux::mount_point();
    #[cfg(windows)]
    let at = windows::folder();
    #[cfg(any(target_os = "linux", windows))]
    if let Some(p) = at {
        use tauri_plugin_opener::OpenerExt;
        if let Err(e) = app.opener().open_path(p.to_string_lossy(), None::<&str>) {
            eprintln!("drive: the folder not opened: {e}");
        }
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = app;
}

/// The walk's drive under load (walk_load.rs)
pub(crate) fn walk(action: &Value) -> Result<Value, String> {
    #[cfg(target_os = "linux")]
    return walk_load::walk(action);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = action;
        Err("the drive's layer is not on this system yet".into())
    }
}

/// The client in hand at an unlock or a sync: the drive's tree and plans
pub(crate) fn synced(device: &Device, c: &commonty_storage::client::Client) {
    #[cfg(any(target_os = "linux", target_os = "android", windows))]
    worker::synced(device, c);
    #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
    let _ = (device, c);
}

/// The device locked: the pins and their key leave memory.
pub(crate) fn forget(dir: &Path) {
    {
        let mut all = held().lock().unwrap_or_else(|e| e.into_inner());
        *locks().lock().unwrap_or_else(|e| e.into_inner()).entry(dir.to_path_buf()).or_default() += 1;
        all.remove(dir);
    }
    space_folders().lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| k.0 != dir);
    #[cfg(any(target_os = "linux", target_os = "android", windows))]
    worker::locked();
}

/// "Space for recent things" changed, or what the other recent caches hold.
pub(crate) fn recap(device: &Device) {
    let (b, others) = (commonty_app_device::recent::budget(device), commonty_app_device::recent::others(device, "drive"));
    if let Some(h) = held().lock().unwrap_or_else(|e| e.into_inner()).get_mut(&device.dir) {
        h.cache.set_budget(b);
        h.cache.set_others(others);
    }
}

/// What the drive's recent files hold now (its share of the one budget);
/// pinned files are not counted
pub(crate) fn recent_held(device: &Device) -> u64 {
    held().lock().unwrap_or_else(|e| e.into_inner()).get(&device.dir).map_or(0, |h| h.cache.recent_bytes())
}

// the drive's part in the device's own work (commonty_app_device::hooks)
struct Hooks;

impl commonty_app_device::hooks::Service for Hooks {
    fn forget_keys(&self, dir: &Path) {
        forget(dir);
    }
    fn forget(&self, device: &Device) {
        forget(&device.dir);
    }
    fn held(&self, device: &Device) -> u64 {
        recent_held(device)
    }
    fn client_synced(&self, device: &Device, client: &commonty_storage::client::Client) {
        synced(device, client);
    }
    fn take_staged(&self, client: &mut commonty_storage::client::Client) {
        take_staged(client);
    }
    fn revoked(&self) {
        revoked();
    }
}

/// The drive told what the device does (services.rs)
pub(crate) fn register() {
    commonty_app_device::hooks::register("drive", &Hooks);
}

// a space's files as the drive builds them
fn space_of(device: &Device, record: &str) -> Result<Space, String> {
    let files = device
        .shared_things(record)?
        .into_iter()
        .map(|t| File { path: t.name.into_bytes(), version: None, size: t.size, time: t.time, conflict: false })
        .collect();
    Ok(Space { record: record.into(), name: "space".into(), rung: commonty_accounts_core::access::Rung::Read, files_hidden: false, files, folders: vec![] })
}

// the tree of one root (None: the person's own files) and of each space in
// `also` beside it; a space in `also` that cannot be read now is left out
fn tree_of(device: &Device, root: Option<&str>, also: &[String]) -> Result<Tree, String> {
    let mut sources = Sources::default();
    match root {
        None => {
            let (files, folders) = device.with_client(|c| {
                Ok((c.list().into_iter().map(commonty_drive::client::file).collect(), c.folders().into_iter().map(String::into_bytes).collect()))
            })?;
            sources.files = files;
            sources.folders = folders;
        }
        Some(record) => sources.spaces.push(space_of(device, record)?),
    }
    for record in also.iter().filter(|r| Some(r.as_str()) != root) {
        match space_of(device, record) {
            Ok(s) => sources.spaces.push(s),
            Err(e) => eprintln!("drive: a space's kept files not listed now: {e}"),
        }
    }
    Ok(tree::build(&sources, System::here()))
}

// the spaces something is pinned in
fn pinned_spaces(pins: &Pins) -> Vec<String> {
    let mut out: Vec<String> = pins.files.iter().chain(&pins.folders).filter_map(|id| space_record(id).map(String::from)).collect();
    out.sort();
    out.dedup();
    out
}

// the space a node is in, None for the person's own files
fn space_record(id: &Id) -> Option<&str> {
    let rest = id.0.strip_prefix("s:")?;
    rest.split([':', '~']).next()
}

fn id_of(space: &Option<String>, name: &str, folder: bool) -> Id {
    match space {
        None => Id::own(name.as_bytes(), folder),
        Some(r) => Id::space(r, name.as_bytes(), folder),
    }
}

// a node's name as the Files screen has it: its path in its space
fn name_of(t: &Tree, id: &Id) -> Option<String> {
    match &t.get(id)?.home {
        tree::Home::Own(p) | tree::Home::Space { path: p, .. } => Some(String::from_utf8_lossy(p).into_owned()),
        _ => None,
    }
}

// what is kept: each pinned folder, and each pinned file not in one, of
// every root in the tree (each with its space, null for one's own), and
// the room the pins take; for the rows of the root shown, every name
// pinned and every name whose bytes are here
fn kept(t: &Tree, cache: &Cache, shown: Option<&str>) -> Value {
    let folders: Vec<&Id> = cache.pins().folders.iter().filter(|f| t.get(f).is_some()).collect();
    let item = |id: &Id, name: String, folder: bool, size: u64| json!({ "name": name, "folder": folder, "size": size, "space": space_record(id) });
    let mut items: Vec<Value> = folders
        .iter()
        .filter_map(|f| {
            let size: u64 = t.files_in(f).iter().map(|n| n.size).sum();
            Some(item(f, name_of(t, f)?, true, size))
        })
        .collect();
    for id in &cache.pins().files {
        if folders.iter().any(|f| t.within(id, f)) {
            continue;
        }
        if let (Some(n), Some(name)) = (t.get(id), name_of(t, id)) {
            items.push(item(id, name, n.kind == Kind::Folder, n.size));
        }
    }
    items.sort_by(|a, b| (a["space"].as_str(), a["name"].as_str()).cmp(&(b["space"].as_str(), b["name"].as_str())));
    let here = |id: &Id| space_record(id) == shown;
    let pins: Vec<Value> = cache.pins().folders.iter().chain(&cache.pins().files)
        .filter(|id| here(id))
        .filter_map(|id| Some(json!({ "name": name_of(t, id)?, "folder": t.get(id)?.kind == Kind::Folder })))
        .collect();
    let local: Vec<String> = cache.kept().iter().filter(|(id, _, _)| here(id)).filter_map(|(id, _, _)| name_of(t, id)).collect();
    json!({ "items": items, "bytes": cache.pinned_bytes(t), "pins": pins, "local": local })
}

// the room on this device and the one budget's use, read with no lock of
// the drive's held (recent.rs asks every cache, the drive's too)
fn with_room(device: &Device, mut v: Value) -> Value {
    let r = room(device);
    v["free"] = json!(r.free);
    v["total"] = json!(r.total);
    v["recent"] = json!(commonty_app_device::recent::used(device));
    v["budget"] = json!(commonty_app_device::recent::budget(device));
    v["on"] = json!(device.settings().drive);
    v
}

// the empty folders shown: the person's own, which no file names; a space
// keeps none (one shows while it has files), so those made in it here show
// for the sitting
fn own_folders(device: &Device, space: &Option<String>) -> Result<Vec<String>, String> {
    match space {
        Some(r) => Ok(space_folders().lock().unwrap_or_else(|e| e.into_inner()).get(&(device.dir.clone(), r.clone())).cloned().unwrap_or_default()),
        None => device.with_client(|c| Ok(c.folders())),
    }
}

// the folders made in each space in this sitting, by device and space,
// gone at the lock
type SpaceFolders = HashMap<(PathBuf, String), Vec<String>>;
fn space_folders() -> &'static Mutex<SpaceFolders> {
    static F: OnceLock<Mutex<SpaceFolders>> = OnceLock::new();
    F.get_or_init(Default::default)
}

// a write to the person's own files, saved
fn own_write<T>(device: &Device, f: impl FnOnce(&mut commonty_storage::client::Client) -> Result<T, commonty_storage::Error>) -> Result<T, String> {
    device.with_client_mut(|c| {
        let out = f(c).map_err(|e| e.to_string())?;
        c.save().map_err(|e| e.to_string())?;
        Ok(out)
    })
}

fn checked(name: &str) -> Result<(), String> {
    if commonty_storage::client::safe_name(name.as_bytes()) && tree::shows(name) {
        Ok(())
    } else {
        Err(format!("not a usable name: {name}"))
    }
}

/// A change the Files screen asks of a space, made through the drive's
/// space store (commonty_drive::space), as the drive's folder commits them
#[derive(Debug, PartialEq)]
pub(crate) enum SpaceChange {
    Rename { name: String, to: String, folder: bool },
    Delete { name: String, folder: bool },
}

/// A change to space `record`'s files through its space store, on the
/// listing just read (each file with its shared namespace). A name that is
/// there already is never written over; the store's refusal comes back as
/// it is (a view-only member: `StoreError::Refused`)
pub(crate) fn space_change_on(spaces: &dyn commonty_drive::space::Spaces, record: &str, listed: &[commonty_app_core::commands::Thing], change: &SpaceChange) -> Result<(), commonty_drive::store::StoreError> {
    use commonty_drive::store::{DriveStore, Spot, StoreError};
    let things: HashMap<Spot, String> = listed.iter().filter_map(|t| Some((Spot::space(record, &t.name), t.namespace.clone()?))).collect();
    let listing = [Space {
        record: record.into(),
        name: String::new(),
        rung: commonty_accounts_core::access::Rung::Write,
        files_hidden: false,
        files: listed.iter().map(|t| File { path: t.name.clone().into_bytes(), version: None, size: t.size, time: t.time, conflict: false }).collect(),
        folders: vec![],
    }];
    let staged = |_| Err(std::io::Error::other("no staged bytes"));
    let mut store = commonty_drive::space::SpaceStore { spaces, listing: &listing, things: &things, staged: &staged };
    let (name, folder) = match change {
        SpaceChange::Rename { name, folder, .. } | SpaceChange::Delete { name, folder } => (name, *folder),
    };
    let at = Spot::space(record, name);
    let inside = |n: &str| if folder { n.starts_with(&format!("{name}/")) } else { n == name };
    if !listed.iter().any(|t| inside(&t.name)) {
        return Err(StoreError::Missing("no such file".into()));
    }
    match change {
        SpaceChange::Rename { to, .. } => {
            let moved = |n: &str| format!("{to}{}", &n[name.len()..]);
            if let Some(t) = listed.iter().find(|t| inside(&t.name) && listed.iter().any(|x| x.name == moved(&t.name))) {
                return Err(StoreError::Refused(format!("{} is there already", moved(&t.name))));
            }
            let to = Spot::space(record, to);
            if folder { store.rename_folder(&at, &to) } else { store.rename(&at, &to, None).map(|_| ()) }
        }
        SpaceChange::Delete { .. } => store.delete(&at, folder),
    }
}

/// The Files screen's drive actions, on the device
pub(crate) trait DriveExt {
    fn space_rung(&self, record: &str) -> Result<(String, bool), String>;
    fn space_change(&self, app: &tauri::AppHandle, record: &str, change: Option<SpaceChange>, name: &str) -> Result<Value, String>;
    fn drive(&self, app: &tauri::AppHandle, action: Action) -> Result<Value, String>;
}

impl DriveExt for Device {
    // the space's name, and whether the person may change its files
    fn space_rung(&self, record: &str) -> Result<(String, bool), String> {
        let orgs = self.org(&commonty_app_core::org::Org::List)?;
        let o = orgs.as_array().into_iter().flatten().find(|o| o["id"] == record).ok_or("not in that space")?;
        Ok((o["title"].as_str().unwrap_or_default().to_string(), o["filesWrite"] == true))
    }

    // a change to a space's files from the Files screen: refused at once in
    // a space the person may only view (the view-only note says so), else
    // made through the space store, refused there the same way
    fn space_change(&self, app: &tauri::AppHandle, record: &str, change: Option<SpaceChange>, name: &str) -> Result<Value, String> {
        use commonty_drive::store::StoreError;
        let (title, write) = self.space_rung(record)?;
        let refuse = || {
            crate::drive_notes::view_only_refused(app, record, &title, name);
            Ok(json!({ "viewOnly": true }))
        };
        if !write {
            return refuse();
        }
        let Some(change) = change else { return Ok(Value::Null) };
        match space_change_on(&content::DeviceSpaces(self), record, &self.shared_things(record)?, &change) {
            Ok(()) => Ok(Value::Null),
            Err(StoreError::Refused(e)) if ["may only read", "may not", "not allowed"].iter().any(|r| e.contains(r)) => refuse(),
            Err(StoreError::Missing(e) | StoreError::Refused(e) | StoreError::Later(e)) => Err(e),
        }
    }

    fn drive(&self, app: &tauri::AppHandle, action: Action) -> Result<Value, String> {
        // the notes need no unlock: names only, held in memory
        match action {
            Action::Notes => return Ok(crate::drive_notes::view()),
            Action::Status => return Ok(crate::drive_notes::status(self, status(self))),
            Action::Answer { answer, space, name } => return crate::drive_notes::answer(app, &answer, space, name),
            _ => {}
        }
        let space = self.settings().space;
        match action {
            Action::Notes | Action::Answer { .. } | Action::Status => Ok(Value::Null),
            Action::Kept => {
                // every space something is kept in, beside the one shown
                let pinned = with_cache(self, |c| pinned_spaces(c.pins()), false)?;
                let t = tree_of(self, space.as_deref(), &pinned)?;
                let mut v = with_room(self, with_cache(self, |c| kept(&t, c, space.as_deref()), false)?);
                v["folders"] = json!(own_folders(self, &space)?);
                Ok(v)
            }
            Action::Rename { name, to, folder } => {
                checked(&to)?;
                match &space {
                    None => own_write(self, |c| if folder { c.rename_folder(&name, &to).map(|_| ()) } else { c.rename(&name, &to).map(|_| ()) })?,
                    Some(r) => {
                        let v = self.space_change(app, r, Some(SpaceChange::Rename { name: name.clone(), to: to.clone(), folder }), &name)?;
                        if !v.is_null() {
                            return Ok(v);
                        }
                    }
                }
                // its pin and what is kept of it follow
                let (from, into) = (id_of(&space, &name, folder), id_of(&space, &to, folder));
                with_cache(self, |c| c.renamed(&from, &into), true)?;
                Ok(Value::Null)
            }
            Action::Delete { name, folder } => match &space {
                None => {
                    own_write(self, |c| if folder { c.delete_folder(&name).map(|_| ()) } else { c.delete(&name) })?;
                    Ok(Value::Null)
                }
                Some(r) => {
                    // a folder made here this sitting may hold nothing yet
                    let key = (self.dir.clone(), r.clone());
                    let made = folder && space_folders().lock().unwrap_or_else(|e| e.into_inner()).get(&key).is_some_and(|f| f.contains(&name));
                    let v = match self.space_change(app, r, Some(SpaceChange::Delete { name: name.clone(), folder }), &name) {
                        Err(e) if made && e == "no such file" => Value::Null,
                        other => other?,
                    };
                    if v.is_null() {
                        if let Some(f) = space_folders().lock().unwrap_or_else(|e| e.into_inner()).get_mut(&key) {
                            f.retain(|x| *x != name && !x.starts_with(&format!("{name}/")));
                        }
                    }
                    Ok(v)
                }
            },
            Action::NewFolder { name } => {
                checked(&name)?;
                match &space {
                    None => {
                        own_write(self, |c| c.make_folder(&name).map(|_| ()))?;
                        Ok(Value::Null)
                    }
                    Some(r) => {
                        let v = self.space_change(app, r, None, &name)?;
                        if v.is_null() {
                            let mut f = space_folders().lock().unwrap_or_else(|e| e.into_inner());
                            let made = f.entry((self.dir.clone(), r.clone())).or_default();
                            if !made.contains(&name) {
                                made.push(name);
                            }
                        }
                        Ok(v)
                    }
                }
            }
            Action::Trash => {
                if space.is_some() {
                    return Ok(json!([]));
                }
                self.with_client(|c| {
                    Ok(json!(c.deleted().into_iter().filter(|l| tree::shows(&l.name))
                        .map(|l| json!({ "name": l.name, "size": l.size, "time": l.time })).collect::<Vec<_>>()))
                })
            }
            Action::PutBack { name } => {
                if space.is_some() {
                    return Err("not in Trash".into());
                }
                let version = self.with_client(|c| c.deleted().into_iter().find(|l| l.name == name).map(|l| l.version).ok_or_else(|| "not in Trash".to_string()))?;
                own_write(self, |c| c.restore(&name, version).map(|_| ()))?;
                Ok(Value::Null)
            }
            Action::Keep { name, folder, on, root } => {
                // of the root named ("" one's own), else of the space shown
                let space = match root {
                    Some(r) if r.is_empty() => None,
                    Some(r) => Some(r),
                    None => space,
                };
                let pinned = with_cache(self, |c| pinned_spaces(c.pins()), false)?;
                let t = tree_of(self, space.as_deref(), &pinned)?;
                let id = id_of(&space, &name, folder);
                if t.get(&id).is_none() {
                    return Err("no such file".into());
                }
                let room = room(self);
                let shown = self.settings().space;
                let no_room = with_cache(
                    self,
                    |c| {
                        if on {
                            c.pin(&t, &id, room).err()
                        } else {
                            c.unpin(&t, &id);
                            None
                        }
                    },
                    true,
                )?;
                // the system's own pin set the same (Explorer's), and read back
                #[cfg(any(target_os = "linux", target_os = "android", windows))]
                worker::keep(&id, on)?;
                // "Free up space": the kept bytes leave this device now (a
                // file open or with a change not committed, once that ends)
                if !on {
                    let ids: Vec<Id> = t.files_in(&id).iter().map(|n| n.id.clone()).collect();
                    let freed = free_up(&ids);
                    with_cache(self, |c| freed.iter().for_each(|f| c.freed(f)), false)?;
                }
                let mut v = with_cache(self, |c| kept(&t, c, shown.as_deref()), false)?;
                // a pin that does not fit says how much is kept and free
                if let Some(no) = no_room {
                    v["noRoom"] = json!({ "kept": no.pinned, "free": no.free, "needed": no.needed });
                }
                Ok(with_room(self, v))
            }
        }
    }
}

// the files' kept bytes off this device now, by the system's layer
fn free_up(ids: &[Id]) -> Vec<Id> {
    #[cfg(any(target_os = "linux", target_os = "android", windows))]
    return worker::free_up(ids);
    #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
    {
        let _ = ids;
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a lock between reading the drive's key and keeping it: the key is
    // not kept, and the call is locked
    #[test]
    fn a_key_read_before_the_lock_is_not_held_after_it() {
        let dir = PathBuf::from("/walk/a-lock-between");
        let read_at = locks_of(&dir);
        let h = Held { key: zeroize::Zeroizing::new([7; 32]), cache: Cache::new(0, Pins::default()) };
        forget(&dir);
        assert_eq!(admit(&dir, read_at, h), Err("locked".to_string()));
        assert!(!held().lock().unwrap().contains_key(&dir));
        // with no lock meanwhile it is kept, and the lock takes it away
        let read_at = locks_of(&dir);
        admit(&dir, read_at, Held { key: zeroize::Zeroizing::new([7; 32]), cache: Cache::new(0, Pins::default()) }).unwrap();
        assert!(held().lock().unwrap().contains_key(&dir));
        forget(&dir);
        assert!(!held().lock().unwrap().contains_key(&dir));
    }

    fn thing(name: &str, ns: &str) -> commonty_app_core::commands::Thing {
        commonty_app_core::commands::Thing { namespace: Some(ns.into()), name: name.into(), size: 1, time: 0, conflict: false }
    }

    // a space's shared namespaces in memory: each one's files, and whether
    // its edge refuses writes (a view-only member)
    #[derive(Default)]
    struct MemSpaces {
        files: Mutex<HashMap<String, HashMap<String, Vec<u8>>>>,
        refuse: bool,
    }
    struct MemFiles<'a> {
        files: HashMap<String, Vec<u8>>,
        out: &'a mut HashMap<String, Vec<u8>>,
        refuse: bool,
    }
    impl commonty_drive::space::SharedFiles for MemFiles<'_> {
        fn head(&self, name: &str) -> Result<Option<[u8; 32]>, String> {
            Ok(self.files.get(name).map(|b| [b.len() as u8; 32]))
        }
        fn get(&self, name: &str) -> Result<Vec<u8>, String> {
            self.files.get(name).cloned().ok_or_else(|| commonty_drive::space::NO_FILE.to_string())
        }
        fn put(&mut self, name: &str, from: &mut dyn std::io::Read, _time: u64) -> Result<(), String> {
            let mut b = Vec::new();
            from.read_to_end(&mut b).map_err(|e| e.to_string())?;
            self.files.insert(name.into(), b);
            Ok(())
        }
        fn remove(&mut self, name: &str) -> Result<(), String> {
            self.files.remove(name).map(|_| ()).ok_or_else(|| commonty_drive::space::NO_FILE.to_string())
        }
        fn commit(&mut self) -> Result<(), String> {
            if self.refuse {
                return Err("this member may only read".into());
            }
            *self.out = self.files.clone();
            Ok(())
        }
    }
    impl commonty_drive::space::Spaces for MemSpaces {
        fn open(&self, _record: &str, thing: &str, _writing: bool, run: &mut dyn FnMut(&mut dyn commonty_drive::space::SharedFiles) -> Result<(), String>) -> Result<(), String> {
            let mut all = self.files.lock().unwrap();
            let out = all.entry(thing.into()).or_default();
            run(&mut MemFiles { files: out.clone(), out, refuse: self.refuse })
        }
        fn new_thing(&self) -> Result<String, String> {
            Ok("new".into())
        }
        fn own_get(&self, _path: &str) -> Result<Vec<u8>, String> {
            Err("not here".into())
        }
        fn own_put(&self, _path: &str, _bytes: &[u8]) -> Result<commonty_drive::VersionId, String> {
            Err("not here".into())
        }
        fn own_delete(&self, _path: &str, _folder: bool) -> Result<(), String> {
            Err("not here".into())
        }
        fn now(&self) -> u64 {
            0
        }
    }

    // the Files screen's changes in a space go through the drive's space
    // store: a folder's files renamed in whichever namespace each is, a
    // deletion, never over a name that is there, and a view-only member's
    // change refused by the content itself
    #[test]
    fn the_files_screens_space_changes_go_through_the_space_store() {
        use commonty_drive::store::StoreError;
        let mem = MemSpaces::default();
        let seed = [("n1", "Design/a.txt"), ("n2", "Design/b/c.txt"), ("n1", "Design.txt"), ("n1", "Other/d.txt")];
        for (ns, name) in seed {
            mem.files.lock().unwrap().entry(ns.into()).or_default().insert(name.into(), name.as_bytes().to_vec());
        }
        let listed = || -> Vec<commonty_app_core::commands::Thing> {
            let all = mem.files.lock().unwrap();
            let mut v: Vec<_> = all.iter().flat_map(|(ns, f)| f.keys().map(move |n| thing(n, ns))).collect();
            v.sort_by(|a, b| a.name.cmp(&b.name));
            v
        };
        // every name the space holds, whichever namespace it is in
        let names = || listed().into_iter().map(|t| t.name).collect::<Vec<_>>();
        let rename = |name: &str, to: &str, folder| SpaceChange::Rename { name: name.into(), to: to.into(), folder };
        space_change_on(&mem, "r", &listed(), &rename("Design", "Design 2026", true)).unwrap();
        assert_eq!(names(), ["Design 2026/a.txt", "Design 2026/b/c.txt", "Design.txt", "Other/d.txt"]);
        let bytes = |n: &str| mem.files.lock().unwrap().values().find_map(|f| f.get(n).cloned());
        assert_eq!(bytes("Design 2026/b/c.txt").as_deref(), Some(&b"Design/b/c.txt"[..]), "the bytes moved with it");
        assert!(matches!(space_change_on(&mem, "r", &listed(), &rename("Design.txt", "Other/d.txt", false)), Err(StoreError::Refused(_))), "never over a file that is there");
        assert_eq!(bytes("Other/d.txt").as_deref(), Some(&b"Other/d.txt"[..]));
        assert!(matches!(space_change_on(&mem, "r", &listed(), &rename("Gone", "x", true)), Err(StoreError::Missing(_))));
        space_change_on(&mem, "r", &listed(), &SpaceChange::Delete { name: "Design 2026".into(), folder: true }).unwrap();
        assert_eq!(names(), ["Design.txt", "Other/d.txt"]);
        // a view-only member: the content refuses it, and nothing changes
        let ro = MemSpaces { files: Mutex::new(mem.files.lock().unwrap().clone()), refuse: true };
        let r = space_change_on(&ro, "r", &listed(), &SpaceChange::Delete { name: "Design.txt".into(), folder: false });
        assert!(matches!(r, Err(StoreError::Refused(e)) if e.contains("may only read")));
        assert!(ro.files.lock().unwrap()["n1"].contains_key("Design.txt"));
    }
    // Settings lists what is kept of every space and one's own at once,
    // each with its space; the rows' pins are the root shown's only
    #[test]
    fn kept_lists_every_space_and_ones_own() {
        let file = |p: &str| File { path: p.as_bytes().to_vec(), version: None, size: 10, time: 0, conflict: false };
        let space = |r: &str, files| Space { record: r.into(), name: r.into(), rung: commonty_accounts_core::access::Rung::Read, files_hidden: false, files, folders: vec![] };
        let t = tree::build(&Sources { files: vec![file("mine.txt"), file("Taxes/a.pdf")], spaces: vec![space("aa", vec![file("plan.txt")]), space("bb", vec![file("Design/x.png"), file("Design/y.png")])], ..Default::default() }, System::Linux);
        let mut c = Cache::new(0, Pins::default());
        let room = Room { free: 1 << 40, total: 1 << 41 };
        for id in [Id::own(b"mine.txt", false), Id::space("aa", b"plan.txt", false), Id::space("bb", b"Design", true)] {
            c.pin(&t, &id, room).unwrap();
        }
        assert_eq!(pinned_spaces(c.pins()), ["aa", "bb"]);
        let v = kept(&t, &c, None);
        let items: Vec<(Option<&str>, &str, u64)> = v["items"].as_array().unwrap().iter().map(|i| (i["space"].as_str(), i["name"].as_str().unwrap(), i["size"].as_u64().unwrap())).collect();
        assert_eq!(items, [(None, "mine.txt", 10), (Some("aa"), "plan.txt", 10), (Some("bb"), "Design", 20)]);
        assert_eq!(v["bytes"], 40);
        assert_eq!(v["pins"], json!([{ "name": "mine.txt", "folder": false }]), "the rows: the root shown");
        assert_eq!(kept(&t, &c, Some("bb"))["pins"], json!([{ "name": "Design", "folder": true }, { "name": "Design/x.png", "folder": false }, { "name": "Design/y.png", "folder": false }]));
        assert_eq!(space_record(&Id::space("bb", b"Design", true)), Some("bb"));
        assert_eq!(space_record(&Id::own(b"s:x", false)), None);
    }

    // the drive never shows what the Files screen hides: one filter for both
    #[test]
    fn the_drive_hides_what_files_hides() {
        assert!(commonty_drive::tree::HIDDEN.contains(&commonty_app_core::apps::FOLDER));
        assert!(!commonty_drive::tree::shows("mail/inbox/1") && !commonty_drive::tree::shows(".commonty/apps"));
    }
}
