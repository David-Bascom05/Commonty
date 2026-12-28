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

/// Enumeration. Under `require` the entries come from the descriptor the
/// strict walk opened, and each entry's metadata is taken relative to that
/// descriptor without following a symlink; nothing re-resolves the path.
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
    let path = path.as_ref();
    #[cfg(unix)] if strict() { return read_dir_strict(path); }
    Ok(ReadDir(Inner::Std(std::fs::read_dir(path)?)))
}
#[cfg(unix)]
fn read_dir_strict(path: &Path) -> io::Result<ReadDir> {
    let fd = std::sync::Arc::new(std::os::fd::OwnedFd::from(walk(path, true)?));
    let entries = rustix::fs::Dir::read_from(&*fd)?;
    Ok(ReadDir(Inner::Fd { fd, entries, path: path.to_path_buf() }))
}

pub struct ReadDir(Inner);
enum Inner {
    Std(std::fs::ReadDir),
    #[cfg(unix)]
    Fd { fd: std::sync::Arc<std::os::fd::OwnedFd>, entries: rustix::fs::Dir, path: std::path::PathBuf },
}
pub struct DirEntry(EntryInner);
enum EntryInner {
    Std(std::fs::DirEntry),
    #[cfg(unix)]
    Fd { parent: std::sync::Arc<std::os::fd::OwnedFd>, name: std::ffi::OsString, path: std::path::PathBuf },
}
impl Iterator for ReadDir {
    type Item = io::Result<DirEntry>;
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            Inner::Std(entries) => entries.next().map(|e| e.map(|e| DirEntry(EntryInner::Std(e)))),
            #[cfg(unix)]
            Inner::Fd { fd, entries, path } => loop {
                let entry = match entries.next()? { Ok(e) => e, Err(e) => return Some(Err(e.into())) };
                let bytes = entry.file_name().to_bytes();
                if bytes == b"." || bytes == b".." { continue; }
                let name = <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes).to_os_string();
                return Some(Ok(DirEntry(EntryInner::Fd { parent: fd.clone(), path: path.join(&name), name })));
            },
        }
    }
}
impl DirEntry {
    pub fn path(&self) -> std::path::PathBuf {
        match &self.0 { EntryInner::Std(e) => e.path(), #[cfg(unix)] EntryInner::Fd { path, .. } => path.clone() }
    }
    pub fn file_name(&self) -> std::ffi::OsString {
        match &self.0 { EntryInner::Std(e) => e.file_name(), #[cfg(unix)] EntryInner::Fd { name, .. } => name.clone() }
    }
    /// The entry itself, never a symlink's target.
    pub fn metadata(&self) -> io::Result<std::fs::Metadata> {
        match &self.0 {
            EntryInner::Std(e) => e.metadata(),
            #[cfg(unix)]
            EntryInner::Fd { parent, name, .. } => {
                use rustix::fs::{Mode, OFlags};
                // O_PATH is Linux's: elsewhere a read-only, non-blocking open
                #[cfg(target_os = "linux")]
                let how = OFlags::PATH;
                #[cfg(not(target_os = "linux"))]
                let how = OFlags::RDONLY | OFlags::NONBLOCK;
                let fd = rustix::fs::openat(&**parent, name.as_os_str(), how | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())?;
                File::from(fd).metadata()
            },
        }
    }
    pub fn file_type(&self) -> io::Result<std::fs::FileType> {
        match &self.0 { EntryInner::Std(e) => e.file_type(), #[cfg(unix)] EntryInner::Fd { .. } => Ok(self.metadata()?.file_type()) }
    }
}

#[cfg(unix)]
fn parent_and_name(path: &Path) -> io::Result<(File, &std::ffi::OsStr)> {
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path names no entry"))?;
    let parent = path.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    Ok((walk(parent, true)?, name))
}

/// What root made below `root` given to the one who owns `root`: each of
/// `parts`, opened from the one above it, so a link that owner put in place of
/// any of them ends it. What is not root's stays as it is
#[cfg(unix)]
pub fn give(root: &Path, parts: &[&str]) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let to = std::fs::metadata(root)?;
    give_from((0, 0), (to.uid(), to.gid()), root, parts)
}
#[cfg(unix)]
fn give_from(from: (u32, u32), to: (u32, u32), root: &Path, parts: &[&str]) -> io::Result<()> {
    use rustix::fs::{Mode, OFlags};
    use std::os::unix::fs::MetadataExt;
    let mut at = File::open(root)?;
    for part in parts {
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        at = File::from(rustix::fs::openat(&at, *part, flags, Mode::empty())?);
        let now = at.metadata()?;
        if (now.uid(), now.gid()) == from {
            std::os::unix::fs::fchown(&at, Some(to.0), Some(to.1))?;
        }
    }
    Ok(())
}

/// Whether the entry itself exists; under `require` a symlink is not followed.
pub fn exists(path: impl AsRef<Path>) -> io::Result<bool> {
    let path = path.as_ref();
    #[cfg(unix)] if strict() { return exists_strict(path); }
    path.try_exists()
}
#[cfg(unix)]
fn exists_strict(path: &Path) -> io::Result<bool> {
    let (parent, name) = match parent_and_name(path) { Ok(v) => v, Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false), Err(e) => return Err(e) };
    match rustix::fs::statat(&parent, name, rustix::fs::AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Ok(true), Err(rustix::io::Errno::NOENT) => Ok(false), Err(e) => Err(e.into()),
    }
}

/// Unlinks the entry relative to its strictly walked parent under `require`.
pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    #[cfg(unix)] if strict() { remove_strict(path)?; crate::note_change(path); return Ok(()); }
    std::fs::remove_file(path)?;
    crate::note_change(path);
    Ok(())
}
#[cfg(unix)]
fn remove_strict(path: &Path) -> io::Result<()> {
    let (parent, name) = parent_and_name(path)?;
    Ok(rustix::fs::unlinkat(&parent, name, rustix::fs::AtFlags::empty())?)
}

/// Removes an empty directory relative to its strictly walked parent under `require`.
pub fn remove_dir(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    #[cfg(unix)] if strict() { let (parent, name) = parent_and_name(path)?; rustix::fs::unlinkat(&parent, name, rustix::fs::AtFlags::REMOVEDIR)?; crate::note_change(path); return Ok(()); }
    std::fs::remove_dir(path)?;
    crate::note_change(path);
    Ok(())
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
    #[test]
    fn what_a_link_points_at_is_never_given_away() {
        use std::os::unix::fs::{symlink, MetadataExt};
        let of = |p: &Path| std::fs::metadata(p).map(|m| (m.uid(), m.gid(), m.ctime(), m.ctime_nsec())).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (root, theirs) = (dir.path().join("root"), dir.path().join("theirs"));
        std::fs::create_dir_all(root.join("ci/live")).unwrap();
        std::fs::create_dir_all(theirs.join("live")).unwrap();
        for f in [root.join("ci/live/job"), theirs.join("job"), theirs.join("live/job")] { std::fs::write(f, b"x").unwrap(); }
        // root gives to another; anyone else to themselves, which marks the
        // file as changed just the same
        let me = (of(&root).0, of(&root).1);
        let to = if me.0 == 0 { (65534, 65534) } else { me };
        let give = || give_from(me, to, &root, &["ci", "live", "job"]);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let before = of(&root.join("ci/live/job"));
        give().unwrap();
        let after = of(&root.join("ci/live/job"));
        assert!((after.0, after.1) == to && (after.2, after.3) != (before.2, before.3), "a file in its own place is given");

        let kept = [theirs.clone(), theirs.join("job"), theirs.join("live"), theirs.join("live/job")];
        let before = kept.each_ref().map(|p| of(p));
        for (link, target) in [("ci/live/job", theirs.join("job")), ("ci/live", theirs.clone()), ("ci", theirs.clone())] {
            let link = root.join(link);
            std::fs::rename(&link, dir.path().join("aside")).unwrap();
            symlink(target, &link).unwrap();
            assert!(give().is_err(), "{link:?}");
            assert_eq!(kept.each_ref().map(|p| of(p)), before, "{link:?}");
            std::fs::remove_file(&link).unwrap();
            std::fs::rename(dir.path().join("aside"), &link).unwrap();
        }
    }
    #[test]
    fn strict_listing_exists_and_remove_use_the_walked_descriptor() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        for d in ["listed", "elsewhere"] { std::fs::create_dir(root.join(d)).unwrap(); }
        std::fs::write(root.join("listed/mine"), b"m").unwrap();
        std::fs::write(root.join("elsewhere/theirs"), b"t").unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere/theirs"), root.join("listed/link")).unwrap();
        // checked and opened, then the directory is swapped for a symlink before use
        let mut listing = read_dir_strict(&root.join("listed")).unwrap();
        std::fs::rename(root.join("listed"), root.join("moved")).unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), root.join("listed")).unwrap();
        let mut names = Vec::new();
        for entry in &mut listing {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            if name == "link" { assert!(entry.file_type().unwrap().is_symlink(), "metadata never follows the entry"); }
            names.push(name);
        }
        names.sort();
        assert_eq!(names, ["link", "mine"], "entries come from the opened directory, not the swapped path");
        assert!(read_dir_strict(&root.join("listed")).is_err());
        assert!(exists_strict(&root.join("listed/theirs")).is_err());
        assert!(remove_strict(&root.join("listed/theirs")).is_err());
        assert!(root.join("elsewhere/theirs").exists());
        assert!(exists_strict(&root.join("moved/link")).unwrap());
        remove_strict(&root.join("moved/link")).unwrap();
        assert!(!exists_strict(&root.join("moved/link")).unwrap());
        assert!(root.join("elsewhere/theirs").exists(), "the symlink itself was removed, not its target");
    }
}
