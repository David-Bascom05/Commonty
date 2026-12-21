//! The drive as Android's DocumentsProvider sees it (files-drive.md, every
//! Android row): documents named by what they stand for, never by the
//! inodes the drive hands out; rows from the drive's own answers (fs.rs),
//! with no write, delete, rename or create flags below Write; reads and
//! writes by handle, for the proxy file descriptors DriveProvider.kt
//! opens. Nothing here is Android's own, so it is tested on any system;
//! android.rs carries it over JNI.
// called through JNI on Android, by the tests elsewhere
#![cfg_attr(not(target_os = "android"), allow(dead_code))]
use super::fs::{Entry, Fs, Key, Notice};
use super::posix::Errno;
use commonty_drive::store::{Root, Spot};
use commonty_drive::tree::{Id, Kind};
use serde::Serialize;
use serde_json::{json, Value};
use std::ffi::OsStr;

/// The provider's authority (AndroidManifest.xml)
pub(crate) const AUTHORITY: &str = "org.commonty.app.drive";
/// Its one root's document
pub(crate) const ROOT: &str = "root";
/// What the root says while the drive holds nothing (the app's process
/// ended): it lists nothing until the unlock
pub(crate) const UNLOCK: &str = "Unlock Commonty";

const O_TRUNC: i32 = 0o1000;

/// Why a call was not answered, as the provider tells the system
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// nothing opens while locked: AuthenticationRequiredException with
    /// the unlock screen's intent
    Locked,
    /// not on this device and no box answers: FileNotFoundException, with
    /// the reason
    Offline(String),
    NotFound(String),
    /// a space at Read or Comment, or a folder that is fixed
    ReadOnly(String),
    Failed(String),
}

impl Refusal {
    pub fn kind(&self) -> &'static str {
        match self {
            Refusal::Locked => "locked",
            Refusal::Offline(_) => "offline",
            Refusal::NotFound(_) => "notFound",
            Refusal::ReadOnly(_) => "readOnly",
            Refusal::Failed(_) => "failed",
        }
    }
    pub fn why(&self) -> String {
        match self {
            Refusal::Locked => UNLOCK.to_string(),
            Refusal::Offline(n) => format!("{n} is not on this device, and no box can be reached"),
            Refusal::NotFound(n) => format!("{n}: no such document"),
            Refusal::ReadOnly(n) => format!("{n}: you can only view this"),
            Refusal::Failed(e) => e.clone(),
        }
    }
}

fn refusal(e: Errno, what: &str) -> Refusal {
    let what = what.to_string();
    if e == Errno::EACCES {
        Refusal::Locked
    } else if e == Errno::EROFS || e == Errno::EPERM {
        Refusal::ReadOnly(what)
    } else if e == Errno::ENOENT {
        Refusal::NotFound(what)
    } else if e == Errno::EEXIST {
        Refusal::Failed(format!("{what}: already there"))
    } else if e == Errno::ENOTEMPTY {
        Refusal::Failed(format!("{what}: not empty"))
    } else if e == Errno::EINVAL {
        Refusal::Failed(format!("{what}: not a name that can be used"))
    } else if e == Errno::ENOSPC {
        Refusal::Failed("no room on this device".into())
    } else {
        Refusal::Failed(format!("{what}: could not be read"))
    }
}

/// A document id for what a node stands for: the same across restarts, so
/// a grant the person gave an app keeps naming the same file
pub(crate) fn doc_id(k: &Key) -> String {
    match k {
        Key::Root => ROOT.into(),
        Key::Photos => "photos".into(),
        Key::Store(Spot { root: Root::Own, path }) => format!("f:{path}"),
        Key::Store(Spot { root: Root::Space(r), path }) => format!("s:{}:{path}", hex::encode(r)),
        Key::Photo(e) => format!("p:{}", hex::encode(e)),
        Key::Odd(id) => format!("x:{}", id.0),
    }
}

pub(crate) fn key_of(id: &str) -> Option<Key> {
    if id == ROOT {
        return Some(Key::Root);
    }
    if id == "photos" {
        return Some(Key::Photos);
    }
    let (scheme, rest) = id.split_once(':')?;
    Some(match scheme {
        "f" => Key::Store(Spot::own(rest)),
        "s" => {
            let (r, path) = rest.split_once(':')?;
            Key::Store(Spot::space(&String::from_utf8(hex::decode(r).ok()?).ok()?, path))
        }
        "p" => Key::Photo(hex::decode(rest).ok()?.try_into().ok()?),
        "x" => Key::Odd(Id(rest.to_string())),
        _ => return None,
    })
}

/// The folder a document is in: the person's Files hold their folders and
/// the spaces', the top holds Files and Photos
pub(crate) fn parent(k: &Key) -> Option<Key> {
    match k {
        Key::Root => None,
        Key::Photos => Some(Key::Root),
        Key::Photo(_) => Some(Key::Photos),
        Key::Odd(_) => None,
        Key::Store(s) if s.path.is_empty() => match s.root {
            Root::Own => Some(Key::Root),
            Root::Space(_) => Some(Key::Store(Spot::own(""))),
        },
        Key::Store(s) => Some(Key::Store(Spot { root: s.root.clone(), path: s.path.rsplit_once('/').map_or("", |p| p.0).to_string() })),
    }
}

/// One row of a cursor: what a file manager shows, and what it may do
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Row {
    pub id: String,
    pub name: String,
    pub folder: bool,
    pub size: u64,
    /// milliseconds, as Android counts them
    pub modified: i64,
    pub write: bool,
    pub delete: bool,
    pub rename: bool,
    #[serde(rename = "move")]
    pub moves: bool,
    pub create: bool,
    /// a photo's date, camera and size (Photos metadata)
    pub summary: Option<String>,
}

fn row(fs: &Fs, name: String, e: &Entry) -> Row {
    let changes = !e.read_only && !e.fixed && matches!(e.key, Key::Store(_));
    let folder = e.kind == Kind::Folder;
    let summary = e.id.as_ref().and_then(|id| fs.snap().tree.get(id).and_then(|n| n.photo.clone())).map(|p| {
        let mut parts = vec![super::fs::chrono_like(p.taken, p.offset_minutes)[..10].to_string()];
        parts.extend(p.camera);
        parts.push(format!("{} × {}", p.width, p.height));
        parts.join(" · ")
    });
    Row {
        id: doc_id(&e.key),
        name,
        folder,
        size: if folder { 0 } else { e.size },
        modified: e.time.saturating_mul(1000),
        write: changes && !folder,
        delete: changes,
        rename: changes,
        moves: changes,
        // a fixed folder may still take new files (Files, a space at Write)
        create: folder && !e.read_only && matches!(e.key, Key::Store(_)),
        summary,
    }
}

/// A calling app as the mass-change guard counts it: its uid, named by the
/// packages the system gives for that uid, never a name the caller
/// supplies. A uid the system names no package for counts with every other
/// such caller, and an answer settles only the deletions it showed
pub(crate) fn caller(uid: u32, packages: Option<&str>) -> String {
    match packages {
        Some(p) if !p.is_empty() => format!("{p} [uid {uid}]"),
        _ => super::fs::UNKNOWN.to_string(),
    }
}

/// The drive holds a tree: the app ran and was unlocked in this process
pub(crate) fn held(fs: Option<&Fs>) -> bool {
    fs.is_some_and(|fs| fs.snap().tree.get(&Id::root()).is_some())
}

fn held_fs(fs: Option<&Fs>) -> Result<&Fs, Refusal> {
    fs.filter(|f| held(Some(*f))).ok_or(Refusal::Locked)
}

// a document's entry and the name it is shown by
fn entry(fs: &Fs, k: &Key) -> Result<(String, Entry), Refusal> {
    let e = fs.entry(k).ok_or_else(|| Refusal::NotFound(doc_id(k)))?;
    if *k == Key::Root {
        return Ok(("Commonty".into(), e));
    }
    let p = parent(k).ok_or_else(|| Refusal::NotFound(doc_id(k)))?;
    let name = fs.list(&p).into_iter().find(|(_, c)| c.key == *k).map(|(n, _)| n).ok_or_else(|| Refusal::NotFound(doc_id(k)))?;
    Ok((name, e))
}

fn key(id: &str) -> Result<Key, Refusal> {
    key_of(id).ok_or_else(|| Refusal::NotFound(id.to_string()))
}

/// One document's row
pub(crate) fn document(fs: Option<&Fs>, id: &str) -> Result<Row, Refusal> {
    let fs = held_fs(fs)?;
    let k = key(id)?;
    let (name, e) = entry(fs, &k)?;
    Ok(row(fs, name, &e))
}

/// A folder's rows, from what the device holds: no box is asked. While
/// the drive holds nothing it lists nothing and asks to unlock
pub(crate) fn children(fs: Option<&Fs>, id: &str) -> Result<Vec<Row>, Refusal> {
    let fs = held_fs(fs)?;
    let k = key(id)?;
    let e = fs.entry(&k).ok_or_else(|| Refusal::NotFound(id.to_string()))?;
    if e.kind != Kind::Folder {
        return Err(Refusal::NotFound(id.to_string()));
    }
    Ok(fs.list(&k).into_iter().map(|(n, e)| row(fs, n, &e)).collect())
}

/// Whether `id` is inside `parent`, for the grants of a whole folder
pub(crate) fn is_child(parent_id: &str, id: &str) -> bool {
    let (Some(p), Some(mut k)) = (key_of(parent_id), key_of(id)) else { return false };
    while let Some(up) = parent(&k) {
        if up == p {
            return true;
        }
        k = up;
    }
    false
}

/// A file opened by the mode Android gives ("r", "w", "wt", "rw", "rwt",
/// "wa"): its handle. A read of a file not wholly on this device fails at
/// once while no box answers; a locked drive asks to unlock
pub(crate) fn open(fs: Option<&Fs>, id: &str, mode: &str, caller: u32) -> Result<u64, Refusal> {
    let fs = held_fs(fs)?;
    let k = key(id)?;
    let write = mode.contains('w');
    let truncate = write && (mode == "w" || mode.contains('t'));
    let flags = match (write, mode.contains('r')) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    } | if truncate { O_TRUNC } else { 0 };
    let ino = fs.ino(&k);
    let (fh, _) = fs.open(ino, flags, caller).map_err(|e| refusal(e, id))?;
    if !truncate && fs.backend().offline() && !fs.here(fh).unwrap_or(false) {
        let _ = fs.release(fh);
        let name = match &k {
            Key::Store(s) => s.path.clone(),
            _ => id.to_string(),
        };
        fs.backend().tell(Notice::Offline(name.clone()));
        return Err(Refusal::Offline(name));
    }
    Ok(fh)
}

/// A read of an open file: the bytes, or the errno the reading program gets
pub(crate) fn read(fs: Option<&Fs>, fh: u64, offset: u64, len: u32) -> Result<Vec<u8>, i32> {
    let fs = fs.ok_or(Errno::EBADF.code())?;
    fs.read(fh, offset, len).map_err(|e| e.code())
}

pub(crate) fn write(fs: Option<&Fs>, fh: u64, offset: u64, data: &[u8]) -> Result<u32, i32> {
    let fs = fs.ok_or(Errno::EBADF.code())?;
    fs.write(fh, offset, data).map_err(|e| e.code())
}

pub(crate) fn size(fs: Option<&Fs>, fh: u64) -> Result<u64, i32> {
    let fs = fs.ok_or(Errno::EBADF.code())?;
    fs.size(fh).map_err(|e| e.code())
}

pub(crate) fn fsync(fs: Option<&Fs>, fh: u64) -> Result<(), i32> {
    let fs = fs.ok_or(Errno::EBADF.code())?;
    fs.fsync(fh).map_err(|e| e.code())
}

/// Closed: a file written commits on the version it opened at, once the
/// folder is quiet
pub(crate) fn release(fs: Option<&Fs>, fh: u64) {
    if let Some(fs) = fs {
        let _ = fs.release(fh);
    }
}

// a name not yet in the folder: "report.pdf", else "report (1).pdf" and on,
// as Android asks of a provider
fn unique(fs: &Fs, folder: &Key, name: &str) -> String {
    let taken: Vec<String> = fs.list(folder).into_iter().map(|(n, _)| n).collect();
    if !taken.iter().any(|t| t == name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (1..).map(|i| format!("{stem} ({i}){ext}")).find(|n| !taken.contains(n)).unwrap_or_else(|| name.to_string())
}

fn store_key(k: &Key, what: &str) -> Result<Spot, Refusal> {
    match k {
        Key::Store(s) => Ok(s.clone()),
        _ => Err(Refusal::ReadOnly(what.to_string())),
    }
}

/// A new file or folder: its document id
pub(crate) fn create(fs: Option<&Fs>, parent_id: &str, name: &str, folder: bool, caller: u32) -> Result<String, Refusal> {
    let fs = held_fs(fs)?;
    let pk = key(parent_id)?;
    let dir = store_key(&pk, parent_id)?;
    let name = unique(fs, &pk, name);
    let ino = fs.ino(&pk);
    if folder {
        fs.mkdir(ino, OsStr::new(&name), caller).map_err(|e| refusal(e, &name))?;
    } else {
        let (_, fh) = fs.create(ino, OsStr::new(&name), caller).map_err(|e| refusal(e, &name))?;
        let _ = fs.release(fh);
    }
    Ok(doc_id(&Key::Store(dir.child(&name))))
}

/// Renamed in its folder: its new id
pub(crate) fn rename(fs: Option<&Fs>, id: &str, to: &str, caller: u32) -> Result<String, Refusal> {
    let fs = held_fs(fs)?;
    let k = key(id)?;
    let (name, _) = entry(fs, &k)?;
    let pk = parent(&k).ok_or_else(|| Refusal::ReadOnly(id.to_string()))?;
    let dir = store_key(&pk, id)?;
    let p = fs.ino(&pk);
    fs.rename(p, OsStr::new(&name), p, OsStr::new(to), true, false, caller).map_err(|e| refusal(e, id))?;
    Ok(doc_id(&Key::Store(dir.child(to))))
}

/// Moved from one folder to another, keeping its name: its new id
pub(crate) fn move_to(fs: Option<&Fs>, id: &str, from_id: &str, to_id: &str, caller: u32) -> Result<String, Refusal> {
    let fs = held_fs(fs)?;
    let k = key(id)?;
    let (from, to) = (key(from_id)?, key(to_id)?);
    if parent(&k).as_ref() != Some(&from) {
        return Err(Refusal::NotFound(id.to_string()));
    }
    let (name, _) = entry(fs, &k)?;
    let dir = store_key(&to, to_id)?;
    fs.rename(fs.ino(&from), OsStr::new(&name), fs.ino(&to), OsStr::new(&name), true, false, caller).map_err(|e| refusal(e, id))?;
    Ok(doc_id(&Key::Store(dir.child(&name))))
}

/// Deleted, a folder with everything in it: each file a deletion the
/// mass-change guard counts, all restorable from the app
pub(crate) fn delete(fs: Option<&Fs>, id: &str, caller: u32) -> Result<(), Refusal> {
    let fs = held_fs(fs)?;
    let k = key(id)?;
    let (name, e) = entry(fs, &k)?;
    if e.fixed || e.read_only {
        return Err(Refusal::ReadOnly(id.to_string()));
    }
    let pk = parent(&k).ok_or_else(|| Refusal::ReadOnly(id.to_string()))?;
    if e.kind == Kind::Folder {
        for (_, c) in fs.list(&k) {
            delete(Some(fs), &doc_id(&c.key), caller)?;
        }
        fs.rmdir(fs.ino(&pk), OsStr::new(&name), caller).map_err(|e| refusal(e, id))
    } else {
        fs.unlink(fs.ino(&pk), OsStr::new(&name), caller).map_err(|e| refusal(e, id))
    }
}

/// The folders whose listings a change touched, for notifyChange
pub(crate) fn touched(ids: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = ids.iter().filter_map(|i| key_of(i)).filter_map(|k| parent(&k)).map(|p| doc_id(&p)).collect();
    out.sort();
    out.dedup();
    out
}

/// A photo's EXIF as the Photos records hold it (Android 10's
/// getDocumentMetadata): no byte of the photo read; {} for anything else
pub(crate) fn metadata(fs: Option<&Fs>, id: &str) -> Result<Value, Refusal> {
    let fs = held_fs(fs)?;
    let (_, e) = entry(fs, &key(id)?)?;
    let Some(p) = e.id.and_then(|i| fs.snap().tree.get(&i).and_then(|n| n.photo.clone())) else { return Ok(json!({})) };
    // EXIF's own form, "2026:12:20 10:15:00", in the time it was taken at
    let t = super::fs::chrono_like(p.taken, p.offset_minutes);
    let mut m = json!({ "width": p.width, "height": p.height, "taken": format!("{} {}", t[..10].replace('-', ":"), &t[11..19]) });
    if let Some(c) = p.camera {
        m["camera"] = json!(c);
    }
    if let Some((lat, lon)) = p.place {
        m["latitude"] = json!(lat);
        m["longitude"] = json!(lon);
    }
    Ok(m)
}

/// One call from DriveProvider.kt, its arguments and its answer as JSON:
/// a refusal as {error, why}, and the folders whose listings changed
pub(crate) fn call(fs: Option<&Fs>, op: &str, a: &Value, caller: u32) -> Value {
    let s = |k: &str| a[k].as_str().unwrap_or("");
    let r: Result<Value, Refusal> = match op {
        "root" => Ok(json!({ "held": held(fs), "summary": (!held(fs)).then_some(UNLOCK) })),
        "document" => document(fs, s("id")).map(|r| json!(r)),
        "children" => children(fs, s("id")).map(|r| json!({ "rows": r })),
        "isChild" => Ok(json!({ "child": is_child(s("parent"), s("id")) })),
        "metadata" => metadata(fs, s("id")),
        // the grid's tiles come with the Photos folder's step
        "thumbnail" => Err(Refusal::NotFound(s("id").to_string())),
        "open" => open(fs, s("id"), s("mode"), caller).map(|fh| json!({ "fh": fh })),
        "create" => create(fs, s("parent"), s("name"), a["folder"] == true, caller).map(|id| json!({ "id": id, "changed": touched(&[&id]) })),
        "rename" => rename(fs, s("id"), s("name"), caller).map(|id| json!({ "id": id, "changed": touched(&[s("id"), &id]) })),
        "move" => move_to(fs, s("id"), s("from"), s("to"), caller).map(|id| json!({ "id": id, "changed": touched(&[s("id"), &id]) })),
        "delete" => delete(fs, s("id"), caller).map(|_| json!({ "changed": touched(&[s("id")]) })),
        _ => Err(Refusal::Failed(format!("no such call: {op}"))),
    };
    r.unwrap_or_else(|e| json!({ "error": e.kind(), "why": e.why() }))
}
