//! Device backups in the app (docs/design/device-backups.md): the window's
//! `backups` command, the running backup and its progress events, folder
//! backups and restores, the schedule. The page draws from what this device
//! holds (`view` answers from memory and starts a fresh read behind it, told
//! by `commonty-backups` when done); a running backup never holds the window
//! or the storage client: the client is lent for one step at a time
//! (app/backup's store) and handed back between.
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_app_backup::engine::check::{self, ReadBackPlan};
use commonty_app_backup::engine::files::{restore_entry, Put, Restored};
use commonty_app_backup::engine::snapshot::{self as snap, Snapshot};
use commonty_app_backup::engine::store::BackupStore;
use commonty_app_backup::engine::tree::{read_tree, Content, Entry, Kind};
use commonty_app_backup::folders::{self, Plan};
use commonty_app_backup::progress::{mono, Progress};
use commonty_app_backup::schedule::{self, Power, Start};
use commonty_app_backup::settings::{self, DeviceInfo, Shared};
use commonty_app_backup::store::{backup_id, ClientStore, Lend};
use commonty_app_backup::{again, place, view};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use tauri::{Manager, Runtime};

// files searched for at most, per search
const SEARCH_MOST: usize = 200;

// how a backup ended: its id, how many it left out and the first of them, what
// the read-back said
type Done = (String, usize, Value, Value);

struct Job {
    kind: &'static str,
    progress: Arc<Progress>,
    // stops a commit still waiting on its last bundles
    halt: Arc<AtomicBool>,
    // how it ended: done (the backup's id and what it left out) or the error
    ended: Option<Result<Done, String>>,
    // begun again by itself after an unlock, from what an interrupted one had stored
    resumed: bool,
}

#[derive(Default)]
struct Cache {
    me: Option<String>,
    shared: Shared,
    // committed backups by id: the record as it was committed, which never
    // changes, and the bytes its chunks hold
    records: BTreeMap<String, (Snapshot, u64)>,
    // and as the table shows them, with their checks so far
    rows: BTreeMap<String, Value>,
    deleted: Vec<Value>,
    // (id, name, retired) of every device the account has known
    devices: Vec<(String, String, bool)>,
    reading: bool,
    // why the shared settings could not be read, said on the page
    settings_error: Option<String>,
}

// What the window holds of this sitting (docs/design/layers.md): the device
// drops it at the lock, and a backup under way is begun again by itself after
// the next unlock from what was stored (`DeviceInfo::running`)
#[derive(Default)]
struct Held {
    cache: Cache,
    job: Option<Job>,
}

impl OfSitting for Held {
    const APP: &'static str = "backups";
}

fn held<R>(device: &Device, f: impl FnOnce(&mut Held) -> R) -> Option<R> {
    device.this_sitting()?.memory(f)
}

// the cache, or `R`'s default once locked
fn cached<R: Default>(device: &Device, f: impl FnOnce(&mut Cache) -> R) -> R {
    held(device, |h| f(&mut h.cache)).unwrap_or_default()
}

fn jobbed<R: Default>(device: &Device, f: impl FnOnce(&mut Option<Job>) -> R) -> R {
    held(device, |h| f(&mut h.job)).unwrap_or_default()
}

fn tell<R: Runtime>(app: &tauri::AppHandle<R>, event: &str, detail: &Value) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent({event:?}, {{ detail: {detail} }}));"));
    }
}

fn lend<R: Runtime>(app: &tauri::AppHandle<R>) -> Lend {
    let h = app.clone();
    Arc::new(move |f: &mut dyn FnMut(&mut commonty_storage::client::Client)| {
        h.state::<Device>().with_client_lent(|c| {
            f(c);
            Ok(())
        })
    })
}

fn system() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        "android" => "android",
        _ => "linux",
    }
}

fn meta() -> String {
    match system() {
        // a label for the screens: unreadable is "Linux", not a failure
        "linux" => commonty_storage::kept::read(std::path::Path::new("/etc/os-release"))
            .ok()
            .flatten()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|t| t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())))
            .unwrap_or_else(|| "Linux".into()),
        "macos" => "macOS".into(),
        "windows" => "Windows".into(),
        _ => "Android".into(),
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// What the window adds to the device for backups (an extension trait, as the
/// other services do: the device names none of them)
pub trait BackupsExt {
    fn backups<R: Runtime>(&self, app: &tauri::AppHandle<R>, action: &Value) -> Result<Value, String>;
    fn backup_me(&self) -> Result<String, String>;
    fn write_shared(&self, f: impl FnOnce(&mut Shared) -> Result<(), String>) -> Result<(), String>;
    fn backups_view(&self) -> Value;
    fn folder_plan(&self) -> Result<Plan, String>;
    fn backups_estimate(&self) -> Result<Value, String>;
    fn backups_start<R: Runtime>(&self, app: &tauri::AppHandle<R>, confirmed: bool, scheduled: bool) -> Result<Value, String>;
    fn backups_browse<R: Runtime>(&self, app: &tauri::AppHandle<R>, a: &Value) -> Result<Value, String>;
    fn backups_search<R: Runtime>(&self, app: &tauri::AppHandle<R>, a: &Value) -> Result<Value, String>;
    fn backups_versions<R: Runtime>(&self, app: &tauri::AppHandle<R>, a: &Value) -> Result<Value, String>;
    fn backups_restore<R: Runtime>(&self, app: &tauri::AppHandle<R>, a: &Value) -> Result<Value, String>;
    fn save_to_files(&self, store: &ClientStore, e: &Entry, path: &str, done: &mut Restored);
    fn backups_tick<R: Runtime>(&self, app: &tauri::AppHandle<R>);
    fn backup_running(&self, on: bool);
}

impl BackupsExt for Device {
    /// The window's `backups` command
    fn backups<R: Runtime>(&self, app: &tauri::AppHandle<R>, action: &Value) -> Result<Value, String> {
        self.unlocked_now()?;
        match action["do"].as_str().unwrap_or_default() {
            "view" => {
                refresh_behind(app);
                Ok(self.backups_view())
            }
            "estimate" => self.backups_estimate(),
            "start" => self.backups_start(app, action["confirm"] == true, false),
            "pause" => set_flag(self, |p| p.paused.store(true, Relaxed)),
            "resume" => set_flag(self, |p| p.paused.store(false, Relaxed)),
            "cancel" => {
                // stopped by the member: it is not begun again by itself
                self.backup_running(false);
                jobbed(self, |j| {
                    if let Some(j) = j.as_ref() {
                        j.halt.store(true, Relaxed);
                    }
                });
                set_flag(self, |p| p.stop.store(true, Relaxed))?;
                Ok(json!({ "ok": true }))
            }
            "dismiss" => {
                jobbed(self, |j| {
                    if j.as_ref().is_some_and(|j| j.ended.is_some()) {
                        *j = None;
                    }
                });
                Ok(self.backups_view())
            }
            "browse" => self.backups_browse(app, action),
            "search" => self.backups_search(app, action),
            "versions" => self.backups_versions(app, action),
            "restore" => self.backups_restore(app, action),
            "delete" => {
                let id = parse_id(action["id"].as_str().unwrap_or_default())?;
                self.with_client_lent(|c| c.backup_delete(&id, &id.to_string()).map_err(err))?;
                after_change(app);
                Ok(self.backups_view())
            }
            "undelete" => {
                let id = parse_id(action["id"].as_str().unwrap_or_default())?;
                self.with_client_lent(|c| c.backup_undelete(&id).map_err(err))?;
                after_change(app);
                Ok(self.backups_view())
            }
            "settings" => {
                let device = action["device"].as_str().unwrap_or_default().to_string();
                let change: settings::Change = serde_json::from_value(action["change"].clone()).map_err(|_| "not a settings change")?;
                self.write_shared(|s| settings::apply(s, &device, &change))?;
                Ok(self.backups_view())
            }
            #[cfg(desktop)]
            // the first-use question: the usual folders of the home folder, each with its size,
            // none chosen until the member says
            "suggest" => {
                let plan = Plan { folders: vec![], exclude: vec![self.dir.clone()], mac: system() == "macos", home: home() };
                let found: Vec<PathBuf> = home()
                    .map(|h| ["Documents", "Desktop", "Pictures", "Downloads", "Music", "Videos", "Movies"].iter().map(|n| h.join(n)).filter(|p| p.is_dir()).collect())
                    .unwrap_or_default();
                let sized = folders::sizes(&found, &plan);
                Ok(json!({ "folders": sized.into_iter().map(|(p, b)| json!({ "path": p, "size": b })).collect::<Vec<_>>() }))
            }
            "chooseFolders" => {
                let paths: Vec<PathBuf> = action["paths"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(PathBuf::from)).collect()).unwrap_or_default();
                if paths.is_empty() || paths.iter().any(|p| !p.is_dir()) {
                    return Err("pick folders on this computer".into());
                }
                let me = self.backup_me()?;
                self.write_shared(|s| settings::add_folders(s, &me, &paths))?;
                Ok(self.backups_view())
            }
            // the system's folder picker is a computer's: a phone has none to give
            #[cfg(not(desktop))]
            "addFolders" => Err("folders are picked on a computer".into()),
            #[cfg(desktop)]
            "addFolders" => {
                use tauri_plugin_dialog::DialogExt;
                let picked = app.dialog().file().set_title("Folders to back up").blocking_pick_folders().unwrap_or_default();
                let paths: Vec<PathBuf> = picked.into_iter().filter_map(|p| p.into_path().ok()).collect();
                if paths.is_empty() {
                    return Ok(self.backups_view());
                }
                let me = self.backup_me()?;
                self.write_shared(|s| settings::add_folders(s, &me, &paths))?;
                Ok(self.backups_view())
            }
            other => Err(format!("{other:?}: not a backups action")),
        }
    }

    fn backup_me(&self) -> Result<String, String> {
        if let Some(me) = cached(self, |c| c.me.clone()) {
            return Ok(me);
        }
        let me = self.with_client_lent(|c| {
            c.devices().into_iter().find(|d| d.3).map(|d| format!("{:016x}", d.0)).ok_or_else(|| "this device is not in the account".to_string())
        })?;
        cached(self, |c| c.me = Some(me.clone()));
        Ok(me)
    }

    // read, change and write the shared settings in one step with the client
    fn write_shared(&self, f: impl FnOnce(&mut Shared) -> Result<(), String>) -> Result<(), String> {
        // over the version that was read; a file that cannot be read is never replaced
        let shared = self.with_client_lent(|c| settings::update(c, f))?;
        cached(self, |c| {
            c.shared = shared;
            c.settings_error = None;
        });
        Ok(())
    }

    fn backups_view(&self) -> Value {
        held(self, |h| {
        let c = &h.cache;
        let me = c.me.clone().unwrap_or_default();
        let mut ids: Vec<String> = c.devices.iter().map(|d| d.0.clone()).collect();
        for id in c.shared.devices.keys().chain(c.rows.values().filter_map(|r| r["device"].as_str().map(String::from)).collect::<Vec<_>>().iter()) {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        let devices: Vec<Value> = ids
            .iter()
            .filter(|id| !again::before(&c.shared, id, &me))
            .map(|id| {
                let info = c.shared.devices.get(id).cloned().unwrap_or_default();
                let known = c.devices.iter().find(|d| &d.0 == id);
                let name = if info.name.is_empty() { known.map(|d| d.1.clone()).unwrap_or_else(|| id.clone()) } else { info.name.clone() };
                let all = again::all_of(&c.shared, id, &me);
                let mut backups: Vec<&Value> = c.rows.values().filter(|r| of(r, &all)).collect();
                backups.sort_by_key(|r| std::cmp::Reverse(r["time"].as_u64()));
                json!({
                    "id": id, "name": name, "kind": info.kind, "system": info.system, "meta": info.meta,
                    "here": *id == me, "old": known.is_none_or(|d| d.2),
                    "folders": info.folders, "schedule": info.schedule,
                    "backups": backups,
                })
            })
            .collect();
        let j = &h.job;
        json!({
            "me": me,
            "system": system(),
            "devices": devices,
            "deleted": c.deleted,
            "job": j.as_ref().map(job_view),
            "reading": c.reading,
            "settingsError": c.settings_error,
            "off": again::off(&c.shared, &me),
        })
        })
        .unwrap_or_else(|| json!({ "locked": true, "devices": [], "deleted": [] }))
    }

    fn folder_plan(&self) -> Result<Plan, String> {
        let me = self.backup_me()?;
        let folders: Vec<PathBuf> = cached(self, |c| c.shared.devices.get(&me).map(|d| d.folders.iter().map(PathBuf::from).collect()).unwrap_or_default());
        // nothing is taken before the member has seen and confirmed which folders
        if folders.is_empty() {
            return Err("Choose which folders to back up first.".into());
        }
        Ok(Plan { folders, exclude: vec![self.dir.clone()], mac: system() == "macos", home: home() })
    }

    // the size first: what the chosen folders hold and what a backup takes
    fn backups_estimate(&self) -> Result<Value, String> {
        let plan = self.folder_plan()?;
        let scanned = folders::scan(&plan, &Progress::default());
        let sample = folders::sample(&scanned, commonty_app_backup::engine::estimate::SAMPLE_BYTES);
        let pieces: Vec<&[u8]> = sample.chunks(commonty_app_backup::engine::estimate::SAMPLE_PIECE as usize).collect();
        let ratio = if pieces.is_empty() { 1.0 } else { commonty_app_backup::engine::estimate::compression_ratio(&pieces) };
        let factor = self.with_client_lent(|c| Ok(c.backup_estimate(1 << 20, &[], &Default::default())))?;
        let likely = (scanned.bytes as f64 * ratio).ceil() as u64;
        let takes = (likely as u128 * factor.on_boxes.max(1) as u128 / factor.stored.max(1) as u128) as u64;
        // nothing is said of room when it cannot be told
        let room = self.storage_usage().ok();
        let (used, limit) = room.map_or((0, 0), |u| (u.used, u.limit));
        let free = limit.saturating_sub(used);
        Ok(json!({
            "folders": plan.folders.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
            "files": scanned.files, "used": scanned.bytes, "likely": likely, "takes": takes,
            "stored": used, "limit": limit, "short": if limit == 0 { 0 } else { takes.saturating_sub(free) }, "leftAfter": free.saturating_sub(takes),
            "unreadable": scanned.unreadable.len(),
            "fullDiskAccess": system() == "macos" && !scanned.unreadable.is_empty(),
        }))
    }

    fn backups_start<R: Runtime>(&self, app: &tauri::AppHandle<R>, confirmed: bool, scheduled: bool) -> Result<Value, String> {
        match schedule::may_start(&power(), scheduled) {
            Start::Go => {}
            Start::Ask(q) if !confirmed => return Ok(json!({ "ask": q })),
            Start::Ask(_) => {}
            Start::Wait(why) => return Err(format!("Not now: {why}")),
        }
        let plan = self.folder_plan()?;
        let me = self.backup_me()?;
        let progress = Arc::new(Progress::default());
        let halt = Arc::new(AtomicBool::new(false));
        let parent_id = cached(self, |c| {
            let all = again::all_of(&c.shared, &me, &me);
            c.rows
                .values()
                .filter(|r| of(r, &all) && r["kind"] == "folders")
                .max_by_key(|r| r["time"].as_u64())
                .and_then(|r| r["id"].as_str().map(String::from))
        });
        // looked at and taken in one step: two starts at once are one backup
        let taken = held(self, |h| {
            if h.job.as_ref().is_some_and(|j| j.ended.is_none()) {
                return false;
            }
            h.job = Some(Job { kind: "folders", progress: progress.clone(), halt: halt.clone(), ended: None, resumed: false });
            true
        });
        match taken {
            Some(true) => {}
            Some(false) => return Err("a backup is already running".into()),
            None => return Err("locked".into()),
        }
        // stored with the account: a lock ends the work, and the next unlock begins it again
        self.backup_running(true);
        let h = app.clone();
        let on_demand = !scheduled;
        let began = self.behind("backups", move |s| {
            let ended = run_folders(&h, &me, &plan, parent_id.as_deref(), on_demand, &progress, halt);
            if let Err(e) = &ended {
                eprintln!("backups: {e}");
            }
            // it ended by itself, finished or failed: nothing to begin again
            if s.now() && !matches!(&ended, Err(e) if e.contains("locked")) {
                s.device().backup_running(false);
            }
            s.memory(|h: &mut Held| {
                if let Some(j) = h.job.as_mut() {
                    j.ended = Some(ended);
                }
            });
            after_change(&h);
        });
        if !began {
            jobbed(self, |j| *j = None);
            return Err("locked".into());
        }
        let h = app.clone();
        self.behind("backups", move |s| ticker(&h, s));
        Ok(self.backups_view())
    }

    fn backups_browse<R: Runtime>(&self, app: &tauri::AppHandle<R>, a: &Value) -> Result<Value, String> {
        let (store, s) = open_backup(app, a["id"].as_str().unwrap_or_default())?;
        let names = names_of(&a["names"]);
        let Some(i) = a["root"].as_u64() else {
            let roots: Vec<Value> = s.roots.iter().enumerate().map(|(i, r)| json!({ "root": i, "path": String::from_utf8_lossy(&r.path), "files": r.files, "bytes": r.bytes })).collect();
            return Ok(json!({ "roots": roots, "kind": view::kind_name(s.kind), "leftOut": view::left_out(&s) }));
        };
        let root = s.roots.get(i as usize).ok_or("no such folder in this backup")?;
        let list = folders::list_dir(&store, root, &names).map_err(err)?;
        Ok(json!({ "entries": view::listing(list) }))
    }

    fn backups_search<R: Runtime>(&self, app: &tauri::AppHandle<R>, a: &Value) -> Result<Value, String> {
        let device = a["device"].as_str().unwrap_or_default();
        let q = a["q"].as_str().unwrap_or_default().trim();
        if q.is_empty() {
            return Ok(json!({ "hits": [] }));
        }
        let ids = backups_of(self, device);
        let mut hits = Vec::new();
        for id in ids.iter().take(10) {
            let (store, s) = open_backup(app, id)?;
            for mut h in view::search(&store, &s, q, SEARCH_MOST).map_err(err)? {
                h["id"] = json!(id);
                h["path"] = json!(format!("{}/{}", String::from_utf8_lossy(&s.roots[h["root"].as_u64().unwrap_or(0) as usize].path).trim_end_matches('/'), h["names"].as_array().map(|n| n.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("/")).unwrap_or_default()));
                hits.push(h);
            }
            if hits.len() >= SEARCH_MOST {
                break;
            }
        }
        Ok(json!({ "hits": hits }))
    }

    fn backups_versions<R: Runtime>(&self, app: &tauri::AppHandle<R>, a: &Value) -> Result<Value, String> {
        let (_, here) = open_backup(app, a["id"].as_str().unwrap_or_default())?;
        let root = here.roots.get(a["root"].as_u64().unwrap_or(0) as usize).ok_or("no such folder")?.path.clone();
        let names = names_of(&a["names"]);
        let mut out = Vec::new();
        for id in backups_of(self, &here.device) {
            let Ok((store, s)) = open_backup(app, &id) else { continue };
            let Some(r) = s.roots.iter().position(|r| r.path == root) else { continue };
            if let Ok(Some(e)) = folders::find(&store, &s.roots[r], &names) {
                out.push(json!({ "id": id, "root": r, "time": s.time.parse::<u64>().unwrap_or(0), "size": e.size, "mtime": e.mtime_ns / 1_000_000_000 }));
            }
        }
        Ok(json!({ "versions": out }))
    }

    fn backups_restore<R: Runtime>(&self, app: &tauri::AppHandle<R>, a: &Value) -> Result<Value, String> {
        let (store, s) = open_backup(app, a["id"].as_str().unwrap_or_default())?;
        let root = s.roots.get(a["root"].as_u64().unwrap_or(0) as usize).ok_or("no such folder")?;
        let picks: Vec<Vec<Vec<u8>>> = a["picks"].as_array().map(|p| p.iter().map(names_of).collect()).unwrap_or_default();
        if picks.is_empty() {
            return Err("pick a file or folder".into());
        }
        // every pick looked up before anything is written
        let picked: Vec<(&Vec<Vec<u8>>, Entry)> = picks
            .iter()
            .map(|p| Ok((p, folders::find(&store, root, p).map_err(err)?.ok_or("not in this backup")?)))
            .collect::<Result<_, String>>()?;
        let mut done = Restored::default();
        let at: Option<String> = match a["to"].as_str().unwrap_or_default() {
            "origin" => {
                let me = self.backup_me()?;
                if !cached(self, |c| again::all_of(&c.shared, &me, &me)).contains(&s.device) {
                    return Err("only on the device it came from".into());
                }
                for (p, e) in &picked {
                    let dir = place::origin(&root.path, p).map_err(err)?;
                    done.add(restore_entry(&store, e, &dir, Put::Back).map_err(err)?);
                }
                None
            }
            #[cfg(desktop)]
            "folder" => {
                use tauri_plugin_dialog::DialogExt;
                let Some(dir) = app.dialog().file().set_title("Save to folder").blocking_pick_folder().and_then(|p| p.into_path().ok()) else {
                    return Ok(json!({ "cancelled": true }));
                };
                for (_, e) in &picked {
                    done.add(restore_entry(&store, e, &dir, Put::Beside).map_err(err)?);
                }
                Some(dir.display().to_string())
            }
            "files" => {
                for (_, e) in &picked {
                    let name = String::from_utf8_lossy(&e.name).into_owned();
                    let path = self.with_client_lent(|c| Ok(free_in_files(c, "Restored", &name)))?;
                    self.save_to_files(&store, e, &path, &mut done);
                }
                None
            }
            _ => return Err("restore where?".into()),
        };
        Ok(json!({
            "files": done.files, "links": done.links, "bytes": done.bytes, "where": at,
            "kept": done.kept.iter().take(view::LEFT_OUT_MOST).map(|(_, now)| now.display().to_string()).collect::<Vec<_>>(), "keptCount": done.kept.len(),
            "leftOut": done.left_out.iter().take(view::LEFT_OUT_MOST).map(|(p, why)| json!({ "path": p.display().to_string(), "why": why })).collect::<Vec<_>>(), "leftOutCount": done.left_out.len(),
        }))
    }

    // `e` saved as `path` in Files, a folder with all in it. The bytes are the
    // member's own chunks, so none is sent again, and a file of any size takes
    // a chunk of memory. Nothing there is written over, and what cannot be
    // saved is named
    fn save_to_files(&self, store: &ClientStore, e: &Entry, path: &str, done: &mut Restored) {
        let saved = match (e.kind, &e.content) {
            (Kind::File, Content::Chunks(_) | Content::None) => self.by("backups").take_new_file(path, &mut folders::reader(store, e)).map(|()| {
                done.files += 1;
                done.bytes += e.size;
            }),
            (Kind::Dir, Content::Tree(refs)) => match read_tree(store, refs) {
                Ok(list) => {
                    for c in list {
                        self.save_to_files(store, &c, &format!("{path}/{}", String::from_utf8_lossy(&c.name)), done);
                    }
                    done.folders += 1;
                    Ok(())
                }
                Err(e) => Err(e.to_string()),
            },
            (Kind::Symlink, _) => Err("a link, which Files does not keep".into()),
            _ => Err("not a file or folder".into()),
        };
        if let Err(why) = saved {
            done.left_out.push((path.into(), why));
        }
    }

    /// The schedule, looked at every few minutes while unlocked: a due
    /// scheduled backup starts when the machine is on power and not metered
    fn backup_running(&self, on: bool) {
        let Ok(me) = self.backup_me() else { return };
        // best effort: when it cannot be written (locked) the old word stands
        let _ = self.write_shared(|s| {
            if let Some(d) = s.devices.get_mut(&me) {
                d.running = on;
            }
            Ok(())
        });
    }

    fn backups_tick<R: Runtime>(&self, app: &tauri::AppHandle<R>) {
        if self.unlocked_now().is_err() || system() == "android" {
            return;
        }
        let Ok(me) = self.backup_me() else { return };
        refresh(app);
        let info = cached(self, |c| c.shared.devices.get(&me).cloned());
        let Some(info) = info else { return };
        // a backup a lock stopped: begun again by itself, from what was stored
        if schedule::resume(info.running, jobbed(self, |j| j.is_some()), &power()) && self.backups_start(app, true, true).is_ok() {
            jobbed(self, |j| {
                if let Some(j) = j.as_mut() {
                    j.resumed = true;
                }
            });
            return;
        }
        let Some(slot) = schedule::due(&info.schedule, info.last_scheduled, commonty_app_device::device::now()) else { return };
        if self.backups_start(app, false, true).is_ok() {
            let _ = self.write_shared(|s| {
                if let Some(d) = s.devices.get_mut(&me) {
                    d.last_scheduled = slot;
                }
                Ok(())
            });
        }
    }
}

// a name in a folder of Files that nothing has: "a.txt", then "a (2).txt"
fn free_in_files(c: &commonty_storage::client::Client, dir: &str, name: &str) -> String {
    let taken = |p: &str| c.list_under(p).iter().any(|l| l.path == p || l.path.strip_prefix(p).is_some_and(|r| r.starts_with('/')));
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (1u64..).map(|n| if n == 1 { format!("{dir}/{name}") } else { format!("{dir}/{stem} ({n}){ext}") }).find(|p| !taken(p)).unwrap_or_default()
}

fn names_of(v: &Value) -> Vec<Vec<u8>> {
    v.as_array().map(|a| a.iter().filter_map(|n| n.as_str().map(|s| s.as_bytes().to_vec())).collect()).unwrap_or_default()
}

fn parse_id(id: &str) -> Result<commonty_storage::client::BackupId, String> {
    let (d, t) = id.split_once('/').ok_or("not a backup")?;
    backup_id(d, t).map_err(err)
}

// whether a backup was made under one of these ids
fn of(row: &Value, ids: &[String]) -> bool {
    row["device"].as_str().is_some_and(|d| ids.iter().any(|i| i == d))
}

fn backups_of(d: &Device, device: &str) -> Vec<String> {
    cached(d, |c| {
        let all = again::all_of(&c.shared, device, c.me.as_deref().unwrap_or_default());
        let mut v: Vec<(u64, String)> = c.rows.values().filter(|r| of(r, &all)).filter_map(|r| Some((r["time"].as_u64()?, r["id"].as_str()?.to_string()))).collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        v.into_iter().map(|x| x.1).collect()
    })
}

// a committed backup's record, and a store that can read its chunks
fn open_backup<R: Runtime>(app: &tauri::AppHandle<R>, id: &str) -> Result<(ClientStore, Snapshot), String> {
    let bid = parse_id(id)?;
    let store = ClientStore::new(lend(app));
    let s = snap::load(&store, &bid.device, &bid.time.to_string()).map_err(err)?;
    Ok((store, s))
}

fn set_flag(d: &Device, f: impl FnOnce(&Progress)) -> Result<Value, String> {
    let view = jobbed(d, |j| {
        let j = j.as_ref().filter(|j| j.ended.is_none())?;
        f(&j.progress);
        Some(job_view(j))
    });
    view.ok_or_else(|| "no backup is running".to_string())
}

fn job_view(j: &Job) -> Value {
    let mut v = j.progress.view(j.kind);
    v["resumed"] = json!(j.resumed);
    match &j.ended {
        None => {}
        Some(Ok((id, count, left_out, checked))) => {
            v["done"] = json!(id);
            v["checked"] = checked.clone();
            v["leftOut"] = left_out.clone();
            v["leftOutCount"] = json!(count);
        }
        Some(Err(e)) => v["failed"] = json!(e),
    }
    v
}

// once a second while a backup runs: the speeds, the battery, the page told
fn ticker<R: Runtime>(app: &tauri::AppHandle<R>, sitting: &Sitting) {
    for second in 0u64.. {
        std::thread::sleep(std::time::Duration::from_secs(1));
        // asked now and then: on a Mac it is a program to run
        let low = second.is_multiple_of(15).then(|| schedule::must_pause(&power()));
        // a lock ends it with the sitting
        let Some(view) = sitting.memory(|h: &mut Held| {
            let j = h.job.as_ref()?;
            j.progress.tick(mono());
            if let Some(low) = low {
                j.progress.power_paused.store(low, Relaxed);
            }
            Some((job_view(j), j.ended.is_some()))
        }).flatten() else { return };
        tell(app, "commonty-backup", &view.0);
        if view.1 {
            return;
        }
    }
}

fn run_folders<R: Runtime>(app: &tauri::AppHandle<R>, me: &str, plan: &Plan, parent: Option<&str>, on_demand: bool, progress: &Arc<Progress>, halt: Arc<AtomicBool>) -> Result<Done, String> {
    progress.set_phase(0);
    let scanned = folders::scan(plan, progress);
    if progress.stop.load(Relaxed) {
        return Err("Stopped".into());
    }
    let mut store = ClientStore::new(lend(app));
    store.stop = halt;
    let parent = match parent {
        Some(id) => {
            let bid = parse_id(id)?;
            snap::load(&store, &bid.device, &bid.time.to_string()).ok()
        }
        None => None,
    };
    let time = commonty_app_device::device::now();
    let out = folders::back_up(&mut store, me, time, &scanned, parent.as_ref(), on_demand, progress).map_err(err)?;
    let id = format!("{me}/{time}");
    // the chunks it added, read back from the boxes
    progress.set_phase(3);
    let mut s = out.snapshot;
    let how = check::plan_for(&s, false);
    let kind = match how {
        ReadBackPlan::Full => snap::CheckKind::Full,
        ReadBackPlan::Added => snap::CheckKind::Added,
    };
    // what the page may say about the read-back: only what happened
    let wait = |why: &str| json!({ "state": "wait", "why": why });
    let checked = match check::chunks_to_read(&store, &s, how, parent.as_ref()).and_then(|ids| check::read_back(&store, &ids)) {
        Ok(rb) => match check::record_check(&mut store, &mut s, kind, &rb, commonty_app_device::device::now()) {
            Ok(_) if !rb.bad.is_empty() => json!({ "state": "bad", "bad": rb.bad.len() }),
            Ok(true) => json!({ "state": "ok", "chunks": rb.checked }),
            Ok(false) => wait("a box did not answer"),
            Err(e) => {
                eprintln!("backups: the check of {id} was not recorded: {e}");
                wait("the result was not recorded")
            }
        },
        Err(e) => {
            eprintln!("backups: the read-back of {id}: {e}");
            wait("the read-back did not run")
        }
    };
    Ok((id, s.left_out.len(), view::left_out(&s), checked))
}

// what the page shows read again behind it, then the page told
fn refresh_behind<R: Runtime>(app: &tauri::AppHandle<R>) {
    let device = app.state::<Device>();
    if cached(&device, |c| {
        if c.reading {
            return true;
        }
        c.reading = true;
        false
    }) {
        return;
    }
    let h = app.clone();
    if !device.behind("backups", move |_| {
        refresh(&h);
        tell(&h, "commonty-backups", &json!({}));
    }) {
        cached(&device, |c| c.reading = false);
    }
}

fn after_change<R: Runtime>(app: &tauri::AppHandle<R>) {
    cached(&app.state::<Device>(), |c| c.reading = false);
    refresh_behind(app);
}

fn refresh<R: Runtime>(app: &tauri::AppHandle<R>) {
    let device = app.state::<Device>();
    let read = device.with_client_lent(|c| {
        let devices: Vec<(String, String, bool)> = c.devices().into_iter().map(|d| (format!("{:016x}", d.0), d.1, d.2)).collect();
        let me = c.devices().into_iter().find(|d| d.3).map(|d| format!("{:016x}", d.0));
        // only "no such file" is an empty start; any other answer leaves the
        // file as it is and the page says it could not be read
        let (mut shared, base, problem) = match settings::load(c) {
            Ok((s, base)) => (s, base, None),
            Err(e) => (cached(&device, |c| c.shared.clone()), None, Some(e)),
        };
        if problem.is_none() {
            // this device says what it is, once and when that changes
            if let Some(me) = &me {
                let name = devices.iter().find(|d| &d.0 == me).map(|d| d.1.clone()).unwrap_or_default();
                let kind = if system() == "android" { "phone" } else { "computer" };
                let info = shared.devices.entry(me.clone()).or_insert_with(DeviceInfo::default);
                let mut news = false;
                if info.name != name || info.kind != kind || info.system != system() || info.meta != meta() {
                    (info.name, info.kind, info.system, info.meta) = (name, kind.into(), system().into(), meta());
                    news = true;
                }
                // what was chosen before a Forgot PIN; a note not read now is tried at the next refresh
                match again::ids(&device.dir, me) {
                    Ok(ids) => news |= again::goes_along(&mut shared, &ids, me),
                    Err(e) => eprintln!("backups: which ids this computer had is not known: {e}"),
                }
                if news {
                    // over what was read: a change on another device meanwhile refuses this, and the next refresh tries again
                    if let Err(e) = settings::SettingsFile::write_over(c, &shared.bytes(), base) {
                        eprintln!("backups: this device's line not saved: {e}");
                    }
                }
            }
        }
        cached(&device, |c| c.settings_error = problem);
        Ok((devices, me, shared, c.backup_list(), c.backup_deleted()))
    });
    let Ok((devices, me, shared, listed, deleted)) = read else {
        cached(&device, |c| c.reading = false);
        return;
    };
    cached(&device, |c| {
        c.devices = devices;
        c.me = me;
        c.shared = shared.clone();
        let live: std::collections::HashSet<String> = listed.iter().map(|e| e.id.to_string()).collect();
        c.rows.retain(|k, _| live.contains(k));
        c.records.retain(|k, _| live.contains(k));
    });
    let store = ClientStore::new(lend(app));
    for e in &listed {
        let id = e.id.to_string();
        let (device_of, time) = (&e.id.device, e.id.time.to_string());
        // the record once; its checks each time, as any device may add one
        let known = cached(&device, |c| c.records.get(&id).cloned());
        let Some((s, bytes)) = known.or_else(|| {
            let bid = e.id.clone();
            let rec = store.with(|c| c.backup_get(&bid)).ok()?;
            let s = Snapshot::decode(&rec.body).ok()?;
            cached(&device, |c| c.records.insert(id.clone(), (s.clone(), rec.bytes)));
            Some((s, rec.bytes))
        }) else {
            // listed all the same: it is there, and what it holds cannot be told now
            cached(&device, |c| c.rows.entry(id.clone()).or_insert_with(|| view::unread(&id, device_of, e.id.time)).clone());
            continue;
        };
        let row = view::row(&id, &snap::with_checks(s, store.checks(device_of, &time).unwrap_or_default()), bytes);
        cached(&device, |c| {
            c.rows.insert(id, row);
        });
    }
    let now = commonty_app_device::device::now();
    let gone: Vec<Value> = deleted
        .iter()
        .map(|e| {
            let left = e.deleted.unwrap_or(now).saturating_add(commonty_storage::client::RECENTLY_DELETED).saturating_sub(now);
            let name = shared.devices.get(&e.id.device).map(|d| d.name.clone()).unwrap_or_else(|| e.id.device.clone());
            json!({ "id": e.id.to_string(), "device": e.id.device, "name": name, "time": e.id.time, "daysLeft": left.div_ceil(86_400) })
        })
        .collect();
    cached(&device, |c| {
        c.deleted = gone;
        c.reading = false;
    });
}

// battery and network as the system says
pub(crate) fn power() -> Power {
    // what the machine a test runs on is plugged into is not the test's
    if cfg!(test) {
        return Power::default();
    }
    #[cfg(target_os = "linux")]
    {
        linux_power()
    }
    #[cfg(target_os = "macos")]
    {
        mac_power()
    }
    #[cfg(windows)]
    {
        windows_power()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        Power::default()
    }
}

#[cfg(target_os = "linux")]
fn linux_power() -> Power {
    let mut p = Power::default();
    let mut mains = None;
    if let Ok(dir) = std::fs::read_dir("/sys/class/power_supply") {
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // what the kernel answers: a missing value (no capacity on a mains supply) is empty
            let read = |f: &str| std::fs::read_to_string(format!("/sys/class/power_supply/{name}/{f}")).map(|s| s.trim().to_string()).unwrap_or_default();
            match read("type").as_str() {
                "Mains" => mains = Some(mains.unwrap_or(false) || read("online") == "1"),
                "Battery" if read("scope") != "Device" => {
                    p.battery = read("capacity").parse().ok().or(p.battery);
                    if read("status") == "Discharging" {
                        p.on_battery = true;
                    }
                }
                _ => {}
            }
        }
    }
    if mains == Some(true) {
        p.on_battery = false;
    }
    // NetworkManager's metered flag: yes (1) or guessed yes (3)
    p.metered = (|| -> Option<bool> {
        let conn = zbus::blocking::Connection::system().ok()?;
        let proxy = zbus::blocking::Proxy::new(&conn, "org.freedesktop.NetworkManager", "/org/freedesktop/NetworkManager", "org.freedesktop.NetworkManager").ok()?;
        let m: u32 = proxy.get_property("Metered").ok()?;
        Some(m == 1 || m == 3)
    })()
    .unwrap_or(false);
    p
}

#[cfg(target_os = "macos")]
fn mac_power() -> Power {
    // pmset's own words: "Now drawing from 'Battery Power'", " 54%;"
    let out = std::process::Command::new("/usr/bin/pmset").args(["-g", "batt"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let battery = out.split_whitespace().find_map(|w| w.trim_end_matches(';').strip_suffix('%')?.parse().ok());
    Power { on_battery: out.contains("'Battery Power'"), battery, metered: false }
}

#[cfg(windows)]
fn windows_power() -> Power {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: a plain out parameter
    let ok = unsafe { GetSystemPowerStatus(&mut s) }.is_ok();
    let metered = (|| -> windows::core::Result<bool> {
        use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
        let profile = NetworkInformation::GetInternetConnectionProfile()?;
        let cost = profile.GetConnectionCost()?;
        let t = cost.NetworkCostType()?;
        Ok(t == NetworkCostType::Fixed || t == NetworkCostType::Variable || cost.Roaming()? || cost.OverDataLimit()?)
    })()
    .unwrap_or(false);
    Power {
        on_battery: ok && s.ACLineStatus == 0,
        battery: (ok && s.BatteryLifePercent <= 100).then_some(s.BatteryLifePercent),
        metered,
    }
}
