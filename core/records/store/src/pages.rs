//! The pages of this device's lists, in one file of its folder: appended, each
//! behind its length and name, synced before the journal names one. Pages are
//! sealed as they come. A torn end is cut off; a page damaged since reads as
//! not what its name says, and whoever asked finds that out.
use crate::files::doubt;
use crate::journal::{folder, sync_names};
use commonty_records::{Hash, PageStore};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const HEAD: u64 = 4 + 32;
/// No page of a list is longer
const MOST_PAGE: u32 = 1 << 20;

pub struct PageFile {
    path: PathBuf,
    held: Mutex<Option<Held>>,
}

struct Held {
    file: File,
    /// where each page's bytes are, and how many
    at: BTreeMap<Hash, (u64, u32)>,
    len: u64,
}

fn options() -> OpenOptions {
    let mut o = OpenOptions::new();
    o.read(true).append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o
}

impl Held {
    fn open(path: &Path) -> io::Result<Held> {
        let file = options().open(path)?;
        let end = file.metadata()?.len();
        let mut reader = io::BufReader::new(&file);
        let (mut at, mut len) = (BTreeMap::new(), 0);
        let mut head = [0; HEAD as usize];
        while len + HEAD <= end {
            reader.read_exact(&mut head)?;
            let size = u32::from_le_bytes(head[..4].try_into().unwrap_or_default());
            if size > MOST_PAGE || len + HEAD + u64::from(size) > end {
                break;
            }
            let mut name = Hash::default();
            name.copy_from_slice(&head[4..]);
            at.insert(name, (len + HEAD, size));
            reader.seek_relative(i64::from(size))?;
            len += HEAD + u64::from(size);
        }
        // what is past the last whole page was never synced and named
        if len < end {
            // Windows cuts nothing off through a file opened to append
            OpenOptions::new().write(true).open(path)?.set_len(len)?;
        }
        Ok(Held { file, at, len })
    }

    fn read(&mut self, at: (u64, u32)) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; at.1 as usize];
        self.file.seek(SeekFrom::Start(at.0))?;
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    /// The pages `keep` names, written whole into a file of their own
    fn clear_into(&mut self, next: &Path, keep: &dyn Fn(&Hash) -> bool) -> io::Result<()> {
        let mut out = File::create(next)?;
        #[cfg(unix)]
        out.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        let wanted: Vec<(Hash, (u64, u32))> = self.at.iter().filter(|(name, _)| keep(name)).map(|(n, at)| (*n, *at)).collect();
        for (name, at) in wanted {
            let bytes = self.read(at)?;
            out.write_all(&at.1.to_le_bytes())?;
            out.write_all(&name)?;
            out.write_all(&bytes)?;
        }
        out.sync_all()
    }
}

impl PageFile {
    /// Nothing is touched until a page is asked for
    pub fn new(path: PathBuf) -> PageFile {
        PageFile { path, held: Mutex::new(None) }
    }

    fn held(&self) -> io::Result<MutexGuard<'_, Option<Held>>> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_none() {
            *held = Some(Held::open(&self.path)?);
        }
        Ok(held)
    }

    fn with<T>(&self, f: impl FnOnce(&mut Held) -> io::Result<T>) -> io::Result<T> {
        let mut held = self.held()?;
        f(held.as_mut().ok_or_else(|| io::Error::other("the pages were not opened"))?)
    }
}

impl PageStore for PageFile {
    fn get(&self, name: &Hash) -> io::Result<Option<Vec<u8>>> {
        self.with(|h| h.at.get(name).copied().map(|at| h.read(at)).transpose())
    }

    fn put(&self, name: &Hash, bytes: &[u8]) -> io::Result<()> {
        self.with(|h| {
            if let Some(at) = h.at.get(name).copied() {
                if h.read(at)? == bytes {
                    return Ok(());
                }
            }
            let size = u32::try_from(bytes.len()).ok().filter(|s| *s <= MOST_PAGE).ok_or_else(|| io::Error::other("a page too long"))?;
            // one that found no more room left half a page, behind which none
            // is found again: cut off first
            if h.file.metadata()?.len() != h.len {
                *h = Held::open(&self.path)?;
            }
            let entry = [&size.to_le_bytes()[..], name, bytes].concat();
            h.file.write_all(&entry)?;
            // where it went, whoever else wrote meanwhile
            let end = h.file.stream_position()?;
            h.at.insert(*name, (end - u64::from(size), size));
            h.len = end;
            Ok(())
        })
    }

    fn sync(&self) -> io::Result<()> {
        let done = self.with(|h| h.file.sync_data());
        if done.is_err() {
            doubt(folder(&self.path));
        }
        done
    }

    fn len(&self) -> u64 {
        self.with(|h| Ok(h.len)).unwrap_or(0)
    }

    fn retain(&self, keep: &dyn Fn(&Hash) -> bool) -> io::Result<()> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let Some(h) = held.as_mut() else { return Ok(()) };
        let next = self.path.with_extension("next");
        // until it takes the other's place, only room is lost
        if h.clear_into(&next, keep).is_err() {
            return Ok(());
        }
        // Windows does not rename over an open file
        *held = None;
        if fs::rename(&next, &self.path).is_err() {
            return Ok(());
        }
        let done = sync_names(folder(&self.path));
        if done.is_err() {
            doubt(folder(&self.path));
        }
        done
    }
}
