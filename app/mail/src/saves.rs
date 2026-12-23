//! "Saved on this device, sent later", in the shape core's call will have
//! (`device.saves("mail")`: save, save_now, read, remove, waiting). Until
//! that call is on a branch this is it, and this module is all that changes
//! then.
//!
//! A save is one small file, sealed to this device's key, written beside the
//! old one, synced, renamed over it and the folder synced, so it holds
//! through a crash or a kill. It reads nothing, so it works locked, offline
//! and during a sync. Reading (unlocked) folds it into the name's record,
//! and `push` puts records into storage, where the other devices' meet them.
//!
//! A record holds a text for each line of edits (a device has one, and one
//! more each time it types on another's text while its own still waits), and
//! how far each line is done with: replaced, sent or discarded. Records join
//! the same in any order, so no text another device has not seen is ever
//! dropped.
use commonty_storage::client::Client;
use commonty_storage::keys::{seal_to, DeviceKey};
use commonty_storage::merged::{self, Mergeable, Merged};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// the most one save holds
pub const MOST: usize = 1 << 20;

/// The texts a save or a read stands for: by line of edits, how far.
/// Opaque to callers
pub type Stamp = BTreeMap<String, u64>;

#[derive(Debug, PartialEq, Eq)]
pub enum NotSaved {
    DiskFull,
    TooLarge,
    /// this device has not been unlocked since it was set up
    NeverUnlocked,
    /// this text was saved here again since the one this was typed on
    Changed,
    Refused(String),
}

impl std::fmt::Display for NotSaved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotSaved::DiskFull => f.write_str("Not saved: this device's disk is full."),
            NotSaved::TooLarge => f.write_str("Not saved: a draft holds at most 1 MB of text."),
            NotSaved::NeverUnlocked => f.write_str("Not saved: unlock Commonty once first."),
            NotSaved::Changed => f.write_str("Not saved: this was changed in another window."),
            NotSaved::Refused(why) => write!(f, "Not saved: {why}"),
        }
    }
}

impl From<std::io::Error> for NotSaved {
    fn from(e: std::io::Error) -> NotSaved {
        match e.kind() {
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => NotSaved::DiskFull,
            _ => NotSaved::Refused(e.to_string()),
        }
    }
}

/// What a name holds: the newest text, and the texts beside it that it was
/// not typed on, which stay until removed
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    pub text: String,
    pub stamp: Stamp,
    pub others: Vec<Other>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Other {
    pub text: String,
    pub stamp: Stamp,
    /// when it was written, in seconds
    pub at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct Record {
    /// by line: the text's number and the text
    live: BTreeMap<String, (u64, String)>,
    /// by line: texts up to this number are done with
    done: Stamp,
}

impl Record {
    fn join(&self, other: &Record) -> Record {
        let mut out = self.clone();
        for (device, n) in &other.done {
            let at = out.done.entry(device.clone()).or_default();
            *at = (*at).max(*n);
        }
        for (device, text) in &other.live {
            let at = out.live.entry(device.clone()).or_insert_with(|| text.clone());
            if *text > *at {
                *at = text.clone();
            }
        }
        let done = &out.done;
        out.live.retain(|device, (n, _)| done.get(device).is_none_or(|d| *n > *d));
        out
    }

    fn finish(&mut self, upto: &Stamp) {
        let gone = Record { live: BTreeMap::new(), done: upto.clone() };
        *self = self.join(&gone);
    }

    /// the texts, newest first, the same text written twice counted once
    fn texts(&self) -> Vec<(String, Stamp)> {
        let mut all: Vec<_> = self.live.iter().collect();
        all.sort_by(|a, b| (b.1 .0, b.0).cmp(&(a.1 .0, a.0)));
        let mut out: Vec<(String, Stamp)> = Vec::new();
        for (device, (n, text)) in all {
            match out.iter_mut().find(|(t, _)| t == text) {
                Some((_, stamp)) => drop(stamp.insert(device.clone(), *n)),
                None => out.push((text.clone(), Stamp::from([(device.clone(), *n)]))),
            }
        }
        out
    }
}

impl Mergeable for Record {
    fn decode(b: &[u8]) -> Option<Record> {
        serde_json::from_slice(b).ok()
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    fn merge(_: Option<&Record>, a: &Record, b: &Record) -> Record {
        a.join(b)
    }
}

/// A record as this device keeps it
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    name: String,
    record: Record,
}

/// A save not yet folded into its record
#[derive(Serialize, Deserialize)]
struct Saved {
    name: String,
    line: String,
    n: u64,
    text: String,
}

/// What a save must know without reading anything sealed: this device's
/// newest number on each of its lines of a name, and what it typed over
#[derive(Default, Serialize, Deserialize)]
struct Noted {
    own: BTreeMap<String, u64>,
    over: Stamp,
}

/// This device's keys as they are needed with the app locked: public halves
#[derive(Serialize, Deserialize)]
struct Keys {
    device: [u8; 32],
    seal: [u8; 32],
}

// one change to the folder at a time; and the last number given out
static FOLDER: Mutex<u64> = Mutex::new(0);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Write beside, sync, rename over, sync the folder: the old file or the new
/// one, never part of either
pub(crate) fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let part = path.with_extension("part");
    let mut f = std::fs::File::create(&part)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(&part, path)?;
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    Ok(())
}

/// Keep this device's public keys for saving while locked
pub(crate) fn keep_keys(app: &Path, client: &Client) {
    let key = client.device_key();
    let keys = Keys { device: key.public(), seal: key.seal_public() };
    let file = app.join("saves").join("keys.json");
    let Ok(bytes) = serde_json::to_vec(&keys) else { return };
    if std::fs::read(&file).ok().as_ref() != Some(&bytes) {
        if let Err(e) = write_whole(&file, &bytes) {
            eprintln!("saves: the device's keys not kept: {e}");
        }
    }
}

/// One service's saved names: only those under `<service>/`
pub(crate) struct Saves {
    app: PathBuf,
    service: &'static str,
}

impl Saves {
    pub fn new(app: &Path, service: &'static str) -> Saves {
        Saves { app: app.to_path_buf(), service }
    }

    fn dir(&self) -> PathBuf {
        self.app.join("saves").join(self.service)
    }

    fn file(&self, name: &str, ext: &str) -> Result<PathBuf, NotSaved> {
        let ours = name.strip_prefix(self.service).and_then(|r| r.strip_prefix('/'));
        if !ours.is_some_and(|r| !r.is_empty() && r.split('/').all(|p| !p.is_empty() && p != "." && p != "..")) {
            return Err(NotSaved::Refused(format!("{name} is not a name of {}", self.service)));
        }
        Ok(self.dir().join(format!("{}.{ext}", blake3::hash(name.as_bytes()).to_hex())))
    }

    fn keys(&self) -> Result<Keys, NotSaved> {
        std::fs::read(self.app.join("saves").join("keys.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or(NotSaved::NeverUnlocked)
    }

    fn put<T: Serialize>(&self, keys: &Keys, file: &Path, what: &T) -> Result<(), NotSaved> {
        let bytes = serde_json::to_vec(what).map_err(|e| NotSaved::Refused(e.to_string()))?;
        let sealed = seal_to(&keys.seal, &bytes).map_err(|e| NotSaved::Refused(e.to_string()))?;
        Ok(write_whole(file, &sealed)?)
    }

    fn noted(&self, name: &str) -> Result<Noted, NotSaved> {
        Ok(std::fs::read(self.file(name, "on")?).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
    }

    /// `bytes` (text) typed on what `on` stands for (none: a new name); on
    /// this disk when this returns
    pub fn save_now(&self, name: &str, bytes: &[u8], on: Option<&Stamp>) -> Result<Stamp, NotSaved> {
        if bytes.len() > MOST {
            return Err(NotSaved::TooLarge);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| NotSaved::Refused("not text".into()))?;
        let keys = self.keys()?;
        let mut last = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        let mut noted = self.noted(name)?;
        let me = hex::encode(keys.device);
        let mine = on.into_iter().flatten().find(|(line, _)| line.starts_with(&me));
        let line = match mine {
            Some((line, n)) if noted.own.get(line).is_some_and(|now| now > n) => return Err(NotSaved::Changed),
            Some((line, _)) => line.clone(),
            None if on.is_none() && !noted.own.is_empty() => return Err(NotSaved::Changed),
            // typed on another's text, or beside our own: a line of its own,
            // so nothing not typed over is replaced
            None => (0..).map(|k| format!("{me}.{k}")).find(|l| !noted.own.contains_key(l)).unwrap_or_default(),
        };
        // numbers only rise, across a clock set back too
        let counter = self.app.join("saves").join("last");
        let before = std::fs::read_to_string(&counter).ok().and_then(|s| s.parse().ok()).unwrap_or(0).max(*last);
        let n = now_ms().max(before + 1);
        let file = self.file(name, &format!("{}.new", &line[me.len() + 1..]))?;
        self.put(&keys, &file, &Saved { name: name.into(), line: line.clone(), n, text: text.into() })?;
        *last = n;
        let _ = std::fs::write(counter, n.to_string());
        for (other, upto) in on.into_iter().flatten().filter(|(l, _)| **l != line) {
            let at = noted.over.entry(other.clone()).or_default();
            *at = (*at).max(*upto);
        }
        noted.own.insert(line.clone(), n);
        write_whole(&self.file(name, "on")?, &serde_json::to_vec(&noted).map_err(|e| NotSaved::Refused(e.to_string()))?)?;
        Ok(Stamp::from([(line, n)]))
    }

    fn open<T: for<'a> Deserialize<'a>>(key: &dyn DeviceKey, file: &Path) -> Option<T> {
        let sealed = std::fs::read(file).ok()?;
        serde_json::from_slice(&key.unseal(&sealed).ok()?).ok()
    }

    // the saves of a name not yet folded in
    fn unfolded(&self, name: &str) -> Result<Vec<PathBuf>, NotSaved> {
        let stem = format!("{}.", blake3::hash(name.as_bytes()).to_hex());
        Ok(std::fs::read_dir(self.dir())
            .into_iter()
            .flatten()
            .filter_map(|f| f.ok().map(|f| f.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "new") && p.file_name().is_some_and(|f| f.to_string_lossy().starts_with(&stem)))
            .collect())
    }

    // the name's record on this device, every save since folded in. With the
    // folder held
    fn kept(&self, c: &Client, name: &str) -> Result<Kept, NotSaved> {
        let file = self.file(name, "sealed")?;
        let key = c.device_key();
        let mut kept: Kept = Self::open(key.as_ref(), &file).unwrap_or_default();
        kept.name = name.into();
        let waiting = self.unfolded(name)?;
        if waiting.is_empty() {
            return Ok(kept);
        }
        let mut noted = self.noted(name)?;
        kept.record.finish(&noted.over);
        for new in &waiting {
            let Some(s) = Self::open::<Saved>(key.as_ref(), new) else { continue };
            // a note a crash left behind is made good
            let at = noted.own.entry(s.line.clone()).or_default();
            *at = (*at).max(s.n);
            let written = Record { live: BTreeMap::from([(s.line, (s.n, s.text))]), done: Stamp::new() };
            kept.record = kept.record.join(&written);
        }
        write_whole(&self.file(name, "on")?, &serde_json::to_vec(&noted).map_err(|e| NotSaved::Refused(e.to_string()))?)?;
        self.put(&self.keys()?, &file, &kept)?;
        for new in waiting {
            std::fs::remove_file(new)?;
        }
        Ok(kept)
    }

    fn stored(c: &Client, name: &str) -> Result<Merged<Record>, String> {
        merged::read::<Record>(c, name).map_err(|e| {
            eprintln!("saves: {name} cannot be read and is left as it is: {e}");
            "a draft is still catching up with your other devices".to_string()
        })
    }

    // this device's record and storage's, joined
    fn all(&self, c: &Client, name: &str) -> Result<Kept, NotSaved> {
        let mut kept = self.kept(c, name)?;
        // storage's unreadable copy leaves this device's to be shown
        if let Ok(Merged { value: Some(there), .. }) = Self::stored(c, name) {
            kept.record = kept.record.join(&there);
        }
        Ok(kept)
    }

    /// What `name` holds, waiting or stored; none once it is removed
    pub fn read(&self, c: &Client, name: &str) -> Result<Option<Text>, String> {
        let mut texts = self.peek(c, name)?.into_iter();
        let Some((text, stamp)) = texts.next() else { return Ok(None) };
        let others = texts.map(|(text, stamp)| Other { at: stamp.values().max().copied().unwrap_or(0) / 1000, text, stamp }).collect();
        Ok(Some(Text { text, stamp, others }))
    }

    /// The texts `name` holds, newest first
    pub fn peek(&self, c: &Client, name: &str) -> Result<Vec<(String, Stamp)>, String> {
        let _held = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self.all(c, name).map_err(|e| e.to_string())?.record.texts())
    }

    /// Sent, discarded, or one other text let go: what `upto` stands for is
    /// done with; a newer save stays
    pub fn remove(&self, c: &Client, name: &str, upto: &Stamp) -> Result<(), String> {
        let _held = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        let mut kept = self.all(c, name).map_err(|e| e.to_string())?;
        kept.record.finish(upto);
        if kept.record.live.is_empty() {
            let _ = std::fs::remove_file(self.file(name, "on").map_err(|e| e.to_string())?);
        }
        let file = self.file(name, "sealed").map_err(|e| e.to_string())?;
        self.put(&self.keys().map_err(|e| e.to_string())?, &file, &kept).map_err(|e| e.to_string())
    }

    // the names this device has a record or a save of. With the folder held
    fn here(&self, c: &Client) -> Vec<String> {
        let key = c.device_key();
        let mut names: Vec<String> = std::fs::read_dir(self.dir())
            .into_iter()
            .flatten()
            .filter_map(|f| f.ok().map(|f| f.path()))
            .filter_map(|p| match p.extension().and_then(|e| e.to_str()) {
                Some("sealed") => Self::open::<Kept>(key.as_ref(), &p).map(|k| k.name),
                Some("new") => Self::open::<Saved>(key.as_ref(), &p).map(|s| s.name),
                _ => None,
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// Every name under `prefix`, on this device or in storage
    pub fn names(&self, c: &Client, prefix: &str) -> Result<Vec<String>, String> {
        let _held = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        let mut names = self.here(c);
        names.extend(c.list().into_iter().filter(|f| !f.conflict).map(|f| f.path));
        names.retain(|n| n.starts_with(prefix));
        names.sort();
        names.dedup();
        Ok(names)
    }

    /// The names whose text here the boxes do not have yet
    #[cfg(test)]
    pub fn waiting(&self, c: &Client) -> Result<Vec<String>, String> {
        let _held = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self
            .here(c)
            .into_iter()
            .filter(|n| {
                let Ok(kept) = self.kept(c, n) else { return true };
                let there = Self::stored(c, n).ok().and_then(|m| m.value).unwrap_or_default();
                kept.record.join(&there) != there
            })
            .collect())
    }

    /// Every text this device has, done with ones left out
    pub fn texts_here(&self, c: &Client) -> Vec<String> {
        let _held = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        self.here(c).iter().filter_map(|n| self.kept(c, n).ok()).flat_map(|k| k.record.texts()).map(|t| t.0).collect()
    }

    /// Storage and this device brought to the same records
    pub fn push(&self, c: &mut Client) -> Result<(), String> {
        let _held = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        let mut wrote = false;
        for name in self.here(c) {
            let Ok(mut kept) = self.kept(c, &name) else { continue };
            // a record that cannot be read is left for a later time
            let Ok(there) = Self::stored(c, &name) else { continue };
            let joined = match &there.value {
                Some(v) => kept.record.join(v),
                None => kept.record.clone(),
            };
            if there.value.as_ref() != Some(&joined) || there.conflicted() {
                merged::write(c, &name, &there, &joined).map_err(|e| e.to_string())?;
                wrote = true;
            }
            if kept.record != joined {
                kept.record = joined;
                let file = self.file(&name, "sealed").map_err(|e| e.to_string())?;
                self.put(&self.keys().map_err(|e| e.to_string())?, &file, &kept).map_err(|e| e.to_string())?;
            }
        }
        if wrote {
            c.save().map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
