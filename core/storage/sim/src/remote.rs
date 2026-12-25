//! A device's copy of the person's own files: the real index rules of
//! storage-core (listing, merging, conflict names), with the client's commit
//! rules (core/storage/store/src/drive.rs: what a save, rename, folder
//! rename and deletion add to the index) mirrored here until the client runs
//! on the simulator's disk. The real mode (real.rs) holds the two together.
use crate::content::Content;
use commonty_drive::store::{DriveStore, Listing, Root, Spot, StageId, StoreError};
use commonty_drive::tree::File;
use commonty_drive::VersionId;
use commonty_storage_core::index::{compare_version, conflict_name, forget, listing, merge, Index, Version};
use std::collections::{BTreeMap, BTreeSet, HashMap};

fn copy_name(path: &[u8], device: String) -> String {
    String::from_utf8_lossy(&conflict_name(path, device.as_bytes())).into_owned()
}

#[derive(Clone, Debug, Default)]
pub struct Replica {
    pub index: Index,
    parents: BTreeSet<VersionId>,
    pub device: u64,
    seq: u64,
    pub now: u64,
    // raised whenever `index` changes
    gen: u64,
    // the listing of `index`, and the rows of it that are numbered, until it
    // next changes
    listed: std::cell::OnceCell<(Vec<commonty_storage_core::index::Entry>, HashMap<usize, String>)>,
}

impl Replica {
    pub fn new(device: u64) -> Replica {
        Replica { device, ..Default::default() }
    }

    fn range(&self, path: &[u8]) -> std::ops::Range<usize> {
        let v = &self.index.versions;
        let start = v.partition_point(|x| x.path.as_slice() < path);
        start..start + v[start..].partition_point(|x| x.path == path)
    }
    // the version holding a name, deleted ones last (client.rs head_of)
    fn head_of(&self, path: &[u8]) -> Option<&Version> {
        self.index.versions[self.range(path)]
            .iter()
            .filter(|v| !self.parents.contains(&v.id) && self.index.forgotten.binary_search(&v.id).is_err())
            .max_by_key(|v| (!v.deleted, v.time, v.id.device, v.id.seq))
    }
    fn live_head(&self, path: &[u8]) -> Option<VersionId> {
        self.head_of(path).filter(|v| !v.deleted).map(|v| v.id)
    }
    // a base counts only when it is a version of this very path
    fn based(&self, path: &[u8], base: Option<VersionId>) -> Option<VersionId> {
        base.filter(|b| self.index.versions[self.range(path)].iter().any(|v| v.id == *b))
    }
    fn add(&mut self, path: Vec<u8>, content: [u8; 32], size: u64, deleted: bool, parent: Option<VersionId>) -> VersionId {
        self.seq += 1;
        let v = Version { id: VersionId { device: self.device, seq: self.seq }, path, parent, content, size, time: self.now, deleted };
        let id = v.id;
        if let Some(p) = parent {
            self.parents.insert(p);
        }
        let at = self.index.versions.partition_point(|x| compare_version(x, &v) == std::cmp::Ordering::Less);
        self.index.versions.insert(at, v);
        self.changed();
        id
    }

    fn changed(&mut self) {
        self.gen += 1;
        self.listed.take();
    }

    /// Another copy's versions taken in: the real merge
    pub fn take_in(&mut self, other: &Index) {
        let merged = merge(&self.index, other);
        if merged.versions.len() != self.index.versions.len() || merged.forgotten.len() != self.index.forgotten.len() {
            self.parents.extend(merged.versions.iter().filter_map(|v| v.parent));
            self.index = merged;
            self.changed();
        }
    }

    /// Versions let go by history thinning: the core's forget
    pub fn forget(&mut self, ids: &[VersionId]) {
        self.index = forget(&self.index, ids);
        self.changed();
    }

    /// Every live file and folder entry: its shown name, its version, and
    /// whether it is a conflict copy
    pub fn rows(&self) -> impl Iterator<Item = (String, &Version, bool)> {
        let (entries, numbered) = self.listed.get_or_init(|| {
            let entries = listing(&self.index);
            let numbered = self.numbered(&entries);
            (entries, numbered)
        });
        entries.iter().enumerate().map(|(i, e)| {
            let v = &self.index.versions[e.at as usize];
            let shown = match numbered.get(&i) {
                Some(name) => name.clone(),
                None if e.conflict => copy_name(&v.path, format!("d{}", v.id.device)),
                None => String::from_utf8_lossy(&v.path).into_owned(),
            };
            (shown, v, e.conflict)
        })
    }

    // as the client names copies that would share a name (Client::list): in
    // listing order, the device's name, then with the version's number
    fn numbered(&self, entries: &[commonty_storage_core::index::Entry]) -> HashMap<usize, String> {
        let at = |i: usize| &self.index.versions[entries[i].at as usize];
        let mut taken: BTreeSet<String> = (0..entries.len()).filter(|&i| !entries[i].conflict).map(|i| String::from_utf8_lossy(&at(i).path).into_owned()).collect();
        let mut out = HashMap::new();
        for i in (0..entries.len()).filter(|&i| entries[i].conflict) {
            let v = at(i);
            let device = format!("d{}", v.id.device);
            let numbered = format!("{device} {}", v.id.seq);
            let name = [device, numbered.clone(), format!("{numbered} {:x}", v.id.device)]
                .into_iter()
                .map(|from| copy_name(&v.path, from))
                .find(|n| taken.insert(n.clone()))
                .unwrap_or_else(|| copy_name(&v.path, numbered));
            out.insert(i, name);
        }
        out
    }

    pub fn resolve(&self, name: &str) -> Option<&Version> {
        match self.head_of(name.as_bytes()) {
            Some(v) if !v.deleted => Some(v),
            // a conflict copy's own name
            _ if name.contains(" (conflict from ") => {
                let id = self.rows().find(|(n, _, _)| n == name)?.1.id;
                self.index.versions.iter().find(|v| v.id == id)
            }
            _ => None,
        }
    }

    fn standing_like(&self, path: &[u8], content: [u8; 32], parent: Option<VersionId>) -> Option<VersionId> {
        let all = &self.index.versions[self.range(path)];
        let gone = |id: &VersionId| self.index.forgotten.binary_search(id).is_ok();
        let mut like = all.iter().filter(|v| !v.deleted && v.content == content && v.parent == parent && !gone(&v.id)).peekable();
        like.peek()?;
        let made_from: BTreeMap<VersionId, Option<VersionId>> = all.iter().map(|v| (v.id, v.parent)).collect();
        let mut standing = BTreeSet::new();
        for head in all.iter().filter(|v| !v.deleted && !self.parents.contains(&v.id) && !gone(&v.id)) {
            let mut at = Some(head.id);
            while let Some(id) = at.filter(|id| standing.insert(*id)) {
                at = made_from.get(&id).copied().flatten();
            }
        }
        like.find(|v| standing.contains(&v.id)).map(|v| v.id)
    }

    pub fn save(&mut self, path: &str, content: Content, base: Option<VersionId>) -> VersionId {
        let p = path.as_bytes();
        let parent = self.based(p, base);
        let hash = content.hash();
        // the same bytes on the same base again: the version already there
        // one that still stands, itself or in what was made from it
        if let Some(v) = self.standing_like(p, hash, parent) {
            return v;
        }
        self.add(p.to_vec(), hash, content.len, false, parent)
    }

    fn rename_file(&mut self, from: &str, to: &str, over: Option<VersionId>) -> Result<VersionId, StoreError> {
        let src = self.resolve(from).ok_or_else(|| StoreError::Missing(from.into()))?.clone();
        let target = self.based(to.as_bytes(), over);
        if to.as_bytes() == src.path && target == Some(src.id) {
            return Ok(src.id);
        }
        let parent = target.filter(|t| *t != src.id).or(Some(src.id));
        self.add(src.path, [0; 32], 0, true, Some(src.id));
        Ok(self.add(to.as_bytes().to_vec(), src.content, src.size, false, parent))
    }

    // every live head under a folder, its own entry too
    fn under(&self, folder: &str) -> Vec<(Version, bool)> {
        let prefix = format!("{folder}/");
        self.rows().filter(|(_, v, _)| v.path.starts_with(prefix.as_bytes())).map(|(_, v, c)| (v.clone(), c)).collect()
    }

    // as Client::deleted: the newest of a name is a deletion of a version
    // that moved nowhere
    fn deleted(&self) -> Vec<(String, VersionId, Content)> {
        let versions = &self.index.versions;
        let moved: BTreeSet<VersionId> = versions.iter().filter(|v| !v.deleted).filter_map(|v| v.parent).collect();
        let mut out = Vec::new();
        let mut at = 0;
        while at < versions.len() {
            let path = &versions[at].path;
            at = self.range(path).end;
            if path.last() == Some(&b'/') {
                continue;
            }
            let Some(head) = self.head_of(path).filter(|h| h.deleted) else { continue };
            let was = versions[self.range(path)].iter().find(|v| Some(v.id) == head.parent && !v.deleted);
            if let Some(was) = was.filter(|w| !moved.contains(&w.id)) {
                if let Some(c) = Content::of_hash(&was.content) {
                    out.push((head.time, String::from_utf8_lossy(path).into_owned(), was.id, c));
                }
            }
        }
        // newest first, as the client lists it
        out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        out.into_iter().map(|(_, path, version, c)| (path, version, c)).collect()
    }

    pub fn list_files(&self) -> Listing {
        let mut out = Listing::default();
        for (name, v, conflict) in self.rows() {
            if v.path.last() == Some(&b'/') {
                if !conflict {
                    out.folders.push(v.path[..v.path.len() - 1].to_vec());
                }
            } else {
                out.files.push(File { path: name.into_bytes(), version: Some(v.id), size: v.size, time: v.time, conflict });
            }
        }
        out
    }
}

/// How the next calls fail
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trouble {
    #[default]
    None,
    /// calls from this one on are not made ("not now")
    Down(u32),
    /// this call lands but its answer is lost
    Lost(u32),
}

impl Trouble {
    /// Whether to refuse this call before it, and whether to lose its answer
    pub fn call(&mut self) -> (bool, bool) {
        let out = match *self {
            Trouble::None => (false, false),
            Trouble::Down(0) => (true, false),
            Trouble::Lost(0) => (false, true),
            _ => (false, false),
        };
        match self {
            Trouble::Down(n) | Trouble::Lost(n) if *n > 0 => *n -= 1,
            Trouble::Lost(_) => *self = Trouble::None,
            _ => {}
        }
        out
    }
}

/// A device's own files, whichever way they are kept: the index alone (fast)
/// or the real client (real.rs)
pub trait Files {
    fn with_store(&mut self, staged: &HashMap<StageId, Content>, f: &mut dyn FnMut(&mut dyn DriveStore));
    fn listing(&self) -> Listing;
    fn content(&self, version: VersionId) -> Option<Content>;
    /// Every file and conflict copy: its shown name and what it holds
    fn files(&self) -> Vec<(String, Content, bool)>;
    fn read(&self, path: &str) -> Option<Content>;
    fn set_time(&mut self, now: u64);
    /// Whether any version, current or past, holds this content
    fn holds(&self, content: Content) -> bool;
    /// Trash: each deleted file's name, and the version and content a
    /// restore brings back
    fn trash(&self) -> Vec<(String, VersionId, Content)>;
    /// Raised whenever what is stored may have changed: what was read at
    /// the same number still holds
    fn generation(&self) -> u64;
    /// The index, where devices can sync through the boxes
    fn replica(&mut self) -> Option<&mut Replica>;
    /// Where there is no index to merge: what this device holds to the
    /// boxes, and theirs from them, as it does it itself
    fn sync(&mut self) {}
    /// The client's own look over its boxes, rebuilding what is missing or
    /// bad. True if nothing is left to do
    fn repair(&mut self) -> bool {
        true
    }
    /// The client's own thinning of history
    fn thin(&mut self) {}
}

impl Files for Replica {
    fn with_store(&mut self, staged: &HashMap<StageId, Content>, f: &mut dyn FnMut(&mut dyn DriveStore)) {
        f(&mut Own { replica: self, staged })
    }
    fn listing(&self) -> Listing {
        self.list_files()
    }
    fn content(&self, version: VersionId) -> Option<Content> {
        self.index.versions.iter().find(|v| v.id == version).and_then(|v| Content::of_hash(&v.content))
    }
    fn files(&self) -> Vec<(String, Content, bool)> {
        self.rows().filter(|(_, v, _)| v.path.last() != Some(&b'/')).filter_map(|(n, v, c)| Some((n, Content::of_hash(&v.content)?, c))).collect()
    }
    fn read(&self, path: &str) -> Option<Content> {
        self.resolve(path).and_then(|v| Content::of_hash(&v.content))
    }
    fn set_time(&mut self, now: u64) {
        self.now = now;
    }
    fn holds(&self, content: Content) -> bool {
        let hash = content.hash();
        self.index.versions.iter().any(|v| v.content == hash)
    }
    fn trash(&self) -> Vec<(String, VersionId, Content)> {
        self.deleted()
    }
    fn generation(&self) -> u64 {
        self.gen
    }
    fn replica(&mut self) -> Option<&mut Replica> {
        Some(self)
    }
}

/// Any store with faults in front of it: calls refused from one on, or one
/// whose answer is lost after it landed
pub struct Faulty<'a, S: ?Sized> {
    pub inner: &'a mut S,
    pub trouble: &'a mut Trouble,
    pub lost: &'a mut u64,
}

impl<S: DriveStore + ?Sized> Faulty<'_, S> {
    fn call<T>(&mut self, f: impl FnOnce(&mut S) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let (down, lost) = self.trouble.call();
        if down {
            return Err(StoreError::Later("offline".into()));
        }
        let r = f(self.inner);
        if lost {
            *self.lost += 1;
            return Err(StoreError::Later("the answer was lost".into()));
        }
        r
    }
}

impl<S: DriveStore + ?Sized> DriveStore for Faulty<'_, S> {
    fn list(&self, root: &Root) -> Result<Listing, StoreError> {
        self.inner.list(root)
    }
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.call(|s| s.put_on(at, stage, base))
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.call(|s| s.rename(from, to, over))
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot) -> Result<(), StoreError> {
        self.call(|s| s.rename_folder(from, to))
    }
    fn copy(&mut self, from: &Spot, to: &Spot) -> Result<VersionId, StoreError> {
        self.call(|s| s.copy(from, to))
    }
    fn delete(&mut self, at: &Spot, folder: bool) -> Result<(), StoreError> {
        self.call(|s| s.delete(at, folder))
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        self.call(|s| s.make_folder(at))
    }
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError> {
        self.call(|s| s.restore(at, version))
    }
}

struct Own<'a> {
    replica: &'a mut Replica,
    staged: &'a HashMap<StageId, Content>,
}

fn path(at: &Spot) -> Result<&str, StoreError> {
    match at.root {
        Root::Own => Ok(&at.path),
        Root::Space(_) => Err(StoreError::Later("a space's files commit through its own storage".into())),
    }
}

impl DriveStore for Own<'_> {
    fn list(&self, _root: &Root) -> Result<Listing, StoreError> {
        Ok(self.replica.list_files())
    }
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        let p = path(at)?;
        let c = *self.staged.get(&stage).ok_or_else(|| StoreError::Missing("staged bytes".into()))?;
        Ok(self.replica.save(p, c, base))
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>) -> Result<VersionId, StoreError> {
        let (from, to) = (path(from)?, path(to)?);
        self.replica.rename_file(from, to, over)
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot) -> Result<(), StoreError> {
        let (from, to) = (path(from)?, path(to)?);
        let r = &mut *self.replica;
            let moving = r.under(from);
            if moving.is_empty() {
                return Err(StoreError::Missing(from.into()));
            }
            let plan: Vec<_> = moving
                .into_iter()
                .map(|(v, conflict)| {
                    let new = [to.as_bytes(), &v.path[from.len()..]].concat();
                    let over = if conflict { None } else { r.live_head(&new) };
                    (v, new, over)
                })
                .collect();
            for (v, new, over) in plan {
                r.add(v.path.clone(), [0; 32], 0, true, Some(v.id));
                r.add(new, v.content, v.size, false, over.or(Some(v.id)));
            }
            Ok(())
    }
    fn copy(&mut self, from: &Spot, to: &Spot) -> Result<VersionId, StoreError> {
        let (from, to) = (path(from)?, path(to)?);
        let r = &mut *self.replica;
            let v = r.resolve(from).ok_or_else(|| StoreError::Missing(from.into()))?;
            let c = Content::of_hash(&v.content).ok_or_else(|| StoreError::Missing(from.into()))?;
            Ok(r.save(to, c, None))
    }
    fn delete(&mut self, at: &Spot, folder: bool) -> Result<(), StoreError> {
        let p = path(at)?;
        let r = &mut *self.replica;
            if folder {
                let going = r.under(p);
                if going.is_empty() {
                    return Err(StoreError::Missing(p.into()));
                }
                for (v, _) in going {
                    r.add(v.path.clone(), [0; 32], 0, true, Some(v.id));
                }
            } else {
                let v = r.resolve(p).ok_or_else(|| StoreError::Missing(p.into()))?;
                let (path, id) = (v.path.clone(), v.id);
                r.add(path, [0; 32], 0, true, Some(id));
            }
            Ok(())
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        let p = path(at)?;
        let r = &mut *self.replica;
            if r.live_head(p.as_bytes()).is_some() {
                return Err(StoreError::Refused(format!("a file is named {p:?}")));
            }
            let entry = format!("{p}/");
            if r.live_head(entry.as_bytes()).is_none() {
                let parent = r.head_of(entry.as_bytes()).map(|v| v.id);
                r.add(entry.into_bytes(), [0; 32], 0, false, parent);
            }
            Ok(())
    }
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError> {
        let p = path(at)?;
        let r = &mut *self.replica;
            let v = r.index.versions.iter().find(|v| v.id == version).ok_or_else(|| StoreError::Missing(p.into()))?;
            let (content, size) = (v.content, v.size);
            let parent = r.head_of(p.as_bytes()).map(|v| v.id);
            Ok(r.add(p.as_bytes().to_vec(), content, size, false, parent))
    }
}
