//! Photos on several devices against a simple model of a photo library: boxes
//! that fail, lie by showing what they held earlier, or drop what they said
//! they took; clocks that are years wrong; and a program killed at any write.
//! After every step a device shows exactly what the model makes of the changes
//! it knows; at the end nothing is lost, nothing is back from the dead and all
//! devices show the same (docs/design/photos-records.md).
//!
//! The calls that change files, and the clock, are this program's own functions
//! of the C library's names, as in core/records/store/tests/power.rs.
//! `PHOTOS_SEEDS` and `PHOTOS_FROM` choose more histories.
#![cfg(target_os = "linux")]
mod common;
#[path = "common/fate.rs"]
mod fate;
use common::{jpeg, Mem};
use commonty_photos_core::recipe::Recipe;
use commonty_photos_store::facts::{indexes, Facts, APP};
use commonty_photos_store::letting::{Freed, Old, Originals, There};
use commonty_photos_store::library::{Added, Given, Upload};
use commonty_photos_store::parts::Needs;
use commonty_photos_store::{Blobs, Photos};
use commonty_records_store::app::{Indexes, Set, Table};
use commonty_records_store::home::Home;
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use fate::{dead, Place, Rng};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const START: i64 = 1_900_000_000;
const DAY: i64 = 86_400;
type Id = [u8; 32];

// ---- the model: what was done, and what its doer knew ----

#[derive(Clone, Debug, PartialEq)]
enum Did {
    Add(Id),
    Favourite(Id, bool),
    Hide(Id, bool),
    Caption(Id, String),
    Trash(Id),
    Restore(Id),
    Gone(Id),
    Edit(Id, Option<String>),
    Album(String, String),
    Rename(String, String),
    Dropped(String),
    Back(String),
    In(String, Id),
    Out(String, Id),
}

struct Event { who: usize, did: Did, at: u64, saw: BTreeSet<usize>, sent: bool }

#[derive(Clone, Debug, Default, PartialEq)]
struct Photo { trash: bool, favourite: bool, hidden: bool, caption: Option<String>, edits: BTreeSet<String> }
#[derive(Clone, Debug, Default, PartialEq)]
struct View { photos: BTreeMap<Id, Photo>, albums: BTreeMap<String, (String, BTreeSet<Id>)> }

/// Of the changes of one thing those that no other knew of
fn last<'a, T>(all: &'a [Event], known: &BTreeSet<usize>, of: impl Fn(&'a Did) -> Option<T>) -> Vec<(u64, T)> {
    let mine: Vec<(usize, T)> = known.iter().filter_map(|i| Some((*i, of(&all[*i].did)?))).collect();
    let over: BTreeSet<usize> = mine.iter().flat_map(|(i, _)| all[*i].saw.iter().copied()).collect();
    mine.into_iter().filter(|(i, _)| !over.contains(i)).map(|(i, v)| (all[i].at, v)).collect()
}
/// The later of them, by the clocks of who made them
fn newest<T>(of: Vec<(u64, T)>) -> Option<T> { of.into_iter().max_by_key(|v| v.0).map(|v| v.1) }
/// An adding stands unless a removal knew of it
fn held(all: &[Event], known: &BTreeSet<usize>, adds: impl Fn(&Did) -> bool, takes: impl Fn(&Did) -> bool) -> bool {
    known.iter().any(|a| adds(&all[*a].did) && !known.iter().any(|r| takes(&all[*r].did) && all[*r].saw.contains(a)))
}

fn view(all: &[Event], known: &BTreeSet<usize>) -> View {
    let mut out = View::default();
    for i in known {
        match &all[*i].did {
            Did::Add(p) => {
                let kept = held(all, known, |d| matches!(d, Did::Add(x) | Did::Restore(x) if x == p), |d| matches!(d, Did::Gone(x) if x == p));
                let library = held(all, known, |d| matches!(d, Did::Add(x) | Did::Restore(x) if x == p), |d| matches!(d, Did::Gone(x) | Did::Trash(x) if x == p));
                if !kept { continue; }
                out.photos.insert(*p, Photo {
                    trash: !library,
                    favourite: newest(last(all, known, |d| match d { Did::Favourite(x, on) if x == p => Some(*on), _ => None })).unwrap_or(false),
                    hidden: newest(last(all, known, |d| match d { Did::Hide(x, on) if x == p => Some(*on), _ => None })).unwrap_or(false),
                    caption: newest(last(all, known, |d| match d { Did::Caption(x, t) if x == p => Some(t.clone()), _ => None })).filter(|t| !t.is_empty()),
                    edits: last(all, known, |d| match d { Did::Edit(x, e) if x == p => Some(e.clone()), _ => None }).into_iter().filter_map(|e| e.1).collect(),
                });
            }
            Did::Album(a, _) => {
                if !held(all, known, |d| matches!(d, Did::Album(x, _) | Did::Back(x) if x == a), |d| matches!(d, Did::Dropped(x) if x == a)) { continue; }
                let name = newest(last(all, known, |d| match d { Did::Album(x, n) | Did::Rename(x, n) if x == a => Some(n.clone()), _ => None })).unwrap();
                out.albums.insert(a.clone(), (name, BTreeSet::new()));
            }
            _ => {}
        }
    }
    let photos: Vec<Id> = out.photos.keys().copied().collect();
    for (a, (_, of)) in &mut out.albums {
        of.extend(photos.iter().filter(|p| held(all, known, |d| matches!(d, Did::In(x, y) if x == a && y == *p), |d| matches!(d, Did::Out(x, y) if x == a && y == *p))));
    }
    out
}

// ---- the devices ----

const NOTES: Table = Table::new("photos.sim", 1);
const KNOWN: Set = Set::new("known");

struct Device { dir: PathBuf, home: Home, p: Photos, skew: i64, who: u64 }

fn start(dir: &Path, skew: i64, who: u64) -> Device {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let key = *blake3::hash(&who.to_le_bytes()).as_bytes();
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&key)), "personal");
    let home = Home::open(&dir.join("records"), keys, Box::new(|_| Standing::Now), indexes(Indexes::default())).unwrap_or_else(|e| panic!("does not open again: {e}"));
    home.whole().unwrap_or_else(|e| panic!("does not open again: {e}"));
    let app = home.app(APP);
    let p = Photos::open(&dir.join("photos"), [3; 32], [9; 32], Facts::new(move || Ok(app.clone()))).unwrap();
    Device { dir: dir.into(), home, p, skew, who }
}

/// The library's files as one device reaches them: a dead program reaches none
struct Files<'a> { b: &'a Mem, home: &'a Home, boxes: [&'a dyn PieceStore; 2], away: Mutex<Rng> }

impl Files<'_> {
    fn op(&self) -> Result<(), String> {
        if fate::op() { return Err("killed".into()); }
        if self.away.lock().unwrap().fails() { return Err("away".into()); }
        Ok(())
    }
}
impl Blobs for Files<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.op()?; self.b.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.op()?; self.b.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.op()?; self.b.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.op()?; self.b.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}
impl Originals for Files<'_> {
    fn heard_all(&self) -> bool { self.home.sync(&self.boxes).is_ok_and(|b| b.ended.is_ok()) && self.heard() }
    fn heard(&self) -> bool { self.home.heard(&self.boxes).unwrap_or(false) }
    fn needs(&self) -> Result<Needs, String> { Ok(Needs::default()) }
    fn versions(&self, n: &str) -> Result<Vec<There>, String> { self.op()?; self.b.versions(n) }
    fn let_go(&self, n: &str, v: &str) -> Result<bool, String> { self.op()?; self.b.let_go(n, v) }
    fn history(&self, n: &str) -> Result<Vec<Old>, String> { self.op()?; self.b.history(n) }
    fn old_range(&self, n: &str, v: &str, o: u64, l: u64) -> Result<Vec<u8>, String> { self.op()?; self.b.old_range(n, v, o, l) }
    fn put_back(&self, n: &str, v: &str) -> Result<(), String> { self.op()?; self.b.put_back(n, v) }
}

#[derive(Clone, Copy, Debug, Default)]
struct Config { lies: bool, skew: bool }

#[derive(Debug, Default)]
struct Coverage { steps: usize, killed: usize, landed: usize, freed: usize, back: usize, gone: usize, apart: usize, boxes_failed: usize, halves: usize, away: usize }

struct World {
    cfg: Config,
    rng: Rng,
    b: Mem,
    boxes: [Place; 2],
    devices: Vec<Device>,
    events: Vec<Event>,
    bytes: BTreeMap<Id, u32>,
    pictures: Vec<Vec<u8>>,
    /// originals a photo ever had: one that broke off before its entry is no photo's
    named: BTreeSet<String>,
    now: i64,
    n: u64,
    /// a box failed or lied, or a program was killed, since all was last brought everywhere
    rough: bool,
    seen: Coverage,
}

impl World {
    fn new(seed: u64, devices: usize, cfg: Config) -> World {
        let mut rng = Rng(seed);
        let b = Mem::default();
        let skews = [0, -20 * 365 * DAY, 3 * 365 * DAY, 90, -400 * DAY];
        let devices = (0..devices).map(|i| {
            let skew = if cfg.skew && i > 0 { skews[rng.below(5) as usize] } else { 0 };
            fate::set_clock(START + skew);
            start(&b.world.dir(), skew, seed << 8 | i as u64)
        }).collect();
        World { cfg, rng, b, boxes: Default::default(), devices, events: Vec::new(), bytes: BTreeMap::new(), pictures: (0..5).map(jpeg).collect(), named: BTreeSet::new(), now: START, n: 0, rough: false, seen: Coverage::default() }
    }

    fn clock(&mut self, d: usize) -> i64 {
        self.now += 1 + self.rng.below(900) as i64;
        let at = self.now + self.devices[d].skew;
        fate::set_clock(at);
        self.b.now.store(at, std::sync::atomic::Ordering::SeqCst);
        at
    }

    fn known(&self, d: usize) -> BTreeSet<usize> {
        let read = self.devices[d].home.app(APP).read(|db| db.members(&NOTES, [1; 16], KNOWN)).unwrap();
        read.iter().map(|m| m.parse().unwrap()).collect()
    }

    /// Notes what device `d` did, and with it in its records, so that whoever
    /// hears of the one hears of the other
    fn did(&mut self, d: usize, at: i64, did: Did) {
        let saw = self.known(d);
        self.events.push(Event { who: d, did, at: at as u64, saw, sent: false });
        let n = (self.events.len() - 1).to_string();
        self.devices[d].home.app(APP).edit(&NOTES, |e| e.add([1; 16], KNOWN, &n)).unwrap();
    }

    /// What a device shows
    fn shows(&mut self, d: usize) -> View {
        let p = &self.devices[d].p;
        self.named.extend(p.library().items.values().map(|i| format!("photos/o/{}", i.content)));
        let photos = p.library().items.values().map(|i| {
            let e = p.edits(&i.id).unwrap();
            (i.id, Photo { trash: i.trashed.is_some(), favourite: i.favourite, hidden: i.hidden, caption: i.caption.clone(), edits: e.unseen(&[]).iter().map(text).collect() })
        }).collect();
        let albums = p.library().albums.iter().map(|(k, a)| (k.clone(), (a.name.clone(), a.items.iter().copied().collect()))).collect();
        View { photos, albums }
    }

    fn look(&mut self, d: usize, when: &str) {
        let (mut got, mut want) = (self.shows(d), view(&self.events, &self.known(d)));
        // a sync that broke off, here or there, may have brought a change and
        // not its note, or what was done to a photo and not the photo: once
        // all is brought, both are here. Never in a world with no such fault
        if (got != want || self.devices[d].p.unread() > 0) && self.rough {
            self.seen.halves += 1;
            self.rough = false;
            for b in &self.boxes { b.mend(); }
            for _ in 0..2 {
                for Device { p, home, .. } in &mut self.devices {
                    home.sync(&[&self.boxes[0], &self.boxes[1]]).unwrap().ended.unwrap();
                    p.refresh(&Files { b: &self.b, home, boxes: [&self.boxes[0], &self.boxes[1]], away: Mutex::new(Rng(0)) }).unwrap();
                }
            }
            (got, want) = (self.shows(d), view(&self.events, &self.known(d)));
        }
        assert_eq!(self.devices[d].p.unread(), 0, "device {d} {when}");
        if got != want {
            // what led here, for whoever reads the failure
            let known = self.known(d);
            for (i, e) in self.events.iter().enumerate() {
                let id = match &e.did { Did::Add(p) | Did::Favourite(p, _) | Did::Hide(p, _) | Did::Caption(p, _) | Did::Trash(p) | Did::Restore(p) | Did::Gone(p) | Did::Edit(p, _) | Did::In(_, p) | Did::Out(_, p) => hex::encode(&p[..4]), _ => String::new() };
                let what: String = format!("{:?}", e.did).split('[').next().unwrap_or_default().into();
                eprintln!("{i}{} by {} at {}: {what} {id}; had not seen {:?}", if known.contains(&i) { "" } else { " (not known)" }, e.who, e.at, (0..i).filter(|n| !e.saw.contains(n)).collect::<Vec<_>>());
            }
        }
        self.seen.apart += want.photos.values().filter(|p| p.edits.len() > 1).count();
        same(&got, &want, &format!("device {d} {when}"));
    }

    /// Opened again after it was killed; of what it was doing (`may`) each part
    /// is done or not, and nothing else has changed
    fn again(&mut self, d: usize, at: i64, may: Vec<Did>) {
        let was = self.devices.remove(d);
        was.home.close();
        drop(was.p);
        fate::live();
        self.devices.insert(d, start(&was.dir, was.skew, was.who));
        self.seen.killed += 1;
        self.rough = true;
        self.came(d, at, may);
    }

    // those of `may` that were done are noted, in their order
    fn came(&mut self, d: usize, at: i64, may: Vec<Did>) {
        let got = self.shows(d);
        for m in may {
            let known = self.known(d);
            let now = view(&self.events, &known);
            let there = |v: &View| match &m {
                Did::Add(p) | Did::Gone(p) => Some(v.photos.contains_key(p).to_string()),
                Did::Favourite(p, _) => v.photos.get(p).map(|x| x.favourite.to_string()),
                Did::Hide(p, _) => v.photos.get(p).map(|x| x.hidden.to_string()),
                Did::Caption(p, _) => v.photos.get(p).map(|x| format!("{:?}", x.caption)),
                Did::Trash(p) | Did::Restore(p) => v.photos.get(p).map(|x| x.trash.to_string()),
                Did::Edit(p, _) => v.photos.get(p).map(|x| format!("{:?}", x.edits)),
                Did::Album(a, _) | Did::Dropped(a) | Did::Back(a) => Some(v.albums.contains_key(a).to_string()),
                Did::Rename(a, _) => v.albums.get(a).map(|x| x.0.clone()),
                Did::In(a, p) | Did::Out(a, p) => v.albums.get(a).map(|x| x.1.contains(p).to_string()),
            };
            if there(&got) != there(&now) { self.seen.landed += 1; self.did(d, at, m); }
        }
        self.look(d, "opened again");
    }

    /// One thing done on a device, killed in the middle if `fuse` says when.
    /// Whether the program was killed
    fn act(&mut self, d: usize, fuse: Option<u64>, work: impl FnOnce(&mut Photos, &Files, i64) -> Result<Vec<Did>, String>, may: Vec<Did>) -> bool {
        let at = self.clock(d);
        let fails = if self.rng.below(12) == 0 { self.rng.below(20) + 1 } else { 0 };
        let away = Mutex::new(Rng(0).failing(fails));
        let dir = self.devices[d].dir.clone();
        let before: BTreeSet<Id> = self.devices[d].p.library().items.values().map(|i| i.id).collect();
        fate::watch(&dir, fuse);
        let Device { p, home, .. } = &mut self.devices[d];
        let files = Files { b: &self.b, home, boxes: [&self.boxes[0], &self.boxes[1]], away };
        let done = work(p, &files, at);
        let killed = dead();
        drop(files);
        if killed {
            // new ones have names nobody foresaw
            self.again_new(d, at, may, &before);
            return true;
        }
        fate::live();
        match done {
            Ok(all) => {
                for x in all { self.did(d, at, x); }
                self.look(d, "after a change");
            }
            // what did not go through is not there, or some of it is
            Err(_) => {
                let Device { p, home, .. } = &mut self.devices[d];
                let files = Files { b: &self.b, home, boxes: [&self.boxes[0], &self.boxes[1]], away: Mutex::new(Rng(0)) };
                p.refresh(&files).unwrap();
                drop(files);
                let new = self.new_ones(d, &before);
                self.came(d, at, new.into_iter().chain(may).collect());
            }
        }
        false
    }

    fn new_ones(&mut self, d: usize, before: &BTreeSet<Id>) -> Vec<Did> {
        let now: Vec<(Id, String)> = self.devices[d].p.library().items.values().filter(|i| !before.contains(&i.id)).map(|i| (i.id, i.name.clone())).collect();
        now.into_iter().map(|(id, name)| { self.bytes.insert(id, name.trim_end_matches(".jpg").parse().unwrap()); Did::Add(id) }).collect()
    }

    fn again_new(&mut self, d: usize, at: i64, may: Vec<Did>, before: &BTreeSet<Id>) {
        let was = self.devices.remove(d);
        was.home.close();
        let (dir, skew, who) = (was.dir.clone(), was.skew, was.who);
        drop(was);
        fate::live();
        self.devices.insert(d, start(&dir, skew, who));
        self.seen.killed += 1;
        self.rough = true;
        let new = self.new_ones(d, before);
        self.came(d, at, new.into_iter().chain(may).collect());
    }

    fn sync(&mut self, d: usize, fuse: Option<u64>) {
        let at = self.clock(d);
        fate::watch(&self.devices[d].dir, fuse);
        let boxes: [&dyn PieceStore; 2] = [&self.boxes[0], &self.boxes[1]];
        let clean = self.boxes.iter().all(Place::honest);
        let ended = self.devices[d].home.sync(&boxes).is_ok_and(|b| b.ended.is_ok());
        if dead() { return self.again(d, at, Vec::new()); }
        fate::live();
        if !ended { self.seen.boxes_failed += 1; }
        if ended && clean && self.devices[d].home.care().is_ok_and(|c| c.not_on_boxes == 0) {
            for e in self.events.iter_mut().filter(|e| e.who == d) { e.sent = true; }
        }
        let Device { p, home, .. } = &mut self.devices[d];
        p.refresh(&Files { b: &self.b, home, boxes: [&self.boxes[0], &self.boxes[1]], away: Mutex::new(Rng(0)) }).unwrap();
        self.look(d, "after a sync");
    }

    /// A day's work of a device: what is over its time leaves Trash, and the
    /// originals no one needs go
    fn daily(&mut self, d: usize, fuse: Option<u64>) -> Option<Freed> {
        let there = self.b.names();
        let view = view(&self.events, &self.known(d));
        let trash: Vec<Did> = view.photos.iter().filter(|(_, p)| p.trash).map(|(id, _)| Did::Gone(*id)).collect();
        let (before, mut freed) = (view.photos, None);
        let mut killed = self.act(d, fuse, |p, b, now| {
            p.purge(b, now, false, false)?;
            p.tidy(b)?;
            Ok(before.keys().filter(|id| p.library().get(id).is_none()).map(|id| Did::Gone(*id)).collect())
        }, trash);
        if !killed {
            killed = self.act(d, fuse, |p, b, now| {
                // a pass that stops has done no harm: what it leaves is for the next
                freed = p.letting().run(b, now).ok();
                // it heard what the others did
                p.refresh(b)?;
                Ok(Vec::new())
            }, Vec::new());
        }
        if let Some(f) = &freed { self.seen.freed += f.originals; self.seen.back += f.back; }
        self.needed(d, &there);
        if killed { None } else { freed }
    }

    /// While no box lies, a pass takes no original (of those `there` before it)
    /// that a photo needs which any device has said, on the boxes, is to stay
    fn needed(&self, d: usize, there: &[String]) {
        if self.cfg.lies { return; }
        let sent: BTreeSet<usize> = (0..self.events.len()).filter(|i| self.events[*i].sent).collect();
        // all its doer knew by then was sent before it, or with it
        let sent: BTreeSet<usize> = sent.iter().copied().chain(sent.iter().flat_map(|i| self.events[*i].saw.iter().copied())).collect();
        for id in view(&self.events, &sent).photos.keys() {
            // one this device knows no longer, by its own deletion not sent yet
            let Some(i) = self.devices[d].p.library().get(id) else { continue };
            let name = format!("photos/o/{}", i.content);
            assert!(!there.contains(&name) || self.b.stamp(&name).is_some(), "an original went that is needed");
        }
    }

    fn step(&mut self, kill: bool) {
        self.seen.steps += 1;
        let d = self.rng.below(self.devices.len() as u64) as usize;
        let fuse = (kill && self.rng.below(4) == 0).then(|| self.rng.below(40));
        let what = self.rng.below(100);
        self.does(d, what, fuse);
    }

    /// What of everything a person or a device does, by its number below 100
    fn does(&mut self, d: usize, what: u64, fuse: Option<u64>) {
        if what < 30 {
            for b in &self.boxes { self.rough |= b.fate(&mut self.rng, self.cfg.lies); }
            return self.sync(d, fuse);
        }
        if what < 34 { self.now += DAY * (1 + self.rng.below(12) as i64); return; }
        if what < 44 {
            for b in &self.boxes { self.rough |= b.fate(&mut self.rng, self.cfg.lies); }
            self.daily(d, fuse);
            return;
        }
        let now = view(&self.events, &self.known(d));
        let photos: Vec<(Id, Photo)> = now.photos.into_iter().collect();
        if what < 56 || photos.is_empty() {
            let k = self.rng.below(self.pictures.len() as u64) as usize;
            let bytes = self.pictures[k].clone();
            self.n += 1;
            let (mut new, id) = (None, *blake3::hash(&self.n.to_le_bytes()).as_bytes());
            self.act(d, fuse, |p, b, now| {
                let up = Upload { name: format!("{k}.jpg"), bytes, from: None, modified: START, given: Given { id: Some(id), ..Given::default() } };
                match p.add(b, vec![up], now)?.remove(0) { Added::Entry { id, .. } => { new = Some(id); Ok(vec![Did::Add(id)]) } Added::Failed(e) => Err(e) }
            }, Vec::new());
            if let Some(id) = new { self.bytes.insert(id, k as u32); }
            return;
        }
        let any = self.rng.below(photos.len() as u64) as usize;
        // often the one just changed, by whichever device: changes made apart
        let last = self.events.iter().rev().find_map(|e| match &e.did { Did::Add(p) | Did::Favourite(p, _) | Did::Hide(p, _) | Did::Caption(p, _) | Did::Edit(p, _) | Did::Trash(p) | Did::Restore(p) => Some(*p), _ => None });
        let at = last.filter(|_| self.rng.below(2) == 0).and_then(|l| photos.iter().position(|(id, _)| *id == l)).unwrap_or(any);
        let (id, photo) = photos[at].clone();
        self.n += 1;
        let n = self.n;
        if what < 84 {
            let did = match what {
                56..=60 => Did::Favourite(id, !photo.favourite),
                61..=63 => Did::Hide(id, !photo.hidden),
                64..=67 => Did::Caption(id, if photo.caption.is_some() && n % 3 == 0 { String::new() } else { format!("words {n}") }),
                68..=71 => Did::Edit(id, (photo.edits.is_empty() || n % 4 != 0).then(|| text(&recipe(n)))),
                _ if photo.trash => Did::Restore(id),
                _ => Did::Trash(id),
            };
            let may = vec![did.clone()];
            self.act(d, fuse, |p, b, now| {
                match &did {
                    Did::Edit(_, e) => p.edit(b, &id, now, e.as_ref().map(|_| recipe(n)))?,
                    _ => p.change(b, &id, now, |l| match &did {
                        Did::Favourite(_, on) => l.favourite(&id, *on),
                        Did::Hide(_, on) => l.hide(&id, *on),
                        Did::Caption(_, t) => l.caption(&id, Some(t.clone()).filter(|t| !t.is_empty())),
                        Did::Trash(_) => l.trash(&id, now),
                        _ => l.restore(&id),
                    })?,
                }
                Ok(vec![did])
            }, may);
            return;
        }
        if what < 86 {
            // all of Trash, by hand
            let may: Vec<Did> = photos.iter().filter(|(_, p)| p.trash).map(|(id, _)| Did::Gone(*id)).collect();
            self.seen.gone += may.len();
            let all = may.clone();
            self.act(d, fuse, |p, b, now| { p.purge(b, now, true, true)?; Ok(all) }, may);
            return;
        }
        let albums: Vec<(String, (String, BTreeSet<Id>))> = now.albums.into_iter().collect();
        if what < 88 || albums.is_empty() {
            let (a, name) = (format!("{n:032x}"), format!("album {n}"));
            // one that was deleted comes back now and then
            let dropped: Option<String> = self.events.iter().rev().filter(|e| e.who == d).find_map(|e| match &e.did { Did::Dropped(a) => Some(a.clone()), _ => None }).filter(|a| albums.iter().all(|x| x.0 != *a));
            let did = match dropped { Some(a) if n % 2 == 0 => Did::Back(a), _ => Did::Album(a, name) };
            let may = vec![did.clone()];
            self.act(d, fuse, |p, b, now| {
                match &did { Did::Back(a) => p.album_restore(b, a)?, Did::Album(a, name) => p.album(b, a, |l| l.album_new(a, name, now))?, _ => unreachable!() }
                Ok(vec![did])
            }, may);
            return;
        }
        let (a, (_, of)) = albums[self.rng.below(albums.len() as u64) as usize].clone();
        let did = match what {
            88..=89 => Did::Rename(a.clone(), format!("name {n}")),
            90 => Did::Dropped(a.clone()),
            _ if of.contains(&id) => Did::Out(a.clone(), id),
            _ => Did::In(a.clone(), id),
        };
        let may = vec![did.clone()];
        self.act(d, fuse, |p, b, _| {
            p.album(b, &a, |l| match &did {
                Did::Rename(_, name) => l.album_rename(&a, name),
                Did::Dropped(_) => { l.albums.remove(&a); Ok(()) }
                Did::Out(..) => l.album_remove(&a, &[id]),
                _ => l.album_add(&a, &[id]),
            })?;
            Ok(vec![did])
        }, may);
    }

    /// One device is out of reach for weeks and puts a photo back that the
    /// others delete for good meanwhile, and whose original they let go
    fn long_away(&mut self) {
        for b in &self.boxes { b.mend(); }
        for _ in 0..2 { for d in 0..self.devices.len() { self.sync(d, None); } }
        // the only one with its bytes, so that they do go
        let ids: Vec<Id> = self.devices[0].p.library().items.values().filter(|i| i.trashed.is_none()).map(|i| i.id).collect();
        let Some(id) = ids.into_iter().find(|id| self.devices[0].p.library().identical_to(id).is_empty()) else { return };
        let away = self.devices.len() - 1;
        self.act(0, None, |p, b, now| p.change(b, &id, now, |l| l.trash(&id, now)).map(|()| vec![Did::Trash(id)]), vec![Did::Trash(id)]);
        for d in [0, away] { self.sync(d, None); }
        if self.devices[away].p.library().get(&id).is_none_or(|i| i.trashed.is_none()) { return; }
        self.act(away, None, |p, b, now| p.change(b, &id, now, |l| l.restore(&id)).map(|()| vec![Did::Restore(id)]), vec![Did::Restore(id)]);
        let may: Vec<Did> = view(&self.events, &self.known(0)).photos.iter().filter(|(_, p)| p.trash).map(|(id, _)| Did::Gone(*id)).collect();
        let all = may.clone();
        self.act(0, None, |p, b, now| { p.purge(b, now, true, true)?; Ok(all) }, may);
        for _ in 0..40 {
            self.now += DAY;
            for d in 0..away { self.daily(d, None); self.sync(d, None); }
        }
        self.seen.away += 1;
    }

    /// Faults end, everybody syncs: all show the same, and that is the model's
    fn end(&mut self) {
        for b in &self.boxes { b.mend(); }
        for _ in 0..3 { for d in 0..self.devices.len() { self.sync(d, None); } }
        let all: BTreeSet<usize> = (0..self.events.len()).collect();
        let want = view(&self.events, &all);
        for d in 0..self.devices.len() {
            assert_eq!(self.known(d), all, "device {d} has not heard of all");
            same(&self.shows(d), &want, &format!("device {d} at the end"));
            // the order of albums, which edit shows, every date: all there is
            let of = |p: &Photos| (p.library().items.values().cloned().collect::<Vec<_>>(), p.library().albums.clone(), p.library().details.clone());
            assert!(of(&self.devices[d].p) == of(&self.devices[0].p), "device {d} and the first show another library");
        }
        // what was let go on a lie is there again after one pass
        self.rng = Rng(7);
        let d = 0;
        let files = Files { b: &self.b, home: &self.devices[d].home, boxes: [&self.boxes[0], &self.boxes[1]], away: Mutex::new(Rng(0)) };
        fate::set_clock(self.now);
        match self.devices[d].p.letting().run(&files, self.now) {
            Ok(f) => { assert_eq!(f.lost, 0); self.seen.back += f.back; }
            // a deletion dated by a clock that is ahead
            Err(e) => assert!(self.cfg.skew, "{e}"),
        }
        for p in want.photos.keys() {
            let got = self.devices[d].p.original(&files, p, true).unwrap_or_else(|e| panic!("an original is lost: {e}"));
            assert!(got == self.pictures[self.bytes[p] as usize], "another photo's original");
        }
    }

    /// Every original of photos deleted for good leaves in the end, whatever
    /// the passes are killed in
    fn frees(&mut self, kill: bool) {
        for day in 0..80 {
            self.now += DAY;
            for d in 0..self.devices.len() {
                let fuse = (kill && day < 40).then(|| self.rng.below(60));
                self.daily(d, fuse);
                self.sync(d, None);
            }
        }
        let all: BTreeSet<usize> = (0..self.events.len()).collect();
        let needed: BTreeSet<String> = self.devices[0].p.library().items.values().map(|i| format!("photos/o/{}", i.content)).collect();
        same(&self.shows(0), &view(&self.events, &all), "at last");
        for n in self.b.names().iter().filter(|n| n.starts_with("photos/o/")) { assert!(needed.contains(n) || !self.named.contains(n), "an original nobody needs stays"); }
        for n in needed { assert!(self.b.stamp(&n).is_some(), "an original went that is needed"); }
    }
}

/// Names the first thing that differs
fn same(got: &View, want: &View, when: &str) {
    for id in got.photos.keys().chain(want.photos.keys()) { assert_eq!(got.photos.get(id), want.photos.get(id), "{when}: photo {}", hex::encode(&id[..4])); }
    for a in got.albums.keys().chain(want.albums.keys()) { assert_eq!(got.albums.get(a), want.albums.get(a), "{when}: album {a}"); }
}

fn recipe(n: u64) -> Recipe { Recipe { straighten: (n % 9000) as f32 / 200.0 - 22.0, turns: (n % 4) as u8, ..Recipe::default() } }
fn text(r: &Recipe) -> String { serde_json::to_string(r).unwrap() }

/// One history at a time: the files watched and the clock are the whole program's
static ONE: Mutex<()> = Mutex::new(());

fn env(name: &str, or: u64) -> u64 { std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or) }

fn histories(cfg: Config, kill: bool) -> Coverage {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = Coverage::default();
    let from = env("PHOTOS_FROM", 1);
    for seed in from..from + env("PHOTOS_SEEDS", 12) {
        let ran = std::panic::catch_unwind(|| {
            let mut w = World::new(seed, 2 + (seed % 3) as usize, cfg);
            for n in 0..70 { if n == 35 && seed % 2 == 0 { w.long_away(); } w.step(kill); }
            w.end();
            if !cfg.skew { w.frees(kill); }
            w.seen
        });
        fate::live();
        let s = ran.unwrap_or_else(|e| { eprintln!("PHOTOS_FROM={seed} PHOTOS_SEEDS=1, {cfg:?}, killed: {kill}"); std::panic::resume_unwind(e) });
        all.steps += s.steps; all.killed += s.killed; all.landed += s.landed; all.freed += s.freed; all.back += s.back; all.gone += s.gone; all.apart += s.apart; all.boxes_failed += s.boxes_failed; all.halves += s.halves; all.away += s.away;
    }
    eprintln!("{all:?}");
    all
}

#[test]
fn several_devices_and_boxes_that_fail() {
    let c = histories(Config::default(), false);
    assert!(c.freed > 0 && c.gone > 0 && c.apart > 0 && c.boxes_failed > 0 && c.away > 0 && c.back > 0, "{c:?}");
}

#[test]
fn clocks_that_are_years_wrong() { histories(Config { skew: true, lies: false }, false); }

#[test]
fn boxes_that_lie() { histories(Config { lies: true, skew: false }, false); }

#[test]
fn killed_anywhere_with_all_of_it_at_once() {
    for skew in [true, false] {
        let c = histories(Config { lies: true, skew }, true);
        assert!(c.killed > 0 && c.landed > 0 && (skew || c.freed > 0), "{c:?}");
    }
}

/// The same short history again and again, and its last step killed at the
/// first thing it writes or asks of a box, then at the second, and so on until
/// it comes to its end; each time all of the library is there after it
#[test]
fn each_step_killed_at_every_write() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    // two devices that did some of everything, a photo of their own each, and one more in Trash
    let history = || {
        let mut w = World::new(5, 2, Config::default());
        for _ in 0..20 { w.step(false); }
        for b in &w.boxes { b.mend(); }
        for d in [0, 1, 0] { w.sync(d, None); }
        for what in [87, 50, 50] { w.does(0, what, None); }
        let id = w.devices[0].p.library().items.values().find(|i| i.trashed.is_none()).unwrap().id;
        w.act(0, None, |p, b, now| p.change(b, &id, now, |l| l.trash(&id, now)).map(|()| vec![Did::Trash(id)]), vec![Did::Trash(id)]);
        w
    };
    // how often the last step was killed before it came to its end
    let killed = |name: &str, last: &dyn Fn(Option<u64>) -> World| {
        for fuse in 0.. {
            let mut w = last(Some(fuse));
            let done = w.seen.killed == 0;
            w.end();
            if done { eprintln!("{name}: {fuse}"); return fuse; }
        }
        unreachable!()
    };
    for (name, what, least) in [
        ("a sync", 0, 3), ("a day's work", 40, 3), ("a photo added", 50, 3), ("a favourite", 56, 1), ("hidden", 61, 1), ("a caption", 64, 1),
        ("an edit", 68, 1), ("trash", 72, 1), ("trash emptied", 84, 1), ("an album", 86, 1), ("its name", 88, 1), ("an album deleted", 90, 1), ("a photo in an album", 95, 1),
    ] {
        let n = killed(name, &|fuse| { let mut w = history(); w.does(0, what, fuse); w });
        assert!(n >= least, "{name} ends after {n} writes");
    }
    // the day on which an original goes
    let days = |until: usize| {
        let mut w = history();
        w.does(0, 84, None);
        for d in [0, 1] { w.sync(d, None); }
        for _ in 0..until { w.now += DAY; w.daily(0, None); }
        w
    };
    let mut w = days(0);
    let day = (1..60).find(|_| { w.now += DAY; w.daily(0, None).is_some_and(|f| f.originals > 0) }).expect("an original goes");
    let n = killed("the day an original goes", &|fuse| { let mut w = days(day - 1); w.now += DAY; w.daily(0, fuse); w });
    assert!(n > 3, "{n}");
}
