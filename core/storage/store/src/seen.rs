//! What the folder a person writes in asks of storage (docs/design/
//! files-drive.md, Changes both ways). A change there is made on a file as it
//! was seen, and sent later, when another device may have changed that file.
//! So each call names the version that was seen and does nothing where that is
//! no longer the file's: `None`, for the caller to look again. The version
//! says which file is meant, not the name: a conflict copy takes the plain
//! name as the file beside it goes.
use super::*;

/// A file a folder's rename moved: the names it was and is listed under, and
/// its versions before and after
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderMove {
    pub from: String,
    pub was: VersionId,
    pub to: String,
    pub now: VersionId,
}

impl Client {
    // the file that was seen, while it is still at that version
    fn as_seen(&self, seen: VersionId) -> Option<&Version> {
        self.version(seen).filter(|v| !v.deleted && self.is_newest(v))
    }

    /// The version a listed name holds now, a conflict copy's too
    pub fn version_at(&self, name: &str) -> Option<VersionId> {
        self.resolve(name).ok().map(|v| v.id)
    }

    /// What became of a version: itself while it is there, or the one it was
    /// saved over by or renamed to, followed to the newest this device can
    /// read. None where it was deleted, and where two devices changed it at
    /// once: which of the two the file went on as cannot be told
    pub fn became(&self, was: VersionId) -> Option<VersionId> {
        let mut v = self.version(was).filter(|v| !v.deleted)?;
        // bounded: a hostile catalog's parents could make a ring
        for _ in 0..self.cat.index.versions.len() {
            if self.is_newest(v) {
                return Some(v.id);
            }
            let next: Vec<&Version> = self.cat.index.versions.of_path(&v.path).into_iter().filter(|c| c.parent == Some(v.id) && !self.coming.away.contains(&c.id)).collect();
            let [next] = next[..] else { return None };
            v = if next.deleted { arrival::moved_to(next, &|id| self.cat.index.versions.iter().find(|x| x.id == id))? } else { next };
        }
        None
    }

    /// The bytes of the file that was seen
    pub fn get_seen(&self, seen: VersionId) -> Result<Option<Vec<u8>>, Error> {
        self.as_seen(seen).map(|v| self.read_version(v)).transpose()
    }

    /// A save under `name` on the version that was seen there, a conflict
    /// copy's too (None: no file was). Where that moved on, the new bytes are
    /// a file of their own beside the other, as with `put_on`
    pub fn put_seen(&mut self, name: &str, reader: impl Read, seen: Option<VersionId>) -> Result<VersionId, Error> {
        let name = usable_name(name)?;
        let base = self.under_its_name(&name, seen)?;
        self.put_reader_at(name, reader, Base::Seen(base))
    }

    /// A save made before the program stopped, given again: that version if
    /// `made` holds just these bytes, else a save as any (`put_seen`)
    pub fn put_seen_again(&mut self, name: &str, reader: impl Read, seen: Option<VersionId>, made: VersionId) -> Result<VersionId, Error> {
        let name = usable_name(name)?;
        let base = self.under_its_name(&name, seen)?;
        self.put_reader_at(name, reader, Base::Again(base, made))
    }

    /// What this device sent and had no answer to when it stopped (sent.rs)
    pub fn sent(&self) -> Result<Vec<Vec<u8>>, Error> {
        sent::read(&self.dir, &self.ring)
    }

    /// The version the next change on this device makes
    pub fn next_version(&self) -> VersionId {
        VersionId { device: self.cat.device, seq: self.cat.seq + 1 }
    }

    /// The versions made on this device from `from` on, before `to` (None: to
    /// now), in the order they were made
    pub fn made_since(&self, from: VersionId, to: Option<VersionId>) -> Vec<&Version> {
        let end = to.filter(|t| t.device == from.device).map_or(u64::MAX, |t| t.seq);
        let mut made: Vec<&Version> = self.cat.index.versions.iter().filter(|v| v.id.device == from.device && (from.seq..end).contains(&v.id.seq)).collect();
        made.sort_by_key(|v| v.id.seq);
        made
    }

    /// The file that was seen renamed to `to`, over the version seen there
    /// (None: no file was); a newer one there is kept beside it
    pub fn rename_seen(&mut self, seen: VersionId, to: &str, over: Option<VersionId>) -> Result<Option<VersionId>, Error> {
        self.settle()?;
        let to = usable_name(to)?;
        let Some(v) = self.as_seen(seen).cloned() else { return Ok(None) };
        let over = if over == Some(seen) { over } else { self.under_its_name(&to, over)? };
        self.rename_version(v, to, Base::Seen(over)).map(Some)
    }

    /// The file that was seen deleted. Whether it was
    pub fn delete_seen(&mut self, seen: VersionId) -> Result<bool, Error> {
        self.settle()?;
        let Some(v) = self.as_seen(seen).cloned() else { return Ok(false) };
        self.delete_this(v).map(|()| true)
    }

    /// A folder renamed as one commit, while its files are exactly the
    /// versions seen in it. Onto a folder there is, the two are one: a file of
    /// a name both have is kept beside the other, never over it
    pub fn rename_folder_seen(&mut self, from: &str, to: &str, seen: &[VersionId]) -> Result<Option<Vec<FolderMove>>, Error> {
        self.settle()?;
        let (from, to) = (clean_path(from)?, usable_name(to)?);
        if to == from || to.starts_with(&format!("{from}/")) {
            return Err(Error::Refused(format!("{from:?} cannot move into itself")));
        }
        let moving = self.under(&from);
        if moving.is_empty() {
            return Err(Error::NotFound(from));
        }
        let files: BTreeSet<VersionId> = moving.iter().filter(|(v, _)| !is_folder_entry(&v.path)).map(|(v, _)| v.id).collect();
        if files != seen.iter().copied().collect() {
            return Ok(None);
        }
        let listed = |c: &Client, folder: &str| -> BTreeMap<VersionId, String> { c.list_under(&format!("{folder}/")).into_iter().map(|l| (l.version, l.name)).collect() };
        let names = listed(self, &from);
        let at = |v: &Version| [to.as_bytes(), &v.path[from.len()..]].concat();
        let moved = self.move_beside(moving.into_iter().map(|(v, conflict)| (at(&v), v, conflict)).collect())?;
        let now_names = listed(self, &to);
        Ok(Some(moved.into_iter().filter_map(|(was, now)| Some(FolderMove { from: names.get(&was)?.clone(), was, to: now_names.get(&now)?.clone(), now })).collect()))
    }

    /// A folder's own entry deleted, and nothing in it: a folder that holds
    /// files still shows by their names. Whether there was one
    pub fn delete_folder_entry(&mut self, path: &str) -> Result<bool, Error> {
        self.settle()?;
        let entry = format!("{}/", clean_path(path)?);
        let going: Vec<Version> = self.heads_of(&entry);
        Ok(!going.is_empty() && self.delete_these(going)? > 0)
    }

    // A conflict copy changed under the name it is listed by becomes a file of
    // that name first, so the change goes on it and no copy is left beside
    fn under_its_name(&mut self, name: &str, seen: Option<VersionId>) -> Result<Option<VersionId>, Error> {
        let Some(v) = seen.and_then(|s| self.as_seen(s)).filter(|v| v.path != name.as_bytes()).cloned() else { return Ok(seen) };
        if self.live_head(name).is_some() {
            return Ok(seen);
        }
        self.rename_version(v, name.to_string(), Base::Seen(None)).map(Some)
    }
}
