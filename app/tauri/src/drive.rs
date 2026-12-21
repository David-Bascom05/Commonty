//! The Files drive in the app (docs/design/files-drive.md): "Keep on this
//! device" and what is kept, on the drive core's pins, kept sealed in this
//! device's folder with a key sealed to the device key; the budget, "Keep
//! recently opened files"; and each system's layer (Linux: FUSE at
//! ~/Commonty, `linux.rs`; Windows: Cloud Files at %USERPROFILE%\Commonty,
//! `windows.rs`).
use crate::device::Device;
use commonty_drive::cache::{default_budget, Cache, Pins, Room, MB};
use commonty_drive::names::System;
use commonty_drive::tree::{self, File, Id, Kind, Sources, Space, Tree};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "linux")]
mod bookmarks;
#[cfg(any(target_os = "linux", windows))]
mod common;
#[cfg(target_os = "linux")]
mod fs;
#[cfg(target_os = "linux")]
mod fuse;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", windows))]
mod local;
#[cfg(any(target_os = "linux", windows))]
mod read;
#[cfg(any(target_os = "linux", windows))]
mod scratch;
#[cfg(target_os = "linux")]
mod walk_load;
#[cfg(all(test, target_os = "linux"))]
mod fs_tests;
#[cfg(windows)]
mod cf;
#[cfg(any(windows, all(test, target_os = "linux")))]
mod win;
#[cfg(windows)]
mod windows;
#[cfg(all(test, windows))]
mod win_tests;

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Action {
    /// what is kept on this device, and the room it takes
    Kept,
    /// "Keep on this device" on a file or folder of the space shown, or off
    Keep { name: String, folder: bool, on: bool },
    /// the folder in the file manager: on, mounted, and why not
    Status,
    /// a program's mass deletion: "Delete them" or "Put them back"
    /// (`upto`: the question's last deletion; those after are asked about anew)
    Answer { program: String, delete: bool, upto: u64 },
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

/// "Keep recently opened files" in bytes: the person's choice, else 5 GB
/// or a tenth of the disk, whichever is smaller
pub(crate) fn budget(device: &Device) -> u64 {
    device.settings().drive_cache_mb.map_or_else(|| default_mb(device) * MB, |mb| mb.saturating_mul(MB))
}

/// The budget's default here, in MB
pub(crate) fn default_mb(device: &Device) -> u64 {
    let total = commonty_storage::boxes::disk_space(&device.dir).map_or(0, |s| s.1);
    default_budget(total) / MB
}

pub(crate) fn room(device: &Device) -> Room {
    let (free, total) = commonty_storage::boxes::disk_space(&device.dir).unwrap_or((0, 0));
    Room { free, total }
}

fn with_cache<T>(device: &Device, f: impl FnOnce(&mut Cache) -> T, save: bool) -> Result<T, String> {
    let dir = device.dir.join("drive");
    let mut h = held().lock().unwrap_or_else(|e| e.into_inner());
    if !h.contains_key(&device.dir) {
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
        h.insert(device.dir.clone(), Held { key, cache: Cache::new(budget(device), pins) });
    }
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
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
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

/// What the drive's recently opened files take, one budget with the
/// other recent caches ("Keep recently viewed")
pub(crate) fn recent_held(device: &Device) -> u64 {
    held_cache(&device.dir, |c| c.recent_bytes(), false).unwrap_or(0)
}

/// The drive started with the app, where this system has its layer
pub(crate) fn start(app: &tauri::AppHandle) {
    #[cfg(target_os = "linux")]
    linux::start(app);
    #[cfg(windows)]
    windows::start(app);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = app;
}

/// The switch "Files in the file manager" moved: the worker mounts or
/// unmounts at once
pub(crate) fn switched(device: &Device) {
    #[cfg(target_os = "linux")]
    let _ = linux::status(device);
    #[cfg(windows)]
    let _ = windows::status(device);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = device;
}

/// This device was removed from the account: the drive's kept chunks go
pub(crate) fn revoked() {
    #[cfg(target_os = "linux")]
    linux::revoked();
    #[cfg(windows)]
    windows::revoked();
}

/// At an unlock: staged saves left from before (a quit, a crash) taken in;
/// the drive's own from this sitting wait for its worker, which commits
/// them in order with the renames and deletions around them
pub(crate) fn take_staged(client: &mut commonty_storage::client::Client) {
    #[cfg(target_os = "linux")]
    if linux::take_leftovers_now(client) {
        return;
    }
    #[cfg(windows)]
    if windows::take_leftovers_now(client) {
        return;
    }
    if let Err(e) = client.take_staged() {
        eprintln!("staged saves not taken in yet: {e}");
    }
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
    #[cfg(windows)]
    windows::synced(device, c);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (device, c);
}

/// The device locked: the pins and their key leave memory.
pub(crate) fn forget(dir: &Path) {
    held().lock().unwrap_or_else(|e| e.into_inner()).remove(dir);
    #[cfg(target_os = "linux")]
    linux::locked();
    #[cfg(windows)]
    windows::locked();
}

/// "Keep recently opened files" changed.
pub(crate) fn recap(device: &Device) {
    let b = budget(device);
    if let Some(h) = held().lock().unwrap_or_else(|e| e.into_inner()).get_mut(&device.dir) {
        h.cache.set_budget(b);
    }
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
fn kept(device: &Device, t: &Tree, cache: &Cache) -> Value {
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
    json!({ "items": items, "bytes": cache.pinned_bytes(t), "free": room(device).free })
}

impl Device {
    pub fn drive(&self, action: Action) -> Result<Value, String> {
        match action {
            Action::Kept => {
                let (t, _) = tree(self)?;
                with_cache(self, |c| kept(self, &t, c), false)
            }
            Action::Keep { name, folder, on } => {
                let (t, space) = tree(self)?;
                let id = id_of(&space, &name, folder);
                if t.get(&id).is_none() {
                    return Err("no such file".into());
                }
                let room = room(self);
                let out = with_cache(
                    self,
                    |c| {
                        if on {
                            c.pin(&t, &id, room).map_err(|e| e.to_string())?;
                        } else {
                            c.unpin(&t, &id);
                        }
                        Ok::<_, String>(kept(self, &t, c))
                    },
                    true,
                )??;
                // Explorer's own pin set the same, and read back
                #[cfg(windows)]
                windows::keep(&id, on)?;
                Ok(out)
            }
            #[cfg(target_os = "linux")]
            Action::Status => Ok(linux::status(self)),
            #[cfg(target_os = "linux")]
            Action::Answer { program, delete, upto } => linux::answer(&program, delete, upto),
            #[cfg(windows)]
            Action::Status => Ok(windows::status(self)),
            #[cfg(windows)]
            Action::Answer { program, delete, upto } => windows::answer(&program, delete, upto),
            #[cfg(not(any(target_os = "linux", windows)))]
            Action::Status => Ok(json!({ "on": self.settings().drive, "mounted": false })),
            #[cfg(not(any(target_os = "linux", windows)))]
            Action::Answer { program, delete, upto } => {
                let _ = (program, delete, upto);
                Ok(json!({ "on": self.settings().drive, "mounted": false }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // the drive never shows what the Files screen hides: one filter for both
    #[test]
    fn the_drive_hides_what_files_hides() {
        assert!(commonty_drive::tree::HIDDEN.contains(&commonty_app_core::apps::FOLDER));
        assert!(!commonty_drive::tree::shows("mail/inbox/1") && !commonty_drive::tree::shows(".commonty/apps"));
    }
}
