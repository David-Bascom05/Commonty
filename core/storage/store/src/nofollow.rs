//! File opens that never follow a symlink once a process asks for it. The
//! root custodian and snapshot job read stores the retention UID controls;
//! after `require`, every component of every path read through here is
//! opened relative to its parent's descriptor with O_NOFOLLOW, so a symlink
//! planted anywhere along the path makes the read fail instead of redirecting
//! root. Ordinary processes keep plain opens.
use std::{fs::File, io::{self, Read}, path::Path, sync::atomic::{AtomicBool, Ordering}};

static STRICT: AtomicBool = AtomicBool::new(false);

pub fn require() { STRICT.store(true, Ordering::SeqCst); }

fn strict() -> bool { STRICT.load(Ordering::SeqCst) }

#[cfg(unix)]
fn walk(path: &Path, directory: bool) -> io::Result<File> {
    use rustix::fs::{self as rfs, FileType, Mode, OFlags};
    use std::path::Component;
    let denied = |m: &str| io::Error::new(io::ErrorKind::PermissionDenied, m.to_string());
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::RootDir => {},
            Component::Normal(name) => parts.push(name),
            _ => return Err(denied("strict read needs an absolute path without . or ..")),
        }
    }
    if !path.is_absolute() || parts.is_empty() { return Err(denied("strict read needs an absolute path")); }
    let walk_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut fd = rfs::open("/", walk_flags, Mode::empty())?;
    let last = parts.len() - 1;
    for (i, name) in parts.into_iter().enumerate() {
        if i < last {
            fd = rfs::openat(&fd, name, walk_flags, Mode::empty())?;
        } else {
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK | if directory { OFlags::DIRECTORY } else { OFlags::empty() };
            let file = rfs::openat(&fd, name, flags, Mode::empty())?;
            let kind = FileType::from_raw_mode(rfs::fstat(&file)?.st_mode);
            if kind != if directory { FileType::Directory } else { FileType::RegularFile } {
                return Err(denied("strict read found a special file"));
            }
            return Ok(File::from(file));
        }
    }
    unreachable!()
}

/// A file for reading.
pub fn open(path: impl AsRef<Path>) -> io::Result<File> {
    let path = path.as_ref();
    #[cfg(unix)] if strict() { return walk(path, false); }
    File::open(path)
}

/// A directory, for enumeration or fsync.
pub fn open_dir(path: impl AsRef<Path>) -> io::Result<File> {
    let path = path.as_ref();
    #[cfg(unix)] if strict() { return walk(path, true); }
    File::open(path)
}

/// Enumeration. Under `require` the directory is first reached by the strict
/// walk, so a symlinked component fails; entries are then listed by path, and
/// every file read from them goes through the strict walk again.
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<std::fs::ReadDir> {
    let path = path.as_ref();
    #[cfg(unix)] if strict() { walk(path, true)?; }
    std::fs::read_dir(path)
}

pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    open(path)?.read_to_end(&mut out)?;
    Ok(out)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn strict_walk_refuses_symlinks_anywhere_on_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(root.join("real")).unwrap();
        std::fs::write(root.join("real/file"), b"bytes").unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("linked-dir")).unwrap();
        std::os::unix::fs::symlink(root.join("real/file"), root.join("real/linked-file")).unwrap();
        // without require(): this test thread checks the walk itself
        assert_eq!(std::io::Read::bytes(walk(&root.join("real/file"), false).unwrap()).count(), 5);
        assert!(walk(&root.join("linked-dir/file"), false).is_err());
        assert!(walk(&root.join("real/linked-file"), false).is_err());
        assert!(walk(&root.join("real"), false).is_err(), "a directory is not a file");
        assert!(walk(&root.join("real"), true).is_ok());
        assert!(walk(Path::new("relative/file"), false).is_err());
        assert!(walk(&root.join("real/../real/file"), false).is_err());
    }
}
