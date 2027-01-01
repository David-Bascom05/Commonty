//! The service's own folder, and the only way its code comes to a file. On
//! Android nothing else stands between it and the app's files, as both are one
//! app to the system (docs/design/network-locked.md, What runs); on Linux the
//! kernel holds it besides (`limits`). Every path the service opens is asked
//! for here, by a plain name; a folder that is not its own, or holds a way out
//! of itself, is not opened at all (tests/service.rs looks for any other)
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Component, Path, PathBuf};

/// The end of its name: the app's folder has none
pub const ENDS: &str = ".network";

/// Beside the app's folder, never in it: but on Android an app has one folder,
/// and this is a part of it with a name of its own
pub fn beside(app: &Path) -> Option<PathBuf> {
    if cfg!(target_os = "android") {
        return Some(app.join(format!("private{ENDS}")));
    }
    let mut name = app.file_name()?.to_os_string();
    name.push(ENDS);
    Some(app.with_file_name(name))
}

fn refused(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why)
}

#[derive(Clone, Debug)]
pub struct Own(PathBuf);

impl Own {
    /// Made for this user alone if it is not there
    pub fn make(app: &Path) -> io::Result<Own> {
        let folder = beside(app).ok_or(io::ErrorKind::InvalidInput)?;
        match std::fs::DirBuilder::new().mode(0o700).create(&folder) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        Own::open(&folder)
    }

    /// The folder and all in it looked at first: this user's, and nothing
    /// there that is another place's under a name of its own
    pub fn open(folder: &Path) -> io::Result<Own> {
        let named = folder.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.len() > ENDS.len() && n.ends_with(ENDS));
        if !named || !folder.is_absolute() || folder.components().any(|c| c == Component::ParentDir) {
            return Err(refused(format!("{} is not the network's own folder", folder.display())));
        }
        let m = std::fs::symlink_metadata(folder)?;
        // SAFETY: asks for this process's user, no pointers
        if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o077 != 0 {
            return Err(refused(format!("{} is not this user's own folder", folder.display())));
        }
        within(folder, 0)?;
        Ok(Own(folder.to_path_buf()))
    }

    /// For what keeps files there itself, each under a plain name
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// One file of it
    pub fn file(&self, name: &str) -> io::Result<PathBuf> {
        let mut parts = Path::new(name).components();
        if name.contains(['/', '\\', '\0']) || !matches!((parts.next(), parts.next()), (Some(Component::Normal(_)), None)) {
            return Err(refused(format!("{name:?} is not a file of the network's own")));
        }
        let at = self.0.join(name);
        match whole(&at) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(at),
        }
    }
}

// all of it, with the folder of files half written (`kept::write`)
fn within(folder: &Path, deep: usize) -> io::Result<()> {
    for f in std::fs::read_dir(folder)? {
        let f = f?;
        // the entry's own kind: a link to a folder is no folder
        let r = match f.file_type() {
            Ok(k) if k.is_dir() && deep == 0 => within(&f.path(), 1),
            Ok(_) => whole(&f.path()),
            Err(e) => Err(e),
        };
        match r {
            // written whole and renamed since the folder was read: what is
            // opened later is looked at then
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            r => r?,
        }
    }
    Ok(())
}

// a file of its own: no link to one elsewhere, and none that has another name
fn whole(f: &Path) -> io::Result<()> {
    let m = std::fs::symlink_metadata(f)?;
    if m.is_file() && m.nlink() <= 1 { Ok(()) } else { Err(refused(format!("{} leads out of the network's own folder", f.display()))) }
}
