//! What the drive asks of storage (files-drive.md, What storage needs for
//! it), as a small trait: the app's implementation wraps the storage
//! client; `MemStore` is an in-memory one with storage's rules, for tests.
use crate::tree::File;
use commonty_storage_core::index::VersionId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Whose storage: the person's own, or a space's (by its access record)
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Root {
    Own,
    Space(String),
}

/// A place in a store: its root and the stored path
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Spot {
    pub root: Root,
    pub path: String,
}

impl Spot {
    pub fn own(path: &str) -> Spot {
        Spot { root: Root::Own, path: path.into() }
    }
    pub fn space(record: &str, path: &str) -> Spot {
        Spot { root: Root::Space(record.into()), path: path.into() }
    }
    pub fn child(&self, name: &str) -> Spot {
        let path = if self.path.is_empty() { name.to_string() } else { format!("{}/{name}", self.path) };
        Spot { root: self.root.clone(), path }
    }
    /// The last part of the path
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
    /// Whether `self` is inside the folder `dir` (not `dir` itself)
    pub fn inside(&self, dir: &Spot) -> bool {
        self.root == dir.root && self.path.len() > dir.path.len() + 1 && self.path.starts_with(&dir.path) && self.path.as_bytes()[dir.path.len()] == b'/'
    }
    /// `self`, inside `from`, moved to the same place inside `to`
    pub fn moved(&self, from: &Spot, to: &Spot) -> Spot {
        Spot { root: to.root.clone(), path: format!("{}{}", to.path, &self.path[from.path.len()..]) }
    }
}

/// A staged change's bytes, sealed in the storage folder by the platform
/// layer, named by it
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StageId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// not now (offline, the client out): tried again at the next step
    Later(String),
    /// the edge refused it (a view-only member, a grant taken back): the
    /// change stays on this device, marked
    Refused(String),
    /// nothing there any more
    Missing(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Later(e) | StoreError::Refused(e) | StoreError::Missing(e) => f.write_str(e),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub files: Vec<File>,
    pub folders: Vec<Vec<u8>>,
}

pub trait DriveStore {
    fn list(&self, root: &Root) -> Result<Listing, StoreError>;
    /// A save on top of `base`, the version the edit began from (None: no
    /// file was there). If the path moved on since, storage keeps the new
    /// bytes beside it as a conflict: nothing is overwritten unseen
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError>;
    /// Renamed or moved as one change, history following; `over`: the
    /// version of the file it replaces at `to`
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>) -> Result<VersionId, StoreError>;
    /// A folder and everything in it renamed in one commit
    fn rename_folder(&mut self, from: &Spot, to: &Spot) -> Result<(), StoreError>;
    /// The same bytes under a second name (no bytes copied within one
    /// store); across stores, read and put
    fn copy(&mut self, from: &Spot, to: &Spot) -> Result<VersionId, StoreError>;
    /// Deleted, kept in history and restorable
    fn delete(&mut self, at: &Spot, folder: bool) -> Result<(), StoreError>;
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError>;
    /// A deleted file back as it was at `version`
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemFile {
    pub version: VersionId,
    pub bytes: Vec<u8>,
    pub time: u64,
}

/// Storage's rules in memory: versions per path, saves on a stale base
/// kept beside as conflicts, deletions kept in history
#[derive(Clone, Debug, Default)]
pub struct MemStore {
    pub files: BTreeMap<Spot, MemFile>,
    pub folders: BTreeSet<Spot>,
    /// every version ever made or deleted, by path: nothing is lost
    pub history: BTreeMap<Spot, Vec<(VersionId, bool, Vec<u8>)>>,
    pub stages: HashMap<StageId, Vec<u8>>,
    /// roots whose writes the edge refuses
    pub refuse: BTreeSet<Root>,
    /// roots that cannot be reached now (a space's boxes away)
    pub away: BTreeSet<Root>,
    /// what a root away says (None: "offline")
    pub why_later: Option<String>,
    pub down: bool,
    /// every call made, in order
    pub calls: Vec<String>,
    pub seq: u64,
    pub now: u64,
}

impl MemStore {
    fn next(&mut self) -> VersionId {
        self.seq += 1;
        VersionId { device: 1, seq: self.seq }
    }
    fn check(&mut self, call: String, root: &Root) -> Result<(), StoreError> {
        self.calls.push(call);
        if self.down || self.away.contains(root) {
            return Err(StoreError::Later(self.why_later.clone().unwrap_or_else(|| "offline".into())));
        }
        if self.refuse.contains(root) {
            return Err(StoreError::Refused("You can only view this".into()));
        }
        Ok(())
    }
    fn write(&mut self, at: &Spot, bytes: Vec<u8>) -> VersionId {
        let v = self.next();
        self.history.entry(at.clone()).or_default().push((v, false, bytes.clone()));
        self.files.insert(at.clone(), MemFile { version: v, bytes, time: self.now });
        v
    }
    fn gone(&mut self, at: &Spot) -> Option<MemFile> {
        let f = self.files.remove(at)?;
        let v = self.next();
        self.history.entry(at.clone()).or_default().push((v, true, f.bytes.clone()));
        Some(f)
    }
    /// A file put as another device would
    pub fn seed(&mut self, at: &Spot, bytes: &[u8]) -> VersionId {
        self.write(at, bytes.to_vec())
    }
    pub fn bytes(&self, at: &Spot) -> Option<&[u8]> {
        self.files.get(at).map(|f| f.bytes.as_slice())
    }
    pub fn deletions(&self) -> usize {
        self.calls.iter().filter(|c| c.starts_with("delete")).count()
    }
}

// "report.pdf" -> "report (conflict).pdf", as storage names the second head
fn conflict_spot(at: &Spot) -> Spot {
    let (dir, name) = match at.path.rsplit_once('/') {
        Some((d, n)) => (format!("{d}/"), n.to_string()),
        None => (String::new(), at.path.clone()),
    };
    let (stem, ext) = crate::names::split_ext(&name);
    Spot { root: at.root.clone(), path: format!("{dir}{stem} (conflict){ext}") }
}

impl DriveStore for MemStore {
    fn list(&self, root: &Root) -> Result<Listing, StoreError> {
        let files = self
            .files
            .iter()
            .filter(|(s, _)| &s.root == root)
            .map(|(s, f)| File { path: s.path.clone().into_bytes(), version: Some(f.version), size: f.bytes.len() as u64, time: f.time, conflict: s.path.contains(" (conflict)") })
            .collect();
        let folders = self.folders.iter().filter(|s| &s.root == root).map(|s| s.path.clone().into_bytes()).collect();
        Ok(Listing { files, folders })
    }
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.check(format!("put {} on {base:?}", at.path), &at.root)?;
        let bytes = self.stages.get(&stage).cloned().ok_or_else(|| StoreError::Missing("staged bytes".into()))?;
        let head = self.files.get(at).map(|f| f.version);
        let to = if head.is_some() && head != base { conflict_spot(at) } else { at.clone() };
        Ok(self.write(&to, bytes))
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.check(format!("rename {} to {}", from.path, to.path), &to.root)?;
        let head = self.files.get(to).map(|f| f.version);
        let f = self.gone(from).ok_or_else(|| StoreError::Missing(from.path.clone()))?;
        let to = if head.is_some() && head != over { conflict_spot(to) } else { to.clone() };
        Ok(self.write(&to, f.bytes))
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot) -> Result<(), StoreError> {
        self.check(format!("rename folder {} to {}", from.path, to.path), &to.root)?;
        let inside: Vec<Spot> = self.files.keys().filter(|s| s.inside(from)).cloned().collect();
        for s in inside {
            if let Some(f) = self.gone(&s) {
                self.write(&s.moved(from, to), f.bytes);
            }
        }
        let dirs: Vec<Spot> = self.folders.iter().filter(|s| *s == from || s.inside(from)).cloned().collect();
        for d in dirs {
            self.folders.remove(&d);
            self.folders.insert(if d == *from { to.clone() } else { d.moved(from, to) });
        }
        Ok(())
    }
    fn copy(&mut self, from: &Spot, to: &Spot) -> Result<VersionId, StoreError> {
        self.check(format!("copy {} to {}", from.path, to.path), &to.root)?;
        let bytes = self.files.get(from).map(|f| f.bytes.clone()).ok_or_else(|| StoreError::Missing(from.path.clone()))?;
        let to = if self.files.contains_key(to) { conflict_spot(to) } else { to.clone() };
        Ok(self.write(&to, bytes))
    }
    fn delete(&mut self, at: &Spot, folder: bool) -> Result<(), StoreError> {
        self.check(format!("delete {}", at.path), &at.root)?;
        if folder {
            self.folders.remove(at);
            return Ok(());
        }
        self.gone(at).map(|_| ()).ok_or_else(|| StoreError::Missing(at.path.clone()))
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        self.check(format!("mkdir {}", at.path), &at.root)?;
        self.folders.insert(at.clone());
        Ok(())
    }
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError> {
        self.check(format!("restore {}", at.path), &at.root)?;
        let bytes = self
            .history
            .get(at)
            .and_then(|h| h.iter().find(|(v, _, _)| *v == version).map(|(_, _, b)| b.clone()))
            .ok_or_else(|| StoreError::Missing(at.path.clone()))?;
        Ok(self.write(at, bytes))
    }
}
