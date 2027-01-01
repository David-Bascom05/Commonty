//! Folders, renames, moves and Trash, each as one change.
//!
//! Everything here is made of the core's versions as they are (index.rs): a
//! rename is a deletion at the old path and a version at the new one naming
//! the same manifest, written in one log record; a folder's own entry is a
//! version at its path with a slash after it. Listing, merging and conflicts
//! stay the core's.
use super::*;

/// What became of a version (`Client::since`)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Since {
    /// it is the newest there
    Here,
    /// this one was made from it, at its place
    Changed(VersionId),
    /// renamed or moved, by the deletion `by` at its old place
    Moved { path: String, id: VersionId, by: VersionId },
    /// thrown away, or let go by the history rules
    Gone,
}

// a folder's own entry: its path with a slash after it, so it never shares
// a path with a file and plain listings pass it over
pub(crate) fn is_folder_entry(path: &[u8]) -> bool {
    path.last() == Some(&b'/')
}

impl Client {
    // the empty manifest, as a deletion or a folder names it
    fn empty_content(&mut self) -> Hash {
        let content = self.manifest_hash(&[]);
        if !self.cat.manifests.contains_key(&content) {
            self.pending.push(Entry::Manifest(content, vec![]));
            self.cat.manifests.insert(content, vec![].into());
        }
        content
    }

    // a version among the pending changes; `commit_new` writes them as one
    // record, or takes them all out again
    fn add_as(&mut self, path: Vec<u8>, content: Hash, size: u64, deleted: bool, parent: Option<VersionId>) -> VersionId {
        let time = self.now();
        self.add_at(path, content, size, deleted, parent, time)
    }

    fn add_at(&mut self, path: Vec<u8>, content: Hash, size: u64, deleted: bool, parent: Option<VersionId>, time: u64) -> VersionId {
        let id = self.cat.next_id();
        let v = Version { id, path, parent, content, size, time, deleted };
        self.pending.push(Entry::Version(v.clone()));
        self.pending.push(Entry::Seq(self.cat.seq));
        self.insert_version(v);
        id
    }

    // the live head holding a path's name, if any
    pub(super) fn live_head(&self, path: &str) -> Option<VersionId> {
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
        self.settle()?;
        let to = usable_name(to)?;
        let src = self.resolve(from)?.clone();
        self.rename_version(src, to, base)
    }

    pub(super) fn rename_version(&mut self, src: Version, to: String, base: Base) -> Result<VersionId, Error> {
        let target = match base {
            Base::Head => self.live_head(&to),
            _ => self.parent_for(&to, base),
        };
        if to.as_bytes() == src.path && target == Some(src.id) {
            return Ok(src.id);
        }
        let parent = target.filter(|t| *t != src.id).or(Some(src.id));
        let gone = self.empty_content();
        let left = self.add_as(src.path.clone(), gone, 0, true, Some(src.id));
        let time = self.time_for(&to, parent, base, &[]);
        let id = self.add_at(to.into_bytes(), src.content, src.size, false, parent, time);
        self.commit_new(&[left, id])?;
        Ok(id)
    }

    /// A folder renamed or moved with everything in it, as one commit: each
    /// file and folder entry under it renamed as `rename` does, conflict
    /// copies kept as conflicts. How many entries moved.
    pub fn rename_folder(&mut self, from: &str, to: &str) -> Result<usize, Error> {
        self.settle()?;
        let from = clean_path(from)?;
        let to = usable_name(to)?;
        if to == from || to.starts_with(&format!("{from}/")) {
            return Err(Error::Refused(format!("{from:?} cannot move into itself")));
        }
        let moving = self.under(&from);
        if moving.is_empty() {
            return Err(Error::NotFound(from));
        }
        let to = |v: &Version| [to.as_bytes(), &v.path[from.len()..]].concat();
        self.move_all(moving.into_iter().map(|(v, conflict)| (to(&v), v, conflict)).collect())
    }

    /// Exactly these moved, each `(from, to)`, as one commit: files by the
    /// name they are listed under, folder entries by their name with a slash
    /// after it. For a folder that shares its place with files that stay
    pub fn rename_all(&mut self, moves: &[(String, String)]) -> Result<usize, Error> {
        self.settle()?;
        let mut plan = Vec::with_capacity(moves.len());
        for (from, to) in moves {
            let found = self.entry(from)?;
            let folder = is_folder_entry(from.as_bytes());
            let to = usable_name(if folder { to.strip_suffix('/').unwrap_or(to) } else { to })?;
            let to = if folder { format!("{to}/") } else { to };
            for (v, conflict) in found {
                if to.as_bytes() != v.path || (conflict && !folder) {
                    plan.push((to.clone().into_bytes(), v, conflict));
                }
            }
        }
        if plan.is_empty() {
            return Ok(0);
        }
        self.move_all(plan)
    }

    // a listed file, and whether it is a conflict copy; or a folder's own
    // entry, every live version of it: made on two devices it has two
    fn entry(&self, name: &str) -> Result<Vec<(Version, bool)>, Error> {
        if !is_folder_entry(name.as_bytes()) {
            let v = self.resolve(name)?.clone();
            let conflict = self.head_of(&String::from_utf8_lossy(&v.path)).is_none_or(|h| h.id != v.id);
            return Ok(vec![(v, conflict)]);
        }
        let Some(first) = self.live_head(name) else { return Err(Error::NotFound(name.to_string())) };
        let here = self.cat.index.versions.of_path(name.as_bytes()).into_iter();
        Ok(here.filter(|v| !v.deleted && self.is_newest(v)).map(|v| (v.clone(), v.id != first)).collect())
    }

    fn move_all(&mut self, moving: Vec<(Vec<u8>, Version, bool)>) -> Result<usize, Error> {
        self.move_each(moving, true).map(|m| m.len())
    }

    // the same, no file over another of its new name: it stands beside it.
    // Each version before and after
    pub(super) fn move_beside(&mut self, moving: Vec<(Vec<u8>, Version, bool)>) -> Result<Vec<(VersionId, VersionId)>, Error> {
        self.move_each(moving, false)
    }

    fn move_each(&mut self, mut moving: Vec<(Vec<u8>, Version, bool)>, over_files: bool) -> Result<Vec<(VersionId, VersionId)>, Error> {
        // all get one time, and of two at one time the later added has the
        // name: the copies first, so each file keeps its name from them
        moving.sort_by_key(|(_, _, conflict)| !conflict);
        let mut plan = Vec::with_capacity(moving.len());
        for (new, v, conflict) in moving {
            let over = if conflict || !(over_files || is_folder_entry(&new)) { None } else { self.live_head(&String::from_utf8_lossy(&new)) };
            plan.push((v, new, over));
        }
        let gone = self.empty_content();
        let mut moved = Vec::with_capacity(plan.len());
        let mut made = Vec::with_capacity(2 * plan.len());
        for (v, new, over) in plan {
            made.push(self.add_as(v.path.clone(), gone, 0, true, Some(v.id)));
            let parent = over.or(Some(v.id));
            let base = if over_files { Base::On(parent) } else { Base::Seen(parent) };
            let time = self.time_for(&String::from_utf8_lossy(&new), parent, base, &[]);
            let now = self.add_at(new, v.content, v.size, false, parent, time);
            made.push(now);
            moved.push((v.id, now));
        }
        self.commit_new(&made)?;
        Ok(moved)
    }

    // every live head under a folder (its own entry too), and whether it is
    // a conflict copy
    pub(super) fn under(&self, folder: &str) -> Vec<(Version, bool)> {
        let prefix = format!("{folder}/");
        self.cat
            .index
            .listing(&self.coming.unread)
            .into_iter()
            .filter(|(v, _)| v.path.starts_with(prefix.as_bytes()))
            .map(|(v, conflict)| (v.clone(), conflict))
            .collect()
    }

    /// An empty folder, kept as its own entry so it exists on every device
    /// after a sync. A folder already there is left as it is; one deleted
    /// before comes back with its history.
    pub fn make_folder(&mut self, path: &str) -> Result<VersionId, Error> {
        self.settle()?;
        let path = usable_name(path)?;
        if self.live_head(&path).is_some() {
            return Err(Error::Refused(format!("a file is named {path:?}")));
        }
        let entry = format!("{path}/");
        if let Some(id) = self.live_head(&entry) {
            return Ok(id);
        }
        let parent = self.head_of(&entry).map(|v| v.id);
        let content = self.empty_content();
        let id = self.add_as(entry.into_bytes(), content, 0, false, parent);
        self.commit_new(&[id])?;
        Ok(id)
    }

    /// The folders kept as entries of their own (`make_folder`), sorted.
    /// Folders holding files are named by their files' paths as before.
    pub fn folders(&self) -> Vec<String> {
        self.cat
            .index
            .listing(&self.coming.unread)
            .into_iter()
            .filter(|(v, conflict)| !conflict && is_folder_entry(&v.path))
            .map(|(v, _)| String::from_utf8_lossy(&v.path[..v.path.len() - 1]).into_owned())
            .collect()
    }

    /// Trash: every version a person deleted that nothing was made from since,
    /// each on its own (its id, for `restore_beside`), with the latest time it
    /// went in `time`, newest first. So both of two conflict copies, and one
    /// deleted beside a copy that is still there. One changed on another device
    /// meanwhile lives on in that change, and a renamed file under its new name.
    /// Of a version still on its way, the last one before it that can be read.
    /// Not one the history rules have let go: nothing is left to put back
    pub fn deleted(&self) -> Vec<Listed> {
        let idx = &self.cat.index;
        let going: Vec<&Version> = idx.versions.iter().filter(|v| v.deleted && !is_folder_entry(&v.path) && self.is_newest(v)).collect();
        if going.is_empty() {
            return Vec::new();
        }
        let by_id: BTreeMap<VersionId, &Version> = idx.versions.iter().map(|v| (v.id, v)).collect();
        // what something was made from: a save, or one on its deletion
        let mut went_on: BTreeSet<VersionId> = BTreeSet::new();
        for v in idx.versions.iter().filter(|v| !v.deleted && !self.coming.away.contains(&v.id)) {
            let Some(p) = v.parent else { continue };
            went_on.insert(p);
            if let Some(gone) = by_id.get(&p).filter(|g| g.deleted) {
                went_on.extend(gone.parent);
            }
        }
        let mut out: BTreeMap<VersionId, Listed> = BTreeMap::new();
        for gone in going {
            if arrival::moved_to(gone, &|id| by_id.get(&id).copied()).is_some() {
                continue;
            }
            let mut was = gone.parent.and_then(|p| by_id.get(&p).copied());
            // bounded: a hostile catalog's parents could make a ring
            for _ in 0..idx.versions.len() {
                match was {
                    Some(w) if self.coming.away.contains(&w.id) => was = w.parent.and_then(|p| by_id.get(&p).copied()),
                    _ => break,
                }
            }
            let Some(was) = was.filter(|w| !w.deleted && !went_on.contains(&w.id) && !contains_id(&idx.forgotten, &w.id)) else { continue };
            let name = String::from_utf8_lossy(&was.path).into_owned();
            let l = out.entry(was.id).or_insert_with(|| Listed { name: name.clone(), path: name, version: was.id, size: was.size, time: gone.time, conflict: false });
            l.time = l.time.max(gone.time);
        }
        let mut out: Vec<Listed> = out.into_values().collect();
        out.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.name.cmp(&b.name)));
        out
    }

    /// A folder deleted with everything in it, as one commit: each file and
    /// folder entry deleted as `delete` does, so each is kept in history and
    /// restorable (`restore`, and `make_folder` for the folder). How many.
    pub fn delete_folder(&mut self, path: &str) -> Result<usize, Error> {
        self.settle()?;
        let path = clean_path(path)?;
        let going = self.under(&path);
        if going.is_empty() {
            return Err(Error::NotFound(path));
        }
        self.delete_these(going.into_iter().map(|(v, _)| v).collect())
    }

    /// Exactly these deleted, as one commit; named as for `rename_all`
    pub fn delete_all(&mut self, names: &[String]) -> Result<usize, Error> {
        self.settle()?;
        let going = names.iter().map(|n| self.entry(n)).collect::<Result<Vec<_>, _>>()?;
        self.delete_these(going.into_iter().flatten().map(|(v, _)| v).collect())
    }

    pub(super) fn delete_these(&mut self, going: Vec<Version>) -> Result<usize, Error> {
        let gone = self.empty_content();
        let made: Vec<VersionId> = going.iter().map(|v| self.add_as(v.path.clone(), gone, 0, true, Some(v.id))).collect();
        self.commit_new(&made)?;
        Ok(going.len())
    }

    /// Files copied, each `(from, to)`, as one commit or none of them: the
    /// content is there already, so nothing is read or sent again. `from` is
    /// a listed name, `to` one nothing has
    pub fn copy_all(&mut self, copies: &[(String, String)]) -> Result<usize, Error> {
        self.settle()?;
        let mut plan = Vec::with_capacity(copies.len());
        let mut into = BTreeSet::new();
        for (from, to) in copies {
            let to = usable_name(to)?;
            if self.live_head(&to).is_some() || !into.insert(to.clone()) {
                return Err(Error::Refused(format!("{to}: the name is taken")));
            }
            let v = self.resolve(from)?;
            plan.push((to, v.content, v.size));
        }
        let n = plan.len();
        let mut made = Vec::with_capacity(n);
        for (to, content, size) in plan {
            // after what a deleted file of that name left, else a line of its own
            let parent = self.head_of(&to).map(|v| v.id);
            made.push(self.add_as(to.into_bytes(), content, size, false, parent));
        }
        self.commit_new(&made)?;
        Ok(n)
    }

    /// A version by its id, unless the history rules have let it go
    pub fn version(&self, id: VersionId) -> Option<&Version> {
        self.cat.index.versions.iter().find(|v| v.id == id && !contains_id(&self.cat.index.forgotten, &v.id))
    }

    /// The files these versions are of as they are now, each by the version of
    /// it that is current: a file written again, moved or renamed since is the
    /// same file, and so is one put back after it was deleted. One that is
    /// deleted, or never was here, is left out
    pub fn now_of(&self, ids: &BTreeSet<VersionId>) -> BTreeMap<VersionId, VersionId> {
        let mut out = BTreeMap::new();
        if ids.is_empty() {
            return out;
        }
        let by_id: BTreeMap<VersionId, &Version> = self.cat.index.versions.iter().map(|v| (v.id, v)).collect();
        // the file that kept its name before a conflicting copy of it
        let mut now = self.list();
        now.sort_by_key(|l| l.conflict);
        // where it went before what is at its old name since: that one comes
        // after a deletion
        for past_deletion in [false, true] {
            for l in &now {
                let (mut at, mut seen) = (Some(l.version), BTreeSet::new());
                while let Some(v) = at.filter(|v| seen.insert(*v)).and_then(|v| by_id.get(&v)) {
                    if v.deleted && !past_deletion {
                        break;
                    }
                    if ids.contains(&v.id) {
                        out.entry(v.id).or_insert(l.version);
                    }
                    at = v.parent;
                }
            }
        }
        out
    }

    /// What became of the version `id`, stored at `path`. One whose newer
    /// version is still on its way is here until that can be read
    pub fn since(&self, path: &str, id: VersionId) -> Since {
        let here = self.cat.index.versions.of_path(path.as_bytes());
        let Some(v) = here.iter().find(|v| v.id == id) else { return Since::Gone };
        if self.is_newest(v) && !v.deleted {
            return Since::Here;
        }
        let from = |id: VersionId| here.iter().filter(move |n| n.parent == Some(id));
        if let Some(n) = from(id).filter(|n| !n.deleted).max_by_key(|n| (n.time, n.id)) {
            return Since::Changed(n.id);
        }
        let by_id = |id: VersionId| self.cat.index.versions.iter().find(|v| v.id == id);
        for gone in from(id).filter(|n| n.deleted) {
            // put back where it was, or saved there again
            if let Some(n) = from(gone.id).filter(|n| !n.deleted).max_by_key(|n| (n.time, n.id)) {
                return Since::Changed(n.id);
            }
            if let Some(to) = arrival::moved_to(gone, &by_id) {
                return Since::Moved { path: String::from_utf8_lossy(&to.path).into_owned(), id: to.id, by: gone.id };
            }
        }
        Since::Gone
    }

    /// Where the file is now that was opened as version `id` at `path`, and
    /// the version a save of it is based on there (`put_on`): the one that was
    /// opened, as it came along through every rename. None where the file was
    /// changed and then renamed: the save goes beside that
    pub fn followed(&self, path: &str, id: VersionId) -> (String, Option<VersionId>) {
        let (mut at, mut now, mut base) = (path.to_string(), id, Some(id));
        let mut seen = BTreeSet::new();
        while seen.insert(now) {
            // its rename first: `since` takes another file saved under the old
            // name since for this one
            if let Some((path, id)) = self.renamed_to(&at, now) {
                base = (base == Some(now)).then_some(id);
                (at, now) = (path, id);
            } else if let Since::Changed(id) = self.since(&at, now) {
                now = id;
            }
        }
        (at, base)
    }

    // where the version `id` at `path` was renamed to, unless it was changed there
    fn renamed_to(&self, path: &str, id: VersionId) -> Option<(String, VersionId)> {
        let next: Vec<&Version> = self.cat.index.versions.of_path(path.as_bytes()).into_iter().filter(|n| n.parent == Some(id)).collect();
        if next.iter().any(|n| !n.deleted) {
            return None;
        }
        let by_id = |id: VersionId| self.cat.index.versions.iter().find(|v| v.id == id);
        next.iter().find_map(|gone| arrival::moved_to(gone, &by_id)).map(|to| (String::from_utf8_lossy(&to.path).into_owned(), to.id))
    }

    /// The versions the device `by` moved from under `from` to under `to`,
    /// both with a slash after them
    pub fn moved_by(&self, by: u64, from: &str, to: &str) -> Vec<VersionId> {
        let all: BTreeMap<VersionId, &Version> = self.cat.index.versions.iter().map(|v| (v.id, v)).collect();
        let gone = all.values().filter(|v| v.id.device == by && v.path.starts_with(from.as_bytes()));
        gone.filter(|v| arrival::moved_to(v, &|id| all.get(&id).copied()).is_some_and(|n| n.path.strip_prefix(to.as_bytes()) == v.path.strip_prefix(from.as_bytes()))).filter_map(|v| v.parent).collect()
    }

    /// The number this device's versions have
    pub fn this_device(&self) -> u64 {
        self.cat.device
    }

    /// Old versions made current again, each `(path, version)`, as one commit
    /// or none of them; a path another file has since is a new version of that
    /// file, as `restore` makes it. A version put back at another path than its
    /// own is no longer in Trash either
    pub fn restore_all(&mut self, back: &[(String, VersionId)]) -> Result<usize, Error> {
        self.restore_beside(back, &[], &[])
    }

    /// The same, and each of `beside` as a new file of its own with that
    /// version's bytes, as if they were saved there again: nothing is read.
    /// And each of `again`, versions out of Trash (`deleted`), as the file it
    /// was: beside another that has its name now it is a conflict copy, or has
    /// the name, as before it went
    pub fn restore_beside(&mut self, back: &[(String, VersionId)], beside: &[(String, VersionId)], again: &[VersionId]) -> Result<usize, Error> {
        self.settle()?;
        let wanted: BTreeSet<VersionId> = back.iter().chain(beside).map(|(_, v)| *v).chain(again.iter().copied()).collect();
        let missing = |v: &VersionId| Error::NotFound(format!("version {}:{}", v.device, v.seq));
        let idx = &self.cat.index;
        let old: BTreeMap<VersionId, &Version> =
            idx.versions.iter().filter(|v| wanted.contains(&v.id) && !v.deleted && !contains_id(&idx.forgotten, &v.id)).map(|v| (v.id, v)).collect();
        let mut plan = Vec::with_capacity(wanted.len());
        let own = beside.iter().map(|b| (b, true));
        for ((path, version), new) in back.iter().map(|b| (b, false)).chain(own) {
            let path = usable_name(path)?;
            let Some((content, size)) = old.get(version).map(|v| (v.content, v.size)) else {
                return Err(missing(version));
            };
            if !self.cat.manifests.contains_key(&content) {
                return Err(Error::Corrupt("manifest"));
            }
            let head = self.head_of(&path).map(|v| v.id);
            plan.push((path, content, size, if new { head } else { head.or(Some(*version)) }, None));
        }
        let mut several: BTreeMap<&[u8], usize> = BTreeMap::new();
        for v in again.iter().filter_map(|v| old.get(v)) {
            *several.entry(&v.path).or_default() += 1;
        }
        let mut olds = again.iter().map(|v| old.get(v).copied().ok_or_else(|| missing(v))).collect::<Result<Vec<_>, _>>()?;
        olds.sort_by_key(|v| (v.time, v.id));
        for v in olds {
            if !self.cat.manifests.contains_key(&v.content) {
                return Err(Error::Corrupt("manifest"));
            }
            let path = String::from_utf8_lossy(&v.path).into_owned();
            // which of several has the name goes by their times, and of one
            // time by their ids, which are new: each gets its place again
            let time = match self.head_of(&path).filter(|h| !h.deleted) {
                Some(h) if h.time == v.time => Some(if v.id > h.id { v.time + 1 } else { v.time.saturating_sub(1) }),
                Some(_) => Some(v.time),
                None => (several[v.path.as_slice()] > 1).then_some(v.time),
            };
            // on the version itself, not on its deletion: another device may
            // have deleted it too
            plan.push((path, v.content, v.size, Some(v.id), time));
        }
        let n = plan.len();
        let made: Vec<VersionId> = plan.into_iter().map(|(path, content, size, parent, time)| {
            let time = time.unwrap_or_else(|| self.now());
            self.add_at(path.into_bytes(), content, size, false, parent, time)
        }).collect();
        self.commit_new(&made)?;
        Ok(n)
    }

    // the earlier versions of files renamed into these: each version whose
    // parent is at another path, and that parent's own line, followed back
    pub(super) fn renamed_from<'a>(&'a self, here: &[&'a Version]) -> Vec<&'a Version> {
        let mut out: Vec<&Version> = Vec::new();
        let mut by_id: Option<BTreeMap<VersionId, &Version>> = None;
        let mut seen: BTreeSet<VersionId> = here.iter().map(|v| v.id).collect();
        for v in here {
            let mut at = *v;
            while let Some(p) = at.parent.filter(|p| seen.insert(*p)) {
                let ids = by_id.get_or_insert_with(|| self.cat.index.versions.iter().map(|x| (x.id, x)).collect());
                let Some(q) = ids.get(&p).copied() else { break };
                out.push(q);
                at = q;
            }
        }
        out
    }
}
