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

// a file of `write_twice`: this, the hash of what follows, and the bytes
const MARK: &[u8; 8] = b"CTYKEPT1";

fn beside(path: &Path, end: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(end);
    PathBuf::from(p)
}

/// The two files a doubly kept `path` is, in the order they are written
pub fn twins(path: &Path) -> [PathBuf; 2] {
    [beside(path, ".twin"), beside(path, ".kept")]
}

fn checked(bytes: &[u8]) -> Option<&[u8]> {
    let (sum, held) = bytes.strip_prefix(MARK)?.split_at_checked(32)?;
    (blake3::hash(held).as_bytes() == sum).then_some(held)
}

fn damage(path: &Path) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{} is damaged", path.display()))
}

/// What must not be forgotten (a number an older answer is known by), kept in
/// two files, each with its own hash: damage to one costs nothing. `parse`
/// must refuse bytes any part of which it cannot read, never leave a part
/// out. None only when nothing was ever kept; when no whole copy is left, an
/// error of the kind `InvalidData`.
///
/// The file at `path` itself is an earlier version's, without a hash. It is
/// read when neither of the two is there, and left for that version
pub fn read_twice<T>(path: &Path, parse: impl Fn(&[u8]) -> Option<T>) -> io::Result<Option<T>> {
    let [newer, older] = twins(path);
    let held = [read(&newer)?, read(&older)?];
    // written first, so of two whole ones it is the newer
    let Some(bytes) = held.iter().flatten().find_map(|b| checked(b)) else {
        if held.iter().any(Option::is_some) {
            return Err(damage(path));
        }
        let Some(plain) = read(path)? else { return Ok(None) };
        let v = parse(&plain).ok_or_else(|| damage(path))?;
        write_twice(path, &plain)?;
        return Ok(Some(v));
    };
    let v = parse(bytes).ok_or_else(|| damage(path))?;
    for (at, held) in [&newer, &older].into_iter().zip(&held) {
        if held.as_deref().and_then(checked) != Some(bytes) {
            if let Some(held) = held {
                set_aside(at, held)?;
            }
            write(at, &marked(bytes))?;
        }
    }
    Ok(Some(v))
}

fn marked(bytes: &[u8]) -> Vec<u8> {
    [&MARK[..], blake3::hash(bytes).as_bytes(), bytes].concat()
}

/// Written for [`read_twice`]
pub fn write_twice(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let marked = marked(bytes);
    twins(path).iter().try_for_each(|p| write(p, &marked))
}

/// `bytes` kept at `path`, and what was there before beside it as
/// `<name>.last`: for a file written whole each time that can be fetched
/// again, where a second copy of each write would cost too much. `path` is
/// missing for a moment on the way; [`read_or_last`] reads either
pub fn write_keeping_last(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let next = beside(path, ".next");
    write(&next, bytes)?;
    if read(path)?.is_some() {
        std::fs::rename(path, beside(path, ".last"))?;
    }
    std::fs::rename(&next, path)?;
    path.parent().map_or(Ok(()), crate::boxes::sync_dir)
}

/// What `path` holds as `parse` reads it, else what it held before its last
/// writing, which is then put back at `path` (the damaged one is kept
/// beside); whether it was the latter. None only when neither is there; when
/// what is there is damaged, an error of the kind `InvalidData`
pub fn read_or_last<T>(path: &Path, parse: impl Fn(&[u8]) -> Option<T>) -> io::Result<Option<(T, bool)>> {
    let last = beside(path, ".last");
    let held = [read(path)?, read(&last)?];
    for (i, bytes) in held.iter().enumerate() {
        let Some(v) = bytes.as_deref().and_then(&parse) else { continue };
        if i == 1 {
            if let Some(damaged) = &held[0] {
                set_aside(path, damaged)?;
            }
            write(path, bytes.as_deref().unwrap_or_default())?;
        }
        return Ok(Some((v, i == 1)));
    }
    if held.iter().all(Option::is_none) { Ok(None) } else { Err(damage(path)) }
}

/// What [`read_or_last`] calls damaged taken away, a copy of each file kept
/// beside: only for what is given again by whoever made it
pub fn give_up_damaged_last(path: &Path) -> io::Result<()> {
    for at in [path.to_path_buf(), beside(path, ".last")] {
        if let Some(b) = read(&at)? {
            set_aside(&at, &b)?;
            std::fs::remove_file(&at)?;
        }
    }
    Ok(())
}

/// What [`read_twice`] calls damaged taken away, a copy of each file kept
/// beside: only where the person has just proved again who they are
pub fn give_up_damaged<T>(path: &Path, parse: impl Fn(&[u8]) -> Option<T>) -> io::Result<()> {
    match read_twice(path, parse) {
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {}
        other => return other.map(|_| ()),
    }
    let [newer, older] = twins(path);
    for p in [path, &newer, &older] {
        if let Some(bytes) = read(p)? {
            set_aside(p, &bytes)?;
            std::fs::remove_file(p)?;
        }
    }
    Ok(())
}

/// For tests: `whole` cut at every length and with every byte changed, two
/// ways. Whoever reads a kept file answers each as it answers `whole`, or
/// with an error: never with less
#[doc(hidden)]
pub fn every_damage(whole: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    let cut = (0..whole.len()).map(|n| whole[..n].to_vec());
    let changed = (0..whole.len()).flat_map(|n| [0x01, 0xff].map(|x| (n, x))).map(|(n, x)| {
        let mut b = whole.to_vec();
        b[n] ^= x;
        b
    });
    cut.chain(changed)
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

    #[test]
    fn the_last_one_stands_in_for_one_that_is_damaged() {
        let dir = tempfile::TempDir::new().unwrap();
        let at = dir.path().join("records");
        assert_eq!(read_or_last(&at, number).unwrap(), None);
        for n in [b"1", b"2", b"3"] {
            write_keeping_last(&at, n).unwrap();
        }
        assert_eq!(read_or_last(&at, number).unwrap(), Some((3, false)));
        // damaged, then a crash between its two renames
        for damaged in [true, false] {
            if damaged { std::fs::write(&at, b"").unwrap() } else { std::fs::remove_file(&at).unwrap() }
            assert_eq!(read_or_last(&at, number).unwrap(), Some((2, true)));
            assert_eq!(read_or_last(&at, number).unwrap(), Some((2, false)), "put back");
        }
        std::fs::write(&at, b"x").unwrap();
        std::fs::write(beside(&at, ".last"), b"x").unwrap();
        assert_eq!(read_or_last(&at, number).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    fn number(b: &[u8]) -> Option<u64> {
        std::str::from_utf8(b).ok()?.parse().ok()
    }

    #[test]
    fn no_damage_to_one_file_or_both_gives_another_answer() {
        let dir = tempfile::TempDir::new().unwrap();
        let at = dir.path().join("seen");
        assert_eq!(read_twice(&at, number).unwrap(), None);
        write_twice(&at, b"71").unwrap();
        let [newer, older] = twins(&at);
        let whole = read(&newer).unwrap().unwrap();
        for bad in every_damage(&whole) {
            for (one, two) in [(&bad, &whole), (&whole, &bad)] {
                std::fs::write(&newer, one).unwrap();
                std::fs::write(&older, two).unwrap();
                assert_eq!(read_twice(&at, number).unwrap(), Some(71));
                assert_eq!((read(&newer).unwrap().unwrap(), read(&older).unwrap().unwrap()), (whole.clone(), whole.clone()), "put right");
            }
            std::fs::write(&newer, &bad).unwrap();
            std::fs::write(&older, &bad).unwrap();
            assert_eq!(read_twice(&at, number).unwrap_err().kind(), io::ErrorKind::InvalidData);
            assert_eq!(read(&newer).unwrap().unwrap(), bad, "left as it is");
        }
        // one gone and the other damaged is damage, not nothing
        std::fs::remove_file(&older).unwrap();
        assert!(read_twice(&at, number).is_err());
        give_up_damaged(&at, number).unwrap();
        assert_eq!(read_twice(&at, number).unwrap(), None);
    }

    #[test]
    fn the_newer_of_two_stands_and_an_earlier_versions_file_is_taken_over() {
        let dir = tempfile::TempDir::new().unwrap();
        let at = dir.path().join("seen");
        write(&at, b"6").unwrap();
        assert_eq!(read_twice(&at, number).unwrap(), Some(6));
        assert_eq!(read(&at).unwrap().unwrap(), b"6", "left for the version it is from");
        // a crash between the two writes
        write(&twins(&at)[0], &marked(b"7")).unwrap();
        assert_eq!(read_twice(&at, number).unwrap(), Some(7));
        // whole: given up by nobody
        give_up_damaged(&at, number).unwrap();
        assert_eq!(read_twice(&at, number).unwrap(), Some(7));
        // the earlier version's own, damaged
        let other = dir.path().join("other");
        write(&other, b"").unwrap();
        assert!(read_twice(&other, number).is_err());
        // one that cannot be read now is no damage, and is left
        let third = dir.path().join("third");
        std::fs::create_dir(&twins(&third)[1]).unwrap();
        assert_ne!(read_twice(&third, number).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(give_up_damaged(&third, number).is_err() && twins(&third)[1].is_dir());
    }
}
