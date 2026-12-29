//! What the drive asks of storage (files-drive.md, What storage needs for
//! it), as a small trait: the app's implementation wraps the storage
//! client; `MemStore` is an in-memory one with storage's rules, for tests.
use crate::tree::File;
use commonty_storage_core::index::VersionId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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
    /// not the version the call was planned on any more: nothing was done,
    /// and the change is planned again on the next listing
    Changed(String),
    /// the answer never came: made or not, and if it was, this is what it
    /// made. The next listing shows which. (`Later` was never made)
    Unsure(String, Made),
}

// a version as it is written down (quit.rs): its two numbers
pub(crate) mod number {
    use super::VersionId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &VersionId, s: S) -> Result<S::Ok, S::Error> {
        (v.device, v.seq).serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<VersionId, D::Error> {
        let (device, seq) = Deserialize::deserialize(d)?;
        Ok(VersionId { device, seq })
    }
}
pub(crate) mod number_or_none {
    use super::VersionId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &Option<VersionId>, s: S) -> Result<S::Ok, S::Error> {
        v.map(|v| (v.device, v.seq)).serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<VersionId>, D::Error> {
        let v: Option<(u64, u64)> = Deserialize::deserialize(d)?;
        Ok(v.map(|(device, seq)| VersionId { device, seq }))
    }
}

/// What one call came to: the file version it made, and what a folder's
/// rename moved
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    #[serde(with = "number_or_none")]
    pub version: Option<VersionId>,
    pub moved: Vec<Moved>,
}

impl From<VersionId> for Made {
    fn from(v: VersionId) -> Made {
        Made { version: Some(v), moved: vec![] }
    }
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Later(e) | StoreError::Refused(e) | StoreError::Missing(e) | StoreError::Changed(e) | StoreError::Unsure(e, _) => f.write_str(e),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub files: Vec<File>,
    pub folders: Vec<Vec<u8>>,
}

/// A file in a folder when its rename was planned (its stored path)
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Held {
    pub path: String,
    #[serde(with = "number_or_none")]
    pub version: Option<VersionId>,
}

/// A file a folder's rename moved, and its versions before and after
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub from: Spot,
    #[serde(with = "number")]
    pub was: VersionId,
    pub to: Spot,
    #[serde(with = "number")]
    pub now: VersionId,
}

/// A version this device made, as `DriveStore::made_since` tells of it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub version: VersionId,
    pub parent: Option<VersionId>,
    pub path: String,
    pub deleted: bool,
}

/// Every call that takes something away names the version it was planned
/// on, and does nothing (`Changed`) when storage holds another by then;
/// every call that puts something where another file is, not the one it
/// names, puts it beside. A version of None: the listing had none to give
pub trait DriveStore {
    fn list(&self, root: &Root) -> Result<Listing, StoreError>;
    /// A save on top of `base`, the version the edit began from (None: no
    /// file was there). If the path moved on since, storage keeps the new
    /// bytes beside it as a conflict: nothing is overwritten unseen
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError>;
    /// Renamed or moved as one change, history following; `over`: the
    /// version of the file it replaces at `to` (another one there is kept,
    /// the renamed file beside it); `base`: the version renamed
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError>;
    /// A folder and everything in it renamed in one commit, if it holds
    /// exactly `holds`; a file already at a new name is kept beside
    fn rename_folder(&mut self, from: &Spot, to: &Spot, holds: &[Held]) -> Result<Vec<Moved>, StoreError>;
    /// The same bytes under a second name (no bytes copied within one
    /// store); across stores, read and put
    fn copy(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError>;
    /// A file deleted, kept in history and restorable
    fn delete(&mut self, at: &Spot, base: Option<VersionId>) -> Result<(), StoreError>;
    /// A folder's own entry deleted, never what is in it: each file goes by
    /// its own deletion, so one that arrived since stays
    fn delete_folder(&mut self, at: &Spot) -> Result<(), StoreError>;
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError>;
    /// A deleted file back as it was at `version`, beside a file there now
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError>;
    /// A save kept over a quit, which may have made `made` before it: that
    /// version where it holds these very bytes, else saved as `put_on` does
    fn put_again(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>, _made: VersionId) -> Result<VersionId, StoreError> {
        self.put_on(at, stage, base)
    }
    /// The version the next call here makes, where this device numbers them
    fn next_version(&self) -> Option<VersionId> {
        None
    }
    /// What the calls from `from` on made here, before `to` (None: up to now)
    fn made_since(&self, _from: VersionId, _to: Option<VersionId>) -> Vec<Step> {
        vec![]
    }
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
    pub stages: BTreeMap<StageId, Vec<u8>>,
    /// roots whose writes the edge refuses
    pub refuse: BTreeSet<Root>,
    /// roots that cannot be reached now (a space's boxes away)
    pub away: BTreeSet<Root>,
    pub down: bool,
    /// staged bytes that cannot be read now
    pub stages_later: bool,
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
            return Err(StoreError::Later("offline".into()));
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
    // where a file on `over` lands: beside another version there
    fn land(&self, at: &Spot, over: Option<VersionId>) -> Spot {
        match self.files.get(at) {
            Some(f) if Some(f.version) != over => conflict_spot(&self.files, at),
            _ => at.clone(),
        }
    }
    // the file still at the version a call was planned on
    fn held(&self, at: &Spot, base: Option<VersionId>) -> Result<(), StoreError> {
        let f = self.files.get(at).ok_or_else(|| StoreError::Missing(at.path.clone()))?;
        if base.is_some() && base != Some(f.version) {
            return Err(StoreError::Changed(at.path.clone()));
        }
        Ok(())
    }
    pub fn deletions(&self) -> usize {
        self.calls.iter().filter(|c| c.starts_with("delete")).count()
    }
}

// "report.pdf" -> "report (conflict).pdf", as storage names the second head,
// and on to a name with nothing there
fn conflict_spot(files: &BTreeMap<Spot, MemFile>, at: &Spot) -> Spot {
    let (dir, name) = match at.path.rsplit_once('/') {
        Some((d, n)) => (format!("{d}/"), n.to_string()),
        None => (String::new(), at.path.clone()),
    };
    let (stem, ext) = crate::names::split_ext(&name);
    (1..)
        .map(|n| if n == 1 { format!("{dir}{stem} (conflict){ext}") } else { format!("{dir}{stem} (conflict {n}){ext}") })
        .map(|path| Spot { root: at.root.clone(), path })
        .find(|s| !files.contains_key(s))
        .expect("names without end")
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
        if self.stages_later {
            return Err(StoreError::Later("staged bytes".into()));
        }
        let bytes = self.stages.get(&stage).cloned().ok_or_else(|| StoreError::Missing("staged bytes".into()))?;
        let to = self.land(at, base);
        Ok(self.write(&to, bytes))
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.check(format!("rename {} to {}", from.path, to.path), &to.root)?;
        self.held(from, base)?;
        let f = self.gone(from).ok_or_else(|| StoreError::Missing(from.path.clone()))?;
        let to = self.land(to, over);
        Ok(self.write(&to, f.bytes))
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot, holds: &[Held]) -> Result<Vec<Moved>, StoreError> {
        self.check(format!("rename folder {} to {}", from.path, to.path), &to.root)?;
        let now: Vec<Held> = self.files.iter().filter(|(s, _)| s.inside(from)).map(|(s, f)| Held { path: s.path.clone(), version: Some(f.version) }).collect();
        if now != holds {
            return Err(StoreError::Changed(from.path.clone()));
        }
        let mut moved = Vec::new();
        for h in now {
            let s = Spot { root: from.root.clone(), path: h.path };
            if let Some(f) = self.gone(&s) {
                let to = self.land(&s.moved(from, to), None);
                moved.push(Moved { from: s, was: f.version, now: self.write(&to, f.bytes), to });
            }
        }
        let dirs: Vec<Spot> = self.folders.iter().filter(|s| *s == from || s.inside(from)).cloned().collect();
        for d in dirs {
            self.folders.remove(&d);
            self.folders.insert(if d == *from { to.clone() } else { d.moved(from, to) });
        }
        Ok(moved)
    }
    fn copy(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.check(format!("copy {} to {}", from.path, to.path), &to.root)?;
        self.held(from, base)?;
        let bytes = self.files.get(from).map(|f| f.bytes.clone()).ok_or_else(|| StoreError::Missing(from.path.clone()))?;
        let to = self.land(to, over);
        Ok(self.write(&to, bytes))
    }
    fn delete(&mut self, at: &Spot, base: Option<VersionId>) -> Result<(), StoreError> {
        self.check(format!("delete {}", at.path), &at.root)?;
        self.held(at, base)?;
        self.gone(at).map(|_| ()).ok_or_else(|| StoreError::Missing(at.path.clone()))
    }
    fn delete_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        self.check(format!("delete {}", at.path), &at.root)?;
        self.folders.remove(at);
        Ok(())
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        self.check(format!("mkdir {}", at.path), &at.root)?;
        if self.files.contains_key(at) {
            return Err(StoreError::Changed(at.path.clone()));
        }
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
        let to = self.land(at, None);
        Ok(self.write(&to, bytes))
    }
}
