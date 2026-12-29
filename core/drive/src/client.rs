//! The drive's storage calls on the storage client (files-drive.md, What
//! storage needs for it): saves on a known version, renames and folder
//! renames as one change, folder entries, deletions kept in history. The
//! person's own storage; a space's storage commits through its own layer.
use crate::store::{DriveStore, Held, Listing, Made, Moved, Root, Spot, StageId, Step, StoreError};
use crate::tree::File;
use commonty_storage::client::Client;
use commonty_storage::Error;
use commonty_storage_core::index::VersionId;
use std::collections::BTreeSet;
use std::io::Read;

/// The client, with where each staged change's bytes are read from
pub struct Own<'a> {
    pub client: &'a mut Client,
    pub staged: &'a dyn Fn(StageId) -> std::io::Result<Box<dyn Read>>,
}

/// A storage error as the drive takes it
pub fn err(e: Error) -> StoreError {
    match e {
        Error::NotFound(n) => StoreError::Missing(n),
        Error::Refused(r) => StoreError::Refused(r),
        Error::Io(_) | Error::NoRoom { .. } | Error::NotEnoughPieces { .. } | Error::NotUploaded(_) => StoreError::Later(e.to_string()),
        e => StoreError::Refused(e.to_string()),
    }
}

/// Staged bytes that do not open: gone for good only when there are none,
/// else tried again
pub(crate) fn unread(e: std::io::Error) -> StoreError {
    if e.kind() == std::io::ErrorKind::NotFound {
        StoreError::Missing(e.to_string())
    } else {
        StoreError::Later(e.to_string())
    }
}

// A change is only ever made on a version that was seen
fn seen(path: &str, base: Option<VersionId>) -> Result<VersionId, StoreError> {
    base.ok_or_else(|| StoreError::Changed(path.into()))
}

/// A storage listing as the drive's tree takes it
pub fn file(l: commonty_storage::client::Listed) -> File {
    File { path: l.name.into_bytes(), version: Some(l.version), size: l.size, time: l.time, conflict: l.conflict }
}

impl Own<'_> {
    fn own<'s>(&self, at: &'s Spot) -> Result<&'s str, StoreError> {
        match at.root {
            Root::Own => Ok(&at.path),
            Root::Space(_) => Err(StoreError::Later("a space's files commit through its own storage".into())),
        }
    }
    // the file is not at the version seen: another has its name, or none has
    fn moved_on(&self, name: &str) -> StoreError {
        match self.client.version_at(name) {
            Some(_) => StoreError::Changed(name.into()),
            None => StoreError::Missing(name.into()),
        }
    }
}

impl DriveStore for Own<'_> {
    fn list(&self, root: &Root) -> Result<Listing, StoreError> {
        if *root != Root::Own {
            return Err(StoreError::Later("a space's files list through its own storage".into()));
        }
        Ok(Listing {
            files: self.client.list().into_iter().map(file).collect(),
            folders: self.client.folders().into_iter().map(String::into_bytes).collect(),
        })
    }
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        let path = self.own(at)?;
        let reader = (self.staged)(stage).map_err(unread)?;
        let before = self.client.version_at(path);
        match self.client.put_seen(path, reader, base) {
            // the disk failed: the save may be in the catalog all the same
            Err(e @ Error::Io(_)) if self.client.version_at(path) != before => {
                Err(StoreError::Unsure(e.to_string(), Made { version: self.client.version_at(path), moved: vec![] }))
            }
            r => r.map_err(err),
        }
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        let (from, to) = (self.own(from)?, self.own(to)?);
        self.client.rename_seen(seen(from, base)?, to, over).map_err(err)?.ok_or_else(|| self.moved_on(from))
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot, holds: &[Held]) -> Result<Vec<Moved>, StoreError> {
        let (from, to) = (self.own(from)?, self.own(to)?);
        let holds: Vec<VersionId> = holds.iter().filter_map(|h| h.version).collect();
        let moved = self.client.rename_folder_seen(from, to, &holds).map_err(err)?.ok_or_else(|| StoreError::Changed(from.into()))?;
        Ok(moved.into_iter().map(|m| Moved { from: Spot::own(&m.from), was: m.was, to: Spot::own(&m.to), now: m.now }).collect())
    }
    // the bytes read and saved again under the second name: storage keeps
    // no shared reference between two names yet
    fn copy(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        let (from, to) = (self.own(from)?, self.own(to)?);
        let bytes = self.client.get_seen(seen(from, base)?).map_err(err)?.ok_or_else(|| self.moved_on(from))?;
        self.client.put_seen(to, bytes.as_slice(), over).map_err(err)
    }
    fn delete(&mut self, at: &Spot, base: Option<VersionId>) -> Result<(), StoreError> {
        let path = self.own(at)?;
        if self.client.delete_seen(seen(path, base)?).map_err(err)? {
            Ok(())
        } else {
            Err(self.moved_on(path))
        }
    }
    fn delete_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        let path = self.own(at)?;
        self.client.delete_folder_entry(path).map(|_| ()).map_err(err)
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        let path = self.own(at)?;
        if self.client.version_at(path).is_some() {
            return Err(StoreError::Changed(path.into()));
        }
        self.client.make_folder(path).map(|_| ()).map_err(err)
    }
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError> {
        let path = self.own(at)?;
        let there = |c: &Client| -> BTreeSet<VersionId> { c.heads_of(path).iter().map(|v| v.id).collect() };
        let before = there(self.client);
        self.client.restore_beside(&[], &[], &[version]).map_err(err)?;
        there(self.client).difference(&before).next().copied().ok_or_else(|| StoreError::Changed(path.into()))
    }
    fn put_again(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>, made: VersionId) -> Result<VersionId, StoreError> {
        let path = self.own(at)?;
        let reader = (self.staged)(stage).map_err(unread)?;
        self.client.put_seen_again(path, reader, base, made).map_err(err)
    }
    fn next_version(&self) -> Option<VersionId> {
        Some(self.client.next_version())
    }
    fn made_since(&self, from: VersionId, to: Option<VersionId>) -> Vec<Step> {
        let step = |v: &commonty_storage_core::index::Version| Step { version: v.id, parent: v.parent, path: String::from_utf8_lossy(&v.path).into_owned(), deleted: v.deleted };
        self.client.made_since(from, to).into_iter().map(step).collect()
    }
}
