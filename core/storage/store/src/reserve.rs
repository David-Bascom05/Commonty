//! Room a full disk keeps back, so that what makes room can still be said: a
//! device's catalog with a file deleted, and what the boxes note among
//! themselves. File data is refused before the reserve is touched. The rest
//! may use it, each account up to a limit, so nobody fills it. Nothing is kept
//! on the disk: a release without this reads the same files.
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

// a catalog is written whole beside the old one before it replaces it, so this
// holds the largest of them several times over
const MOST: u64 = 512 << 20;
// of a small disk, the share
const SHARE: u64 = 32;
// of the reserve, what one account may add while the disk is full
const ACCOUNT_SHARE: u64 = 4;
// what the smallest file takes of a disk
const BLOCK: u64 = 4096;

/// Free and total bytes, in place of the disk's (tests).
pub type Space = Arc<dyn Fn() -> io::Result<(u64, u64)> + Send + Sync>;

#[derive(Default)]
pub(crate) struct Reserve {
    space: Option<Space>,
    // what each account added since the disk ran into the reserve
    added: Mutex<HashMap<String, u64>>,
}

fn size(total: u64) -> u64 {
    MOST.min(total / SHARE)
}

// a file's bytes: a piece, or one waiting for its record
fn data(name: &str) -> bool {
    name.starts_with("incoming/") || name.split('/').any(|part| part == "pieces")
}

fn account(name: &str) -> &str {
    let mut parts = name.splitn(3, '/');
    match (parts.next(), parts.next()) {
        (Some("o"), Some(owner)) => owner,
        (first, _) => first.unwrap_or(""),
    }
}

impl Reserve {
    pub(crate) fn with_space(space: Space) -> Reserve {
        Reserve { space: Some(space), ..Reserve::default() }
    }

    fn disk(&self, root: &Path) -> io::Result<(u64, u64)> {
        match &self.space {
            Some(space) => space(),
            None => crate::boxes::disk_space(root),
        }
    }

    /// Free and total bytes, as told to whoever places data.
    pub(crate) fn space(&self, root: &Path) -> io::Result<(u64, u64)> {
        let (free, total) = self.disk(root)?;
        Ok((free.saturating_sub(size(total)), total))
    }

    /// Whether `len` bytes may be written at `name`.
    pub(crate) fn admit(&self, root: &Path, name: &str, len: u64) -> io::Result<()> {
        let (free, total) = self.disk(root)?;
        let mut added = self.added.lock().unwrap_or_else(|e| e.into_inner());
        if free >= size(total).saturating_add(len) {
            added.clear();
            return Ok(());
        }
        let old = std::fs::symlink_metadata(root.join(name)).ok().filter(|m| m.is_file()).map(|m| m.len());
        if data(name) {
            // the same piece sent again is already here
            return if old == Some(len) { Ok(()) } else { Err(io::ErrorKind::StorageFull.into()) };
        }
        let more = match old {
            Some(old) => len.saturating_sub(old),
            None => len.max(BLOCK),
        };
        if more == 0 {
            return Ok(());
        }
        let so_far = added.entry(account(name).to_string()).or_default();
        if so_far.saturating_add(more) > size(total) / ACCOUNT_SHARE {
            return Err(io::ErrorKind::StorageFull.into());
        }
        *so_far += more;
        Ok(())
    }
}
