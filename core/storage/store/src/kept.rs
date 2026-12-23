//! A file this device keeps for itself: read, written and set aside in one
//! way by everything that keeps one. No file and a file that cannot be read
//! are two answers: only the first may be taken for "nothing yet", and what
//! cannot be read is never written over.
use crate::boxes::atomic_write;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a read waits for an error that passes by itself
const PATIENCE: Duration = Duration::from_secs(2);
const PAUSE: Duration = Duration::from_millis(50);

/// Whether an error may be gone a moment later: too many files open, or the
/// file held by another program (a virus scanner on Windows)
fn passes(e: &io::Error) -> bool {
    if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock) {
        return true;
    }
    // ERROR_TOO_MANY_OPEN_FILES, ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
    #[cfg(windows)]
    let codes = [4, 32, 33];
    // ENFILE, EMFILE
    #[cfg(not(windows))]
    let codes = [23, 24];
    e.raw_os_error().is_some_and(|c| codes.contains(&c))
}

fn read_by(mut read: impl FnMut() -> io::Result<Vec<u8>>, mut wait: impl FnMut() -> bool) -> io::Result<Option<Vec<u8>>> {
    loop {
        match read() {
            Ok(b) => return Ok(Some(b)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) if passes(&e) && wait() => {}
            Err(e) => return Err(e),
        }
    }
}

/// What `path` holds; none only when there is no such file. An error that
/// passes by itself is waited out for a moment, any other is returned as it is
pub fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut left = PATIENCE;
    let wait = || {
        std::thread::sleep(PAUSE);
        left = left.saturating_sub(PAUSE);
        !left.is_zero()
    };
    read_by(|| std::fs::read(path), wait)
}

/// `bytes` kept at `path`, for this user alone: on the disk when this returns
/// Ok, and until then the file as it was
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file's name"));
    };
    atomic_write(dir, name, bytes, None)
}

/// A file that was read and is damaged, kept beside itself as
/// `<name>.unreadable-<n>` before anything new is written at its name. The
/// file itself stays, so a crash in between changes nothing; a copy already
/// there of the same bytes is enough
pub fn set_aside(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file's name"));
    };
    for n in 1u32.. {
        let aside = path.with_file_name(format!("{name}.unreadable-{n}"));
        match read(&aside)? {
            None => {
                write(&aside, bytes)?;
                return Ok(aside);
            }
            Some(held) if held == bytes => return Ok(aside),
            Some(_) => {}
        }
    }
    Err(io::Error::other("no name left to set it aside"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_no_file_is_nothing() {
        let dir = tempfile::TempDir::new().unwrap();
        let at = dir.path().join("kept");
        assert_eq!(read(&at).unwrap(), None);
        write(&at, b"one").unwrap();
        assert_eq!(read(&at).unwrap().unwrap(), b"one");
        // something there that does not read as a file
        std::fs::create_dir(dir.path().join("other")).unwrap();
        assert!(read(&dir.path().join("other")).is_err());
    }

    #[test]
    fn an_error_that_passes_is_waited_out_and_one_that_stays_is_returned() {
        let busy = || io::Error::from_raw_os_error(if cfg!(windows) { 32 } else { 24 });
        let (mut asked, mut waited) = (0, 0);
        let got = read_by(|| { asked += 1; if asked < 4 { Err(busy()) } else { Ok(b"here".to_vec()) } }, || { waited += 1; true });
        assert_eq!((got.unwrap().unwrap(), waited), (b"here".to_vec(), 3));
        let mut left = 5;
        let e = read_by(|| Err(busy()), || { left -= 1; left > 0 }).unwrap_err();
        assert_eq!(e.raw_os_error(), busy().raw_os_error(), "the error keeps its kind");
        assert!(read_by(|| Err(io::ErrorKind::PermissionDenied.into()), || panic!("waited for one that stays")).is_err());
    }

    #[test]
    fn what_is_set_aside_is_kept_once_and_never_written_over() {
        let dir = tempfile::TempDir::new().unwrap();
        let at = dir.path().join("kept");
        write(&at, b"damaged").unwrap();
        let one = set_aside(&at, b"damaged").unwrap();
        assert_eq!(set_aside(&at, b"damaged").unwrap(), one);
        let two = set_aside(&at, b"damaged again").unwrap();
        assert_eq!((std::fs::read(&one).unwrap(), std::fs::read(&two).unwrap()), (b"damaged".to_vec(), b"damaged again".to_vec()));
        assert_eq!(std::fs::read(&at).unwrap(), b"damaged", "the file itself is left");
    }
}
