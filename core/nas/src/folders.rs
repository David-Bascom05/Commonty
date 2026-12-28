//! The folders the container was given, read. No link is ever followed, in a
//! folder or out of it, and nothing but files and folders is opened: each part
//! of a path is opened beneath the one before (many a NAS's kernel is too old
//! for openat2).
use crate::proto::{Entry, Listed, Part, PAGE};
use rustix::fs::{fstat, open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags, Stat};
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

pub struct Folders {
    at: PathBuf,
}

fn plain(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && name.len() <= 255 && !name.contains(['/', '\0'])
}

fn said(e: rustix::io::Errno) -> String {
    use rustix::io::Errno;
    match e {
        Errno::NOENT => "It is not there any more".into(),
        Errno::ACCESS | Errno::PERM => "The NAS does not let Commonty read this".into(),
        Errno::LOOP | Errno::NOTDIR => "This is a link or not a folder".into(),
        e => format!("The NAS could not read this: {e}"),
    }
}

fn changed(s: &Stat) -> u64 {
    u64::try_from(s.st_mtime).unwrap_or(0)
}

impl Folders {
    pub fn new(at: impl Into<PathBuf>) -> Folders {
        Folders { at: at.into() }
    }

    /// The names of those there are
    pub fn names(&self) -> Result<Vec<String>, String> {
        let all = match std::fs::read_dir(&self.at) {
            Ok(all) => all,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(format!("The NAS could not read which folders it has: {e}")),
        };
        let mut out: Vec<String> = all
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| plain(n))
            .collect();
        out.sort();
        Ok(out)
    }

    fn within(&self, folder: &str, path: &str, last: OFlags) -> Result<OwnedFd, String> {
        let parts: Vec<&str> = if path.is_empty() { vec![] } else { path.split('/').collect() };
        if !plain(folder) || !parts.iter().all(|p| plain(p)) {
            return Err("This is not a name in the folder".into());
        }
        let common = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let dir = common | OFlags::DIRECTORY;
        let mut fd = open(self.at.as_path() as &Path, dir, Mode::empty()).map_err(said)?;
        let steps = parts.len();
        for (i, p) in std::iter::once(folder).chain(parts).enumerate() {
            let flags = if i == steps { common | last } else { dir };
            fd = openat(&fd, p, flags, Mode::empty()).map_err(said)?;
        }
        Ok(fd)
    }

    /// The names after `after`, in order. Links, sockets and names that are
    /// no text are left out
    pub fn list(&self, folder: &str, path: &str, after: &str) -> Result<Listed, String> {
        let fd = self.within(folder, path, OFlags::DIRECTORY)?;
        let mut names = vec![];
        for e in Dir::read_from(&fd).map_err(said)? {
            let e = e.map_err(said)?;
            let Ok(name) = e.file_name().to_str() else { continue };
            if plain(name) && name > after && matches!(e.file_type(), FileType::RegularFile | FileType::Directory | FileType::Unknown) {
                names.push(name.to_string());
            }
        }
        names.sort();
        let more = names.len() > PAGE;
        names.truncate(PAGE);
        let mut out = Listed { entries: vec![], more, last: names.last().cloned().unwrap_or_default() };
        for name in names {
            // gone or changed meanwhile: not there
            let Ok(s) = statat(&fd, name.as_str(), AtFlags::SYMLINK_NOFOLLOW) else { continue };
            let dir = match FileType::from_raw_mode(s.st_mode) {
                FileType::Directory => true,
                FileType::RegularFile => false,
                _ => continue,
            };
            out.entries.push(Entry { name, dir, size: if dir { 0 } else { s.st_size as u64 }, changed: changed(&s) });
        }
        Ok(out)
    }

    pub fn open(&self, folder: &str, path: &str, from: u64, len: u64) -> Result<(File, Part), String> {
        // NONBLOCK: a pipe in the folder must not hold the ask up
        let fd = self.within(folder, path, OFlags::NONBLOCK)?;
        let s = fstat(&fd).map_err(said)?;
        if FileType::from_raw_mode(s.st_mode) != FileType::RegularFile {
            return Err("This is not a file".into());
        }
        let size = s.st_size as u64;
        let len = len.min(crate::proto::READ).min(size.saturating_sub(from));
        Ok((File::from(fd), Part { size, changed: changed(&s), len }))
    }
}

/// Up to `most` bytes of an opened file; fewer only at its end
pub fn read(f: &File, at: u64, most: usize) -> std::io::Result<Vec<u8>> {
    let mut b = vec![0; most];
    let mut n = 0;
    while n < most {
        match f.read_at(&mut b[n..], at + n as u64) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    b.truncate(n);
    Ok(b)
}
