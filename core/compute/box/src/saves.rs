// A computer's saves (docs/design/compute.md, Backups): the box's side.
//
// The owner's app asks for a save; the box fixes a point in time (the guest
// frozen through its agent, QEMU told to copy what changed since the last
// save aside, the guest thawed), and the app takes the copy out in pieces of
// 4 MiB and keeps it in the owner's storage. The box never holds a key to
// that storage. Which pieces changed is what QEMU's dirty bitmaps say; a disk
// whose bitmap is gone (a rebuild, a power cut) is listed whole, each piece
// with its hash, so the app takes only those that differ.
//
// Going back writes new disks beside the ones there; they change places only
// once the app has every piece checked, and the old ones stay until the next
// save is taken out.
//
// An owner's order never waits long for a save: what talks to the computer
// holds it for seconds (`host::Gate`), the copying holds nothing, and an
// order that stops the computer ends the save, which is made again later.

use crate::computer::Os;
use crate::host::{self, create_file, lock, own_uid, replace_file, Host, Job, Record};
use crate::nbd::Disk;
use crate::qemu::{Dirs, Installed};
use crate::qmp::{self, Line};
use commonty_control_worker::wire::digest;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A piece of a disk: what is hashed, sent and kept
pub const PIECE: u64 = 4 << 20;
/// pieces hashed for one ask
const LISTED: usize = 64;
/// room a box keeps free beside a copy: a tenth of its disk, this at least
const SPARE: u64 = 20_000_000_000;
/// a copy or a restore nobody asked about for this long is dropped
const IDLE: Duration = Duration::from_secs(2 * 3600);
/// a computer an app stopped to put a save back, and has not asked about for
/// this long, was left off by it
const LEFT: Duration = Duration::from_secs(600);
/// an order under way is waited for this long
const WAIT: Duration = Duration::from_secs(150);
const DISKS: [&str; 2] = ["root", "home"];

/// One ask: `{"node":"name.owner","save":<this>}`
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Ask {
    /// what is there: a copy ready or being made, a restore
    Status,
    /// a copy of what changed since the save `base` (all, without one)
    Begin { base: Option<String> },
    /// the copy's pieces from `from` on, with their hashes (null: zeroes).
    /// `of` a restore's new disk, for the app to check it
    Pieces { disk: String, from: usize, #[serde(default)] restored: bool },
    Read { disk: String, piece: u64 },
    /// the copy `save` is in the owner's storage: the next one starts from it
    Taken { save: String },
    /// new disks beside the computer's, all zeroes, to put a save on;
    /// `bytes` is about what will be written
    /// `after`: only if the computer was not used since that save of it. The
    /// answer's `putting` names this restore in what follows
    PutBegin { root: u64, home: u64, os: Os, bytes: u64, #[serde(default)] after: Option<String> },
    Put { restore: String, disk: String, piece: u64, bytes_b64: String },
    /// every piece is there and checked: the new disks take the old ones'
    /// place
    PutEnd { restore: String },
    /// the app stops the computer now, to put a save on it: should the app go
    /// away, `status` says why it is off (`stopped`) and that nobody is at it
    /// (`left`), and the owner's next one to look goes on from there
    Stopping { why: Value },
    /// it stays off
    NotLeft,
    /// the copy or the restore given up
    Drop,
}

/// A copy made, kept beside the disks (root's)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Point {
    pub save: String,
    pub base: Option<String>,
    pub at: u64,
    /// the guest's filesystems were frozen for it; not: as after a power cut
    pub frozen: bool,
    pub disks: BTreeMap<String, Copied>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Copied {
    pub bytes: u64,
    /// all of the disk: a piece not listed is zeroes. Not: a piece not
    /// listed is as the base has it
    pub whole: bool,
    pub pieces: Vec<u64>,
}

#[derive(Default)]
pub struct Saves {
    doing: Mutex<BTreeMap<String, Doing>>,
}

struct Doing {
    making: bool,
    error: Option<String>,
    asked: Instant,
    /// asks at work on it now
    at_work: usize,
    /// `watch` waits to drop it
    watched: bool,
}

impl Default for Doing {
    fn default() -> Self {
        Doing { making: false, error: None, asked: Instant::now(), at_work: 0, watched: false }
    }
}

/// An ask at work, for the watch to leave its computer's copy alone
struct Asked<'a>(&'a Saves, String);

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        self.0.with(&self.1, |d| {
            d.at_work -= 1;
            d.asked = Instant::now();
        });
    }
}

impl Saves {
    fn with<T>(&self, id: &str, f: impl FnOnce(&mut Doing) -> T) -> T {
        f(self.doing.lock().unwrap_or_else(|p| p.into_inner()).entry(id.into()).or_default())
    }
}

fn copy_path(d: &Dirs, disk: &str) -> PathBuf {
    d.disks.join(format!("save-{disk}.qcow2"))
}
fn point_path(d: &Dirs) -> PathBuf {
    d.disks.join("save.json")
}
fn putting_path(d: &Dirs) -> PathBuf {
    d.disks.join("restore.json")
}
/// Which restore was finished last
fn done_path(d: &Dirs) -> PathBuf {
    d.disks.join("restore.done")
}
/// The save a stopped computer's disks are still as in: gone with its start
fn as_path(d: &Dirs) -> PathBuf {
    d.disks.join("save.still")
}
/// Why the owner's app stopped the computer: gone with its start
fn why_path(d: &Dirs) -> PathBuf {
    d.disks.join("save.stopped")
}
fn new_path(d: &Dirs, disk: &str) -> PathBuf {
    d.disks.join(format!("{disk}.qcow2.new"))
}
fn before_path(d: &Dirs, disk: &str) -> PathBuf {
    d.disks.join(format!("{disk}.qcow2.before"))
}
fn swap_path(d: &Dirs) -> PathBuf {
    d.disks.join("restore.swap")
}
fn disk_path(d: &Dirs, disk: &str) -> PathBuf {
    if disk == "root" { d.root() } else { d.home() }
}
fn bitmap(save: &str) -> String {
    format!("point-{save}")
}

fn zeroes(b: &[u8]) -> bool {
    static NONE: [u8; 64 << 10] = [0; 64 << 10];
    b.chunks(NONE.len()).all(|c| c == &NONE[..c.len()])
}

fn there(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

fn gone(p: &Path) -> Result<(), String> {
    match fs::remove_file(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", p.display())),
        _ => Ok(()),
    }
}

/// a save's name: 16 hex digits
fn save_ok(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn disk_named(d: &str) -> Result<&'static str, String> {
    DISKS.into_iter().find(|n| *n == d).ok_or_else(|| "a disk is root or home".to_string())
}

/// The pieces of a disk of `bytes` that `qemu-img map` says are in its copy:
/// all it holds, zeroes too, or (`whole`) those holding data
pub fn pieces_in(map: &str, bytes: u64, whole: bool) -> Result<Vec<u64>, String> {
    let list: Vec<Value> = serde_json::from_str(map).map_err(|_| "qemu-img map: not JSON".to_string())?;
    let mut out = BTreeSet::new();
    for e in &list {
        let (Some(start), Some(len)) = (e["start"].as_u64(), e["length"].as_u64()) else { return Err("qemu-img map: an odd line".into()) };
        let in_it = if whole { e["data"] == true } else { e["present"] == true };
        if in_it && len > 0 {
            let end = start.saturating_add(len).min(bytes);
            out.extend(start / PIECE..end.div_ceil(PIECE));
        }
    }
    Ok(out.into_iter().collect())
}

/// New disks put where the old ones were, the old ones kept as `.before`:
/// from wherever an earlier try was cut short
pub fn swap(d: &Dirs) -> Result<(), String> {
    if !there(&swap_path(d)) {
        return Ok(());
    }
    for disk in DISKS {
        let (new, now, before) = (new_path(d, disk), disk_path(d, disk), before_path(d, disk));
        if !there(&new) {
            continue;
        }
        if there(&now) {
            fs::rename(&now, &before).map_err(|e| e.to_string())?;
        }
        fs::rename(&new, &now).map_err(|e| e.to_string())?;
    }
    gone(&putting_path(d))?;
    // which one it was, for an app that did not hear that it is done
    fs::rename(swap_path(d), done_path(d)).map_err(|e| e.to_string())
}

/// What a disk of so many bytes has free, and how many
fn free_room(dir: &Path) -> Result<(u64, u64), String> {
    use std::os::unix::ffi::OsStrExt;
    let p = std::ffi::CString::new(dir.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY: a zeroed statvfs is a valid one, filled in by the call; `p`
    // outlives it
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(p.as_ptr(), &mut s) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    #[allow(clippy::unnecessary_cast)]
    Ok((s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64))
}

/// What stays free of a disk of `all` bytes, for the box's other work
fn spare(all: u64) -> u64 {
    SPARE.max(all / 10)
}

fn room_for(j: &Job, dir: &Path, bytes: u64) -> Result<(), String> {
    let (free, all) = free_room(dir)?;
    if free < bytes.saturating_add(j.config.save_spare.unwrap_or(spare(all))) {
        return Err(format!("its box has no room for a copy of {} GB", bytes.div_ceil(1 << 30)));
    }
    Ok(())
}

/// A QEMU with no machine, only disks open: `nodes` are its names for them,
/// their files and whether it may write
fn opened(i: &Installed, d: &Dirs, nodes: &[(&str, PathBuf, bool)]) -> Result<std::process::Command, String> {
    let mut c = i.disks_only(d, &d.save_qmp())?;
    for (name, file, writes) in nodes {
        c.arg("-blockdev").arg(node(name, file, *writes)?.to_string());
    }
    Ok(c)
}

fn node(name: &str, file: &Path, writes: bool) -> Result<Value, String> {
    let file = file.to_str().ok_or("a path that is not UTF-8")?;
    Ok(json!({"driver": "qcow2", "node-name": name, "read-only": !writes, "discard": "unmap", "detect-zeroes": if writes { "unmap" } else { "off" },
        "file": {"driver": "file", "filename": file}, "encrypt": {"format": "luks", "key-secret": "disk"}}))
}

fn ask(q: &mut Line, execute: &str, arguments: Value) -> Result<Value, String> {
    q.ask(&json!({"execute": execute, "arguments": arguments}).to_string())
}

/// The computer `node` and `id` name, as its box has it now
fn found(host: &Mutex<Host>, node: &str, id: Option<&str>) -> Result<Job, String> {
    let h = lock(host);
    let r = h.named(node, id).ok_or("no such computer on this box")?;
    if r.trashed.is_some() {
        return Err("that computer is in Trash".into());
    }
    if r.settings.os == Os::Games {
        return Err("a game server's worlds are backed up on their own".into());
    }
    Ok(h.aside(r.clone()))
}

/// `f` with the computer held still: no order at work on it, none starting
fn held<T>(host: &Mutex<Host>, id: &str, f: impl FnOnce(Job) -> Result<T, String>) -> Result<T, String> {
    let until = Instant::now() + WAIT;
    loop {
        let got = {
            let h = lock(host);
            let r = h.state.computers.get(id).cloned().filter(|r| r.trashed.is_none()).ok_or("the computer is gone")?;
            if h.is_busy(id) { None } else { h.gate.enter(id, Duration::ZERO).map(|p| (p, h.aside(r))) }
        };
        if let Some((_pass, job)) = got {
            return f(job);
        }
        if Instant::now() > until {
            return Err("the computer is busy".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn rec(j: &Job) -> Result<&Record, String> {
    j.record.as_ref().ok_or_else(|| "no such computer".to_string())
}

/// The key is where the computer's own QEMU reads it: there while it runs,
/// put there for one that is stopped
fn staged(j: &Job) -> Result<Dirs, String> {
    let d = j.dirs();
    if j.running() || there(&d.key()) {
        return Ok(d);
    }
    rec(j).and_then(|r| j.stage(r.uid, r.generation))
}

/// The QEMU that has the copy (or a restore's new disks) open for pieces
fn serve(j: &Job, d: &Dirs, nodes: &[(&str, PathBuf, bool)]) -> Result<(), String> {
    if there(&d.save_nbd()) && j.save_runs() {
        return Ok(());
    }
    j.save_stop();
    let _ = fs::remove_file(d.save_nbd());
    let uid = rec(j)?.uid;
    j.save_run(uid, d, &opened(&j.installed(), d, nodes)?)?;
    let mut q = qmp::qmp(&d.save_qmp(), uid, Duration::from_secs(30))?;
    ask(&mut q, "nbd-server-start", json!({"addr": {"type": "unix", "data": {"path": d.save_nbd()}}}))?;
    for (name, _, writes) in nodes {
        ask(&mut q, "block-export-add", json!({"type": "nbd", "id": name, "node-name": name, "name": name, "writable": writes}))?;
    }
    Ok(())
}

fn disk<T>(j: &Job, d: &Dirs, name: &str, f: impl FnOnce(&mut Disk) -> Result<T, String>) -> Result<T, String> {
    let mut l = qmp::pipe(&d.save_nbd(), rec(j)?.uid, Duration::from_secs(180))?;
    let (to, from) = l.ends();
    f(&mut Disk::open(to, from, name)?)
}

fn copies(d: &Dirs) -> Vec<(&'static str, PathBuf, bool)> {
    DISKS.iter().map(|n| (*n, copy_path(d, n), false)).collect()
}
fn news(d: &Dirs) -> Vec<(&'static str, PathBuf, bool)> {
    DISKS.iter().map(|n| (*n, new_path(d, n), true)).collect()
}

/// None only when there is no such file
fn read_json<T: serde::de::DeserializeOwned>(p: &Path) -> Result<Option<T>, String> {
    let Some(b) = commonty_storage::kept::read(p).map_err(|e| format!("{}: {e}", p.display()))? else { return Ok(None) };
    serde_json::from_slice(&b).map(Some).map_err(|e| format!("{}: {e}", p.display()))
}

/// A restore under way given up: the disks it was made for change
pub(crate) fn no_restore(j: &Job, d: &Dirs) -> Result<(), String> {
    if there(&swap_path(d)) {
        return Ok(());
    }
    j.save_stop();
    gone(&putting_path(d))?;
    DISKS.iter().try_for_each(|n| gone(&new_path(d, n)))
}

/// The disks are used from now on: a restore under way is given up, and no
/// save is what is on them
pub(crate) fn used(j: &Job, d: &Dirs) -> Result<(), String> {
    no_restore(j, d)?;
    gone(&as_path(d))?;
    not_left(d)
}

/// Its disks grow while it is off
pub(crate) fn resized(j: &Job, d: &Dirs) -> Result<(), String> {
    no_restore(j, d)?;
    gone(&as_path(d))
}

/// It is off because its owner wants it so, not for a restore
pub(crate) fn not_left(d: &Dirs) -> Result<(), String> {
    gone(&why_path(d))
}

/// A stop: the app's own, which it said just before, or its owner's
pub(crate) fn stopped(d: &Dirs, running: bool) -> Result<(), String> {
    let said = fs::symlink_metadata(why_path(d)).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    if running && said.is_some_and(|s| s < LEFT) { Ok(()) } else { not_left(d) }
}

/// The copy and a restore not finished, away, with what had them open
fn clean(j: &Job) -> Result<(), String> {
    let d = j.dirs();
    // one that has every piece takes its place, never thrown away
    no_restore(j, &d)?;
    j.save_stop();
    gone(&point_path(&d))?;
    for n in DISKS {
        gone(&copy_path(&d, n))?;
    }
    if !j.running() {
        j.halt();
    }
    Ok(())
}

/// Each disk as the QEMU that has it open says: its size, and whether the
/// bitmap of `base` can be gone by. Bitmaps of other saves are removed
fn looked(q: &mut Line, base: Option<&str>) -> Result<BTreeMap<String, (u64, Option<u64>)>, String> {
    // an earlier copy nobody ended: this service was restarted meanwhile
    give_way(q)?;
    let nodes = ask(q, "query-named-block-nodes", json!({"flat": true}))?;
    for n in nodes.as_array().into_iter().flatten().filter_map(|n| n["node-name"].as_str()).filter(|n| n.starts_with("copy-")) {
        ask(q, "blockdev-del", json!({"node-name": n}))?;
    }
    let mut out = BTreeMap::new();
    for name in DISKS {
        let n = nodes.as_array().and_then(|a| a.iter().find(|n| n["node-name"] == name)).ok_or("the computer's QEMU does not know its disk")?;
        let bytes = n["image"]["virtual-size"].as_u64().ok_or("a disk of no size")?;
        let mut changed = None;
        for b in n["dirty-bitmaps"].as_array().into_iter().flatten() {
            let Some(called) = b["name"].as_str() else { continue };
            if base.is_some_and(|s| bitmap(s) == called) && b["inconsistent"] != true && b["recording"] == true {
                changed = Some(b["count"].as_u64().unwrap_or(bytes));
            } else {
                ask(q, "block-dirty-bitmap-remove", json!({"node": name, "name": called}))?;
            }
        }
        out.insert(name.to_string(), (bytes, changed));
    }
    Ok(out)
}

/// The actions that fix one point in time on both disks at once. A system
/// disk is copied with the image under it, /home has nothing under it
fn actions(speed: u64, save: &str, base: Option<&str>, disks: &BTreeMap<String, (u64, Option<u64>)>) -> Value {
    let mut a = Vec::new();
    for (name, (_, changed)) in disks {
        a.push(json!({"type": "block-dirty-bitmap-add", "data": {"node": name, "name": bitmap(save), "persistent": true, "granularity": PIECE}}));
        let mut b = json!({"device": name, "target": format!("copy-{name}"), "job-id": format!("save-{name}"), "sync": if name == "root" { "full" } else { "top" }, "speed": speed, "auto-dismiss": false});
        if let (Some(base), Some(_)) = (base, changed) {
            b["sync"] = json!("bitmap");
            b["bitmap"] = json!(bitmap(base));
            b["bitmap-mode"] = json!("never");
        }
        a.push(json!({"type": "blockdev-backup", "data": b}));
    }
    json!({ "actions": a })
}

/// The point fixed: how each disk's copy was begun, and whether frozen
fn fix(j: &Job, save: &str, base: Option<&str>, stopped: bool) -> Result<(BTreeMap<String, Copied>, bool), String> {
    let r = rec(j)?;
    let i = j.installed();
    let d = if stopped { j.stage(r.uid, r.generation)? } else { j.dirs() };
    let socket = if stopped {
        j.check(r.uid, r, &d)?;
        j.save_run(r.uid, &d, &opened(&i, &d, &[("root", d.root(), true), ("home", d.home(), true)])?)?;
        d.save_qmp()
    } else {
        d.qmp()
    };
    let limit = Duration::from_secs(60);
    // one session for it all: QEMU at times never greets a second one made
    // just after the first closed
    let mut q = qmp::qmp(&socket, r.uid, 2 * limit)?;
    let disks = looked(&mut q, base)?;
    use std::os::unix::fs::MetadataExt;
    let held = |n: &str| fs::symlink_metadata(disk_path(&d, n)).map(|m| m.blocks() * 512).unwrap_or(0);
    // a system disk's image is copied with it, the first time
    let image = fs::metadata(&r.backing).map(|m| m.len() * 3).unwrap_or(0);
    let needs = disks.iter().map(|(n, (bytes, changed))| changed.unwrap_or(held(n) + if n == "root" { image } else { 0 }).min(*bytes)).sum();
    room_for(j, &d.disks, needs)?;
    for (n, (bytes, _)) in &disks {
        let to = copy_path(&d, n);
        gone(&to)?;
        create_file(&to, b"", r.uid, 0o600)?;
        j.img(r.uid, &r.settings, &d, i.make_plain(&to, *bytes, &d)?)?;
    }
    for n in disks.keys() {
        let mut to = node(&format!("copy-{n}"), &copy_path(&d, n), true)?;
        to["detect-zeroes"] = json!("off");
        ask(&mut q, "blockdev-add", to)?;
    }
    // no agent in the guest, or one that does not answer: the copy is as
    // after a power cut, which its filesystems are made for
    let mut agent = None;
    if !stopped {
        match qmp::agent(&d.agent(), r.uid, Duration::from_secs(30)) {
            Ok(mut a) => match a.ask(r#"{"execute":"guest-fsfreeze-freeze"}"#) {
                Ok(_) => agent = Some(a),
                Err(e) => {
                    eprintln!("{}: not frozen for its save: {e}", j.id());
                    drop(a);
                    thaw(&d, r.uid);
                }
            },
            Err(e) => eprintln!("{}: not frozen for its save: {e}", j.id()),
        }
    }
    let begun = ask(&mut q, "transaction", actions(j.config.save_speed, save, base, &disks));
    let frozen = stopped || agent.is_some();
    if let Some(mut a) = agent {
        if a.ask(r#"{"execute":"guest-fsfreeze-thaw"}"#).is_err() {
            drop(a);
            thaw(&d, r.uid);
        }
    }
    if let Err(e) = begun {
        for n in disks.keys() {
            let _ = ask(&mut q, "blockdev-del", json!({"node-name": format!("copy-{n}")}));
        }
        return Err(format!("copying the disks: {e}"));
    }
    let of = |(n, (bytes, changed)): (&String, &(u64, Option<u64>))| (n.clone(), Copied { bytes: *bytes, whole: changed.is_none(), pieces: vec![] });
    Ok((disks.iter().map(of).collect(), frozen))
}

/// Thawed on a fresh line, whatever became of the one that froze
fn thaw(d: &Dirs, uid: u32) {
    let r = qmp::agent(&d.agent(), uid, Duration::from_secs(30)).and_then(|mut a| a.ask(r#"{"execute":"guest-fsfreeze-thaw"}"#));
    if let Err(e) = r {
        eprintln!("a guest's filesystems not thawed: {e}");
    }
}

/// Whether both copies are whole; an error is one that failed
fn copied(q: &mut Line) -> Result<bool, String> {
    let jobs = ask(q, "query-jobs", json!({}))?;
    let ours: Vec<&Value> = jobs.as_array().into_iter().flatten().filter(|j| j["id"].as_str().is_some_and(|i| i.starts_with("save-"))).collect();
    if ours.iter().any(|j| j["status"] != "concluded") {
        return Ok(false);
    }
    let failed = ours.iter().find_map(|j| j["error"].as_str()).map(str::to_string);
    let whole = ours.len() == DISKS.len();
    for j in &ours {
        ask(q, "job-dismiss", json!({"id": j["id"]}))?;
    }
    for n in DISKS {
        ask(q, "blockdev-del", json!({"node-name": format!("copy-{n}")}))?;
    }
    match failed {
        Some(e) => Err(format!("copying the disks: {e}")),
        None if !whole => Err("a disk's copy ended early".into()),
        None => Ok(true),
    }
}

/// A copy under way ended, for an order a disk being copied would refuse
pub(crate) fn give_way(q: &mut Line) -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let jobs = ask(q, "query-jobs", json!({}))?;
        let mut left = false;
        for j in jobs.as_array().into_iter().flatten().filter(|j| j["id"].as_str().is_some_and(|i| i.starts_with("save-"))) {
            if j["status"] == "concluded" {
                // dismissed: the copy then finds itself ended early
                ask(q, "job-dismiss", json!({"id": j["id"]}))?;
            } else {
                left = true;
                let _ = ask(q, "job-cancel", json!({"id": j["id"]}));
            }
        }
        if !left {
            return Ok(());
        }
        if Instant::now() > until {
            return Err("a copy of its disks does not end".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn make(host: &Mutex<Host>, id: &str, base: Option<String>) -> Result<(), String> {
    let save = random()?;
    held(host, id, |j| clean(&j))?;
    let (disks, frozen, stopped) = held(host, id, |j| {
        let stopped = !j.running();
        let r = fix(&j, &save, base.as_deref(), stopped).map(|(d, f)| (d, f, stopped));
        if r.is_err() {
            let _ = clean(&j);
        } else if stopped {
            // before a start can come between
            replace_file(&as_path(&j.dirs()), save.as_bytes(), own_uid(), 0o600)?;
        }
        r
    })?;
    let at = host::now();
    let mut unheard = 0;
    let done = loop {
        std::thread::sleep(Duration::from_secs(1));
        let r = held(host, id, |j| {
            let d = j.dirs();
            if j.running() == stopped {
                return Err("the computer was started or stopped meanwhile".into());
            }
            let socket = if stopped { d.save_qmp() } else { d.qmp() };
            match qmp::qmp(&socket, rec(&j)?.uid, Duration::from_secs(30)) {
                Ok(mut q) => {
                    unheard = 0;
                    copied(&mut q)
                }
                Err(e) => {
                    unheard += 1;
                    if unheard > 5 { Err(e) } else { Ok(false) }
                }
            }
        });
        match r {
            Ok(false) => {}
            Ok(true) => break Ok(()),
            Err(e) => break Err(e),
        }
    };
    held(host, id, |j| {
        let made = done.and_then(|_| {
            let (d, r, i) = (j.dirs(), rec(&j)?, j.installed());
            if stopped {
                // closed before the copies are read: its bitmaps are written
                // as it ends
                j.save_quit(r.uid, &d);
            }
            let d = staged(&j).map(|_| d)?;
            let mut p = Point { save: save.clone(), base, at, frozen, disks };
            for (n, c) in p.disks.iter_mut() {
                let map = j.img(r.uid, &r.settings, &d, i.map(&copy_path(&d, n), &d)?)?;
                c.pieces = pieces_in(&map, c.bytes, c.whole)?;
            }
            let bytes = serde_json::to_vec(&p).map_err(|e| e.to_string())?;
            replace_file(&point_path(&d), &bytes, own_uid(), 0o600)
        });
        if made.is_err() {
            let _ = clean(&j);
        }
        made
    })
}

/// The copy dropped once nobody asks about it any more, so a box's disk is
/// not held by an app that went away
fn watch(saves: &Arc<Saves>, host: &Arc<Mutex<Host>>, id: &str) {
    if saves.with(id, |d| std::mem::replace(&mut d.watched, true)) {
        return;
    }
    let (saves, host, id) = (saves.clone(), host.clone(), id.to_string());
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(60));
        let idle = saves.with(&id, |d| !d.making && d.at_work == 0 && d.asked.elapsed() > IDLE);
        if idle {
            saves.with(&id, |d| d.watched = false);
            if let Err(e) = held(&host, &id, |j| clean(&j)) {
                eprintln!("{id}: its copy not removed: {e}");
            }
            return;
        }
    });
}

fn pieces(j: &Job, d: &Dirs, p: &[u64], name: &str, bytes: u64, from: usize) -> Result<Value, String> {
    let some: Vec<u64> = p.iter().skip(from).take(LISTED).copied().collect();
    let list = disk(j, d, name, |k| {
        let mut out = Vec::with_capacity(some.len());
        for n in &some {
            let b = k.read(n * PIECE, PIECE.min(bytes - n * PIECE) as u32)?;
            out.push(json!([n, if zeroes(&b) { None } else { Some(digest(&b)) }]));
        }
        Ok(out)
    })?;
    let next = from + list.len();
    Ok(json!({"pieces": list, "next": if next < p.len() { Some(next) } else { None }, "of": p.len()}))
}

/// One ask of an owner's device about the computer `node`
pub fn answer(saves: &Arc<Saves>, host: &Arc<Mutex<Host>>, (node, id): (&str, Option<&str>), a: Ask) -> Result<Value, String> {
    let j = found(host, node, id)?;
    let id = j.id().to_string();
    let (making, left) = saves.with(&id, |d| {
        let left = d.at_work == 0 && !d.making && d.asked.elapsed() > j.config.save_left.map_or(LEFT, Duration::from_secs);
        d.asked = Instant::now();
        d.at_work += 1;
        (d.making, left)
    });
    let _asked = Asked(saves, id.clone());
    let d = j.dirs();
    if making && !matches!(a, Ask::Status | Ask::Begin { .. }) {
        return Err("a copy of it is being made".into());
    }
    // left by this service before it was started again
    if there(&point_path(&d)) || there(&putting_path(&d)) {
        watch(saves, host, &id);
    }
    let point = || read_json::<Point>(&point_path(&d))?.ok_or_else(|| "no copy of it is ready".to_string());
    match a {
        Ask::Status => {
            let error = saves.with(&id, |d| d.error.clone());
            let ready = if making { None } else { point().ok() };
            let of = |p: &Point| {
                let disks: serde_json::Map<String, Value> = p.disks.iter().map(|(n, c)| (n.clone(), json!({"bytes": c.bytes, "whole": c.whole, "of": c.pieces.len()}))).collect();
                json!({"save": p.save, "base": p.base, "age": host::now().saturating_sub(p.at), "frozen": p.frozen, "disks": disks})
            };
            Ok(json!({"making": making, "error": error, "ready": ready.as_ref().map(of), "restoring": there(&putting_path(&d)) && !j.running(), "running": j.running(), "stopped": why(&d)?, "left": left, "back": back(&d),
                "os": rec(&j)?.settings.os, "root": rec(&j)?.settings.root_bytes, "home": rec(&j)?.settings.home_bytes}))
        }
        Ask::Begin { base } => {
            if base.as_deref().is_some_and(|b| !save_ok(b)) {
                return Err("an odd save".into());
            }
            // one its owner started meanwhile goes on as it was
            if there(&putting_path(&d)) && !j.running() {
                return Err("a save is being put back on it".into());
            }
            let mine = saves.with(&id, |d| {
                let first = !d.making;
                if first {
                    d.making = true;
                    d.error = None;
                }
                first
            });
            if mine {
                let (s, h) = (saves.clone(), host.clone());
                std::thread::spawn(move || {
                    // a panic is a failed copy, never one being made for ever
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(&h, &id, base))).unwrap_or_else(|_| Err("the copy failed".into()));
                    if let Err(e) = &r {
                        eprintln!("{id}: its save: {e}");
                    }
                    s.with(&id, |d| {
                        d.making = false;
                        d.error = r.err();
                        d.asked = Instant::now();
                    });
                    watch(&s, &h, &id);
                });
            }
            Ok(json!({"making": true}))
        }
        Ask::Pieces { disk: name, from, restored } => {
            let name = disk_named(&name)?;
            if restored {
                let p: Putting = read_json(&putting_path(&d))?.ok_or("nothing is being put back on it")?;
                held(host, &id, |j| staged(&j).and_then(|d| serve(&j, &d, &news(&d))))?;
                let bytes = p.bytes(name);
                let all: Vec<u64> = (0..bytes.div_ceil(PIECE)).collect();
                return pieces(&j, &d, &all, name, bytes, from);
            }
            let p = point()?;
            held(host, &id, |j| staged(&j).and_then(|d| serve(&j, &d, &copies(&d))))?;
            let c = p.disks.get(name).ok_or("no copy of that disk")?;
            pieces(&j, &d, &c.pieces, name, c.bytes, from)
        }
        Ask::Read { disk: name, piece } => {
            let name = disk_named(&name)?;
            let p = point()?;
            let c = p.disks.get(name).ok_or("no copy of that disk")?;
            if c.pieces.binary_search(&piece).is_err() {
                return Err("not a piece of the copy".into());
            }
            held(host, &id, |j| staged(&j).and_then(|d| serve(&j, &d, &copies(&d))))?;
            let b = disk(&j, &d, name, |k| k.read(piece * PIECE, PIECE.min(c.bytes - piece * PIECE) as u32))?;
            Ok(json!({"bytes_b64": qmp::b64(&b)}))
        }
        Ask::Taken { save } => {
            if point()?.save != save {
                return Err("another copy is there now".into());
            }
            held(host, &id, |j| {
                clean(&j)?;
                // that save is in storage: the disks from before a restore go
                DISKS.iter().try_for_each(|n| gone(&before_path(&d, n)))
            })?;
            Ok(json!({"taken": save}))
        }
        Ask::Stopping { why } => held(host, &id, |j| {
            if serde_json::to_vec(&why).map_or(true, |b| b.len() > 512) {
                return Err("an odd reason".into());
            }
            replace_file(&why_path(&j.dirs()), why.to_string().as_bytes(), own_uid(), 0o600)?;
            Ok(json!({"stopping": true}))
        }),
        Ask::NotLeft => held(host, &id, |j| not_left(&j.dirs())).map(|_| json!({"left": false})),
        Ask::PutBegin { root, home, os, bytes, after } => held(host, &id, |j| {
            let r = rec(&j)?;
            if j.running() {
                return Err("stop the computer first".into());
            }
            if os != r.settings.os {
                return Err("that save is of another system: make a new computer from it".into());
            }
            if root > r.settings.root_bytes || home > r.settings.home_bytes || root % 512 != 0 || home % 512 != 0 {
                return Err("its disks are smaller than the save's".into());
            }
            // what its owner did since that save would be lost
            if let Some(s) = after {
                let still = commonty_storage::kept::read(&as_path(&d)).map_err(|e| format!("whether it was used since that save: {e}"))?;
                if still.is_none_or(|b| b != s.as_bytes()) {
                    return Err("it was used since that save".into());
                }
            }
            let restore = random()?;
            let c = &r.settings;
            clean(&j)?;
            room_for(&j, &d.disks, bytes)?;
            let d = j.stage(r.uid, r.generation)?;
            let made = (|| {
                for (n, size) in [("root", c.root_bytes), ("home", c.home_bytes)] {
                    let to = new_path(&d, n);
                    create_file(&to, b"", r.uid, 0o600)?;
                    let i = j.installed();
                    let cmd = if n == "root" { i.make_root_at(&to, c, &r.backing, &d)? } else { i.make_plain(&to, size, &d)? };
                    j.img(r.uid, c, &d, cmd)?;
                }
                serve(&j, &d, &news(&d))?;
                // nothing of the image shows through where the save has zeroes
                disk(&j, &d, "root", |k| k.clear().and_then(|_| k.flush()))?;
                let p = Putting { restore: restore.clone(), root: c.root_bytes, home: c.home_bytes };
                replace_file(&putting_path(&d), &serde_json::to_vec(&p).map_err(|e| e.to_string())?, own_uid(), 0o600)
            })();
            if made.is_err() {
                let _ = clean(&j);
            }
            made.map(|_| restore)
        })
        .map(|restore| {
            watch(saves, host, &id);
            json!({"putting": restore})
        }),
        Ask::Put { restore, disk: name, piece, bytes_b64 } => {
            let name = disk_named(&name)?;
            let p: Putting = read_json(&putting_path(&d))?.ok_or("nothing is being put back on it")?;
            ours(&p, &restore)?;
            let b = qmp::unb64(&bytes_b64).ok_or("not base64")?;
            if b.len() as u64 > PIECE || piece.checked_mul(PIECE).and_then(|o| o.checked_add(b.len() as u64)).is_none_or(|end| end > p.bytes(name)) {
                return Err("not a piece of that disk".into());
            }
            held(host, &id, |j| staged(&j).and_then(|d| serve(&j, &d, &news(&d))))?;
            disk(&j, &d, name, |k| k.write(piece * PIECE, &b))?;
            Ok(json!({"put": piece}))
        }
        Ask::PutEnd { restore } => held(host, &id, |j| {
            // asked again by an app that did not hear the answer
            if read_json::<Finished>(&done_path(&d))?.is_some_and(|f| f.restore == restore) {
                return Ok(json!({"restored": true}));
            }
            let p: Putting = read_json(&putting_path(&d))?.ok_or("nothing is being put back on it")?;
            ours(&p, &restore)?;
            if j.running() {
                return Err("the computer was started meanwhile".into());
            }
            staged(&j).and_then(|d| serve(&j, &d, &news(&d)))?;
            for n in DISKS {
                disk(&j, &d, n, |k| k.flush())?;
            }
            j.save_quit(rec(&j)?.uid, &d);
            for n in DISKS {
                let f = fs::File::open(new_path(&d, n)).map_err(|e| e.to_string())?;
                f.sync_all().map_err(|e| e.to_string())?;
                gone(&before_path(&d, n))?;
            }
            replace_file(&swap_path(&d), &serde_json::to_vec(&Finished { restore }).map_err(|e| e.to_string())?, own_uid(), 0o600)?;
            swap(&d)?;
            j.halt();
            Ok(json!({"restored": true}))
        }),
        Ask::Drop => held(host, &id, |j| clean(&j)).map(|_| json!({"dropped": true})),
    }
}

/// A restore under way: its new disks' sizes
#[derive(Serialize, Deserialize)]
struct Putting {
    restore: String,
    root: u64,
    home: u64,
}

/// The restore whose disks took their place
#[derive(Serialize, Deserialize)]
struct Finished {
    restore: String,
}

fn ours(p: &Putting, restore: &str) -> Result<(), String> {
    if p.restore == restore { Ok(()) } else { Err("another save is being put back on it".into()) }
}

/// What the app said when it stopped it
fn why(d: &Dirs) -> Result<Option<Value>, String> {
    read_json(&why_path(d))
}

/// Whether the restore it was stopped for was finished
fn back(d: &Dirs) -> bool {
    let at = |p: PathBuf| fs::symlink_metadata(p).and_then(|m| m.modified()).ok();
    at(why_path(d)).zip(at(done_path(d))).is_some_and(|(why, done)| done >= why)
}

/// A name for a save or a restore
fn random() -> Result<String, String> {
    let mut b = [0u8; 8];
    fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b)).map_err(|e| format!("random: {e}"))?;
    Ok(hex::encode(b))
}

impl Putting {
    fn bytes(&self, disk: &str) -> u64 {
        if disk == "root" { self.root } else { self.home }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copys_pieces() {
        let m = PIECE;
        let map = json!([
            {"start": 0, "length": 3 * m, "present": false, "zero": true, "data": false},
            {"start": 3 * m, "length": 10, "present": true, "zero": false, "data": true},
            {"start": 5 * m, "length": m, "present": true, "zero": true, "data": false},
            {"start": 9 * m - 1, "length": 2, "present": true, "zero": false, "data": true},
        ])
        .to_string();
        assert_eq!(pieces_in(&map, 10 * m, false).unwrap(), [3, 5, 8, 9], "changed to zeroes is a change");
        assert_eq!(pieces_in(&map, 10 * m, true).unwrap(), [3, 8, 9], "of a whole disk only what holds data");
        assert_eq!(pieces_in(&map, 9 * m, true).unwrap(), [3, 8], "never past the disk's end");
        assert!(pieces_in("{}", m, true).is_err());
    }

    #[test]
    fn a_disk_goes_by_its_own_bitmap() {
        let disks = BTreeMap::from([("home".to_string(), (1 << 30, Some(5))), ("root".to_string(), (2 << 30, None))]);
        let a = actions(1, "bb", Some("aa"), &disks);
        let of = |n: usize| &a["actions"][n]["data"];
        assert_eq!((&of(0)["name"], &of(1)["sync"], &of(1)["bitmap"]), (&json!("point-bb"), &json!("bitmap"), &json!("point-aa")));
        assert_eq!((&of(2)["node"], &of(3)["sync"]), (&json!("root"), &json!("full")));
        assert!(of(3)["bitmap"].is_null());
    }

    #[test]
    fn new_disks_take_their_place_from_wherever_it_was_cut_short() {
        // each state a power cut between two renames leaves
        for cut in 0..5 {
            let at = std::env::temp_dir().join(format!("compute-swap-{cut}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&at);
            fs::create_dir_all(&at).unwrap();
            let d = Dirs { disks: at.clone(), run: at.join("run") };
            for n in DISKS {
                fs::write(disk_path(&d, n), format!("old {n}")).unwrap();
                fs::write(new_path(&d, n), format!("new {n}")).unwrap();
            }
            fs::write(swap_path(&d), br#"{"restore":"aa"}"#).unwrap();
            let steps = DISKS.iter().flat_map(|n| [(disk_path(&d, n), before_path(&d, n)), (new_path(&d, n), disk_path(&d, n))]);
            for (from, to) in steps.take(cut) {
                fs::rename(from, to).unwrap();
            }
            swap(&d).unwrap();
            for n in DISKS {
                assert_eq!(fs::read(disk_path(&d, n)).unwrap(), format!("new {n}").as_bytes(), "cut after {cut}");
                assert_eq!(fs::read(before_path(&d, n)).unwrap(), format!("old {n}").as_bytes(), "cut after {cut}: the old disk is kept");
            }
            assert!(!there(&swap_path(&d)));
            assert_eq!(read_json::<Finished>(&done_path(&d)).unwrap().unwrap().restore, "aa", "cut after {cut}: said again when asked");
            let _ = fs::remove_dir_all(&at);
        }
    }

    #[test]
    fn a_tenth_of_a_box_stays_free() {
        assert_eq!(spare(1_000_000_000_000), 100_000_000_000);
        assert_eq!(spare(100_000_000_000), 20_000_000_000, "20 GB at least");
    }

    #[test]
    fn asks_are_read_strictly() {
        let ok = |v: Value| serde_json::from_value::<Ask>(v).is_ok();
        assert!(ok(json!({"do": "begin", "base": null})));
        assert!(ok(json!({"do": "stopping", "why": {"new": false}})));
        assert!(ok(json!({"do": "put-begin", "root": 1, "home": 1, "os": "debian", "bytes": 5})));
        assert!(!ok(json!({"do": "begin", "path": "/etc"})));
        assert!(!ok(json!({"do": "delete"})));
        assert!(save_ok("0123456789abcdef") && !save_ok("../../etc") && !save_ok(""));
        assert!(disk_named("root").is_ok() && disk_named("../x").is_err());
    }
}
