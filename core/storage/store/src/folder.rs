//! One program at a time works on a folder. Whoever opens it to write holds the
//! system's lock on the file `lock` in it until it closes the folder: the lock
//! goes with the process however it ends, so nothing is left to clear away.
//! One program may open its own folder more than once. On a disk that takes no
//! locks the folder opens all the same, and a line says so.

use crate::Error;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};

const LOCK: &str = "lock";
// which program has it, beside the lock: a locked file is not readable on Windows
const WHO: &str = "lock.who";

// this process's folders: the locked file, and how many holds there are on it
static HELD: LazyLock<Mutex<HashMap<PathBuf, (File, usize)>>> = LazyLock::new(Default::default);

fn held() -> MutexGuard<'static, HashMap<PathBuf, (File, usize)>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// A hold on a folder; the folder is free again when the last one is dropped.
pub struct Folder(PathBuf);

/// The folder for this program, or who has it. The folder must be there.
pub fn hold(dir: &Path) -> Result<Folder, Error> {
    let dir = fs::canonicalize(dir)?;
    let mut held = held();
    if let Some((_, holds)) = held.get_mut(&dir) {
        *holds += 1;
        return Ok(Folder(dir));
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(dir.join(LOCK))?;
    if held_elsewhere(&dir, try_lock(&file)) {
        let who = fs::read_to_string(dir.join(WHO)).unwrap_or_else(|_| "another program".into());
        return Err(Error::Refused(format!("{} is in use by {who}: close it and try again", dir.display())));
    }
    let program = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    // only for the message above: a folder is not refused over it
    let _ = fs::write(dir.join(WHO), format!("{} (process {})", program.unwrap_or_else(|| "a program".into()), std::process::id()));
    held.insert(dir.clone(), (file, 1));
    Ok(Folder(dir))
}

// only another process's lock refuses a folder: a disk that takes none (some
// network and user-space file systems) would otherwise never open at all
fn held_elsewhere(dir: &Path, locked: io::Result<bool>) -> bool {
    match locked {
        Ok(ours) => !ours,
        Err(e) => {
            eprintln!("{}: this disk takes no file locks, so nothing keeps a second program off it: {e}", dir.display());
            false
        }
    }
}

/// The process the folder's note names as having it.
pub fn holder(dir: &Path) -> Option<u32> {
    fs::read_to_string(dir.join(WHO)).ok()?.rsplit_once("(process ")?.1.strip_suffix(')')?.parse().ok()
}

impl Drop for Folder {
    fn drop(&mut self) {
        let mut held = held();
        if let Some((_, holds)) = held.get_mut(&self.0) {
            *holds -= 1;
            if *holds == 0 {
                // closed under the map's lock: the next hold finds it free
                held.remove(&self.0);
            }
        }
    }
}

// false when another process holds it
#[cfg(unix)]
fn try_lock(file: &File) -> io::Result<bool> {
    match rustix::fs::flock(file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(true),
        Err(e) if e == rustix::io::Errno::WOULDBLOCK => Ok(false),
        Err(e) => Err(e.into()),
    }
}

#[cfg(windows)]
fn try_lock(file: &File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::ERROR_LOCK_VIOLATION, Storage::FileSystem::LockFile};
    // SAFETY: the file owns this valid handle; locking one byte changes no
    // file content. Closing the handle releases the lock. LockFile never waits
    if unsafe { LockFile(file.as_raw_handle(), 0, 0, 1, 0) } != 0 {
        return Ok(true);
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32) {
        Ok(false)
    } else {
        Err(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_another_programs_lock_refuses_a_folder() {
        let dir = Path::new("a folder");
        assert!(!held_elsewhere(dir, Ok(true)));
        assert!(held_elsewhere(dir, Ok(false)));
        assert!(!held_elsewhere(dir, Err(io::ErrorKind::Unsupported.into())), "a disk without locks must open");
    }
}
