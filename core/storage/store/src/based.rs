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
    /// `On`, for a save that was kept elsewhere until now
    Saved(Option<VersionId>, Saved),
}

/// A save kept outside storage until storage has it, and given again when
/// nobody knows whether it was: what tells its own version from another with
/// the same bytes
#[derive(Clone, Copy, Debug)]
pub struct Saved {
    /// when it was made, in seconds: its version's time
    pub at: u64,
    /// the version an earlier save of the name became: its own came after.
    /// Of another device: the save is from a storage this one replaced
    pub after: Option<VersionId>,
}

impl Saved {
    // whether `v`, made by `device`, can be what this save became
    fn may_be(&self, v: &Version, device: u64) -> bool {
        v.id.device == device && v.time >= self.at && self.after.is_none_or(|a| a.device != device || v.id.seq > a.seq)
    }

    // the storage it is from may have sent it, as the device it was then
    fn carried(&self, device: u64) -> bool {
        self.after.is_some_and(|a| a.device != device)
    }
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
            Base::On(Some(b)) | Base::Beside(Some(b)) | Base::Seen(Some(b)) | Base::Again(Some(b), _) | Base::Saved(Some(b), _) => self.cat.index.versions.of_path(path.as_bytes())
                .iter()
                .any(|v| v.id == b)
                .then_some(b),
            Base::On(None) | Base::Beside(None) | Base::Seen(None) | Base::Again(None, _) | Base::Saved(None, _) | Base::Late(_) => None,
        }
    }

    // when a new version of `path` is made: now, but
    // - a save that waited, when it was typed, not when storage took it, or it
    //   would stand before what another device changed since. No earlier than
    //   what it was made from or takes the place of (`over`), and never ahead
    //   of now
    // - a change made in the folder, just after every other file of its name
    //   here, so the last one made has the name whatever this device's clock says
    pub(super) fn time_for(&self, path: &str, parent: Option<VersionId>, base: Base, over: &[VersionId]) -> u64 {
        match base {
            Base::Late(made) => made,
            Base::Seen(_) | Base::Again(..) => self.heads_of(path).iter().filter(|v| Some(v.id) != parent).map(|v| v.time.saturating_add(1)).fold(self.now(), u64::max),
            Base::Saved(on, s) => {
                let of = self.cat.index.versions.of_path(path.as_bytes());
                let before = of.iter().filter(|v| Some(v.id) == on || Some(v.id) == s.after || over.contains(&v.id)).map(|v| v.time).max();
                s.at.max(before.unwrap_or(0)).min(self.now())
            }
            _ => self.now(),
        }
    }

    // a version of `path` on the same base with the same bytes, already saved:
    // one that still stands, itself or in what was made from it, its content
    // kept. One deleted since is no answer to a new save, and a save given
    // again after a deletion it did not hear of brings the file back: seen
    // again rather than lost. For a `Saved`, only a version that can be its
    // own: another's with the same bytes is no answer to it, unless the save
    // was carried here from a storage this one replaced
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
            .filter(|v| if let Base::Saved(_, s) = base { s.carried(self.cat.device) || s.may_be(v, self.cat.device) } else { true })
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

    /// `put_on` for a save kept elsewhere until now: given twice it is one
    /// version, and never taken for another save with the same bytes
    pub fn put_saved(&mut self, path: &str, data: &[u8], base: Option<VersionId>, saved: Saved) -> Result<VersionId, Error> {
        self.put_at(usable_name(path)?, data, Base::Saved(base, saved))
    }

    /// `put_saved`, taking the place of the versions in `over`, those another
    /// one took the place of since too: all in one commit, by which it is known
    /// later that the save was made from them (`merged`). In two, what the save
    /// had let go of came back
    pub fn put_saved_for(&mut self, path: &str, data: &[u8], base: Option<VersionId>, saved: Saved, over: &[VersionId]) -> Result<VersionId, Error> {
        let (path, on) = (usable_name(path)?, Base::Saved(base, saved));
        let there: BTreeSet<VersionId> = self.cat.index.versions.of_path(path.as_bytes()).iter().filter(|v| !v.deleted).map(|v| v.id).collect();
        let over: Vec<VersionId> = over.iter().copied().filter(|v| there.contains(v)).collect();
        if over.is_empty() {
            return self.put_at(path, data, on);
        }
        let cuts = pipeline::cut(data);
        let ids = pipeline::name_chunks(self.ring.naming(), data, &cuts);
        self.pin(&ids);
        let done = self.put_for(&path, data, (&cuts, &ids), on, &over);
        self.unpin(&ids);
        done
    }

    fn put_for(&mut self, path: &str, data: &[u8], (cuts, ids): (&[(usize, usize)], &[Hash]), on: Base, over: &[VersionId]) -> Result<VersionId, Error> {
        let known = |id: &Hash| self.has_chunk(id);
        let prepared = pipeline::prepare(data, cuts, ids, &known)?;
        let refs = self.append_chunks(prepared)?;
        let parent = self.parent_for(path, on);
        // given before, and cut off: only what it replaced is left to go
        if let Some(there) = self.same_save(path, self.manifest_hash(&refs), parent, on) {
            let live: Vec<VersionId> = self.heads_of(path).iter().map(|v| v.id).collect();
            for v in over.iter().filter(|v| **v != there && live.contains(v)) {
                self.delete_version(path, *v)?;
            }
            return Ok(there);
        }
        // what the save is made on goes by being its parent
        let over: Vec<VersionId> = over.iter().copied().filter(|v| Some(*v) != parent).collect();
        let time = self.time_for(path, parent, on, &over);
        self.commit_over(path, refs, data.len() as u64, parent, time, &over)
    }

    /// The versions of `path` that stand and can be what a save became of which
    /// nobody knows whether storage had it: made by this device on one of
    /// `on`, and no older than the save
    pub fn saved_as(&self, path: &str, on: &[Option<VersionId>], saved: Saved) -> Vec<VersionId> {
        let own = self.heads_of(path).into_iter().filter(|v| on.contains(&v.parent) && saved.may_be(v, self.cat.device));
        own.map(|v| v.id).collect()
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
