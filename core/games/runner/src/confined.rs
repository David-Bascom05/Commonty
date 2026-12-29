//! Every file the runner touches in a server's folder goes through here: a
//! directory handle (cap-std) that cannot reach outside the folder, by `..`,
//! an absolute path or a link, whatever the game or a mod planted in it. A
//! file read or replaced must be a plain file, never a link; new files are
//! written under a fresh random name made with create_new, then renamed.
use cap_std::fs::{Dir, MetadataExt, OpenOptions};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::Path;

/// A file's size, and when it last changed: seconds and nanoseconds
pub type Mark = (u64, i64, i64);

pub struct Folder {
    dir: Dir,
}

fn refused(why: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::PermissionDenied, why.to_string())
}

fn check(rel: &str) -> std::io::Result<&Path> {
    if commonty_games_core::catalogue::is_inside(rel) {
        Ok(Path::new(rel))
    } else {
        Err(refused("not a path inside the server's folder"))
    }
}

fn random_name() -> String {
    let mut b = [0u8; 12];
    getrandom::getrandom(&mut b).expect("the system's random bytes");
    format!(".commonty-{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}

// what reached the disk and what was renamed, in turn, for the tests of what
// a power cut leaves
#[cfg(test)]
thread_local!(pub(crate) static DONE: std::cell::RefCell<Vec<(&'static str, String)>> = const { std::cell::RefCell::new(vec![]) });

#[cfg(test)]
fn note(what: &'static str, rel: &str) {
    DONE.with(|d| d.borrow_mut().push((what, rel.to_string())));
}

// a power cut for the tests: after so many changes of the disk none is made
#[cfg(test)]
thread_local!(pub(crate) static CUT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) });

fn change() -> std::io::Result<()> {
    #[cfg(test)]
    if let Some(left) = CUT.get() {
        if left == 0 {
            return Err(std::io::Error::other("the power is off"));
        }
        CUT.set(Some(left - 1));
    }
    Ok(())
}

impl Folder {
    pub fn open(path: &Path) -> std::io::Result<Folder> {
        std::fs::create_dir_all(path)?;
        Ok(Folder { dir: Dir::open_ambient_dir(path, cap_std::ambient_authority())? })
    }

    /// A folder in this one, confined in turn
    pub fn sub(&self, rel: &str) -> std::io::Result<Folder> {
        Ok(Folder { dir: self.dir.open_dir(check(rel)?)? })
    }

    /// A file's text; empty if there is none; refused if a link or not a file.
    pub fn read(&self, rel: &str) -> std::io::Result<Vec<u8>> {
        let p = check(rel)?;
        match self.dir.symlink_metadata(p) {
            Ok(m) if !m.is_file() => return Err(refused("not a plain file")),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        }
        let mut f = self.dir.open_with(p, OpenOptions::new().read(true))?;
        let mut out = Vec::new();
        f.read_to_end(&mut out)?;
        Ok(out)
    }

    pub fn mkdirs(&self, rel: &str) -> std::io::Result<()> {
        let p = check(rel)?;
        self.dir.create_dir_all(p)
    }

    /// Write a file whole: a new random name beside it, then renamed over;
    /// a link at the name is refused, not followed or replaced.
    pub fn write(&self, rel: &str, bytes: &[u8]) -> std::io::Result<()> {
        change()?;
        let p = check(rel)?;
        if let Ok(m) = self.dir.symlink_metadata(p) {
            if !m.is_file() {
                return Err(refused("not a plain file"));
            }
        }
        let parent = p.parent().filter(|d| !d.as_os_str().is_empty());
        if let Some(d) = parent {
            self.dir.create_dir_all(d)?;
        }
        let tmp = match parent {
            Some(d) => d.join(random_name()),
            None => Path::new(&random_name()).to_path_buf(),
        };
        let mut f = self.dir.open_with(&tmp, OpenOptions::new().write(true).create_new(true))?;
        let written = f.write_all(bytes).and_then(|_| f.sync_all());
        drop(f);
        if let Err(e) = written.and_then(|_| self.dir.rename(&tmp, &self.dir, p)) {
            let _ = self.dir.remove_file(&tmp);
            return Err(e);
        }
        Ok(())
    }

    /// A new file to write as it comes, replacing a plain file of that name;
    /// a link at the name is refused.
    pub fn create(&self, rel: &str) -> std::io::Result<cap_std::fs::File> {
        change()?;
        let p = check(rel)?;
        match self.dir.symlink_metadata(p) {
            Ok(m) if !m.is_file() => return Err(refused("not a plain file")),
            Ok(_) => self.dir.remove_file(p)?,
            Err(_) => {}
        }
        if let Some(d) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
            self.dir.create_dir_all(d)?;
        }
        self.dir.open_with(p, OpenOptions::new().write(true).read(true).create_new(true))
    }

    /// A plain file opened as it is, to read or add to; never a link.
    pub fn open_file(&self, rel: &str, append: bool) -> std::io::Result<cap_std::fs::File> {
        let p = check(rel)?;
        if !self.dir.symlink_metadata(p)?.is_file() {
            return Err(refused("not a plain file"));
        }
        self.dir.open_with(p, OpenOptions::new().read(true).append(append))
    }

    /// A file's bytes, unless it is larger than `most`: then nothing of it is
    /// read. Empty if there is none
    pub fn read_small(&self, rel: &str, most: u64) -> std::io::Result<Vec<u8>> {
        let f = match self.open_file(rel, false) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            f => f?,
        };
        let large = || std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{rel} is too large"));
        if f.metadata()?.len() > most {
            return Err(large());
        }
        let mut out = Vec::new();
        f.take(most + 1).read_to_end(&mut out)?;
        if out.len() as u64 > most { Err(large()) } else { Ok(out) }
    }

    /// A file copied into another folder a piece at a time, whatever its size;
    /// empty there if there is none here
    pub fn copy_to(&self, rel: &str, to: &Folder, at: &str) -> std::io::Result<()> {
        let mut from = match self.open_file(rel, false) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return to.write(at, b""),
            f => f?,
        };
        let mut out = to.create(at)?;
        std::io::copy(&mut from, &mut out)?;
        // some games start with the save that was written last
        let out = out.into_std();
        if let Ok(at) = from.metadata().and_then(|m| m.modified()) {
            let _ = out.set_modified(at.into_std());
        }
        out.sync_all()
    }

    /// Everything under a folder forced to the disk: its files, and every
    /// folder with the names in it. Only then may what it replaces go: a
    /// rename can reach the disk before the bytes of what was renamed
    pub fn settle(&self, rel: &str) -> std::io::Result<()> {
        let sync = |at: &str| -> std::io::Result<()> {
            self.dir.open_with(check(at)?, OpenOptions::new().read(true))?.sync_all()?;
            #[cfg(test)]
            note("settled", at);
            Ok(())
        };
        let mut folders = vec![rel.to_string()];
        let mut next = 0;
        while let Some(d) = folders.get(next).cloned() {
            next += 1;
            for e in self.dir.read_dir(check(&d)?)? {
                let e = e?;
                let path = format!("{d}/{}", e.file_name().to_string_lossy());
                let t = e.file_type()?;
                if t.is_dir() {
                    folders.push(path);
                } else if t.is_file() {
                    sync(&path)?;
                }
            }
        }
        folders.iter().rev().try_for_each(|d| sync(d))
    }

    /// Everything written to the folder's disk so far is on it, names too
    pub fn sync(&self) -> std::io::Result<()> {
        // the folder's own handle is one to look names up by only
        let here = self.dir.open_with(".", OpenOptions::new().read(true))?;
        if unsafe { libc::syncfs(here.as_raw_fd()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// What a plain file holds once it is on the disk, as its hash
    pub fn settled(&self, rel: &str) -> std::io::Result<[u8; 32]> {
        use sha2::Digest;
        let mut f = self.open_file(rel, false)?;
        f.sync_all()?;
        let mut sum = sha2::Sha256::new();
        std::io::copy(&mut f, &mut sum)?;
        Ok(sum.finalize().into())
    }

    pub fn rename(&self, from: &str, to: &str) -> std::io::Result<()> {
        change()?;
        #[cfg(test)]
        note("renamed", from);
        let (f, t) = (check(from)?, check(to)?);
        if let Some(d) = t.parent().filter(|d| !d.as_os_str().is_empty()) {
            self.dir.create_dir_all(d)?;
        }
        self.dir.rename(f, &self.dir, t)
    }

    /// A plain file or a link goes; a folder only when asked for, with all in it.
    pub fn remove(&self, rel: &str) -> std::io::Result<()> {
        change()?;
        let p = check(rel)?;
        match self.dir.symlink_metadata(p) {
            Ok(m) if m.is_dir() => self.dir.remove_dir_all(p),
            Ok(_) => self.dir.remove_file(p),
            // nor under a name that is a file
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// The plain files under a folder, by path inside the server's folder,
    /// with their sizes; links are listed nowhere and never entered.
    pub fn files_under(&self, rel: &str) -> std::io::Result<Vec<(String, u64)>> {
        let mut out = Vec::new();
        let mut todo = vec![rel.to_string()];
        while let Some(d) = todo.pop() {
            let entries = match self.dir.read_dir(check(&d)?) {
                Ok(e) => e,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            for e in entries {
                let e = e?;
                let name = e.file_name().to_string_lossy().into_owned();
                let path = format!("{d}/{name}");
                if !commonty_games_core::catalogue::is_inside(&path) {
                    continue;
                }
                let t = e.file_type()?;
                if t.is_dir() {
                    todo.push(path);
                } else if t.is_file() {
                    out.push((path, e.metadata()?.len()));
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Every file here with its size and when it last changed in any way (its
    /// ctime, which no program sets), links left out. One that goes meanwhile
    /// is left out too.
    pub fn marks(&self) -> std::io::Result<BTreeMap<String, Mark>> {
        let mut out = BTreeMap::new();
        for name in self.top()? {
            let files = if self.is_dir(&name) { self.files_under(&name)?.into_iter().map(|f| f.0).collect() } else { vec![name] };
            for f in files {
                if let Ok(m) = self.dir.symlink_metadata(check(&f)?) {
                    out.insert(f, (m.len(), m.ctime(), m.ctime_nsec()));
                }
            }
        }
        Ok(out)
    }

    /// The names at the folder's top, links left out.
    pub fn top(&self) -> std::io::Result<Vec<String>> {
        let mut out = Vec::new();
        for e in self.dir.entries()? {
            let e = e?;
            let t = e.file_type()?;
            if t.is_file() || t.is_dir() {
                out.push(e.file_name().to_string_lossy().into_owned());
            }
        }
        out.sort();
        Ok(out)
    }

    /// Free bytes on the folder's disk, and all of it
    pub fn space(&self) -> std::io::Result<(u64, u64)> {
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstatvfs(self.dir.as_raw_fd(), &mut s) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize))
    }

    /// A file's size, a link's own if it is one
    pub fn size(&self, rel: &str) -> std::io::Result<u64> {
        Ok(self.dir.symlink_metadata(check(rel)?)?.len())
    }

    pub fn is_dir(&self, rel: &str) -> bool {
        check(rel).is_ok_and(|p| self.dir.symlink_metadata(p).is_ok_and(|m| m.is_dir()))
    }

    pub fn exists(&self, rel: &str) -> bool {
        check(rel).is_ok_and(|p| self.dir.symlink_metadata(p).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_out_of_the_folder_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let server = tmp.path().join("server");
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&server).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("passwd"), "root").unwrap();
        // a planted folder link and a planted file link, both pointing out
        std::os::unix::fs::symlink(&outside, server.join("config")).unwrap();
        std::os::unix::fs::symlink(outside.join("passwd"), server.join("server.properties")).unwrap();
        let f = Folder::open(&server).unwrap();
        assert!(f.write("config/x.ini", b"a=1").is_err());
        assert!(f.mkdirs("config/deeper").is_err());
        assert!(f.write("server.properties", b"a=1").is_err());
        assert!(f.read("server.properties").is_err());
        assert!(f.read("config/passwd").is_err());
        assert!(f.write("../outside/y", b"x").is_err());
        assert!(f.write("/etc/z", b"x").is_err());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
        assert_eq!(std::fs::read_to_string(outside.join("passwd")).unwrap(), "root");
        // and nothing under the folder lists a link's files
        f.write("world/level.dat", b"w").unwrap();
        assert_eq!(f.files_under("world").unwrap(), vec![("world/level.dat".to_string(), 1)]);
        assert!(f.files_under("config").is_err() || f.files_under("config").unwrap().is_empty());
        // no stray temporary files
        assert_eq!(std::fs::read_dir(server.join("world")).unwrap().count(), 1);
    }

    #[test]
    fn write_read_rename_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let f = Folder::open(tmp.path()).unwrap();
        f.write("a/b/c.txt", b"one").unwrap();
        f.write("a/b/c.txt", b"two").unwrap();
        assert_eq!(f.read("a/b/c.txt").unwrap(), b"two");
        assert_eq!(f.read("missing").unwrap(), b"");
        f.rename("a/b/c.txt", "d/c.txt").unwrap();
        assert!(f.exists("d/c.txt") && !f.exists("a/b/c.txt"));
        f.remove("d").unwrap();
        assert!(!f.exists("d"));
    }
}
