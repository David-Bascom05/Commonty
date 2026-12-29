//! A save on a known version: on top of it, or beside what replaced it.
use super::*;

/// What a new version replaces: the path's head now, or the version an edit
/// was based on (None: the editor saw no file there)
#[derive(Clone, Copy, Debug)]
pub(super) enum Base {
    Head,
    On(Option<VersionId>),
    /// the same, for a change to join later: one saved before is the answer
    /// only while nothing was made from it
    Beside(Option<VersionId>),
    /// a change made in the folder (seen.rs): always a version of its own, also
    /// of bytes that are there already, and it has the name from the others
    /// there, also where this device's clock is behind
    Seen(Option<VersionId>),
    /// the same, a save from before the program stopped: it may be that
    /// version already, and is where the bytes are the same
    Again(Option<VersionId>, VersionId),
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
            Base::On(Some(b)) | Base::Beside(Some(b)) | Base::Seen(Some(b)) | Base::Again(Some(b), _) => self.cat.index.versions.of_path(path.as_bytes())
                .iter()
                .any(|v| v.id == b)
                .then_some(b),
            Base::On(None) | Base::Beside(None) | Base::Seen(None) | Base::Again(None, _) | Base::Late(_) => None,
        }
    }

    // when a new version of `path` is made: now, or for a change made in the
    // folder just after every other file of its name here, so the last one
    // made has the name whatever this device's clock says
    pub(super) fn time_for(&self, path: &str, parent: Option<VersionId>, base: Base) -> u64 {
        match base {
            Base::Late(made) => made,
            Base::Seen(_) | Base::Again(..) => self.heads_of(path).iter().filter(|v| Some(v.id) != parent).map(|v| v.time.saturating_add(1)).fold(self.now(), u64::max),
            _ => self.now(),
        }
    }

    // a version of `path` on the same base with the same bytes, already saved:
    // one that still stands, itself or in what was made from it, its content
    // kept. One deleted since is no answer to a new save, and a save given
    // again after a deletion it did not hear of brings the file back: seen
    // again rather than lost
    pub(super) fn same_save(&self, path: &str, content: Hash, parent: Option<VersionId>, base: Base) -> Option<VersionId> {
        // saved, or renamed or deleted since: that version all the same
        if let Base::Again(_, made) = base {
            return self.version(made).filter(|v| !v.deleted && v.content == content).map(|v| v.id);
        }
        // (in the folder two files of the same bytes are two)
        if matches!(base, Base::Head | Base::Seen(_)) {
            return None;
        }
        let all = self.cat.index.versions.of_path(path.as_bytes());
        let gone = &self.cat.index.forgotten;
        let mut like = all
            .iter()
            .filter(|v| !v.deleted && v.content == content && v.parent == parent && !contains_id(gone, &v.id))
            .peekable();
        like.peek()?;
        let made_from: BTreeMap<VersionId, Option<VersionId>> = all.iter().map(|v| (v.id, v.parent)).collect();
        let mut standing = BTreeSet::new();
        for head in self.heads_of(path) {
            if matches!(base, Base::Beside(_)) {
                standing.insert(head.id);
                continue;
            }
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

    // a change made on `base`, for the next join to find: what was made from
    // the same save since may have taken it off again, so that is no answer
    pub(crate) fn put_beside(&mut self, path: &str, data: &[u8], base: Option<VersionId>) -> Result<VersionId, Error> {
        self.put_at(usable_name(path)?, data, Base::Beside(base))
    }

    /// `put_on`, read in segments
    pub fn put_reader_on(&mut self, path: &str, reader: impl Read, base: Option<VersionId>) -> Result<VersionId, Error> {
        self.put_reader_at(usable_name(path)?, reader, Base::On(base))
    }
}
