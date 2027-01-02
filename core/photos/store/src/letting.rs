//! When an original may go, and when one comes back (photos-records.md, When an
//! original may go). How long a deletion is held is core's to say
//! (`commonty_storage::held`); which originals a fact still needs is said
//! here. What is not known for certain frees nothing.
use crate::cache::Disk;
use crate::facts::{originals, Facts, Original};
use crate::library::{original, CODECS};
use crate::parts::{self, Needs, Part};
use crate::Blobs;
use commonty_photos_core::{fingerprint, kept, mp4};
use commonty_storage::held::{self, Watch};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

const DAY: u64 = 86_400;
/// An original no larger is rebuilt in memory to be checked; a larger one is
/// kept in a form that is read through
const WHOLE: u64 = 128 << 20;
const PART: u64 = 4 << 20;

/// An original no longer in the library and still in storage's history
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Old { pub version: String, pub size: u64 }

/// An original in the library's files: this version, and when it was saved by
/// the clock of the device that saved it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct There { pub version: String, pub saved: i64 }

/// What a freeing pass asks of storage, beyond its files
pub trait Originals: Blobs {
    /// One sync, now, that had every box of the account and read the newest of
    /// every other device, files and records (`Device::heard_all`). Not known
    /// is no
    fn heard_all(&self) -> bool;
    /// Whether that still stands: asked right before each original goes
    fn heard(&self) -> bool;
    /// What the app knows to need an original: the entries this person has in
    /// shared albums and family libraries, which read it where it lies. An
    /// error, where one of them could not be read
    fn needs(&self) -> Result<Needs, String>;
    /// The versions that are this file now, conflict copies too
    fn versions(&self, name: &str) -> Result<Vec<There>, String>;
    /// This very version goes into the history, or nothing does
    fn let_go(&self, name: &str, version: &str) -> Result<bool, String>;
    /// What the history has of it, the newest first
    fn history(&self, name: &str) -> Result<Vec<Old>, String>;
    fn old_range(&self, name: &str, version: &str, offset: u64, len: u64) -> Result<Vec<u8>, String>;
    fn put_back(&self, name: &str, version: &str) -> Result<(), String>;
}

/// What a pass did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Freed {
    pub left_trash: usize,
    pub originals: usize,
    /// originals of photos put back, from the history
    pub back: usize,
    /// photos in the library whose original is nowhere
    pub lost: usize,
}

/// What this device has watched wait, kept on its disk. One that is lost or
/// does not read is counted anew: later, never sooner
pub(crate) struct Watching<'a> { disk: &'a Disk, name: &'static str, before: BTreeMap<String, Watch> }

impl Watching<'_> {
    pub fn of<'a>(disk: &'a Disk, name: &'static str) -> Watching<'a> {
        let read = disk.get(name).and_then(|b| serde_json::from_slice::<BTreeMap<String, (u64, u64)>>(&b).ok()).unwrap_or_default();
        Watching { disk, name, before: read.into_iter().map(|(k, (waited, last))| (k, Watch { waited, last })).collect() }
    }

    pub fn look(&self, dates: &BTreeMap<String, u64>, now: u64) -> Result<held::Look<String>, String> {
        let look = held::look(&self.before, dates, now);
        if look.news {
            let all: BTreeMap<&String, (u64, u64)> = look.watched.iter().map(|(k, w)| (k, (w.waited, w.last))).collect();
            self.disk.put(self.name, &serde_json::to_vec(&all).map_err(|e| e.to_string())?)?;
        }
        Ok(look)
    }
}

/// Of the photos in Trash, each with when it went there, those whose time is
/// over: by that date, and by how long this device has watched them there
pub(crate) fn over(disk: &Disk, trash: impl Iterator<Item = ([u8; 32], i64)>, days: u32, now: i64) -> Result<Vec<[u8; 32]>, String> {
    let (Ok(now), keep) = (u64::try_from(now), u64::from(days) * DAY) else { return Ok(Vec::new()) };
    let of: BTreeMap<String, ([u8; 32], u64)> = trash.map(|(id, at)| (format!("{} {at}", hex::encode(id)), (id, u64::try_from(at).unwrap_or(0)))).collect();
    let look = Watching::of(disk, "photos/watch/trash").look(&of.iter().map(|(k, v)| (k.clone(), v.1)).collect(), now)?;
    Ok(of.iter().filter(|(k, (_, at))| look.watched.get(*k).is_some_and(|w| w.waited >= keep) && now.checked_sub(*at).is_some_and(|d| d >= keep)).map(|(_, v)| v.0).collect())
}

/// The pass over the originals, made from the library and run with it let go
#[derive(Clone)]
pub struct Letting {
    pub(crate) facts: Facts,
    pub(crate) disk: Arc<Disk>,
    pub(crate) fp_key: [u8; 32],
    // one at a time: two would each count what the other watched
    pub(crate) one: Arc<Mutex<()>>,
    // one thing of the library, a pack of tiles too, that did not read
    pub(crate) unread: Option<String>,
    pub(crate) parts: Vec<Arc<dyn Part>>,
}

impl Letting {
    fn judged(&self) -> Result<(u64, BTreeMap<String, Original>), String> {
        self.facts.read(|db| { let turn = db.turn(); originals(db).map(|o| (turn, o)) })?
    }

    /// Puts back what is missing and frees what may go, or stops at the first
    /// thing that is not certain
    pub fn run(&self, b: &dyn Originals, now: i64) -> Result<Freed, String> {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        let heard = b.heard_all();
        let (turn, mut all) = self.judged()?;
        let mut done = Freed::default();
        if heard { self.back(b, &all, &mut done)?; }
        if let Some(name) = &self.unread { return Err(format!("{name} could not be read, so no original goes")); }

        let clock = u64::try_from(now).map_err(|_| "this device's clock is not set")?;
        let mut dates: BTreeMap<String, u64> = BTreeMap::new();
        let mut of: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
        let files: BTreeSet<String> = b.list("photos/o/")?.into_iter().map(|(n, _)| n).collect();
        for (content, o) in &all {
            if o.gone.iter().any(|g| g.0 > now) { return Err("a photo was deleted by a device whose clock is ahead, so no original goes".into()); }
            if o.needed { continue; }
            let (Some(last), true) = (o.gone.iter().chain(&o.made).max(), files.contains(&original(content))) else { continue };
            // what was deleted: one saved since is another device's, whose
            // photo may not have come yet
            let mut versions: Vec<String> = b.versions(&original(content))?.into_iter().filter(|v| v.saved <= last.0).map(|v| v.version).collect();
            if versions.is_empty() { continue; }
            versions.sort_unstable();
            // the deletion, not the original: put back and deleted again it is
            // another, and the same one on two devices is the later. With
            // another file come it waits anew: what goes was there all along
            let gone = o.gone.iter().chain(&o.made).map(|g| format!("{} {}", g.0, g.1)).collect::<Vec<_>>();
            let key = format!("{content} {} {}", gone.join(","), versions.join(","));
            dates.insert(key.clone(), u64::try_from(last.0).unwrap_or(0));
            of.insert(key, (content.clone(), versions));
        }
        let goes = Watching::of(&self.disk, "photos/watch/gone").look(&dates, clock)?.goes(heard);
        if goes.is_empty() { return Ok(done); }

        let needs = parts::needs(&self.parts, b, b.needs()?)?;
        let mut at = turn;
        for (content, versions) in goes.iter().map(|k| &of[k]) {
            if needs.contents.contains(content) || all.get(content).is_none_or(|o| o.of.iter().any(|id| needs.photos.contains(id))) { continue; }
            if !b.heard() { return Ok(done); }
            // a change since, of this device or another: judged again
            if self.facts.turn()? != at {
                let (turn, again) = self.judged()?;
                all.retain(|c, o| again.get(c).is_some_and(|n| !n.needed && n.gone == o.gone && n.made == o.made && n.of == o.of));
                at = turn;
            }
            if !all.contains_key(content) { continue; }
            let mut went = false;
            for v in versions { went |= b.let_go(&original(content), v)?; }
            done.originals += usize::from(went);
        }
        Ok(done)
    }

    // a photo in the library without its original: put back by a device that
    // was away while the others let it go
    fn back(&self, b: &dyn Originals, all: &BTreeMap<String, Original>, done: &mut Freed) -> Result<(), String> {
        let there: BTreeSet<String> = b.list("photos/o/")?.into_iter().map(|(n, _)| n).collect();
        for (content, o) in all {
            let (Some((fp, bytes)), name) = (o.there, original(content)) else { continue };
            if there.contains(&name) { continue; }
            let (mut found, mut unread) = (false, false);
            for old in b.history(&name)? {
                match self.is(b, &name, &old, &fp, bytes) {
                    Ok(true) => { b.put_back(&name, &old.version)?; found = true; break; }
                    Ok(false) => {}
                    Err(e) => { unread = true; eprintln!("photos: an old original not read: {e}"); }
                }
            }
            if found { done.back += 1; continue; }
            // needed only for an edit made while away, over a picture that is there
            let mut edit = false;
            if !unread { for id in &o.of { edit |= self.facts.undrawn(id, content)?; } }
            if !edit { done.lost += 1; }
        }
        Ok(())
    }

    // whether an old version holds this photo's own file, byte for byte
    fn is(&self, b: &dyn Originals, name: &str, old: &Old, fp: &[u8; 32], bytes: u64) -> Result<bool, String> {
        let read = |at: u64, len: u64| b.old_range(name, &old.version, at, len);
        let head = read(0, kept::HEAD as u64)?;
        let (codec, len) = kept::head(&head)?;
        if len != bytes { return Ok(false); }
        let mut hash = fingerprint::Hasher::new(&self.fp_key);
        if old.size <= WHOLE {
            hash.update(&kept::restore(&read(0, old.size)?, &CODECS)?);
        } else {
            let whole = match codec {
                kept::STORED => vec![mp4::Part::At(0, len)],
                mp4::ID => mp4::parts(&mut |at, n| read(kept::HEAD as u64 + at, n), len)?,
                _ => return Err("too large to check".into()),
            };
            let mut all = blake3::Hasher::new();
            for p in whole {
                let mut take = |b: &[u8]| { hash.update(b); all.update(b); };
                match p {
                    mp4::Part::At(from, n) => {
                        let mut at = 0;
                        while at < n {
                            let got = read(kept::HEAD as u64 + from + at, PART.min(n - at))?;
                            if got.is_empty() { return Err("an old original ends early".into()); }
                            take(&got);
                            at += got.len() as u64;
                        }
                    }
                    mp4::Part::Bytes(b) => take(&b),
                }
            }
            if all.finalize().as_bytes()[..] != head[13..45] { return Err("an old original does not read as it was kept".into()); }
        }
        Ok(hash.finish() == *fp)
    }
}
