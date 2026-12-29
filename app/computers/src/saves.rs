//! A computer's saves (docs/design/compute.md, Backups): its disks as they
//! were at one moment, in the owner's own storage.
//!
//! The box fixes the moment and holds the copy (core/compute/box/saves.rs);
//! this device takes it out over the private connection and keeps it, so the
//! box never has a key to the storage. A disk is pieces of 4 MiB, each named
//! by its hash. Pieces go into packs of eight, one file each, written once
//! and named by what they hold; a save is a list that says where each piece
//! is, and is written last, so one cut short is never offered. Pieces an
//! earlier save has are named, not kept twice.
//!
//! Going back first saves the computer as it is, then writes new disks beside
//! the ones there; the box changes them over once every piece was read back
//! and is right. The same makes a new computer from a save, which is how one
//! whose box is lost comes back.
use base64::Engine;
use commonty_storage_core::history;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

pub const FOLDER: &str = ".commonty/computers/";
pub const PIECE: u64 = 4 << 20;
/// pieces in one pack
pub const PACK: usize = 8;
/// a save this old is followed by the next
pub const EVERY: u64 = 86_400;
const DISKS: [&str; 2] = ["root", "home"];
const LOOK: Duration = Duration::from_secs(20);
const WAIT: Duration = Duration::from_secs(200);
/// a copy the box is making is waited for this long
const COPY_WITHIN: u64 = 6 * 3600;
/// a computer started or stopped is waited for this long
const TURN_WITHIN: u64 = 900;
/// nothing going to the storage for this long gives a restore up
const SENT_WITHIN: u64 = 1800;
/// the other devices are listened for so many times
const HEAR: u32 = 3;
/// what the storage keeps free beside a save, of what the member has
const LEFT_FREE: u64 = 10;

/// One of the member's computers, as the controller has it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mine {
    pub id: String,
    pub name: String,
    pub os: String,
    pub running: bool,
    /// an order is on its way to its box
    pub pending: bool,
    /// why its box could not do the last one
    pub failed: Option<String>,
    pub cores: f64,
    pub memory: f64,
}

/// What a save is taken from and put back to
pub trait Source {
    /// the sitting stands and the app is not ending: asked before each step
    fn here(&self) -> bool;
    fn mine(&self, id: &str) -> Result<Mine, String>;
    /// `start` or `stop`, through the controller
    fn change(&self, id: &str, what: &str) -> Result<(), String>;
    /// one ask of its box (`Ask` in core/compute/box/saves.rs)
    fn ask(&self, id: &str, ask: &Value, wait: Duration) -> Result<Value, String>;
    fn read(&self, path: &str) -> Result<Vec<u8>, String>;
    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), String>;
    /// the names under a folder, each with its bytes
    fn list(&self, prefix: &str) -> Result<BTreeMap<String, u64>, String>;
    fn remove(&self, paths: &[String]) -> Result<(), String>;
    /// deleted files there again as they were, with nothing sent anew
    fn back(&self, paths: &[String]) -> Result<(), String>;
    /// what the member's other devices did until now, known here. False: not
    /// all of it, ask again
    fn hear(&self) -> Result<bool, String>;
    /// bytes in the storage and how many it may hold
    fn room(&self) -> Result<(u64, u64), String>;
    /// what waits on this device to go to the storage's boxes
    fn waiting(&self) -> usize;
    fn now(&self) -> u64;
    fn sleep(&self, d: Duration);
    /// how far it is, for the page
    fn tell(&self, id: &str, step: Step);
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Step {
    /// `copying`, `saving`, `sending`, `stopping`, `putting`, `checking`, `starting`
    pub what: &'static str,
    pub done: u64,
    pub of: u64,
}

/// Where a piece is
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece(pub u64, pub String, pub u32, pub u32);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Disk {
    pub bytes: u64,
    /// number on the disk, hash, pack (its place in `packs`), place in the
    /// pack; a piece not named is zeroes
    pub pieces: Vec<Piece>,
}

/// A save, as its list in storage says
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Save {
    pub v: u32,
    pub save: String,
    pub at: u64,
    /// its filesystems were at rest; not: as after a power cut
    pub frozen: bool,
    pub name: String,
    pub os: String,
    pub cores: f64,
    pub memory: f64,
    pub packs: Vec<String>,
    pub disks: BTreeMap<String, Disk>,
}

fn folder(id: &str) -> String {
    format!("{FOLDER}{id}/")
}
fn list_path(id: &str, at: u64, save: &str) -> String {
    format!("{}saves/{at:012}-{save}.json", folder(id))
}
fn pack_path(id: &str, pack: &str) -> String {
    format!("{}packs/{pack}", folder(id))
}

/// A list's time and save, by its name
fn named(path: &str) -> Option<(u64, String)> {
    let (at, save) = path.rsplit('/').next()?.strip_suffix(".json")?.split_once('-')?;
    (save.len() == 16 && save.bytes().all(|b| b.is_ascii_hexdigit())).then_some(())?;
    Some((at.parse().ok()?, save.to_string()))
}

fn hash(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}
fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

/// The saves of a computer in storage, newest first
pub fn saves(src: &dyn Source, id: &str) -> Result<Vec<(u64, String)>, String> {
    let mut all: Vec<_> = src.list(&format!("{}saves/", folder(id)))?.keys().filter_map(|p| named(p)).collect();
    all.sort();
    all.reverse();
    Ok(all)
}

/// The computers that have a save, or parts of one that was cut short,
/// whether they are still there or not
pub fn computers(src: &dyn Source) -> Result<Vec<String>, String> {
    let of = |p: &String| Some(p.strip_prefix(FOLDER)?.split_once('/')?.0.to_string());
    Ok(src.list(FOLDER)?.keys().filter_map(of).collect::<BTreeSet<_>>().into_iter().collect())
}

pub fn read(src: &dyn Source, id: &str, at: u64, save: &str) -> Result<Save, String> {
    let s: Save = serde_json::from_slice(&src.read(&list_path(id, at, save))?).map_err(|_| "that save's list does not read".to_string())?;
    let odd = |d: &Disk| {
        let last = d.bytes.div_ceil(PIECE);
        d.pieces.iter().any(|p| p.0 >= last || p.2 as usize >= s.packs.len() || p.3 as usize >= PACK)
    };
    if s.v != 1 {
        return Err("that save was made by a newer app: update this one".into());
    }
    if s.save != save || DISKS.iter().any(|d| s.disks.get(*d).is_none_or(odd)) {
        return Err("that save's list does not read".into());
    }
    Ok(s)
}

/// How long the last piece of a disk is; the others are whole
fn long(bytes: u64, n: u64) -> usize {
    PIECE.min(bytes.saturating_sub(n * PIECE)) as usize
}

fn here(src: &dyn Source) -> Result<(), String> {
    if src.here() { Ok(()) } else { Err("locked".into()) }
}

/// Every piece the box lists of a disk, with its hash (None: zeroes)
fn listed(src: &dyn Source, id: &str, disk: &str, restored: bool, mut told: impl FnMut(u64, u64)) -> Result<Vec<(u64, Option<String>)>, String> {
    let mut out: Vec<(u64, Option<String>)> = Vec::new();
    loop {
        here(src)?;
        let from = out.len();
        let v = src.ask(id, &json!({"do": "pieces", "disk": disk, "from": from, "restored": restored}), WAIT)?;
        for p in v["pieces"].as_array().ok_or("its box said something else")? {
            let n = p[0].as_u64().ok_or("its box said something else")?;
            // in order, so none is there twice
            if out.last().is_some_and(|l| l.0 >= n) {
                return Err("its box said something else".into());
            }
            out.push((n, p[1].as_str().map(String::from)));
        }
        told(out.len() as u64, v["of"].as_u64().unwrap_or(0));
        match v["next"].as_u64() {
            None => return Ok(out),
            Some(n) if n as usize == out.len() && out.len() > from => {}
            Some(_) => return Err("its box said something else".into()),
        }
    }
}

/// The box's copy ready to be taken: one there already that this storage can
/// go on from, or a new one. Without `have` it holds all of the disks
fn copy(src: &dyn Source, id: &str, have: &[(u64, String)], fresh: bool) -> Result<Value, String> {
    let has = |s: &Value| s.as_str().is_some_and(|s| have.iter().any(|h| h.1 == s));
    let mut st = src.ask(id, &json!({"do": "status"}), LOOK)?;
    if st["restoring"] == true {
        return Err("a save is being put back on it".into());
    }
    let good = |st: &Value| !st["ready"].is_null() && (st["ready"]["base"].is_null() || has(&st["ready"]["base"]));
    if st["making"] != true && (fresh || !good(&st) || has(&st["ready"]["save"])) {
        src.ask(id, &json!({"do": "begin", "base": have.first().map(|h| &h.1)}), LOOK)?;
        st = json!({"making": true});
    }
    let since = src.now();
    while st["making"] == true {
        here(src)?;
        if src.now() > since + COPY_WITHIN {
            return Err("its box did not finish the copy".into());
        }
        src.tell(id, Step { what: "copying", ..Step::default() });
        src.sleep(Duration::from_secs(3));
        // a look that fails is made again: the copy goes on without it
        st = src.ask(id, &json!({"do": "status"}), LOOK).unwrap_or(st);
    }
    if let Some(e) = st["error"].as_str() {
        return Err(e.to_string());
    }
    if !good(&st) {
        return Err("its box has no copy of it".into());
    }
    Ok(st["ready"].clone())
}

/// A save of the computer taken into storage: the box's copy, listed, what is
/// new of it packed and written, then the list. Its time and name
pub fn take(src: &dyn Source, id: &str, fresh: bool) -> Result<(u64, String), String> {
    let c = src.mine(id)?;
    let have = saves(src, id)?;
    let written = src.list(&format!("{}packs/", folder(id)))?;
    let whole = |s: &Save| s.packs.iter().all(|p| written.contains_key(&pack_path(id, p)));
    let mut ready = copy(src, id, &have, fresh)?;
    // the save it goes on from, all of it in storage; else the disks whole
    let from = |r: &Value| have.iter().find(|h| r["base"] == json!(h.1)).map(|(at, s)| read(src, id, *at, s));
    let base = match from(&ready) {
        Some(Ok(l)) if whole(&l) => Some(l),
        Some(l) => {
            eprintln!("computers: {id} is saved whole: {}", l.err().unwrap_or("a part of the save before is missing".into()));
            ready = copy(src, id, &[], true)?;
            None
        }
        None => None,
    };
    // by this device's clock: the box's may be wrong
    let at = src.now().saturating_sub(ready["age"].as_u64().unwrap_or(0).min(EVERY));
    let save = ready["save"].as_str().unwrap_or_default().to_string();
    if named(&list_path(id, at, &save)).is_none() {
        return Err("its box said something else".into());
    }
    let mut out = Save { v: 1, save: save.clone(), at, frozen: ready["frozen"] == true, name: c.name, os: c.os, cores: c.cores, memory: c.memory, packs: vec![], disks: BTreeMap::new() };
    // where the pieces kept already are, by their hash
    let mut kept: HashMap<String, (String, u32)> = HashMap::new();
    let last = have.first().and_then(|(at, s)| read(src, id, *at, s).ok());
    for l in [&last, &base].into_iter().flatten() {
        let of = |p: &Piece| (p.1.clone(), (l.packs[p.2 as usize].clone(), p.3));
        let here = |p: &&Piece| written.contains_key(&pack_path(id, &l.packs[p.2 as usize]));
        kept.extend(l.disks.values().flat_map(|d| d.pieces.iter().filter(here).map(of)));
    }
    // what each disk holds now
    let mut disks: BTreeMap<&str, (u64, BTreeMap<u64, String>)> = BTreeMap::new();
    for name in DISKS {
        let d = &ready["disks"][name];
        let bytes = d["bytes"].as_u64().ok_or("its box said something else")?;
        let mut now: BTreeMap<u64, String> = BTreeMap::new();
        if d["whole"] != true {
            let base = base.as_ref().ok_or("its box said something else")?;
            now.extend(base.disks[name].pieces.iter().map(|p| (p.0, p.1.clone())));
        }
        for (n, h) in listed(src, id, name, false, |done, of| src.tell(id, Step { what: "copying", done, of }))? {
            if n >= bytes.div_ceil(PIECE) || h.as_ref().is_some_and(|h| h.len() != 64) {
                return Err("its box said something else".into());
            }
            match h {
                Some(h) => now.insert(n, h),
                None => now.remove(&n),
            };
        }
        disks.insert(name, (bytes, now));
    }
    // each new piece once, in the order they are on the disks
    let mut new: Vec<(&str, u64, &String)> = Vec::new();
    let mut seen = BTreeSet::new();
    for (name, (_, now)) in &disks {
        new.extend(now.iter().filter(|(_, h)| !kept.contains_key(*h) && seen.insert(*h)).map(|(n, h)| (*name, *n, h)));
    }
    let (used, limit) = src.room()?;
    let needs = new.len() as u64 * PIECE;
    if used.saturating_add(needs) > limit - limit / LEFT_FREE {
        return Err(format!("your storage has no room for its save: it takes {:.1} GB", needs as f64 / (1u64 << 30) as f64));
    }
    let of = new.len() as u64;
    for (i, some) in new.chunks(PACK).enumerate() {
        let done = (i * PACK) as u64;
        src.tell(id, Step { what: "saving", done, of });
        // named by what it holds: one there from a save cut short is this one
        let pack = hash(some.iter().map(|p| p.2.as_str()).collect::<String>().as_bytes())[..32].to_string();
        if !written.contains_key(&pack_path(id, &pack)) {
            let mut bytes = Vec::with_capacity(some.len() * PIECE as usize);
            for (k, (name, n, h)) in some.iter().enumerate() {
                here(src)?;
                let v = src.ask(id, &json!({"do": "read", "disk": name, "piece": n}), WAIT)?;
                let b = b64().decode(v["bytes_b64"].as_str().unwrap_or_default()).map_err(|_| "an odd piece from its box")?;
                if b.len() != long(disks[name].0, *n) || hash(&b) != **h {
                    return Err("a piece came damaged from its box".into());
                }
                bytes.extend(b);
                bytes.resize((k + 1) * PIECE as usize, 0);
                src.tell(id, Step { what: "saving", done: done + k as u64 + 1, of });
            }
            // every device fetches the apps' files of up to 4 MiB by itself
            // (reads.rs, KEPT): none of these is one
            bytes.resize(bytes.len().max(PIECE as usize + 1), 0);
            // this device never fills with what still has to go up
            sent(src, id, 8)?;
            src.write(&pack_path(id, &pack), &bytes)?;
        }
        kept.extend(some.iter().enumerate().map(|(k, p)| (p.2.clone(), (pack.clone(), k as u32))));
    }
    let mut places: HashMap<String, u32> = HashMap::new();
    for (name, (bytes, now)) in &disks {
        let mut d = Disk { bytes: *bytes, pieces: Vec::with_capacity(now.len()) };
        for (n, h) in now {
            let (pack, at) = kept.get(h).ok_or("a piece of it is nowhere")?;
            let place = *places.entry(pack.clone()).or_insert_with(|| {
                out.packs.push(pack.clone());
                out.packs.len() as u32 - 1
            });
            d.pieces.push(Piece(*n, h.clone(), place, *at));
        }
        out.disks.insert(name.to_string(), d);
    }
    here(src)?;
    mend(src, id, &out.packs)?;
    src.write(&list_path(id, at, &save), &serde_json::to_vec(&out).map_err(|e| e.to_string())?)?;
    taken(src, id, at, &save);
    Ok((at, save))
}

/// Packs a save names that another device deleted meanwhile, with the save it
/// deleted: there again
fn mend(src: &dyn Source, id: &str, packs: &[String]) -> Result<(), String> {
    let there = src.list(&format!("{}packs/", folder(id)))?;
    let gone: Vec<String> = packs.iter().map(|p| pack_path(id, p)).filter(|p| !there.contains_key(p)).collect();
    if gone.is_empty() {
        return Ok(());
    }
    eprintln!("computers: {} parts of {id}'s save were deleted meanwhile: brought back", gone.len());
    src.back(&gone).map_err(|e| format!("a part of it was deleted meanwhile: {e}"))
}

/// What this device did is in the storage, and what the others did is known
/// here. Of a device that writes a save and one that deletes, each by this
/// before it looks a last time, one at least sees what the other did. A box
/// of the storage that is away holds nobody up: what it would have told is
/// seen at a later pass
fn agreed(src: &dyn Source, id: &str) -> Result<(), String> {
    sent(src, id, 0)?;
    for _ in 0..HEAR {
        here(src)?;
        if src.hear()? {
            break;
        }
        src.sleep(Duration::from_secs(5));
    }
    Ok(())
}

/// A save in storage with every part of it, whatever other devices deleted
fn sure(src: &dyn Source, id: &str, at: u64, save: &str) -> Result<(), String> {
    agreed(src, id)?;
    mend(src, id, &read(src, id, at, save)?.packs)
}

/// Waited for until at most `most` of this device's are still on their way to
/// the storage's boxes. Only when nothing went for long is it given up
fn sent(src: &dyn Source, id: &str, most: usize) -> Result<(), String> {
    let (mut least, mut since) = (usize::MAX, src.now());
    loop {
        here(src)?;
        let left = src.waiting();
        if left <= most {
            return Ok(());
        }
        if left < least {
            (least, since) = (left, src.now());
        }
        if src.now() > since + SENT_WITHIN {
            return Err("your storage does not take it in now".into());
        }
        src.tell(id, Step { what: "sending", ..Step::default() });
        // its box hears that this is not given up
        let _ = src.ask(id, &json!({"do": "status"}), LOOK);
        src.sleep(Duration::from_secs(5));
    }
}

/// The box told that a save is in storage, once it is there whole: the box then lets go of what it kept for the case that it does not get there.
/// Not told, it is told at the next pass
fn taken(src: &dyn Source, id: &str, at: u64, save: &str) {
    if let Err(e) = sure(src, id, at, save).and_then(|_| src.ask(id, &json!({"do": "taken", "save": save}), WAIT)) {
        eprintln!("computers: its box not told that the save is kept: {e}");
    }
}

/// The daily look at one computer: saved when its last save is a day old
pub fn pass(src: &dyn Source, id: &str) -> Result<Option<(u64, String)>, String> {
    if src.mine(id)?.pending {
        return Ok(None);
    }
    let have = saves(src, id)?;
    // one dated ahead of now says nothing about today
    let today = |at: u64| at <= src.now().saturating_add(3600) && src.now() < at.saturating_add(EVERY);
    if let Some((at, save)) = have.iter().find(|h| today(h.0)) {
        let st = src.ask(id, &json!({"do": "status"}), LOOK)?;
        // one that lost a part for good is no save of today
        match read(src, id, *at, save).and_then(|l| mend(src, id, &l.packs)) {
            Err(e) => eprintln!("computers: {id} is saved again: {e}"),
            Ok(()) => {
                if st["ready"]["save"] == json!(save) {
                    taken(src, id, *at, save);
                }
                return Ok(None);
            }
        }
    }
    take(src, id, false).map(Some)
}

/// What `resume` found
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Left {
    Nothing,
    /// it is off for a save being put on it, by a device still at it
    Busy,
    /// it was left off, and is as it should be again
    Mended,
}

/// A computer an app stopped to put a save on it, and then went away (locked,
/// closed, its device off): it runs again as it was, or gets its save when it
/// was made for one. An error says that going back did not come about
pub fn resume(src: &dyn Source, id: &str) -> Result<Left, String> {
    if src.mine(id)?.pending {
        return Ok(Left::Nothing);
    }
    let st = src.ask(id, &json!({"do": "status"}), LOOK)?;
    let why = &st["stopped"];
    if why.is_null() || st["running"] == true {
        return Ok(Left::Nothing);
    }
    if st["left"] != true {
        return Ok(Left::Busy);
    }
    if st["back"] != true {
        if let (true, Some(from), Some(at), Some(save)) = (why["new"] == true, why["from"].as_str(), why["at"].as_u64(), why["save"].as_str()) {
            return put_back(src, from, at, save, id, false).map(|_| Left::Mended);
        }
    }
    src.tell(id, Step { what: "starting", ..Step::default() });
    src.change(id, "start")?;
    if st["back"] != true {
        return Err("going back was cut short, so it runs again as it was".into());
    }
    Ok(Left::Mended)
}

/// Waited for until its box has answered every order
fn settled(src: &dyn Source, id: &str) -> Result<Mine, String> {
    let since = src.now();
    loop {
        here(src)?;
        let c = src.mine(id)?;
        if !c.pending {
            return Ok(c);
        }
        if src.now() > since + TURN_WITHIN {
            return Err("its box did not answer".into());
        }
        src.sleep(Duration::from_secs(3));
    }
}

/// Waited for until the computer runs, or does not, with no order under way
fn turned(src: &dyn Source, id: &str, running: bool) -> Result<(), String> {
    let since = src.now();
    loop {
        here(src)?;
        let ok = src.mine(id).is_ok_and(|c| !c.pending && c.running == running)
            && src.ask(id, &json!({"do": "status"}), LOOK).is_ok_and(|s| s["running"] == running);
        if ok {
            return Ok(());
        }
        if src.now() > since + TURN_WITHIN {
            return Err(format!("it did not {}", if running { "start" } else { "stop" }));
        }
        src.sleep(Duration::from_secs(3));
    }
}

/// A save put on the computer `to`, in place of what is on it. `keep`: what
/// is on it is saved first (one made just now for this has nothing)
pub fn put_back(src: &dyn Source, from: &str, at: u64, save: &str, to: &str, keep: bool) -> Result<(), String> {
    let s = read(src, from, at, save)?;
    let there = src.list(&format!("{}packs/", folder(from)))?;
    if s.packs.iter().any(|p| !there.contains_key(&pack_path(from, p))) {
        return Err("a part of that save is missing".into());
    }
    let c = settled(src, to)?;
    if !keep && c.failed.is_some() {
        return Err(c.failed.unwrap_or_default());
    }
    if c.os != s.os {
        return Err("that save is of another system: make a new computer from it".into());
    }
    // what is on its way already goes first, while the computer still runs
    if keep {
        sent(src, to, 0)?;
    }
    if c.running || !keep {
        src.ask(to, &json!({"do": "stopping", "why": {"new": !keep, "from": from, "at": at, "save": save}}), WAIT)?;
    }
    if c.running {
        src.tell(to, Step { what: "stopping", ..Step::default() });
        src.change(to, "stop")?;
    }
    turned(src, to, false)?;
    let done = (|| {
        let mut after = None;
        if keep {
            let first = take(src, to, true).and_then(|t| sure(src, to, t.0, &t.1).map(|_| t.1));
            after = Some(first.map_err(|e| format!("what is on it now could not be saved first, so nothing was changed: {e}"))?);
        }
        put(src, from, &s, to, after).inspect_err(|_| {
            let _ = src.ask(to, &json!({"do": "drop"}), WAIT);
        })
    })();
    // whatever came of it, it runs again as it did; one made for the save
    // runs once that is on it. One its owner started meanwhile is theirs
    let now = src.ask(to, &json!({"do": "status"}), LOOK);
    let theirs = now.as_ref().is_ok_and(|n| n["running"] == true || (n["stopped"].is_null() && (c.running || !keep)));
    if theirs {
        return done.map_err(|_| "it was started meanwhile, so it stays as it is".into());
    }
    if if keep { c.running } else { done.is_ok() } {
        src.tell(to, Step { what: "starting", ..Step::default() });
        src.change(to, "start").map_err(|e| match &done {
            Err(why) => why.clone(),
            Ok(()) => format!("the save is back on it, and it did not start: {e}"),
        })?;
    } else if !keep && src.here() {
        let _ = src.ask(to, &json!({"do": "not-left"}), LOOK);
    }
    done
}

fn put(src: &dyn Source, from: &str, s: &Save, to: &str, after: Option<String>) -> Result<(), String> {
    let (root, home) = (&s.disks["root"], &s.disks["home"]);
    let of = (root.pieces.len() + home.pieces.len()) as u64;
    src.tell(to, Step { what: "putting", done: 0, of });
    let begun = src.ask(to, &json!({"do": "put-begin", "root": root.bytes, "home": home.bytes, "os": s.os, "bytes": of * PIECE, "after": after}), WAIT)?;
    let restore = begun["putting"].as_str().ok_or("its box said something else")?;
    // a pack at a time, so each is read once
    let mut by_pack: BTreeMap<u32, Vec<(&str, &Piece)>> = BTreeMap::new();
    for name in DISKS {
        for p in &s.disks[name].pieces {
            by_pack.entry(p.2).or_default().push((name, p));
        }
    }
    let mut done = 0;
    for (pack, pieces) in by_pack {
        here(src)?;
        let bytes = src.read(&pack_path(from, &s.packs[pack as usize]))?;
        for (name, p) in pieces {
            let start = p.3 as usize * PIECE as usize;
            let b = bytes.get(start..start + long(s.disks[name].bytes, p.0)).filter(|b| hash(b) == p.1).ok_or("a piece of that save is damaged")?;
            here(src)?;
            src.ask(to, &json!({"do": "put", "restore": restore, "disk": name, "piece": p.0, "bytes_b64": b64().encode(b)}), WAIT)?;
            done += 1;
            src.tell(to, Step { what: "putting", done, of });
        }
    }
    // read back from the new disks, all of them, before they take the old
    // ones' place
    for name in DISKS {
        let d = &s.disks[name];
        let want: BTreeMap<u64, String> = d.pieces.iter().map(|p| (p.0, p.1.clone())).collect();
        let is: BTreeMap<u64, String> = listed(src, to, name, true, |done, of| src.tell(to, Step { what: "checking", done, of }))?
            .into_iter().filter_map(|(n, h)| Some((n, h?))).collect();
        if is != want {
            return Err("the new disks do not read as the save does, so the old ones stay".into());
        }
    }
    src.ask(to, &json!({"do": "put-end", "restore": restore}), WAIT)?;
    Ok(())
}

/// The packs that no save but those in `gone` names, with their bytes. Where
/// a list that stays does not read, none: nobody knows what it needs
fn only_of(src: &dyn Source, id: &str, gone: &[(u64, String)]) -> Result<BTreeMap<String, u64>, String> {
    let all = saves(src, id)?;
    let packs = src.list(&format!("{}packs/", folder(id)))?;
    let (go, stay): (Vec<_>, Vec<_>) = all.iter().partition(|s| gone.contains(s));
    if stay.is_empty() {
        return Ok(packs);
    }
    let named = |s: &(u64, String)| read(src, id, s.0, &s.1).map(|l| l.packs.iter().map(|p| pack_path(id, p)).collect::<Vec<_>>());
    let needed: BTreeSet<String> = match stay.into_iter().map(named).collect::<Result<Vec<_>, _>>() {
        Ok(n) => n.into_iter().flatten().collect(),
        Err(e) => {
            eprintln!("computers: no part of {id}'s saves removed: {e}");
            return Ok(BTreeMap::new());
        }
    };
    // of a save that does not read, only its list goes
    let named: BTreeSet<String> = go.into_iter().filter_map(|s| named(s).ok()).flatten().collect();
    Ok(packs.into_iter().filter(|(p, _)| named.contains(p) && !needed.contains(p)).collect())
}

/// Bytes only these saves take
pub fn taking(src: &dyn Source, id: &str, gone: &[(u64, String)]) -> Result<u64, String> {
    Ok(only_of(src, id, gone)?.values().sum())
}

/// Bytes all saves of a computer take
pub fn bytes(src: &dyn Source, id: &str) -> Result<u64, String> {
    Ok(src.list(&folder(id))?.values().sum())
}

/// Saves the owner asked to delete, and what no other save needs of them:
/// the packs that went, for `deleted`. The lists go first: a save is never
/// listed with a part missing
pub fn delete(src: &dyn Source, id: &str, gone: &[(u64, String)]) -> Result<Vec<String>, String> {
    let packs: Vec<String> = only_of(src, id, gone)?.into_keys().collect();
    let lists: Vec<String> = saves(src, id)?.iter().filter(|s| gone.contains(s)).map(|(at, s)| list_path(id, *at, s)).collect();
    here(src)?;
    src.remove(&lists)?;
    src.remove(&packs)?;
    Ok(packs)
}

/// After a delete, once every device's word is in: what a save that another
/// device wrote meanwhile needs of it is brought back
pub fn deleted(src: &dyn Source, id: &str, packs: &[String]) -> Result<(), String> {
    agreed(src, id)?;
    for (at, save) in saves(src, id)? {
        let Ok(l) = read(src, id, at, &save) else { continue };
        let needs: Vec<String> = l.packs.into_iter().filter(|p| packs.contains(&pack_path(id, p))).collect();
        mend(src, id, &needs)?;
    }
    Ok(())
}

/// Which saves the rule every file's history goes by would let go (all of 30
/// days, one a day for a year, then one a month), and the packs none of those
/// left names. Nothing calls it to remove anything yet: storage removes
/// nothing old until its own thinning is on
pub fn to_let_go(all: &[Save], packs: &BTreeSet<String>, now: u64) -> (Vec<String>, Vec<String>) {
    let times: Vec<u64> = all.iter().map(|s| s.at).collect();
    let keep = history::thin(&times, &[], now, &history::DEFAULT_THIN);
    let used: BTreeSet<&String> = all.iter().zip(&keep).filter(|(_, k)| **k).flat_map(|(s, _)| &s.packs).collect();
    let old = all.iter().zip(&keep).filter(|(_, k)| !**k).map(|(s, _)| s.save.clone()).collect();
    (old, packs.iter().filter(|p| !used.contains(p)).cloned().collect())
}
