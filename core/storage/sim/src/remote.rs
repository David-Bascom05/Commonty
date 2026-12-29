//! A device's copy of the person's own files: the real index rules of
//! storage-core (listing, merging, conflict names), with the client's commit
//! rules (core/storage/store/src/seen.rs and drive.rs: what a save, rename, folder
//! rename and deletion add to the index) mirrored here until the client runs
//! on the simulator's disk. The real mode (real.rs) holds the two together.
use crate::content::Content;
use commonty_drive::store::{DriveStore, Held, Listing, Made, Moved, Root, Spot, StageId, Step, StoreError};
use commonty_drive::tree::File;
use commonty_drive::VersionId;
use commonty_storage_core::index::{compare_version, conflict_name, forget, listing, merge, Index, Version};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub struct Replica {
    pub index: Index,
    parents: BTreeSet<VersionId>,
    pub device: u64,
    seq: u64,
    pub now: u64,
    // the listing of `index` by name, until it next changes
    listed: std::cell::OnceCell<Vec<(String, usize, bool)>>,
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
        let v = Version { id: VersionId { device: self.device, seq: self.seq }, time: if deleted { self.now } else { self.time_on(&path, parent) }, path, parent, content, size, deleted };
        let id = v.id;
        if let Some(p) = parent {
            self.parents.insert(p);
        }
        let at = self.index.versions.partition_point(|x| compare_version(x, &v) == std::cmp::Ordering::Less);
        self.index.versions.insert(at, v);
        self.listed.take();
        id
    }

    /// Another copy's versions taken in: the real merge
    pub fn take_in(&mut self, other: &Index) {
        let merged = merge(&self.index, other);
        if merged.versions.len() != self.index.versions.len() || merged.forgotten.len() != self.index.forgotten.len() {
            self.parents.extend(merged.versions.iter().filter_map(|v| v.parent));
            self.index = merged;
            self.listed.take();
        }
    }

    /// Versions let go by history thinning: the core's forget
    pub fn forget(&mut self, ids: &[VersionId]) {
        self.index = forget(&self.index, ids);
        self.listed.take();
    }

    /// Every live file and folder entry: its shown name, its version, and
    /// whether it is a conflict copy
    pub fn rows(&self) -> impl Iterator<Item = (String, &Version, bool)> {
        self.listed.get_or_init(|| self.named()).iter().map(|(n, at, c)| (n.clone(), &self.index.versions[*at], *c))
    }

    // each under a name of its own (client.rs named): a second copy from one
    // device has its version's number too
    fn named(&self) -> Vec<(String, usize, bool)> {
        let rows: Vec<(usize, bool)> = listing(&self.index).iter().map(|e| (e.at as usize, e.conflict)).collect();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        let path = |at: usize| &self.index.versions[at].path;
        let mut taken: BTreeSet<String> = rows.iter().filter(|r| !r.1).map(|r| text(path(r.0))).collect();
        rows.iter()
            .map(|&(at, conflict)| {
                if !conflict {
                    return (text(path(at)), at, conflict);
                }
                let id = self.index.versions[at].id;
                let (one, two) = (format!("d{}", id.device), format!("d{} {}", id.device, id.seq));
                let mut names = [one, two.clone()].into_iter().map(|from| text(&conflict_name(path(at), from.as_bytes())));
                let name = names.find(|n| taken.insert(n.clone())).unwrap_or_else(|| text(&conflict_name(path(at), two.as_bytes())));
                (name, at, conflict)
            })
            .collect()
    }

    // every live head at a path, the one holding the name first
    fn live_at(&self, path: &[u8]) -> Vec<&Version> {
        let mut live: Vec<&Version> = self.index.versions[self.range(path)]
            .iter()
            .filter(|v| !v.deleted && !self.parents.contains(&v.id) && self.index.forgotten.binary_search(&v.id).is_err())
            .collect();
        if let Some(w) = (0..live.len()).max_by_key(|i| (live[*i].time, live[*i].id)) {
            live[..=w].rotate_right(1);
        }
        live
    }

    // the file a call means, by the version it was planned on (client's
    // seen.rs as_seen)
    fn meant(&self, name: &str, base: Option<VersionId>) -> Result<Version, StoreError> {
        let missing = || StoreError::Missing(name.into());
        let here = self.resolve(name);
        let Some(b) = base else { return here.cloned().ok_or_else(missing) };
        if let Some(v) = here.filter(|v| v.id == b) {
            return Ok(v.clone());
        }
        let there = self.index.versions.iter().find(|v| v.id == b && !v.deleted && !self.parents.contains(&b));
        there.cloned().ok_or_else(|| if here.is_some() { StoreError::Changed(name.into()) } else { missing() })
    }

    // the save made last has the name (client's time_on)
    fn time_on(&self, path: &[u8], parent: Option<VersionId>) -> u64 {
        self.live_at(path).iter().filter(|v| Some(v.id) != parent).map(|v| v.time + 1).fold(self.now, u64::max)
    }

    // a change on a conflict copy under its listed name: first a file of
    // that name (client's seen.rs under_its_name)
    fn copy_named(&mut self, name: &str, base: Option<VersionId>) -> Option<VersionId> {
        let b = base?;
        if self.live_head(name.as_bytes()).is_some() {
            return base;
        }
        match self.meant(name, Some(b)) {
            Ok(v) if v.path != name.as_bytes() => self.rename_version(v, name, None).ok(),
            _ => base,
        }
    }

    // what became of a version (client's seen.rs became)
    pub fn became(&self, was: VersionId) -> Option<VersionId> {
        let all = &self.index.versions;
        let mut v = all.iter().find(|v| v.id == was)?;
        for _ in 0..all.len() {
            if !self.parents.contains(&v.id) {
                return (!v.deleted && self.index.forgotten.binary_search(&v.id).is_err()).then_some(v.id);
            }
            let (removed, saved): (Vec<&Version>, Vec<&Version>) = all.iter().filter(|c| c.parent == Some(v.id) && c.path == v.path).partition(|c| c.deleted);
            v = match (saved.len(), removed.len()) {
                (1, 0) => saved[0],
                (0, 1) => {
                    let next = VersionId { device: removed[0].id.device, seq: removed[0].id.seq + 1 };
                    all.iter().find(|n| n.id == next && !n.deleted && n.content == v.content && n.path != v.path)?
                }
                _ => return None,
            };
        }
        None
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

    pub fn save(&mut self, path: &str, content: Content, base: Option<VersionId>) -> VersionId {
        let p = path.as_bytes();
        let parent = self.based(p, base);
        let hash = content.hash();
        self.add(p.to_vec(), hash, content.len, false, parent)
    }

    fn rename_version(&mut self, src: Version, to: &str, over: Option<VersionId>) -> Result<VersionId, StoreError> {
        let target = self.based(to.as_bytes(), over);
        if to.as_bytes() == src.path && target == Some(src.id) {
            return Ok(src.id);
        }
        let parent = target.filter(|t| *t != src.id).or(Some(src.id));
        self.add(src.path, [0; 32], 0, true, Some(src.id));
        Ok(self.add(to.as_bytes().to_vec(), src.content, src.size, false, parent))
    }

    // every live head under a folder, its own entry too, by its listed name
    fn under(&self, folder: &str) -> Vec<(String, Version, bool)> {
        let prefix = format!("{folder}/");
        self.rows().filter(|(_, v, _)| v.path.starts_with(prefix.as_bytes())).map(|(n, v, c)| (n, v.clone(), c)).collect()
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
    /// the program stops at this call: before it is sent, once it was made,
    /// or as it was sent and never arrived
    Quit(u32, Stop),
    /// it has stopped: nothing is made or written down any more
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Before,
    Made,
    OnItsWay,
}

/// What becomes of one call
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Made,
    Refused,
    /// made, its answer lost
    Lost,
    /// sent and not made
    Dropped,
}

impl Trouble {
    pub fn call(now: &Cell<Trouble>) -> Fate {
        let (fate, next) = match now.get() {
            Trouble::None => (Fate::Made, Trouble::None),
            Trouble::Down(0) => (Fate::Refused, Trouble::Down(0)),
            Trouble::Down(n) => (Fate::Made, Trouble::Down(n - 1)),
            Trouble::Lost(0) => (Fate::Lost, Trouble::None),
            Trouble::Lost(n) => (Fate::Made, Trouble::Lost(n - 1)),
            Trouble::Quit(0, Stop::Before) | Trouble::Gone => (Fate::Refused, Trouble::Gone),
            Trouble::Quit(0, Stop::Made) => (Fate::Lost, now.get()),
            Trouble::Quit(0, Stop::OnItsWay) => (Fate::Dropped, now.get()),
            Trouble::Quit(n, how) => (Fate::Made, Trouble::Quit(n - 1, how)),
        };
        now.set(next);
        fate
    }
    /// The call is over: a program that stops at it is gone from here on
    pub fn over(now: &Cell<Trouble>) {
        if matches!(now.get(), Trouble::Quit(0, Stop::Made | Stop::OnItsWay)) {
            now.set(Trouble::Gone);
        }
    }
}

/// A device's own files, whichever way they are kept: the index alone (fast)
/// or the real client (real.rs)
pub trait Files {
    fn with_store(&mut self, staged: &BTreeMap<StageId, Content>, f: &mut dyn FnMut(&mut dyn DriveStore));
    fn listing(&self) -> Listing;
    fn content(&self, version: VersionId) -> Option<Content>;
    /// Every file and conflict copy: its shown name and what it holds
    fn files(&self) -> Vec<(String, Content, bool)>;
    fn read(&self, path: &str) -> Option<Content>;
    fn set_time(&mut self, now: u64);
    /// The index, where devices can sync through the boxes
    fn replica(&mut self) -> Option<&mut Replica>;
    fn follow(&self, version: VersionId) -> Option<VersionId>;
}

impl Files for Replica {
    fn with_store(&mut self, staged: &BTreeMap<StageId, Content>, f: &mut dyn FnMut(&mut dyn DriveStore)) {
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
    fn replica(&mut self) -> Option<&mut Replica> {
        Some(self)
    }
    fn follow(&self, version: VersionId) -> Option<VersionId> {
        self.became(version)
    }
}

/// Any store with faults in front of it: calls refused from one on, or one
/// whose answer is lost after it landed
pub struct Faulty<'a, S: ?Sized> {
    pub inner: &'a mut S,
    pub trouble: &'a Cell<Trouble>,
    pub lost: &'a mut u64,
}

impl<S: DriveStore + ?Sized> Faulty<'_, S> {
    fn call<T: Answer>(&mut self, f: impl FnOnce(&mut S) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let fate = Trouble::call(self.trouble);
        // the person's own index is on this device: a call is made or it is not
        if matches!(fate, Fate::Refused | Fate::Dropped) {
            Trouble::over(self.trouble);
            return Err(StoreError::Later("offline".into()));
        }
        let r = f(self.inner);
        Trouble::over(self.trouble);
        if fate == Fate::Lost {
            *self.lost += 1;
            return Err(match r {
                Ok(t) => StoreError::Unsure("the answer was lost".into(), t.made()),
                Err(e) => e,
            });
        }
        r
    }
}

/// What an answer says was made
trait Answer {
    fn made(self) -> Made;
}
impl Answer for VersionId {
    fn made(self) -> Made {
        self.into()
    }
}
impl Answer for () {
    fn made(self) -> Made {
        Made::default()
    }
}
impl Answer for Vec<Moved> {
    fn made(self) -> Made {
        Made { version: None, moved: self }
    }
}

impl<S: DriveStore + ?Sized> DriveStore for Faulty<'_, S> {
    fn list(&self, root: &Root) -> Result<Listing, StoreError> {
        self.inner.list(root)
    }
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.call(|s| s.put_on(at, stage, base))
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.call(|s| s.rename(from, to, over, base))
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot, holds: &[Held]) -> Result<Vec<Moved>, StoreError> {
        self.call(|s| s.rename_folder(from, to, holds))
    }
    fn copy(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.call(|s| s.copy(from, to, over, base))
    }
    fn delete(&mut self, at: &Spot, base: Option<VersionId>) -> Result<(), StoreError> {
        self.call(|s| s.delete(at, base))
    }
    fn delete_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        self.call(|s| s.delete_folder(at))
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        self.call(|s| s.make_folder(at))
    }
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError> {
        self.call(|s| s.restore(at, version))
    }
    fn put_again(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>, made: VersionId) -> Result<VersionId, StoreError> {
        self.call(|s| s.put_again(at, stage, base, made))
    }
    fn next_version(&self) -> Option<VersionId> {
        self.inner.next_version()
    }
    fn made_since(&self, from: VersionId, to: Option<VersionId>) -> Vec<Step> {
        self.inner.made_since(from, to)
    }
}

struct Own<'a> {
    replica: &'a mut Replica,
    staged: &'a BTreeMap<StageId, Content>,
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
        let base = self.replica.copy_named(p, base);
        Ok(self.replica.save(p, c, base))
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        let (from, to) = (path(from)?, path(to)?);
        let src = self.replica.meant(from, base)?;
        let over = if from == to { over } else { self.replica.copy_named(to, over) };
        self.replica.rename_version(src, to, over)
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot, holds: &[Held]) -> Result<Vec<Moved>, StoreError> {
        let (from, to) = (path(from)?, path(to)?);
        let r = &mut *self.replica;
        let moving = r.under(from);
        let entry = |v: &Version| v.path.last() == Some(&b'/');
        let mut now: Vec<VersionId> = moving.iter().filter(|(_, v, _)| !entry(v)).map(|(_, v, _)| v.id).collect();
        let mut want: Vec<VersionId> = holds.iter().filter_map(|h| h.version).collect();
        now.sort_unstable();
        want.sort_unstable();
        if now != want {
            return Err(StoreError::Changed(from.into()));
        }
        if moving.is_empty() {
            return Err(StoreError::Missing(from.into()));
        }
        let mut files = Vec::new();
        // the copies first: of one time, the later added has the name
        let mut moving = moving;
        moving.sort_by_key(|(_, _, conflict)| !conflict);
        let plan: Vec<_> = moving.into_iter().map(|(was, v, conflict)| {
            let new = [to.as_bytes(), &v.path[from.len()..]].concat();
            let parent = if entry(&v) && !conflict { r.live_head(&new).unwrap_or(v.id) } else { v.id };
            (was, v, new, parent)
        }).collect();
        for (was, v, new, parent) in plan {
            r.add(v.path.clone(), [0; 32], 0, true, Some(v.id));
            let id = r.add(new, v.content, v.size, false, Some(parent));
            if !entry(&v) {
                files.push((was, v.id, id));
            }
        }
        let named: std::collections::BTreeMap<VersionId, String> = r.under(to).into_iter().map(|(n, v, _)| (v.id, n)).collect();
        Ok(files.into_iter().map(|(from, was, now)| Moved { from: Spot::own(&from), was, to: Spot::own(&named[&now]), now }).collect())
    }
    fn copy(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        let (from, to) = (path(from)?, path(to)?);
        let r = &mut *self.replica;
        let v = r.meant(from, base)?;
        let c = Content::of_hash(&v.content).ok_or_else(|| StoreError::Missing(from.into()))?;
        let over = r.copy_named(to, over);
        Ok(r.save(to, c, over))
    }
    fn delete(&mut self, at: &Spot, base: Option<VersionId>) -> Result<(), StoreError> {
        let p = path(at)?;
        let r = &mut *self.replica;
        let v = r.meant(p, base)?;
        r.add(v.path, [0; 32], 0, true, Some(v.id));
        Ok(())
    }
    fn delete_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        let entry = format!("{}/", path(at)?);
        let r = &mut *self.replica;
        let live: Vec<VersionId> = r.live_at(entry.as_bytes()).iter().map(|v| v.id).collect();
        for id in live {
            r.add(entry.clone().into_bytes(), [0; 32], 0, true, Some(id));
        }
        Ok(())
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        let p = path(at)?;
        let r = &mut *self.replica;
        if r.live_head(p.as_bytes()).is_some() {
            return Err(StoreError::Changed(p.into()));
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
        let v = r.index.versions.iter().find(|v| v.id == version && !v.deleted).cloned().ok_or_else(|| StoreError::Missing(p.into()))?;
        // the file it was, beside one that has its name now (client's
        // drive.rs restore_beside); which has the name goes by their times
        let now = r.now;
        r.now = match r.head_of(&v.path).filter(|h| !h.deleted) {
            Some(h) if h.time == v.time => if v.id > h.id { v.time + 1 } else { v.time.saturating_sub(1) },
            Some(_) => v.time,
            None => now,
        };
        let back = r.add(v.path, v.content, v.size, false, Some(version));
        r.now = now;
        Ok(back)
    }
    fn put_again(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>, made: VersionId) -> Result<VersionId, StoreError> {
        let c = self.staged.get(&stage).ok_or_else(|| StoreError::Missing("staged bytes".into()))?;
        if self.replica.index.versions.iter().any(|v| v.id == made && !v.deleted && v.content == c.hash()) {
            return Ok(made);
        }
        self.put_on(at, stage, base)
    }
    fn next_version(&self) -> Option<VersionId> {
        Some(VersionId { device: self.replica.device, seq: self.replica.seq + 1 })
    }
    fn made_since(&self, from: VersionId, to: Option<VersionId>) -> Vec<Step> {
        let end = to.map_or(u64::MAX, |t| t.seq);
        let mut made: Vec<Step> = self.replica.index.versions.iter().filter(|v| v.id.device == from.device && (from.seq..end).contains(&v.id.seq))
            .map(|v| Step { version: v.id, parent: v.parent, path: String::from_utf8_lossy(&v.path).into_owned(), deleted: v.deleted })
            .collect();
        made.sort_by_key(|s| s.version.seq);
        made
    }
}
