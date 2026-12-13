//! Root's access to daemon-owned store trees. The retention UID controls every
//! entry below a registered root, so root never resolves a path there: it walks
//! directory descriptors with O_NOFOLLOW, creates files with openat and changes
//! modes with fchmod, so a planted symlink can only make an operation fail.
use rustix::fs::{self as rfs, AtFlags, FileType, Mode, OFlags};
use std::{fs::File, io::{self, Read, Write}, os::fd::OwnedFd, path::Path};

const READ_LIMIT: u64 = 64 * 1024 * 1024;

fn denied(message: &str) -> io::Error { io::Error::new(io::ErrorKind::PermissionDenied, message) }

fn components(relative: &str) -> io::Result<Vec<&str>> {
    if relative.is_empty() { return Ok(Vec::new()); }
    let parts: Vec<&str> = relative.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains('\0')) {
        return Err(denied("root store path escapes its registered root"));
    }
    Ok(parts)
}

fn split(relative: &str) -> io::Result<(&str, &str)> {
    let (dir, name) = relative.rsplit_once('/').unwrap_or(("", relative));
    components(relative)?;
    if name.is_empty() { return Err(denied("root store path names no file")); }
    Ok((dir, name))
}

fn walk_flags() -> OFlags { OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC }

/// The registered root itself is configuration, but it is opened the same way:
/// a root replaced by a symlink is refused rather than followed.
fn open_root(root: &Path) -> io::Result<OwnedFd> { Ok(rfs::open(root, walk_flags(), Mode::empty())?) }

/// `None` when a component is missing and `create` is not given.
fn directory(root: &Path, relative: &str, create: Option<u32>) -> io::Result<Option<OwnedFd>> {
    let mut fd = open_root(root)?;
    for part in components(relative)? {
        fd = match rfs::openat(&fd, part, walk_flags(), Mode::empty()) {
            Ok(next) => next,
            Err(rustix::io::Errno::NOENT) => {
                let Some(mode) = create else { return Ok(None) };
                match rfs::mkdirat(&fd, part, Mode::from_raw_mode(mode)) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => {},
                    Err(e) => return Err(e.into()),
                }
                rfs::fsync(&fd)?;
                rfs::openat(&fd, part, walk_flags(), Mode::empty())?
            },
            Err(e) => return Err(e.into()),
        };
    }
    Ok(Some(fd))
}

fn open_file(root: &Path, relative: &str) -> io::Result<File> {
    let (dir, name) = split(relative)?;
    let parent = directory(root, dir, None)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    // NONBLOCK: a planted FIFO must not stall root before the type check
    let fd = rfs::openat(&parent, name, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK, Mode::empty())?;
    if FileType::from_raw_mode(rfs::fstat(&fd)?.st_mode) != FileType::RegularFile {
        return Err(denied("root store entry is not a regular file"));
    }
    Ok(File::from(fd))
}

pub fn read(root: &Path, relative: &str) -> io::Result<Vec<u8>> {
    let file = open_file(root, relative)?;
    if file.metadata()?.len() > READ_LIMIT { return Err(io::Error::new(io::ErrorKind::InvalidData, "metadata exceeds 64 MiB recovery budget")); }
    let mut out = Vec::new();
    file.take(READ_LIMIT + 1).read_to_end(&mut out)?;
    if out.len() as u64 > READ_LIMIT { return Err(io::Error::new(io::ErrorKind::InvalidData, "metadata grew past recovery budget")); }
    Ok(out)
}

pub fn is_file(root: &Path, relative: &str) -> io::Result<bool> {
    match open_file(root, relative) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Names in a directory, `None` if it does not exist.
pub fn names(root: &Path, relative: &str) -> io::Result<Option<Vec<String>>> {
    let Some(fd) = directory(root, relative, None)? else { return Ok(None) };
    let mut out = Vec::new();
    for entry in rfs::Dir::read_from(&fd)? {
        let entry = entry?;
        let name = entry.file_name().to_str().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 root store entry"))?;
        if name != "." && name != ".." { out.push(name.to_string()); }
    }
    Ok(Some(out))
}

/// Durably replaces `dir/name` with `bytes` in `file_mode`. With `dir_mode`
/// the directory is given that mode through its descriptor; without it an
/// existing directory keeps its mode and a missing one is created owner-only.
pub fn publish(root: &Path, dir: &str, name: &str, bytes: &[u8], dir_mode: Option<u32>, file_mode: u32) -> io::Result<()> {
    split(name)?;
    if name.contains('/') { return Err(denied("root store file name contains a separator")); }
    let parent = directory(root, dir, Some(dir_mode.unwrap_or(0o700)))?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    if let Some(mode) = dir_mode { rfs::fchmod(&parent, Mode::from_raw_mode(mode))?; }
    let mut nonce = [0u8; 8];
    getrandom::getrandom(&mut nonce).map_err(|e| io::Error::other(e.to_string()))?;
    let tmp = format!(".{name}.{}.tmp", hex::encode(nonce));
    let fd = rfs::openat(&parent, tmp.as_str(), OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::from_raw_mode(0o600))?;
    let written = (|| {
        rfs::fchmod(&fd, Mode::from_raw_mode(file_mode))?;
        let mut file = File::from(fd);
        file.write_all(bytes)?;
        file.sync_all()?;
        rfs::renameat(&parent, tmp.as_str(), &parent, name)?;
        Ok::<_, io::Error>(())
    })();
    if let Err(e) = written {
        let _ = rfs::unlinkat(&parent, tmp.as_str(), AtFlags::empty());
        return Err(e);
    }
    rfs::fsync(&parent)?;
    Ok(())
}

/// Removes one file; false if it was already absent.
pub fn remove(root: &Path, relative: &str) -> io::Result<bool> {
    let (dir, name) = split(relative)?;
    let Some(parent) = directory(root, dir, None)? else { return Ok(false) };
    match rfs::unlinkat(&parent, name, AtFlags::empty()) {
        Ok(()) => { rfs::fsync(&parent)?; Ok(true) },
        Err(rustix::io::Errno::NOENT) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn planted_symlinks_never_redirect_root_writes_reads_or_modes() {
        let store = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("victim");
        std::fs::write(&victim, b"secret").unwrap();
        std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o600)).unwrap();
        let outside_mode = std::fs::metadata(outside.path()).unwrap().permissions().mode();
        let root = store.path();
        std::fs::create_dir(root.join(".retained-v1")).unwrap();

        // a symlinked directory component: no write, no chmod outside the store
        symlink(outside.path(), root.join(".retained-v1/expiry-proofs")).unwrap();
        assert!(publish(root, ".retained-v1/expiry-proofs", "victim", b"proof", Some(0o755), 0o644).is_err());
        assert_eq!(std::fs::read(&victim).unwrap(), b"secret");
        assert_eq!(std::fs::metadata(&victim).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(outside.path()).unwrap().permissions().mode(), outside_mode);
        assert!(read(root, ".retained-v1/expiry-proofs/victim").is_err());
        assert!(remove(root, ".retained-v1/expiry-proofs/victim").is_err());
        assert!(victim.exists());
        std::fs::remove_file(root.join(".retained-v1/expiry-proofs")).unwrap();

        // a symlinked final name: replaced, never written through or chmodded
        std::fs::create_dir(root.join(".retained-v1/expiry-proofs")).unwrap();
        symlink(&victim, root.join(".retained-v1/expiry-proofs/p")).unwrap();
        assert!(read(root, ".retained-v1/expiry-proofs/p").is_err());
        assert!(!is_file(root, ".retained-v1/expiry-proofs/p").unwrap_or(false));
        publish(root, ".retained-v1/expiry-proofs", "p", b"proof", Some(0o755), 0o644).unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"secret");
        assert_eq!(std::fs::metadata(&victim).unwrap().permissions().mode() & 0o777, 0o600);
        let written = root.join(".retained-v1/expiry-proofs/p");
        assert!(!std::fs::symlink_metadata(&written).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::metadata(&written).unwrap().permissions().mode() & 0o777, 0o644);
        assert_eq!(read(root, ".retained-v1/expiry-proofs/p").unwrap(), b"proof");

        // a FIFO is refused without blocking; traversal and absolute names are refused
        rustix::fs::mknodat(rustix::fs::CWD, root.join(".retained-v1/fifo"), FileType::Fifo, Mode::from_raw_mode(0o600), 0).unwrap();
        assert!(read(root, ".retained-v1/fifo").is_err());
        for bad in ["../x", "/etc/passwd", ".retained-v1//x", ".retained-v1/./x"] { assert!(read(root, bad).is_err(), "{bad}"); }
        assert!(publish(root, ".retained-v1", "a/b", b"x", None, 0o644).is_err());
        assert_eq!(names(root, ".retained-v1/expiry-proofs").unwrap().unwrap(), vec!["p".to_string()]);
    }
}
