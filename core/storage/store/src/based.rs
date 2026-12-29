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
            Base::On(Some(b)) | Base::Beside(Some(b)) => self.cat.index.versions.of_path(path.as_bytes())
                .iter()
                .any(|v| v.id == b)
                .then_some(b),
            Base::On(None) | Base::Beside(None) | Base::Late(_) => None,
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

    /// `put_on` with the versions in `gone` that still stand let go for it, all
    /// in one commit and at one time: a crash leaves all of it or none, and
    /// `merged` knows from it what the save was made from (as `put_over`)
    pub fn put_on_for(&mut self, path: &str, data: &[u8], base: Option<VersionId>, gone: &[VersionId]) -> Result<VersionId, Error> {
        let path = usable_name(path)?;
        let cuts = pipeline::cut(data);
        let ids = pipeline::name_chunks(self.ring.naming(), data, &cuts);
        self.pin(&ids);
        let known = |id: &Hash| self.has_chunk(id);
        let done = pipeline::prepare(data, &cuts, &ids, &known)
            .and_then(|prepared| self.append_chunks(prepared))
            .and_then(|refs| self.commit_for(&path, refs, data.len() as u64, base, gone));
        self.unpin(&ids);
        done
    }

    fn commit_for(&mut self, path: &str, refs: Vec<ChunkRef>, size: u64, base: Option<VersionId>, gone: &[VersionId]) -> Result<VersionId, Error> {
        let (id, new) = self.add_version(path, refs, size, false, Base::On(base));
        let mut all = if new { vec![id] } else { vec![] };
        // the save itself takes its base's place, and is none of those let go
        let over: Vec<VersionId> = self.heads_of(path).iter().map(|v| v.id).filter(|v| *v != id && gone.contains(v)).collect();
        if !over.is_empty() {
            let time = self.cat.index.versions.of_path(path.as_bytes()).iter().find(|v| v.id == id).map_or_else(|| self.now(), |v| v.time);
            let empty = self.manifest_hash(&[]);
            self.pending.push(Entry::Manifest(empty, vec![]));
            self.cat.manifests.insert(empty, vec![].into());
            for o in over {
                let v = Version { id: self.cat.next_id(), path: path.as_bytes().to_vec(), parent: Some(o), content: empty, size: 0, time, deleted: true };
                all.push(v.id);
                self.pending.push(Entry::Version(v.clone()));
                self.insert_version(v);
            }
            self.pending.push(Entry::Seq(self.cat.seq));
        }
        if all.is_empty() { self.settle()?; } else { self.commit_new(&all)?; }
        Ok(id)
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
