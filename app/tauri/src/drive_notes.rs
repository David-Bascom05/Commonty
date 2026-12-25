//! What the drive tells the window (docs/design/files-drive.md): its first
//! run on this system, a program's mass deletion held (Delete them / Put
//! them back), files syncing, waiting to upload or failing, a file that
//! could not open offline, a change refused in a view-only space, a file
//! dropped into Photos that is not a photo, files still open at the lock,
//! and a file opened while locked. Each platform layer (`drive/`) says these
//! with the functions here; each tells the page (`commonty-drive`), which
//! reads them again (`view`). What the person answers goes back to the layer
//! through its hook (`on_answer`). Held in memory only: names, never bytes.
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Manager};

/// The drive's first run on this system
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setup {
    /// the Commonty folder is in the file manager
    Ready,
    /// Linux: the system has no `fusermount3` (the fuse3 package)
    NeedsFuse,
    /// macOS: the File Provider extension waits for the person's allowing
    AllowInSettings,
}

/// A program's deletions held (guard.rs): how many, the files it rewrote
/// meanwhile, and the last deletion an answer settles
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Mass {
    pub program: String,
    pub deleted: u64,
    pub changed: u64,
    pub upto: u64,
}

/// What the person answered, for the platform layer
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// the mass deletion held: put every file back
    PutBack,
    /// the mass deletion held: delete them (restorable from history)
    DeleteThem,
    /// a sync error: try the file again
    Retry { space: Option<String>, name: String },
    /// a change refused in a view-only space: save the copy in my own Files
    SaveMine { space: String, name: String },
    /// the first run's problem fixed: try again
    TryAgain,
    /// show the Commonty folder in the file manager
    OpenFolder,
    /// macOS: open System Settings where the extension is allowed
    OpenSystemSettings,
    /// unlocked from the locked screen that named a file: open it now
    Unlocked,
}

pub type Hook = Arc<dyn Fn(&AppHandle, Answer) + Send + Sync>;

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Item {
    #[serde(skip_serializing_if = "Option::is_none")]
    space: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    space_name: Option<String>,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pct: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<String>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Notes {
    setup: Option<&'static str>,
    mass: Option<Mass>,
    syncing: Vec<Item>,
    waiting: Vec<Item>,
    errors: Vec<Item>,
    offline: Vec<String>,
    view_only: Vec<Item>,
    not_photo: Vec<String>,
    open_at_lock: Vec<String>,
    locked_open: Option<String>,
    restoring: Option<Value>,
}

static NOTES: Mutex<Option<Notes>> = Mutex::new(None);
static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

fn notes() -> MutexGuard<'static, Option<Notes>> {
    NOTES.lock().unwrap_or_else(|e| e.into_inner())
}

fn change(app: &AppHandle, f: impl FnOnce(&mut Notes)) {
    f(notes().get_or_insert_with(Notes::default));
    tell(app);
}

// the page told: it reads `view` again
fn tell(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-drive'));");
    }
}

fn same(i: &Item, space: Option<&str>, name: &str) -> bool {
    i.space.as_deref() == space && i.name == name
}

fn item(space: Option<&str>, name: &str) -> Item {
    Item { space: space.map(String::from), name: name.into(), ..Default::default() }
}

/// The platform layer's hook for the person's answers
pub fn on_answer(hook: Hook) {
    *HOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
}

/// The first run on this system, or None once it is seen
pub fn setup(app: &AppHandle, s: Option<Setup>) {
    change(app, |n| {
        n.setup = s.map(|s| match s {
            Setup::Ready => "ready",
            Setup::NeedsFuse => "needsFuse",
            Setup::AllowInSettings => "allowInSettings",
        })
    });
}

/// A program's deletions held; None once answered or let go
pub fn mass(app: &AppHandle, held: Option<Mass>) {
    change(app, |n| n.mass = held);
}

/// A file syncing (downloading or uploading), how far; None once done
pub fn syncing(app: &AppHandle, space: Option<&str>, name: &str, pct: Option<u8>) {
    change(app, |n| {
        n.syncing.retain(|i| !same(i, space, name));
        if let Some(p) = pct {
            n.syncing.push(Item { pct: Some(p.min(100)), ..item(space, name) });
        }
    });
}

/// A change made here waiting to upload, or not any more
pub fn waiting(app: &AppHandle, space: Option<&str>, name: &str, on: bool) {
    change(app, |n| {
        n.waiting.retain(|i| !same(i, space, name));
        if on {
            n.waiting.push(item(space, name));
        }
    });
}

/// A file that could not sync and why, or None once it did
pub fn sync_error(app: &AppHandle, space: Option<&str>, name: &str, why: Option<&str>) {
    change(app, |n| {
        n.errors.retain(|i| !same(i, space, name));
        if let Some(w) = why {
            n.errors.push(Item { why: Some(w.into()), ..item(space, name) });
        }
    });
}

/// A file opened offline that is not on this device: it needs the boxes
pub fn offline_open(app: &AppHandle, name: &str) {
    change(app, |n| {
        n.offline.retain(|x| x != name);
        n.offline.push(name.into());
    });
}

/// A change refused in a space the person may only view: the copy stays
/// on this device (`space_name`: the space's own name)
pub fn view_only(app: &AppHandle, space: &str, space_name: &str, name: &str) {
    change(app, |n| {
        n.view_only.retain(|i| !same(i, Some(space), name));
        n.view_only.push(Item { space_name: Some(space_name.into()), ..item(Some(space), name) });
    });
}

/// A change refused at once in a space the person may only view (a
/// rename, a deletion, a new folder or file): nothing of it is kept
pub fn view_only_refused(app: &AppHandle, space: &str, space_name: &str, name: &str) {
    change(app, |n| {
        n.view_only.retain(|i| !same(i, Some(space), name));
        n.view_only.push(Item { space_name: Some(space_name.into()), why: Some("refused".into()), ..item(Some(space), name) });
    });
}

/// A file dropped into Photos that is not a photo or video
pub fn not_photo(app: &AppHandle, name: &str) {
    change(app, |n| {
        n.not_photo.retain(|x| x != name);
        n.not_photo.push(name.into());
    });
}

/// Files still open in programs at the lock (Windows, macOS): their
/// copies leave the disk when they are closed. Empty once all have
pub fn open_at_lock(app: &AppHandle, names: Vec<String>) {
    change(app, |n| n.open_at_lock = names);
}

/// A file opened from the file manager while locked: the locked screen
/// names it ("" where the system does not say which) and unlocking opens
/// it. Shows the window
pub fn open_locked(app: &AppHandle, name: Option<&str>) {
    change(app, |n| n.locked_open = name.map(String::from));
    // a phone's system brings the app forward itself
    #[cfg(desktop)]
    if name.is_some() {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    }
}

/// At the unlock on Windows and macOS: kept files put back from their
/// sealed copies, how many of how many; None once done
pub fn restoring(app: &AppHandle, at: Option<(u64, u64)>) {
    change(app, |n| n.restoring = at.map(|(done, total)| json!({ "done": done, "total": total })));
}

fn system() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "android") {
        "android"
    } else {
        "linux"
    }
}

const FIRST_RUN_SEEN: &str = "first-run-seen";

/// The folder's status (drive.rs) read by the page: its first run said from
/// it (the system has no fuse3, the folder is not empty, or it is mounted
/// and not said before on this device), unless the layer said otherwise
pub fn status(device: &commonty_app_device::device::Device, v: Value) -> Value {
    let said = match v["problem"].as_str() {
        Some("no-fuse") => Some("needsFuse"),
        Some("not-empty") => Some("notEmpty"),
        _ if v["mounted"] == true && !device.dir.join("drive").join(FIRST_RUN_SEEN).exists() => Some("ready"),
        _ => None,
    };
    if let Some(s) = said {
        notes().get_or_insert_with(Notes::default).setup = Some(s);
    }
    v
}

/// What the page shows
pub fn view() -> Value {
    let n = notes();
    let mut v = serde_json::to_value(n.as_ref().unwrap_or(&Notes::default())).unwrap_or(Value::Null);
    v["system"] = json!(system());
    v
}

/// The person's answer: a note that is only seen goes; the rest go to the
/// platform layer too
pub fn answer(app: &AppHandle, what: &str, space: Option<String>, name: Option<String>) -> Result<Value, String> {
    let name_or = || name.clone().ok_or("which file?");
    let to_layer = {
        let mut g = notes();
        let n = g.get_or_insert_with(Notes::default);
        match what {
            "dismissSetup" => {
                n.setup = None;
                let dir = app.state::<commonty_app_device::device::Device>().dir.join("drive");
                let _ = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join(FIRST_RUN_SEEN), b""));
                None
            }
            "dismissOffline" => {
                n.offline.clear();
                None
            }
            "dismissViewOnly" => {
                n.view_only.retain(|i| i.why.is_none());
                None
            }
            "dismissNotPhoto" => {
                n.not_photo.clear();
                None
            }
            "putBack" | "deleteThem" => {
                let m = n.mass.take().ok_or("nothing is held")?;
                let delete = what == "deleteThem";
                drop(g);
                // a layer that is not there (the walk) is told through its hook
                if let Err(e) = crate::drive::mass_answer(&m.program, delete, m.upto) {
                    eprintln!("drive: {e}");
                }
                return finish(app, if delete { Answer::DeleteThem } else { Answer::PutBack });
            }
            "retry" => {
                let name = name_or()?;
                n.errors.retain(|i| !same(i, space.as_deref(), &name));
                drop(g);
                crate::drive::switched(&app.state::<commonty_app_device::device::Device>());
                return finish(app, Answer::Retry { space, name });
            }
            "saveMine" => {
                let (space, name) = (space.clone().ok_or("which space?")?, name_or()?);
                n.view_only.retain(|i| !same(i, Some(&space), &name));
                Some(Answer::SaveMine { space, name })
            }
            "tryAgain" => {
                n.setup = None;
                drop(g);
                crate::drive::switched(&app.state::<commonty_app_device::device::Device>());
                return finish(app, Answer::TryAgain);
            }
            "openFolder" => {
                drop(g);
                crate::drive::open_folder(app);
                return finish(app, Answer::OpenFolder);
            }
            "openSettings" => Some(Answer::OpenSystemSettings),
            "unlocked" => {
                n.locked_open.take().map(|_| Answer::Unlocked)
            }
            other => return Err(format!("no answer {other:?}")),
        }
    };
    let hook = HOOK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let (Some(a), Some(h)) = (to_layer, hook) {
        h(app, a);
    }
    tell(app);
    Ok(view())
}

// an answer that went to the layer: its hook told, the page told
fn finish(app: &AppHandle, a: Answer) -> Result<Value, String> {
    let hook = HOOK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(h) = hook {
        h(app, a);
    }
    tell(app);
    Ok(view())
}
