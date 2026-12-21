// The file-order walk: where each file's blocks lie on its volume, so a large
// file's blocks can be read in the file's own order. Linux asks FIEMAP;
// Windows asks FSCTL_GET_RETRIEVAL_POINTERS through `RetrievalPointers`
// (the Windows part implements it).

use crate::image::FileMap;
use crate::Result;

// (offset in the file, offset on the volume, length)
pub type Extents = Vec<(u64, u64, u64)>;

pub trait RetrievalPointers {
    // the file's runs as (VCN, LCN, clusters), sparse runs left out
    fn retrieval_pointers(&mut self, path: &[Vec<u8>]) -> Result<Vec<(u64, u64, u64)>>;
    fn cluster_size(&self) -> u64;
}

// runs in clusters to byte extents
pub fn from_runs(runs: &[(u64, u64, u64)], cluster: u64) -> Extents {
    runs.iter().map(|&(vcn, lcn, n)| (vcn * cluster, lcn * cluster, n * cluster)).collect()
}

// a walker hands the engine every file it found with its extents
pub trait FileOrderSource {
    fn files(&mut self) -> Result<Vec<FileMap>>;
}

#[cfg(target_os = "linux")]
pub mod linux {
    use super::Extents;
    use crate::image::FileMap;
    use crate::tree::{Entry, Kind};
    use crate::Result;
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::io::AsRawFd;
    use std::path::{Path, PathBuf};

    const FS_IOC_FIEMAP: libc::c_ulong = 0xC020_660B;
    const FIEMAP_FLAG_SYNC: u32 = 1;
    const FIEMAP_EXTENT_LAST: u32 = 0x1;
    // extents whose bytes on disk are not the file's bytes as stored: left
    // to the volume-order stream
    const NOT_PLAIN: u32 = 0x2 | 0x4 | 0x8 | 0x80 | 0x100 | 0x200 | 0x400;
    const BATCH: usize = 256;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FiemapExtent {
        logical: u64,
        physical: u64,
        length: u64,
        reserved64: [u64; 2],
        flags: u32,
        reserved: [u32; 3],
    }

    #[repr(C)]
    struct Fiemap {
        start: u64,
        length: u64,
        flags: u32,
        mapped: u32,
        count: u32,
        reserved: u32,
        extents: [FiemapExtent; BATCH],
    }

    // the file's extents; None when some extent is not plain (inline, packed,
    // encrypted, delayed), so the file is left to the volume-order stream.
    // On btrfs the offsets are logical: usedmap::btrfs::to_physical maps them
    pub fn fiemap(file: &std::fs::File) -> std::io::Result<Option<Extents>> {
        let mut out = Vec::new();
        let mut start = 0u64;
        loop {
            let mut m = Box::new(Fiemap { start, length: u64::MAX - start, flags: FIEMAP_FLAG_SYNC, mapped: 0, count: BATCH as u32, reserved: 0, extents: [FiemapExtent::default(); BATCH] });
            if unsafe { libc::ioctl(file.as_raw_fd(), FS_IOC_FIEMAP as _, &mut *m as *mut Fiemap) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if m.mapped == 0 {
                return Ok(Some(out));
            }
            let mut last = false;
            for e in &m.extents[..m.mapped as usize] {
                if e.flags & NOT_PLAIN != 0 {
                    return Ok(None);
                }
                out.push((e.logical, e.physical, e.length));
                start = e.logical + e.length;
                last |= e.flags & FIEMAP_EXTENT_LAST != 0;
            }
            if last {
                return Ok(Some(out));
            }
        }
    }

    // every file and folder below a mounted volume's root, staying on that
    // filesystem; files with their FIEMAP extents
    pub struct Walker {
        pub root: PathBuf,
    }

    impl super::FileOrderSource for Walker {
        fn files(&mut self) -> Result<Vec<FileMap>> {
            let dev = std::fs::symlink_metadata(&self.root)?.dev();
            let mut out = Vec::new();
            let mut todo: Vec<(PathBuf, Vec<Vec<u8>>)> = vec![(self.root.clone(), vec![])];
            while let Some((dir, prefix)) = todo.pop() {
                let mut names: Vec<_> = std::fs::read_dir(&dir)?.filter_map(|e| e.ok()).collect();
                names.sort_by_key(|e| e.file_name());
                for de in names {
                    let p = de.path();
                    let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
                    if m.dev() != dev {
                        continue;
                    }
                    let mut path = prefix.clone();
                    path.push(std::os::unix::ffi::OsStrExt::as_bytes(de.file_name().as_os_str()).to_vec());
                    let entry = entry_of(&path, &m);
                    if m.is_dir() {
                        out.push(FileMap { path: path.clone(), entry, extents: vec![] });
                        todo.push((p, path));
                    } else if m.is_file() {
                        let extents = std::fs::File::open(&p).ok().and_then(|f| fiemap(&f).ok().flatten()).unwrap_or_default();
                        out.push(FileMap { path, entry, extents });
                    }
                }
            }
            Ok(out)
        }
    }

    fn entry_of(path: &[Vec<u8>], m: &std::fs::Metadata) -> Entry {
        let mut e = Entry::new(path.last().unwrap(), if m.is_dir() { Kind::Dir } else { Kind::File });
        e.size = if m.is_dir() { 0 } else { m.len() };
        e.mode = m.mode();
        e.uid = m.uid();
        e.gid = m.gid();
        e.mtime_ns = m.mtime() * 1_000_000_000 + m.mtime_nsec();
        e.atime_ns = m.atime() * 1_000_000_000 + m.atime_nsec();
        e.ctime_ns = m.ctime() * 1_000_000_000 + m.ctime_nsec();
        e
    }

    pub fn walk(root: &Path) -> Result<Vec<FileMap>> {
        super::FileOrderSource::files(&mut Walker { root: root.to_path_buf() })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn fiemap_covers_a_written_file() {
            let tmp = tempfile::tempdir_in(std::env::var_os("CARGO_TARGET_TMPDIR").unwrap_or_else(|| std::env::temp_dir().into_os_string())).unwrap();
            let p = tmp.path().join("f");
            std::fs::write(&p, vec![7u8; 300_000]).unwrap();
            let f = std::fs::File::open(&p).unwrap();
            match fiemap(&f) {
                // tmpfs and some others have no FIEMAP
                Err(e) => eprintln!("skipped: FIEMAP not offered here ({e})"),
                Ok(None) => eprintln!("skipped: extents not plain here (inline or packed)"),
                Ok(Some(ext)) => {
                    let covered: u64 = ext.iter().map(|e| e.2).sum();
                    assert!(covered >= 300_000, "{ext:?}");
                    let mut pos = 0;
                    for (l, _, n) in &ext {
                        assert!(*l >= pos);
                        pos = l + n;
                    }
                }
            }
            let files = walk(tmp.path()).unwrap();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].entry.size, 300_000);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retrieval_pointer_runs_become_byte_extents() {
        assert_eq!(from_runs(&[(0, 100, 2), (2, 50, 1)], 4096), vec![(0, 409600, 8192), (8192, 204800, 4096)]);
    }
}
