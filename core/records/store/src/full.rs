//! A disk without room, for tests of what stands on the store: nothing is
//! written to the journals of a folder while its [`Full`] is held
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

static FULL: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
fn all() -> MutexGuard<'static, Vec<PathBuf>> {
    FULL.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Full(PathBuf);

impl Full {
    pub fn of(dir: &Path) -> Full {
        all().push(dir.into());
        Full(dir.into())
    }
}

impl Drop for Full {
    fn drop(&mut self) {
        let mut all = all();
        if let Some(at) = all.iter().position(|d| *d == self.0) {
            all.remove(at);
        }
    }
}

pub(crate) fn room(file: &Path) -> io::Result<()> {
    match all().iter().any(|dir| file.starts_with(dir)) {
        true => Err(io::ErrorKind::StorageFull.into()),
        false => Ok(()),
    }
}
