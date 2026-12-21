//! The Files drive in the app (docs/design/files-drive.md): "Keep on this
//! device" and what is kept, on the drive core's pins, kept sealed in this
//! device's folder with a key sealed to the device key; the drive's share of
//! "Space for recent things" (recent.rs); what the Files screen asks of it
//! (what each name is on this device, renames, deletions, new folders,
//! Trash) and the drive's notes (drive_notes.rs); and each system's layer
//! (Linux: FUSE at ~/Commonty, `linux.rs`).
use crate::device::Device;
use commonty_drive::cache::{Cache, Pins, Room};
use commonty_drive::names::System;
use commonty_drive::tree::{self, File, Id, Kind, Sources, Space, Tree};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "linux")]
mod bookmarks;
#[cfg(target_os = "linux")]
mod fs;
#[cfg(target_os = "linux")]
mod fuse;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod read;
#[cfg(target_os = "linux")]
mod scratch;
#[cfg(target_os = "linux")]
mod walk_load;
#[cfg(all(test, target_os = "linux"))]
mod fs_tests;

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Action {
    /// what is kept on this device, and the room it takes
    Kept,
    /// "Keep on this device" on a file or folder of the space shown, or off
    /// ("Free up space")
    Keep { name: String, folder: bool, on: bool },
    /// the folder in the file manager: on, mounted, why not, and whether
    /// its first run is still to be said
    Status,
    /// what the drive tells the window (drive_notes.rs); answered locked too
    Notes,
    /// the person's answer to one of them
    Answer { answer: String, space: Option<String>, name: Option<String> },
    /// a file or folder of the person's own renamed or moved
    Rename { name: String, to: String, folder: bool },
    /// a file or folder of the person's own deleted: kept in Trash
    Delete { name: String, folder: bool },
    /// a new, empty folder of the person's own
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
        let mut cache = Cache::new(crate::recent::budget(device), pins);
        cache.set_others(crate::recent::others(device, crate::recent::Who::Drive));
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

/// The same with the pins already held, never read in (that needs the
/// client): what the drive's callbacks use. None while locked
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}

/// The switch "Files in the file manager" moved: the worker mounts or
/// unmounts at once
pub(crate) fn switched(device: &Device) {
    #[cfg(target_os = "linux")]
    let _ = linux::status(device);
    #[cfg(not(target_os = "linux"))]
    let _ = device;
}

/// This device was removed from the account: the drive's kept chunks go
pub(crate) fn revoked() {
    #[cfg(target_os = "linux")]
    linux::revoked();
}

/// At an unlock: staged saves left from before (a quit, a crash) taken in;
/// the drive's own from this sitting wait for its worker, which commits
/// them in order with the renames and deletions around them
pub(crate) fn take_staged(client: &mut commonty_storage::client::Client) {
    #[cfg(target_os = "linux")]
    if linux::take_leftovers_now(client) {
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
    #[cfg(not(target_os = "linux"))]
    json!({ "on": device.settings().drive, "mounted": false, "problem": Value::Null })
}

/// The mass deletion held: "Delete them" or "Put them back", up to the
/// question's last deletion (those after are asked about anew)
pub(crate) fn mass_answer(program: &str, delete: bool, upto: u64) -> Result<Value, String> {
    #[cfg(target_os = "linux")]
    return linux::answer(program, delete, upto);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (program, delete, upto);
        Err("the drive's layer is not on this system yet".into())
    }
}

/// The folder shown in the file manager (the first run's Open folder)
pub(crate) fn open_folder(app: &tauri::AppHandle) {
    #[cfg(target_os = "linux")]
    if let Some(p) = linux::mount_point() {
        use tauri_plugin_opener::OpenerExt;
        if let Err(e) = app.opener().open_path(p.to_string_lossy(), None::<&str>) {
            eprintln!("drive: the folder not opened: {e}");
        }
    }
    #[cfg(not(target_os = "linux"))]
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
    #[cfg(target_os = "linux")]
    linux::synced(device, c);
    #[cfg(not(target_os = "linux"))]
    let _ = (device, c);
}

/// The device locked: the pins and their key leave memory.
pub(crate) fn forget(dir: &Path) {
    {
        let mut all = held().lock().unwrap_or_else(|e| e.into_inner());
        *locks().lock().unwrap_or_else(|e| e.into_inner()).entry(dir.to_path_buf()).or_default() += 1;
        all.remove(dir);
    }
    #[cfg(target_os = "linux")]
    linux::locked();
}

/// "Space for recent things" changed, or what the other recent caches hold.
pub(crate) fn recap(device: &Device) {
    let (b, others) = (crate::recent::budget(device), crate::recent::others(device, crate::recent::Who::Drive));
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

// the tree of the space the Files screen shows
fn tree(device: &Device) -> Result<(Tree, Option<String>), String> {
    let sys = System::here();
    match device.settings().space {
        None => {
            let (files, folders) = device.with_client(|c| {
                Ok((c.list().into_iter().map(commonty_drive::client::file).collect(), c.folders().into_iter().map(String::into_bytes).collect()))
            })?;
            Ok((tree::build(&Sources { files, folders, ..Default::default() }, sys), None))
        }
        Some(record) => {
            let files = device
                .shared_things(&record)?
                .into_iter()
                .map(|t| File { path: t.name.into_bytes(), version: None, size: t.size, time: t.time, conflict: false })
                .collect();
            let space = Space { record: record.clone(), name: "space".into(), rung: commonty_accounts_core::access::Rung::Read, files_hidden: false, files, folders: vec![] };
            Ok((tree::build(&Sources { spaces: vec![space], ..Default::default() }, sys), Some(record)))
        }
    }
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

// what is kept: each pinned folder, and each pinned file not in one, with
// the room the pins take
fn kept(t: &Tree, cache: &Cache) -> Value {
    let folders: Vec<&Id> = cache.pins().folders.iter().filter(|f| t.get(f).is_some()).collect();
    let mut items: Vec<Value> = folders
        .iter()
        .filter_map(|f| {
            let size: u64 = t.files_in(f).iter().map(|n| n.size).sum();
            Some(json!({ "name": name_of(t, f)?, "folder": true, "size": size }))
        })
        .collect();
    for id in &cache.pins().files {
        if folders.iter().any(|f| t.within(id, f)) {
            continue;
        }
        if let (Some(n), Some(name)) = (t.get(id), name_of(t, id)) {
            items.push(json!({ "name": name, "folder": n.kind == Kind::Folder, "size": n.size }));
        }
    }
    items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    // every name pinned, and every name whose bytes are here, for the rows
    let pins: Vec<Value> = cache.pins().folders.iter().chain(&cache.pins().files)
        .filter_map(|id| Some(json!({ "name": name_of(t, id)?, "folder": t.get(id)?.kind == Kind::Folder })))
        .collect();
    let local: Vec<String> = cache.kept().iter().filter_map(|(id, _, _)| name_of(t, id)).collect();
    json!({ "items": items, "bytes": cache.pinned_bytes(t), "pins": pins, "local": local })
}

// the room on this device and the one budget's use, read with no lock of
// the drive's held (recent.rs asks every cache, the drive's too)
fn with_room(device: &Device, mut v: Value) -> Value {
    let r = room(device);
    v["free"] = json!(r.free);
    v["total"] = json!(r.total);
    v["recent"] = json!(crate::recent::used(device));
    v["budget"] = json!(crate::recent::budget(device));
    v["on"] = json!(device.settings().drive);
    v
}

// the person's own empty folders, which no file names
fn own_folders(device: &Device, space: &Option<String>) -> Result<Vec<String>, String> {
    if space.is_some() {
        return Ok(vec![]);
    }
    device.with_client(|c| Ok(c.folders()))
}

// a write to the person's own files, saved; a space's waits for its own storage
fn own_write<T>(device: &Device, space: &Option<String>, f: impl FnOnce(&mut commonty_storage::client::Client) -> Result<T, commonty_storage::Error>) -> Result<T, String> {
    if space.is_some() {
        return Err("changes in a space are made in its own storage".into());
    }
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

impl Device {
    pub fn drive(&self, app: &tauri::AppHandle, action: Action) -> Result<Value, String> {
        // the notes need no unlock: names only, held in memory
        match action {
            Action::Notes => return Ok(crate::drive_notes::view()),
            Action::Status => return Ok(crate::drive_notes::status(self, status(self))),
            Action::Answer { answer, space, name } => return crate::drive_notes::answer(app, &answer, space, name),
            _ => {}
        }
        let (t, space) = tree(self)?;
        match action {
            Action::Notes | Action::Answer { .. } | Action::Status => Ok(Value::Null),
            Action::Kept => {
                let mut v = with_room(self, with_cache(self, |c| kept(&t, c), false)?);
                v["folders"] = json!(own_folders(self, &space)?);
                Ok(v)
            }
            Action::Rename { name, to, folder } => {
                checked(&to)?;
                own_write(self, &space, |c| if folder { c.rename_folder(&name, &to).map(|_| ()) } else { c.rename(&name, &to).map(|_| ()) })?;
                // its pin and what is kept of it follow
                let (from, into) = (id_of(&space, &name, folder), id_of(&space, &to, folder));
                with_cache(self, |c| c.renamed(&from, &into), true)?;
                Ok(Value::Null)
            }
            Action::Delete { name, folder } => {
                own_write(self, &space, |c| if folder { c.delete_folder(&name).map(|_| ()) } else { c.delete(&name) })?;
                Ok(Value::Null)
            }
            Action::NewFolder { name } => {
                checked(&name)?;
                own_write(self, &space, |c| c.make_folder(&name).map(|_| ()))?;
                Ok(Value::Null)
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
                let version = self.with_client(|c| c.deleted().into_iter().find(|l| l.name == name).map(|l| l.version).ok_or_else(|| "not in Trash".to_string()))?;
                own_write(self, &space, |c| c.restore(&name, version).map(|_| ()))?;
                Ok(Value::Null)
            }
            Action::Keep { name, folder, on } => {
                let id = id_of(&space, &name, folder);
                if t.get(&id).is_none() {
                    return Err("no such file".into());
                }
                let room = room(self);
                let v = with_cache(
                    self,
                    |c| {
                        // a pin that does not fit says how much is kept and free
                        if on {
                            if let Err(no) = c.pin(&t, &id, room) {
                                let mut v = kept(&t, c);
                                v["noRoom"] = json!({ "kept": no.pinned, "free": no.free, "needed": no.needed });
                                return v;
                            }
                        } else {
                            c.unpin(&t, &id);
                        }
                        kept(&t, c)
                    },
                    true,
                )?;
                Ok(with_room(self, v))
            }
        }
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

    // the drive never shows what the Files screen hides: one filter for both
    #[test]
    fn the_drive_hides_what_files_hides() {
        assert!(commonty_drive::tree::HIDDEN.contains(&commonty_app_core::apps::FOLDER));
        assert!(!commonty_drive::tree::shows("mail/inbox/1") && !commonty_drive::tree::shows(".commonty/apps"));
    }
}
