//! A save on a known version: on top of it, or beside what replaced it.
use super::*;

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

/// A name with parts between single slashes, none empty, `.` or `..`, and no
/// backslash or NUL: one that cannot climb out of a folder on any system
pub fn safe_name(path: &[u8]) -> bool {
    !path.is_empty()
        && path
            .split(|b| *b == b'/')
            .all(|p| !p.is_empty() && p != b"." && p != b".." && !p.contains(&b'\\') && !p.contains(&0))
}

pub(super) fn usable_name(name: &str) -> Result<String, Error> {
    if safe_name(name.as_bytes()) {
        Ok(name.to_string())
    } else {
        Err(Error::Refused(format!("not a usable name: {name:?}")))
    }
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

    // a version of `path` on the same base with the same bytes, already saved:
    // one that still stands, itself or in what was made from it, its content
    // kept. One deleted since is no answer to a new save, and a save given
    // again after a deletion it did not hear of brings the file back: seen
    // again rather than lost
    pub(super) fn same_save(&self, path: &str, content: Hash, parent: Option<VersionId>, base: Base) -> Option<VersionId> {
        if matches!(base, Base::Head) {
            return None;
        }
        let all = &self.cat.index.versions[self.path_range(path)];
        let gone = &self.cat.index.forgotten;
        let mut like = all
            .iter()
            .filter(|v| !v.deleted && v.content == content && v.parent == parent && !contains_id(gone, &v.id))
            .peekable();
        like.peek()?;
        let made_from: BTreeMap<VersionId, Option<VersionId>> = all.iter().map(|v| (v.id, v.parent)).collect();
        let mut standing = BTreeSet::new();
        for head in self.heads_of(path) {
            let mut at = Some(head.id);
            while let Some(id) = at.filter(|id| standing.insert(*id)) {
                at = made_from.get(&id).copied().flatten();
            }
        }
        like.find(|v| standing.contains(&v.id)).map(|v| v.id)
    }

    /// A save on top of the version the edit was based on. If the path moved
    /// on since (another device's version arrived), the new bytes are a
    /// second head beside it, shown under its conflict name: nothing is
    /// overwritten unseen.
    pub fn put_on(&mut self, path: &str, data: &[u8], base: Option<VersionId>) -> Result<VersionId, Error> {
        self.put_at(usable_name(path)?, data, Base::On(base))
    }

    /// The same, read in segments
    pub fn put_reader_on(&mut self, path: &str, reader: impl Read, base: Option<VersionId>) -> Result<VersionId, Error> {
        self.put_reader_at(usable_name(path)?, reader, Base::On(base))
    }

    /// This very version of `path` given the name `to`, as one change: the
    /// same content under the new name, the old one ended. Refused if the
    /// version is not there any more (replaced, renamed or deleted since the
    /// caller saw it), so nothing else is ever moved for it; one that waited,
    /// offline, says by version what it means, as a conflict copy's name can
    /// pass to another copy. `base`: the version of `to` the caller knew, as in
    /// `put_on` (None: no file there); what came there since is not replaced,
    /// the two stand beside each other
    pub fn rename_version(&mut self, path: &str, version: VersionId, to: &str, base: Option<VersionId>) -> Result<VersionId, Error> {
        let path = usable_name(path)?;
        let to = usable_name(to)?;
        let Some(src) = self.heads_of(&path).into_iter().find(|v| v.id == version) else {
            return Err(Error::Refused(format!("{path} is not the file it was when it was to be renamed: it was changed, renamed or deleted since")));
        };
        let over = self.parent_for(&to, Base::On(base));
        if to == path && over == Some(src.id) {
            return Ok(src.id);
        }
        self.end(&src);
        let id = self.cat.next_id();
        // onto a free name the history follows the file; onto a file it goes
        // on from that one
        let parent = over.filter(|t| *t != src.id).or(Some(src.id));
        let moved = Version { id, path: to.into_bytes(), parent, time: self.now(), ..src };
        self.pending.push(Entry::Version(moved.clone()));
        self.pending.push(Entry::Seq(self.cat.seq));
        self.insert_version(moved);
        self.commit_log()?;
        Ok(id)
    }
}
