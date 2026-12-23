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
                // let go and closed under the map's lock: the next hold finds
                // it free
                if let Some((file, _)) = held.remove(&self.0) {
                    unlock(&file);
                }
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

// Let go by itself, not by closing the file: a program this one is starting
// has a copy of it for a moment (from fork to exec), and with it the lock
#[cfg(unix)]
fn unlock(file: &File) {
    let _ = rustix::fs::flock(file, rustix::fs::FlockOperation::Unlock);
}

// Windows lets go of a closed file's locks when it comes to it
#[cfg(windows)]
fn unlock(file: &File) {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: the file owns this valid handle; the byte is the one locked
    unsafe { windows_sys::Win32::Storage::FileSystem::UnlockFile(file.as_raw_handle(), 0, 0, 1, 0) };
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
    use crate::keys::{DeviceKey, FileDeviceKey, Key, KeySigner};
    use std::sync::Arc;

    // a part of a client that asks, as it goes, whether the folder is still held
    struct Asks(FileDeviceKey, PathBuf, Arc<Mutex<Vec<bool>>>);

    impl KeySigner for Asks {
        fn public(&self) -> Key {
            self.0.public()
        }
        fn sign(&self, message: &[u8]) -> [u8; 64] {
            self.0.sign(message)
        }
    }

    impl DeviceKey for Asks {
        fn seal_public(&self) -> Key {
            self.0.seal_public()
        }
        fn unseal(&self, sealed: &[u8]) -> Result<Vec<u8>, Error> {
            self.0.unseal(sealed)
        }
    }

    impl Drop for Asks {
        fn drop(&mut self) {
            // opened anew, so refused as another program would be
            let free = try_lock(&File::open(self.1.join(LOCK)).unwrap()).unwrap();
            self.2.lock().unwrap_or_else(|e| e.into_inner()).push(!free);
        }
    }

    #[test]
    #[cfg(unix)]
    fn the_folder_is_the_last_of_a_client_to_go() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, held) = (tmp.path().join("device"), Arc::new(Mutex::new(Vec::new())));
        let key = Arc::new(Asks(FileDeviceKey::from_secret([7; 32]), dir.clone(), held.clone()));
        let keys = crate::keys::Keys::from_master([9; 32]);
        drop(crate::Client::create_with(&dir, "laptop", keys, key).unwrap());
        assert_eq!(*held.lock().unwrap(), [true]);
        assert!(try_lock(&File::open(dir.join(LOCK)).unwrap()).unwrap(), "free once the client is gone");
    }

    #[test]
    fn only_another_programs_lock_refuses_a_folder() {
        let dir = Path::new("a folder");
        assert!(!held_elsewhere(dir, Ok(true)));
        assert!(held_elsewhere(dir, Ok(false)));
        assert!(!held_elsewhere(dir, Err(io::ErrorKind::Unsupported.into())), "a disk without locks must open");
    }
}
