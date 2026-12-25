//! The drive's storage calls on the storage client (files-drive.md, What
//! storage needs for it): saves on a known version, renames and folder
//! renames as one change, folder entries, deletions kept in history. The
//! person's own storage; a space's storage commits through its own layer.
use crate::store::{DriveStore, Listing, Root, Spot, StageId, StoreError};
use crate::tree::File;
use commonty_storage::client::Client;
use commonty_storage::Error;
use commonty_storage_core::index::VersionId;
use std::io::Read;

/// The client, with where each staged change's bytes are read from
pub struct Own<'a> {
    pub client: &'a mut Client,
    pub staged: &'a dyn Fn(StageId) -> std::io::Result<Box<dyn Read>>,
}

fn err(e: Error) -> StoreError {
    match e {
        Error::NotFound(n) => StoreError::Missing(n),
        Error::Refused(r) => StoreError::Refused(r),
        Error::Io(_) | Error::NoRoom { .. } | Error::NotEnoughPieces { .. } | Error::NotUploaded(_) => StoreError::Later(e.to_string()),
        e => StoreError::Refused(e.to_string()),
    }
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
        let reader = (self.staged)(stage).map_err(|e| StoreError::Missing(e.to_string()))?;
        self.client.put_reader_on(path, reader, base).map_err(err)
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>) -> Result<VersionId, StoreError> {
        let (from, to) = (self.own(from)?, self.own(to)?);
        self.client.rename_on(from, to, over).map_err(err)
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot) -> Result<(), StoreError> {
        let (from, to) = (self.own(from)?, self.own(to)?);
        self.client.rename_folder(from, to).map(|_| ()).map_err(err)
    }
    // the bytes read and saved again under the second name: storage keeps
    // no shared reference between two names yet
    fn copy(&mut self, from: &Spot, to: &Spot) -> Result<VersionId, StoreError> {
        let (from, to) = (self.own(from)?, self.own(to)?);
        let bytes = self.client.get(from).map_err(err)?;
        self.client.put_on(to, &bytes, None).map_err(err)
    }
    fn delete(&mut self, at: &Spot, folder: bool) -> Result<(), StoreError> {
        let path = self.own(at)?;
        if folder {
            return self.client.delete_folder(path).map(|_| ()).map_err(err);
        }
        self.client.delete(path).map_err(err)
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        let path = self.own(at)?;
        self.client.make_folder(path).map(|_| ()).map_err(err)
    }
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError> {
        let path = self.own(at)?;
        self.client.restore(path, version).map_err(err)
    }
}
