//! The device's journal as a file: appended and synced before a write is
//! confirmed, swapped whole by a rename.
use crate::files::{doubt, sure};
use crate::pages::PageFile;
use commonty_records::{Disk, PageStore};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Journal {
    pages: Arc<PageFile>,
    path: PathBuf,
    file: Option<File>,
}

fn open_append(path: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)
}

/// The names in `dir`, on disk on return
pub(crate) fn sync_names(dir: &Path) -> io::Result<()> {
    // a new or renamed name is on disk once its directory is (Windows has no
    // such call; NTFS journals names itself)
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    let _ = dir;
    Ok(())
}

/// The folder `path` is in
pub(crate) fn folder(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new(""))
}

impl Journal {
    pub fn new(path: PathBuf) -> io::Result<Journal> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let new = !path.exists();
        let file = open_append(&path)?;
        if new {
            sure(folder(&path), sync_names(folder(&path)))?;
        }
        let pages = Arc::new(PageFile::new(path.with_file_name("pages")));
        Ok(Journal { pages, path, file: Some(file) })
    }

    fn file(&mut self) -> io::Result<&mut File> {
        self.file.as_mut().ok_or_else(|| io::Error::other("the journal was not reopened"))
    }
}

impl Disk for Journal {
    fn pages(&self) -> Arc<dyn PageStore> {
        self.pages.clone()
    }
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        #[cfg(feature = "testing")]
        crate::full::room(&self.path)?;
        let done = self.file()?.write_all(bytes);
        sure(folder(&self.path), done)
    }
    fn sync(&mut self) -> io::Result<()> {
        let done = self.file()?.sync_data();
        if done.is_err() {
            doubt(folder(&self.path));
        }
        done
    }
    fn read(&self) -> io::Result<Vec<u8>> {
        fs::read(&self.path)
    }
    fn replace(&mut self, bytes: &[u8]) -> io::Result<()> {
        #[cfg(feature = "testing")]
        crate::full::room(&self.path)?;
        let next = self.path.with_extension("next");
        let mut f = File::create(&next)?;
        #[cfg(unix)]
        f.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        f.write_all(bytes)?;
        sure(folder(&self.path), f.sync_all())?;
        drop(f);
        // Windows does not rename over an open file
        self.file = None;
        let renamed = fs::rename(&next, &self.path);
        self.file = Some(open_append(&self.path)?);
        let done = renamed.and_then(|()| sync_names(folder(&self.path)));
        // full or not: it may have taken the other's place already
        if done.is_err() {
            doubt(folder(&self.path));
        }
        done
    }
}
