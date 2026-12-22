//! What the drive needs of storage (docs/design/files-drive.md, What storage
//! needs for it): renames and moves as one change, saves on top of a known
//! version, empty folders, and big saves staged while the client is out.
//!
//! Everything here is made of the core's versions as they are (index.rs): a
//! rename is a deletion at the old path and a version at the new one naming
//! the same manifest, written in one log record; a folder's own entry is a
//! version at its path with a slash after it. Listing, merging and conflicts
//! stay the core's.
use super::*;
use crate::staging;

/// What a new version replaces: the path's head now, or the version an edit
/// was based on (None: the editor saw no file there)
#[derive(Clone, Copy, Debug)]
pub(super) enum Base {
    Head,
    On(Option<VersionId>),
    /// a staged save taken in after a quit, maybe the second time: the same
    /// bytes this device saved on the same base are that save
    Again(Option<VersionId>),
}

// a folder's own entry: its path with a slash after it, so it never shares
// a path with a file and plain listings pass it over
pub(super) fn is_folder_entry(path: &[u8]) -> bool {
    path.last() == Some(&b'/')
}

/// A name the drive may show and write: parts between single slashes, none
/// empty, `.` or `..`, and no backslash or NUL (files-drive.md, Names across
/// systems: a hostile member of a shared space cannot plant a path that
/// climbs out of the folder)
pub fn safe_name(path: &[u8]) -> bool {
    !path.is_empty()
        && path
            .split(|b| *b == b'/')
            .all(|p| !p.is_empty() && p != b"." && p != b".." && !p.contains(&b'\\') && !p.contains(&0))
}

fn drive_name(name: &str) -> Result<String, Error> {
    if safe_name(name.as_bytes()) {
        Ok(name.to_string())
    } else {
        Err(Error::Refused(format!("not a usable name: {name:?}")))
    }
}

/// A file a folder's rename moved, by the names it was and is listed under,
/// and its versions before and after
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderMove {
    pub from: String,
    pub was: VersionId,
    pub to: String,
    pub now: VersionId,
}

impl Client {
    pub(super) fn parent_for(&self, path: &str, base: Base) -> Option<VersionId> {
        match base {
            Base::Head => self.head_of(path).map(|v| v.id),
            // only a version of this very path: a base from elsewhere would
            // end another file's head
            Base::On(Some(b)) | Base::Again(Some(b)) => self.cat.index.versions[self.path_range(path)]
                .iter()
                .any(|v| v.id == b)
                .then_some(b),
            Base::On(None) | Base::Again(None) => None,
        }
    }

    // a version of `path` on the same base with the same bytes, already saved
    // by this device and still there: one deleted or replaced since, or
    // another device's, is no answer to a save
    pub(super) fn same_save(&self, path: &str, content: Hash, parent: Option<VersionId>, base: Base) -> Option<VersionId> {
        if !matches!(base, Base::Again(_)) {
            return None;
        }
        self.cat.index.versions[self.path_range(path)]
            .iter()
            .find(|v| !v.deleted && v.content == content && v.parent == parent && v.id.device == self.cat.device && !self.parents.contains(&v.id) && !contains_id(&self.cat.index.forgotten, &v.id))
            .map(|v| v.id)
    }

    /// A save on top of the version the edit was based on. If the path moved
    /// on since (another device's version arrived), the new bytes are a
    /// second head beside it, shown under its conflict name: nothing is
    /// overwritten unseen.
    pub fn put_on(&mut self, path: &str, data: &[u8], base: Option<VersionId>) -> Result<VersionId, Error> {
        let path = drive_name(path)?;
        let base = self.copy_named(&path, Base::On(base))?;
        self.put_at(path, data, base)
    }

    /// The same, read in segments
    pub fn put_reader_on(&mut self, path: &str, reader: impl Read, base: Option<VersionId>) -> Result<VersionId, Error> {
        let path = drive_name(path)?;
        let base = self.copy_named(&path, Base::On(base))?;
        self.put_reader_at(path, reader, base)
    }

    // the empty manifest, as a deletion or a folder names it
    fn empty_content(&mut self) -> Hash {
        let content = self.manifest_hash(&[]);
        if !self.cat.manifests.contains_key(&content) {
            self.pending.push(Entry::Manifest(content, vec![]));
            self.cat.manifests.insert(content, vec![]);
        }
        content
    }

    // a version among the pending changes; `commit_log` writes them as one record
    fn add_version(&mut self, path: Vec<u8>, content: Hash, size: u64, deleted: bool, parent: Option<VersionId>) -> VersionId {
        let id = self.cat.next_id();
        let time = if deleted { self.now() } else { self.time_on(&path, parent) };
        let v = Version {
            id,
            path,
            parent,
            content,
            size,
            time,
            deleted,
        };
        self.pending.push(Entry::Version(v.clone()));
        self.pending.push(Entry::Seq(self.cat.seq));
        self.insert_version(v);
        id
    }

    // The time a new version is given: now, or just after every other file
    // of its name here where this device's clock is behind theirs, so the
    // save made last has the name
    pub(super) fn time_on(&self, path: &[u8], parent: Option<VersionId>) -> u64 {
        self.live_at(path).iter().filter(|v| Some(v.id) != parent).map(|v| v.time.saturating_add(1)).fold(self.now(), u64::max)
    }

    // The file a call means: the version it was planned on, while that is
    // still there, whatever name it is listed under by now (a conflict copy
    // gets the plain name as the file beside it leaves, a file becomes the
    // copy as another device's save arrives). None when it moved on
    fn meant(&self, name: &str, base: Option<VersionId>) -> Result<Option<Version>, Error> {
        let here = self.resolve(name);
        let Some(b) = base else { return here.map(|v| Some(v.clone())) };
        if let Ok(v) = &here {
            if v.id == b {
                return Ok(Some((*v).clone()));
            }
        }
        let live = |v: &&Version| v.id == b && !v.deleted && !self.parents.contains(&b) && !contains_id(&self.cat.index.forgotten, &b);
        match self.cat.index.versions.iter().find(live) {
            Some(v) => Ok(Some(v.clone())),
            None => here.map(|_| None),
        }
    }

    // the live head holding a path's name, if any
    fn live_head(&self, path: &str) -> Option<VersionId> {
        self.head_of(path).filter(|v| !v.deleted).map(|v| v.id)
    }

    /// A file renamed or moved, as one change: the new name points at the
    /// same chunks (nothing is read or uploaded again) and the old name is
    /// deleted in the same commit. Onto a free name the new version's parent
    /// is the old one, so history follows the file (`history`); onto an
    /// existing file it is a new version of that file (an editor's save by
    /// rename), whose history continues. `from` may be a conflict copy's name.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<VersionId, Error> {
        self.rename_file(from, to, Base::Head)
    }

    /// The same, onto the version of `to` the change was based on (None: no
    /// file there as far as the caller knew); if `to` moved on since, the
    /// renamed file is a second head beside it, a conflict
    pub fn rename_on(&mut self, from: &str, to: &str, base: Option<VersionId>) -> Result<VersionId, Error> {
        let base = if from == to { Base::On(base) } else { self.copy_named(to, Base::On(base))? };
        self.rename_file(from, to, base)
    }

    /// What became of a version of a file: itself while it is still there,
    /// or the one it was saved over by or renamed to, followed to the
    /// newest. None where it was deleted, or where it cannot be told which
    /// of two the file went on as
    pub fn became(&self, was: VersionId) -> Option<VersionId> {
        let all = &self.cat.index.versions;
        let mut v = all.iter().find(|v| v.id == was)?;
        for _ in 0..all.len() {
            if !self.parents.contains(&v.id) {
                return (!v.deleted && !contains_id(&self.cat.index.forgotten, &v.id)).then_some(v.id);
            }
            let (mut saved, mut removed): (Vec<&Version>, Vec<&Version>) = (vec![], vec![]);
            for c in all.iter().filter(|c| c.parent == Some(v.id) && c.path == v.path) {
                if c.deleted { removed.push(c) } else { saved.push(c) }
            }
            v = match (saved[..].len(), removed[..].len()) {
                (1, 0) => saved[0],
                // a rename: the deletion and, next from the same device,
                // the same file under its new name
                (0, 1) => {
                    let next = VersionId { device: removed[0].id.device, seq: removed[0].id.seq + 1 };
                    all.iter().find(|n| n.id == next && !n.deleted && n.content == v.content && n.path != v.path)?
                }
                _ => return None,
            };
        }
        None
    }

    /// The version a listed name holds now, a conflict copy's too
    pub fn version_at(&self, name: &str) -> Option<VersionId> {
        self.resolve(name).ok().map(|v| v.id)
    }

    /// `get`, only while the name is still at `base` (None: whatever it
    /// holds). None when it moved on
    pub fn get_if(&self, name: &str, base: Option<VersionId>) -> Result<Option<Vec<u8>>, Error> {
        self.meant(name, base)?.map(|v| self.read_version(&v)).transpose()
    }

    /// `rename_on`, only while `from` is still at `base` (None: whatever it
    /// holds). None when it moved on: nothing is changed
    pub fn rename_if(&mut self, from: &str, to: &str, over: Option<VersionId>, base: Option<VersionId>) -> Result<Option<VersionId>, Error> {
        let Some(src) = self.meant(from, base)? else { return Ok(None) };
        let over = if from == to { Base::On(over) } else { self.copy_named(to, Base::On(over))? };
        self.rename_version(src, to, over).map(Some)
    }

    /// `delete`, only while the name is still at `base` (None: whatever it
    /// holds). Whether it was
    pub fn delete_if(&mut self, name: &str, base: Option<VersionId>) -> Result<bool, Error> {
        let Some(v) = self.meant(name, base)? else { return Ok(false) };
        let gone = self.empty_content();
        self.add_version(v.path, gone, 0, true, Some(v.id));
        self.commit_log()?;
        Ok(true)
    }

    /// `restore`, never over a file there now: that one stays, and the one
    /// restored is a conflict beside it
    pub fn restore_beside(&mut self, path: &str, version: VersionId) -> Result<VersionId, Error> {
        let path = clean_path(path)?;
        if self.live_head(&path).is_none() {
            return self.restore(&path, version);
        }
        let old = self.cat.index.versions.iter().find(|v| v.id == version && !contains_id(&self.cat.index.forgotten, &v.id));
        let old = old.ok_or_else(|| Error::NotFound(format!("version {}:{}", version.device, version.seq)))?;
        let (size, content) = (old.size, old.content);
        let refs = self.cat.manifests.get(&content).cloned().ok_or(Error::Corrupt("manifest"))?;
        self.commit_on(&path, refs, size, false, Base::On(None))
    }

    fn rename_file(&mut self, from: &str, to: &str, base: Base) -> Result<VersionId, Error> {
        let src = self.resolve(from)?.clone();
        self.rename_version(src, to, base)
    }

    fn rename_version(&mut self, src: Version, to: &str, base: Base) -> Result<VersionId, Error> {
        let to = drive_name(to)?;
        let target = match base {
            Base::Head => self.live_head(&to),
            _ => self.parent_for(&to, base),
        };
        if to.as_bytes() == src.path && target == Some(src.id) {
            return Ok(src.id);
        }
        let parent = target.filter(|t| *t != src.id).or(Some(src.id));
        let gone = self.empty_content();
        self.add_version(src.path.clone(), gone, 0, true, Some(src.id));
        let id = self.add_version(to.into_bytes(), src.content, src.size, false, parent);
        self.commit_log()?;
        Ok(id)
    }

    /// A folder renamed or moved with everything in it, as one commit: each
    /// file and folder entry under it renamed as `rename` does, conflict
    /// copies kept as conflicts. Onto a folder there is, the two are one: a
    /// file of a name both have is kept beside the other, a conflict, never
    /// over it. How many entries moved.
    pub fn rename_folder(&mut self, from: &str, to: &str) -> Result<usize, Error> {
        self.move_folder(from, to, None).map(|m| m.map_or(0, |(n, _)| n))
    }

    /// The same, only while the folder's files are exactly the versions in
    /// `holds`. None when one came, went or changed: nothing is moved
    pub fn rename_folder_if(&mut self, from: &str, to: &str, holds: &[VersionId]) -> Result<Option<Vec<FolderMove>>, Error> {
        self.move_folder(from, to, Some(holds)).map(|m| m.map(|(_, files)| files))
    }

    fn move_folder(&mut self, from: &str, to: &str, holds: Option<&[VersionId]>) -> Result<Option<(usize, Vec<FolderMove>)>, Error> {
        let from = clean_path(from)?;
        let to = drive_name(to)?;
        if to == from || to.starts_with(&format!("{from}/")) {
            return Err(Error::Refused(format!("{from:?} cannot move into itself")));
        }
        let moving = self.under(&from);
        if let Some(holds) = holds {
            let mut want = holds.to_vec();
            want.sort_unstable();
            let mut now: Vec<VersionId> = moving.iter().filter(|(v, _)| !is_folder_entry(&v.path)).map(|(v, _)| v.id).collect();
            now.sort_unstable();
            if now != want {
                return Ok(None);
            }
        }
        if moving.is_empty() {
            return Err(Error::NotFound(from));
        }
        let gone = self.empty_content();
        let n = moving.len();
        let mut files = Vec::new();
        // the names they were listed under, before any moves
        let moving: Vec<(Version, bool, String)> = moving.into_iter().map(|(v, c)| { let n = self.listed_name(&v, c); (v, c, n) }).collect();
        // the one holding a name last, so it holds the new name too
        for (v, conflict, was) in moving.into_iter().rev() {
            let new = [to.as_bytes(), &v.path[from.len()..]].concat();
            let entry = is_folder_entry(&new);
            let name = String::from_utf8_lossy(&new).into_owned();
            // a folder's entry goes on from the one there; a file never
            // replaces one: it is a second head beside it
            let there = self.live_head(&name);
            let parent = if entry && !conflict { there.unwrap_or(v.id) } else { v.id };
            self.add_version(v.path.clone(), gone, 0, true, Some(v.id));
            let now = self.add_version(new, v.content, v.size, false, Some(parent));
            if !entry {
                files.push((was, v.id, name, now));
            }
        }
        self.commit_log()?;
        // the names they are listed under now
        let named: BTreeMap<VersionId, String> = self.under(&to).iter().map(|(v, c)| (v.id, self.listed_name(v, *c))).collect();
        let files = files.into_iter().map(|(from, was, to, now)| FolderMove { from, was, to: named.get(&now).cloned().unwrap_or(to), now }).collect();
        Ok(Some((n, files)))
    }

    // The name a live head is listed under. Two conflict copies of one file
    // from one device, or one beside a file of that very name, are told
    // apart: "a (conflict from laptop 2).txt"
    pub(super) fn listed_name(&self, v: &Version, conflict: bool) -> String {
        let path = String::from_utf8_lossy(&v.path).into_owned();
        if !conflict {
            return path;
        }
        let label = |v: &Version| self.cat.devices.get(&v.id.device).cloned().unwrap_or_else(|| format!("{:x}", v.id.device));
        let mine = label(v);
        let before = self
            .live_at(&v.path)
            .into_iter()
            .skip(1)
            .take_while(|x| x.id != v.id)
            .filter(|x| label(x) == mine)
            .count();
        (1..)
            .map(|n| if n == 1 { mine.clone() } else { format!("{mine} {n}") })
            .map(|label| String::from_utf8_lossy(&conflict_name(&v.path, label.as_bytes())).into_owned())
            .filter(|name| self.live_head(name).is_none())
            .nth(before)
            .unwrap_or(path)
    }

    // every live head at a path, the one holding the name first
    fn live_at(&self, path: &[u8]) -> Vec<&Version> {
        let vs = &self.cat.index.versions;
        let start = vs.partition_point(|x| compare_bytes(&x.path, path) == Ordering::Less);
        let mut live: Vec<&Version> = vs[start..]
            .iter()
            .take_while(|v| v.path == path)
            .filter(|v| !v.deleted && !self.parents.contains(&v.id) && !contains_id(&self.cat.index.forgotten, &v.id))
            .collect();
        if let Some(w) = (0..live.len()).max_by_key(|i| (live[*i].time, live[*i].id)) {
            live[..=w].rotate_right(1);
        }
        live
    }

    // A change on a conflict copy under the name it is listed by: first it
    // becomes a file of that name, so the change goes on it and no copy is
    // left beside. The version to go on
    pub(super) fn copy_named(&mut self, path: &str, base: Base) -> Result<Base, Error> {
        let Base::On(Some(b)) = base else { return Ok(base) };
        if self.live_head(path).is_some() {
            return Ok(base);
        }
        match self.meant(path, Some(b)) {
            Ok(Some(v)) if v.path != path.as_bytes() => Ok(Base::On(Some(self.rename_version(v, path, Base::On(None))?))),
            _ => Ok(base),
        }
    }

    // every live head under a folder (its own entry too), and whether it is
    // a conflict copy: as `listing` gives them, looking at that folder only
    fn under(&self, folder: &str) -> Vec<(Version, bool)> {
        let prefix = format!("{folder}/");
        let vs = &self.cat.index.versions;
        let mut at = vs.partition_point(|v| compare_bytes(&v.path, prefix.as_bytes()) == Ordering::Less);
        let mut out = Vec::new();
        while at < vs.len() && vs[at].path.starts_with(prefix.as_bytes()) {
            let live = self.live_at(&vs[at].path);
            out.extend(live.into_iter().enumerate().map(|(i, v)| (v.clone(), i > 0)));
            at += vs[at..].partition_point(|v| v.path == vs[at].path);
        }
        out
    }

    /// An empty folder, kept as its own entry so it exists on every device
    /// after a sync. A folder already there is left as it is; one deleted
    /// before comes back with its history.
    pub fn make_folder(&mut self, path: &str) -> Result<VersionId, Error> {
        let path = drive_name(path)?;
        if self.live_head(&path).is_some() {
            return Err(Error::Refused(format!("a file is named {path:?}")));
        }
        let entry = format!("{path}/");
        if let Some(id) = self.live_head(&entry) {
            return Ok(id);
        }
        let parent = self.head_of(&entry).map(|v| v.id);
        let content = self.empty_content();
        let id = self.add_version(entry.into_bytes(), content, 0, false, parent);
        self.commit_log()?;
        Ok(id)
    }

    /// The folders kept as entries of their own (`make_folder`), sorted.
    /// Folders holding files are named by their files' paths as before.
    pub fn folders(&self) -> Vec<String> {
        let idx = &self.cat.index;
        listing(idx)
            .into_iter()
            .filter(|e| !e.conflict)
            .map(|e| &idx.versions[e.at as usize].path)
            .filter(|p| is_folder_entry(p))
            .map(|p| String::from_utf8_lossy(&p[..p.len() - 1]).into_owned())
            .collect()
    }

    /// Trash: each file whose name's newest version is a deletion, as it was
    /// just before (its version, for `restore`), the time it went in `time`,
    /// newest first. A rename's old name is not in it: its bytes moved on.
    pub fn deleted(&self) -> Vec<Listed> {
        let idx = &self.cat.index;
        let moved: BTreeSet<VersionId> = idx.versions.iter().filter(|v| !v.deleted).filter_map(|v| v.parent).collect();
        let by_id: BTreeMap<VersionId, &Version> = idx.versions.iter().map(|v| (v.id, v)).collect();
        let mut out = Vec::new();
        let mut at = 0;
        while at < idx.versions.len() {
            let path = &idx.versions[at].path;
            let end = at + idx.versions[at..].partition_point(|v| v.path == *path);
            at = end;
            if is_folder_entry(path) {
                continue;
            }
            let name = String::from_utf8_lossy(path).into_owned();
            let Some(head) = self.head_of(&name).filter(|h| h.deleted) else { continue };
            let Some(was) = head.parent.and_then(|p| by_id.get(&p)).filter(|w| !w.deleted && w.path == *path) else { continue };
            if moved.contains(&was.id) {
                continue;
            }
            out.push(Listed { name: name.clone(), path: name, version: was.id, size: was.size, time: head.time, conflict: false });
        }
        out.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.name.cmp(&b.name)));
        out
    }

    /// A folder deleted with everything in it, as one commit: each file and
    /// folder entry deleted as `delete` does, so each is kept in history and
    /// restorable (`restore`, and `make_folder` for the folder). How many.
    pub fn delete_folder(&mut self, path: &str) -> Result<usize, Error> {
        let path = clean_path(path)?;
        let going = self.under(&path);
        if going.is_empty() {
            return Err(Error::NotFound(path));
        }
        let gone = self.empty_content();
        for (v, _) in &going {
            self.add_version(v.path.clone(), gone, 0, true, Some(v.id));
        }
        self.commit_log()?;
        Ok(going.len())
    }

    /// A folder's own entry deleted, and nothing in it: a folder that holds
    /// files still shows by their paths. Whether there was one
    pub fn delete_folder_entry(&mut self, path: &str) -> Result<bool, Error> {
        let entry = format!("{}/", clean_path(path)?);
        let live: Vec<Version> = self.under(entry.trim_end_matches('/')).into_iter().map(|(v, _)| v).filter(|v| v.path == entry.as_bytes()).collect();
        if live.is_empty() {
            return Ok(false);
        }
        let gone = self.empty_content();
        for v in live {
            self.add_version(v.path, gone, 0, true, Some(v.id));
        }
        self.commit_log()?;
        Ok(true)
    }

    // the earlier versions of files renamed into these: each version whose
    // parent is at another path, and that parent's own line, followed back
    pub(super) fn renamed_from<'a>(&'a self, here: &'a [Version]) -> Vec<&'a Version> {
        let mut out: Vec<&Version> = Vec::new();
        let mut by_id: Option<BTreeMap<VersionId, &Version>> = None;
        let mut seen: BTreeSet<VersionId> = here.iter().map(|v| v.id).collect();
        for v in here {
            let mut at = v;
            while let Some(p) = at.parent {
                let ids = by_id.get_or_insert_with(|| self.cat.index.versions.iter().map(|x| (x.id, x)).collect());
                let Some(q) = ids.get(&p).copied() else { break };
                if !seen.insert(q.id) {
                    break;
                }
                out.push(q);
                at = q;
            }
        }
        out
    }

    /// Big saves staged while the client was out or the device locked
    /// (staging.rs), each taken in as a save on the version it was based on,
    /// so a name that moved on meanwhile gets a conflict beside it. Each goes
    /// once its save is in the catalog. How many were taken.
    pub fn take_staged(&mut self) -> Result<usize, Error> {
        staging::clear_abandoned(&self.dir, self.now());
        let names = staging::items(&self.dir)?;
        self.take_staged_named(&names)
    }

    /// A staged save opened, if it is for a space (`staging::space_name`):
    /// the space's record, the path, the version it goes on, and its bytes
    #[allow(clippy::type_complexity)]
    pub fn staged_for_space(&self, name: &str) -> Result<Option<(String, String, Option<VersionId>, staging::StagedReader<File>)>, Error> {
        let (named, base, reader) = staging::open(&self.ring, File::open(self.dir.join(staging::STAGING).join(name))?)?;
        Ok(staging::of_space(&named).map(|(record, path)| (record.to_string(), path.to_string(), base, reader)))
    }

    /// The same for the staged saves named only (the drive's left from
    /// before a quit, not those its worker commits itself); names no longer
    /// there are passed over
    pub fn take_staged_named(&mut self, names: &[String]) -> Result<usize, Error> {
        let mut n = 0;
        let here = staging::items(&self.dir)?;
        for name in names.iter().filter(|n| here.contains(n)) {
            let at = self.dir.join(staging::STAGING).join(name);
            let opened = staging::open(&self.ring, File::open(&at)?);
            // one for a space waits for the space's own storage
            if matches!(&opened, Ok((path, ..)) if staging::of_space(path).is_some()) {
                continue;
            }
            let taken = opened.and_then(|(path, base, reader)| self.put_reader_at(drive_name(&path)?, reader, Base::Again(base)));
            match taken {
                Ok(_) => {
                    self.save()?;
                    fs::remove_file(&at)?;
                    n += 1;
                }
                // changed or cut on the disk: set aside, never taken in short
                Err(e) if staging::damaged(&e) => {
                    fs::rename(&at, self.dir.join(staging::STAGING).join(format!(".damaged-{name}")))?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(n)
    }
}
