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
    /// a save taken in long after it was made, at this time: beside what was
    /// saved there since, never over it
    Late(u64),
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

/// A change made in a space, staged by the drive (Client::staged_spaces)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedSpace {
    /// its name in the staging
    pub name: String,
    /// the space's record
    pub record: String,
    /// its path in the space
    pub path: String,
    /// the version it was based on (None: a new file)
    pub base: Option<VersionId>,
}

impl Client {
    pub(super) fn parent_for(&self, path: &str, base: Base) -> Option<VersionId> {
        match base {
            Base::Head => self.head_of(path).map(|v| v.id),
            // only a version of this very path: a base from elsewhere would
            // end another file's head
            Base::On(Some(b)) => self.cat.index.versions[self.path_range(path)]
                .iter()
                .any(|v| v.id == b)
                .then_some(b),
            Base::On(None) | Base::Late(_) => None,
        }
    }

    // a version of `path` on the same base with the same bytes, already saved
    pub(super) fn same_save(&self, path: &str, content: Hash, parent: Option<VersionId>, base: Base) -> Option<VersionId> {
        if matches!(base, Base::Head) {
            return None;
        }
        self.cat.index.versions[self.path_range(path)]
            .iter()
            .find(|v| !v.deleted && v.content == content && v.parent == parent)
            .map(|v| v.id)
    }

    /// A save on top of the version the edit was based on. If the path moved
    /// on since (another device's version arrived), the new bytes are a
    /// second head beside it, shown under its conflict name: nothing is
    /// overwritten unseen.
    pub fn put_on(&mut self, path: &str, data: &[u8], base: Option<VersionId>) -> Result<VersionId, Error> {
        self.put_at(drive_name(path)?, data, Base::On(base))
    }

    /// The same, read in segments
    pub fn put_reader_on(&mut self, path: &str, reader: impl Read, base: Option<VersionId>) -> Result<VersionId, Error> {
        self.put_reader_at(drive_name(path)?, reader, Base::On(base))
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
        let v = Version {
            id,
            path,
            parent,
            content,
            size,
            time: self.now(),
            deleted,
        };
        self.pending.push(Entry::Version(v.clone()));
        self.pending.push(Entry::Seq(self.cat.seq));
        self.insert_version(v);
        id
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
        self.rename_file(from, to, Base::On(base))
    }

    fn rename_file(&mut self, from: &str, to: &str, base: Base) -> Result<VersionId, Error> {
        let to = drive_name(to)?;
        let src = self.resolve(from)?.clone();
        let target = match base {
            Base::Head => self.live_head(&to),
            Base::On(_) | Base::Late(_) => self.parent_for(&to, base),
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
    /// copies kept as conflicts. How many entries moved.
    pub fn rename_folder(&mut self, from: &str, to: &str) -> Result<usize, Error> {
        let from = clean_path(from)?;
        let to = drive_name(to)?;
        if to == from || to.starts_with(&format!("{from}/")) {
            return Err(Error::Refused(format!("{from:?} cannot move into itself")));
        }
        let moving = self.under(&from);
        if moving.is_empty() {
            return Err(Error::NotFound(from));
        }
        let mut plan = Vec::with_capacity(moving.len());
        for (v, conflict) in moving {
            let new = [to.as_bytes(), &v.path[from.len()..]].concat();
            let over = if conflict {
                None
            } else {
                self.live_head(&String::from_utf8_lossy(&new))
            };
            plan.push((v, new, over));
        }
        let gone = self.empty_content();
        let n = plan.len();
        for (v, new, over) in plan {
            self.add_version(v.path.clone(), gone, 0, true, Some(v.id));
            self.add_version(new, v.content, v.size, false, over.or(Some(v.id)));
        }
        self.commit_log()?;
        Ok(n)
    }

    // every live head under a folder (its own entry too), and whether it is
    // a conflict copy
    fn under(&self, folder: &str) -> Vec<(Version, bool)> {
        let prefix = format!("{folder}/");
        let idx = &self.cat.index;
        let start = idx
            .versions
            .partition_point(|v| compare_bytes(&v.path, prefix.as_bytes()) == Ordering::Less);
        listing(idx)
            .into_iter()
            .filter(|e| e.at as usize >= start)
            .map(|e| (&idx.versions[e.at as usize], e.conflict))
            .take_while(|(v, _)| v.path.starts_with(prefix.as_bytes()))
            .map(|(v, c)| (v.clone(), c))
            .collect()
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

    /// The spaces' staged saves (staging::space_path), oldest first. One
    /// that fails its checks is set aside
    pub fn staged_spaces(&self) -> Result<Vec<StagedSpace>, Error> {
        let mut out = Vec::new();
        for name in staging::items(&self.dir)? {
            let at = self.dir.join(staging::STAGING).join(&name);
            match staging::open(&self.ring, File::open(&at)?) {
                Ok((path, base, _)) => {
                    if let Some((record, p)) = staging::space_of(&path) {
                        out.push(StagedSpace { name, record: record.to_string(), path: p.to_string(), base });
                    }
                }
                Err(e) if staging::damaged(&e) => {
                    fs::rename(&at, self.dir.join(staging::STAGING).join(format!("{}{name}", staging::DAMAGED)))?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// A staged save's bytes, each segment checked as it is read
    pub fn read_staged(&self, name: &str) -> Result<impl Read, Error> {
        let at = self.dir.join(staging::STAGING).join(name);
        Ok(staging::open(&self.ring, File::open(at)?)?.2)
    }

    /// The same for the staged saves named only (the drive's left from
    /// before a quit, not those its worker commits itself); names no longer
    /// there are passed over. One that cannot be taken in holds back none
    /// after it (as take_inbox_items); the first such error is the answer
    pub fn take_staged_named(&mut self, names: &[String]) -> Result<usize, Error> {
        let mut n = 0;
        let mut held = None;
        let here = staging::items(&self.dir)?;
        for name in names.iter().filter(|n| here.contains(n)) {
            let at = self.dir.join(staging::STAGING).join(name);
            let taken = staging::open(&self.ring, File::open(&at)?).and_then(|(path, base, reader)| {
                // a space's: the drive takes it to the space, never here
                if staging::space_of(&path).is_some() {
                    return Ok(None);
                }
                self.put_reader_at(drive_name(&path)?, reader, Base::On(base)).map(Some)
            });
            match taken {
                Ok(None) => {}
                Ok(Some(_)) => {
                    self.save()?;
                    fs::remove_file(&at)?;
                    n += 1;
                }
                // changed or cut on the disk: set aside, never taken in short
                Err(e) if staging::damaged(&e) => {
                    fs::rename(&at, self.dir.join(staging::STAGING).join(format!("{}{name}", staging::DAMAGED)))?;
                }
                Err(e @ Error::Io(_)) => return Err(e),
                Err(e) => {
                    held.get_or_insert(e);
                }
            }
        }
        held.map_or(Ok(n), Err)
    }
}
