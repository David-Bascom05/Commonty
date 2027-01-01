//! One program at a time works on a folder. Whoever opens it to write holds the
//! system's lock on the file `lock` in it until it closes the folder: the lock
//! goes with the process however it ends, so nothing is left to clear away.
//! One program may open its own folder more than once: only the newest opening
//! writes in it (`Turn`). On a disk that takes no locks the folder opens all
//! the same, and a line says so.

use crate::boxes::Faults;
use crate::Error;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::ops::Deref;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak};

const LOCK: &str = "lock";
// which program has it, beside the lock: a locked file is not readable on Windows
const WHO: &str = "lock.who";

// this process's folders: the locked file, how many holds there are on it, and
// the number of the newest
type Held = HashMap<PathBuf, (File, usize, Arc<Mutex<u64>>)>;
static HELD: LazyLock<Mutex<Held>> = LazyLock::new(Default::default);
// the numbers of folders closed since, as long as a `Turn` from before is kept
// somewhere: the next opening counts on from them, so that one is over
static NUMBERS: LazyLock<Mutex<HashMap<PathBuf, Weak<Mutex<u64>>>>> = LazyLock::new(Default::default);

// the folder's numbers, those a kept `Turn` still has or new ones
fn numbers(dir: &Path) -> Arc<Mutex<u64>> {
    let mut all = NUMBERS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|_, n| n.strong_count() > 0);
    if let Some(kept) = all.get(dir).and_then(Weak::upgrade) {
        return kept;
    }
    let new = Arc::default();
    all.insert(dir.to_path_buf(), Arc::downgrade(&new));
    new
}

fn held() -> MutexGuard<'static, Held> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// A hold on a folder; the folder is free again when the last one is dropped.
pub struct Folder(PathBuf, Turn);

/// Whose turn it is to write in a folder: the newest opening's. An app's lock
/// does not wait for a sync under way, so the next unlock may open the folder
/// while the client before is still at work. That one writes nothing more: what
/// it holds is older than what the new one read and has saved since. A write
/// under way when the folder is opened again ends first, so it is read. Kept
/// after the folder was closed, it is over all the same at the next opening
#[derive(Clone, Default)]
pub struct Turn {
    newest: Arc<Mutex<u64>>,
    mine: u64,
}

impl Turn {
    fn next(newest: Arc<Mutex<u64>>) -> Turn {
        let mine = {
            let mut n = newest.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            *n
        };
        Turn { newest, mine }
    }

    /// Held for one write, never across a call that writes too; refused once
    /// the folder was opened again
    pub fn take(&self) -> io::Result<MutexGuard<'_, u64>> {
        let newest = self.newest.lock().unwrap_or_else(|e| e.into_inner());
        if *newest != self.mine {
            return Err(io::Error::other("the folder was opened again since: nothing more is written from before"));
        }
        Ok(newest)
    }
}

/// A client's folder, and its turn to write there
#[derive(Clone)]
pub(crate) struct Dir {
    path: PathBuf,
    turn: Turn,
}

impl Dir {
    /// One nobody else has open yet (`held`)
    pub(crate) fn new(path: &Path) -> Dir {
        Dir { path: path.to_path_buf(), turn: Turn::default() }
    }

    pub(crate) fn held(&mut self, by: &Folder) {
        self.turn = by.1.clone();
    }

    pub(crate) fn turn(&self) -> Turn {
        self.turn.clone()
    }

    pub(crate) fn writing(&self) -> io::Result<MutexGuard<'_, u64>> {
        self.turn.take()
    }

    pub(crate) fn remove(&self, file: impl AsRef<Path>) -> io::Result<()> {
        let _turn = self.writing()?;
        fs::remove_file(file)
    }

    /// `remove`, and gone after a power cut too. One that was gone already is
    /// flushed as well: the try before may have stopped short of it
    pub(crate) fn remove_flushed(&self, name: &str) -> io::Result<()> {
        match self.remove(self.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        crate::boxes::sync_dir(self)
    }
}

impl Deref for Dir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

/// `boxes::atomic_write` into a client's folder, while it is its turn
pub(crate) fn atomic_write(dir: &Dir, name: &str, bytes: &[u8], faults: Option<&Faults>) -> io::Result<()> {
    let _turn = dir.writing()?;
    crate::boxes::atomic_write(dir, name, bytes, faults)
}

/// The folder for this program, or who has it. The folder must be there. The
/// clients that had it open before write nothing in it from here on
pub fn hold(dir: &Path) -> Result<Folder, Error> {
    let dir = fs::canonicalize(dir)?;
    let mut held = held();
    if let Some((_, holds, newest)) = held.get_mut(&dir) {
        *holds += 1;
        let newest = newest.clone();
        // a write under way is waited for, and no other folder waits with it
        drop(held);
        return Ok(Folder(dir, Turn::next(newest)));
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
    let newest = numbers(&dir);
    held.insert(dir.clone(), (file, 1, Arc::clone(&newest)));
    drop(held);
    Ok(Folder(dir, Turn::next(newest)))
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
        if let Some((_, holds, _)) = held.get_mut(&self.0) {
            *holds -= 1;
            if *holds == 0 {
                // let go and closed under the map's lock: the next hold finds
                // it free
                if let Some((file, ..)) = held.remove(&self.0) {
                    unlock(&file);
                }
            }
        }
    }
}

// false when another process holds it
#[cfg(unix)]
pub(crate) fn try_lock(file: &File) -> io::Result<bool> {
    match rustix::fs::flock(file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(true),
        Err(e) if e == rustix::io::Errno::WOULDBLOCK => Ok(false),
        Err(e) => Err(e.into()),
    }
}

// Let go by itself, not by closing the file: a program this one is starting
// has a copy of it for a moment (from fork to exec), and with it the lock
#[cfg(unix)]
pub(crate) fn unlock(file: &File) {
    let _ = rustix::fs::flock(file, rustix::fs::FlockOperation::Unlock);
}

// Windows lets go of a closed file's locks when it comes to it
#[cfg(windows)]
pub(crate) fn unlock(file: &File) {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: the file owns this valid handle; the byte is the one locked
    unsafe { windows_sys::Win32::Storage::FileSystem::UnlockFile(file.as_raw_handle(), 0, 0, 1, 0) };
}

#[cfg(windows)]
pub(crate) fn try_lock(file: &File) -> io::Result<bool> {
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
    fn opening_a_folder_again_waits_for_a_write_under_way() {
        let tmp = tempfile::tempdir().unwrap();
        let first = hold(tmp.path()).unwrap();
        let mut dir = Dir::new(tmp.path());
        dir.held(&first);
        let write = dir.writing().unwrap();
        std::thread::scope(|s| {
            let again = s.spawn(|| hold(tmp.path()).map(|_| std::fs::read(tmp.path().join("file")).unwrap()));
            // the other opening is counted, and waits
            let at = fs::canonicalize(tmp.path()).unwrap();
            while held().get(&at).unwrap().1 < 2 {
                std::thread::yield_now();
            }
            std::fs::write(tmp.path().join("file"), b"whole").unwrap();
            assert!(!again.is_finished());
            drop(write);
            assert_eq!(again.join().unwrap().unwrap(), b"whole");
        });
        assert!(dir.writing().is_err() && atomic_write(&dir, "file", b"old", None).is_err());
        assert_eq!(std::fs::read(tmp.path().join("file")).unwrap(), b"whole");
    }

    #[test]
    fn a_turn_kept_after_the_folder_closed_is_over_when_it_opens_again() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = hold(tmp.path()).unwrap();
        let kept = folder.1.clone();
        drop(folder);
        let again = hold(tmp.path()).unwrap();
        assert!(kept.take().is_err() && again.1.take().is_ok());
        // and so at every opening after, whichever of them is kept
        let second = again.1.clone();
        drop(again);
        let third = hold(tmp.path()).unwrap();
        assert!(kept.take().is_err() && second.take().is_err() && third.1.take().is_ok());
        // another folder's is not touched
        let other = tempfile::tempdir().unwrap();
        let _other = hold(other.path()).unwrap();
        assert!(third.1.take().is_ok());
        // nothing is noted of a folder no one has a turn in
        let at = fs::canonicalize(tmp.path()).unwrap();
        drop((kept, second, third));
        assert!(NUMBERS.lock().unwrap().get(&at).is_none_or(|n| n.strong_count() == 0));
    }

    #[test]
    fn only_another_programs_lock_refuses_a_folder() {
        let dir = Path::new("a folder");
        assert!(!held_elsewhere(dir, Ok(true)));
        assert!(held_elsewhere(dir, Ok(false)));
        assert!(!held_elsewhere(dir, Err(io::ErrorKind::Unsupported.into())), "a disk without locks must open");
    }
}
