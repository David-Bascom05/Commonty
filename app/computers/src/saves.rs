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
    /// the names under a folder
    fn list(&self, prefix: &str) -> Result<BTreeSet<String>, String>;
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
    /// `copying`, `saving`, `stopping`, `putting`, `checking`, `starting`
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
    let mut all: Vec<_> = src.list(&format!("{}saves/", folder(id)))?.iter().filter_map(|p| named(p)).collect();
    all.sort();
    all.reverse();
    Ok(all)
}

/// The computers that have a save, whether they are still there or not
pub fn computers(src: &dyn Source) -> Result<Vec<String>, String> {
    let of = |p: &String| Some(p.strip_prefix(FOLDER)?.split_once("/saves/")?.0.to_string());
    Ok(src.list(FOLDER)?.iter().filter_map(of).collect::<BTreeSet<_>>().into_iter().collect())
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
/// go on from, or a new one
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
    let ready = copy(src, id, &have, fresh)?;
    let (save, at) = (ready["save"].as_str().unwrap_or_default().to_string(), ready["at"].as_u64().unwrap_or(0));
    if named(&list_path(id, at, &save)).is_none() {
        return Err("its box said something else".into());
    }
    let mut out = Save { v: 1, save: save.clone(), at, frozen: ready["frozen"] == true, name: c.name, os: c.os, cores: c.cores, memory: c.memory, packs: vec![], disks: BTreeMap::new() };
    // where the pieces kept already are, by their hash
    let mut kept: HashMap<String, (String, u32)> = HashMap::new();
    let mut base = None;
    for (at, s) in &have {
        let is_base = ready["base"] == json!(s);
        if !is_base && have[0].1 != *s {
            continue;
        }
        match read(src, id, *at, s) {
            Ok(l) => {
                let of = |p: &Piece| (p.1.clone(), (l.packs[p.2 as usize].clone(), p.3));
                kept.extend(l.disks.values().flat_map(|d| d.pieces.iter().map(of)));
                if is_base {
                    base = Some(l);
                }
            }
            Err(e) if is_base => {
                // no more saves on one that does not read: the next is whole
                let _ = src.ask(id, &json!({"do": "drop"}), LOOK);
                src.ask(id, &json!({"do": "begin", "base": null}), LOOK)?;
                return Err(format!("the save before it: {e}. A whole one is being made"));
            }
            Err(_) => {}
        }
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
    let written = src.list(&format!("{}packs/", folder(id)))?;
    let of = new.len() as u64;
    for (i, some) in new.chunks(PACK).enumerate() {
        let done = (i * PACK) as u64;
        src.tell(id, Step { what: "saving", done, of });
        // named by what it holds: one there from a save cut short is this one
        let pack = hash(some.iter().map(|p| p.2.as_str()).collect::<String>().as_bytes())[..32].to_string();
        if !written.contains(&pack_path(id, &pack)) {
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
            // this device never fills with what still has to go up
            while src.waiting() > 8 {
                here(src)?;
                src.sleep(Duration::from_secs(1));
            }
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
    src.write(&list_path(id, at, &save), &serde_json::to_vec(&out).map_err(|e| e.to_string())?)?;
    taken(src, id, &save);
    Ok((at, save))
}

/// The box told that a save is in storage, once it has left this device: the
/// box then lets go of what it kept for the case that it does not get there.
/// Not told, it is told at the next pass
fn taken(src: &dyn Source, id: &str, save: &str) {
    let since = src.now();
    while src.waiting() > 0 {
        if !src.here() || src.now() > since + 600 {
            return;
        }
        src.sleep(Duration::from_secs(2));
    }
    if let Err(e) = src.ask(id, &json!({"do": "taken", "save": save}), WAIT) {
        eprintln!("computers: its box not told that the save is kept: {e}");
    }
}

/// The daily look at one computer: saved when its last save is a day old
pub fn pass(src: &dyn Source, id: &str) -> Result<Option<(u64, String)>, String> {
    let c = src.mine(id)?;
    if c.pending {
        return Ok(None);
    }
    let have = saves(src, id)?;
    if let Some((at, save)) = have.first() {
        if src.now() < at.saturating_add(EVERY) {
            let st = src.ask(id, &json!({"do": "status"}), LOOK)?;
            if st["ready"]["save"] == json!(save) {
                taken(src, id, save);
            }
            return Ok(None);
        }
    }
    take(src, id, false).map(Some)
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
    if s.packs.iter().any(|p| !there.contains(&pack_path(from, p))) {
        return Err("a part of that save is missing".into());
    }
    let c = settled(src, to)?;
    if !keep && c.failed.is_some() {
        return Err(c.failed.unwrap_or_default());
    }
    if c.os != s.os {
        return Err("that save is of another system: make a new computer from it".into());
    }
    let was = c.running;
    if was {
        src.tell(to, Step { what: "stopping", ..Step::default() });
        src.change(to, "stop")?;
    }
    turned(src, to, false)?;
    let done = (|| {
        if keep {
            take(src, to, true).map_err(|e| format!("what is on it now could not be saved first, so nothing was changed: {e}"))?;
        }
        put(src, from, &s, to).inspect_err(|_| {
            let _ = src.ask(to, &json!({"do": "drop"}), WAIT);
        })
    })();
    // whatever came of it, it runs again as it did; one made for the save
    // runs once that is on it
    if if keep { was } else { done.is_ok() } {
        src.tell(to, Step { what: "starting", ..Step::default() });
        src.change(to, "start").map_err(|e| match &done {
            Err(why) => why.clone(),
            Ok(()) => format!("the save is back on it, and it did not start: {e}"),
        })?;
    }
    done
}

fn put(src: &dyn Source, from: &str, s: &Save, to: &str) -> Result<(), String> {
    let (root, home) = (&s.disks["root"], &s.disks["home"]);
    let of = (root.pieces.len() + home.pieces.len()) as u64;
    src.tell(to, Step { what: "putting", done: 0, of });
    src.ask(to, &json!({"do": "put-begin", "root": root.bytes, "home": home.bytes, "os": s.os, "bytes": of * PIECE}), WAIT)?;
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
            src.ask(to, &json!({"do": "put", "disk": name, "piece": p.0, "bytes_b64": b64().encode(b)}), WAIT)?;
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
    src.ask(to, &json!({"do": "put-end"}), WAIT)?;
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
