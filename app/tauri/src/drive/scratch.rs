//! A file being written in the drive (files-drive.md, Reading and writing
//! without blocking: on Linux a sealed staging file in the storage folder).
//! Its bytes are sealed block by block under a key held in memory only, so
//! no plaintext reaches the disk; a block not written reads from what the
//! file was (its stored version, or the scratch before it). Readable while
//! staged: a file being committed reads from here until the new version is
//! in the catalog.
use super::read::ReadErr;
use commonty_drive::store::StageId;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub(crate) const BLOCK: u64 = 64 << 10;
const AAD: &[u8] = b"commonty drive scratch v1";

/// What a scratch reads where it was not written
pub(crate) trait Below: Send + Sync {
    fn len(&self) -> u64;
    fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, ReadErr>;
    /// Whether reading it may wait on the boxes
    fn remote(&self) -> bool;
}

struct St {
    size: u64,
    // each written block's write count, bound into its seal
    written: HashMap<u64, u64>,
    below: Option<Arc<dyn Below>>,
    // how much of what is below still shows (a truncation cuts it)
    below_len: u64,
    count: u64,
    // the storage staging item that keeps it across a quit, once written,
    // and the path it was staged under
    durable: Option<(String, String)>,
    writers: u32,
}

pub(crate) struct Scratch {
    pub id: StageId,
    path: PathBuf,
    file: File,
    key: zeroize::Zeroizing<[u8; 32]>,
    st: Mutex<St>,
}

#[cfg(unix)]
fn read_exact_at(f: &File, buf: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(f, buf, at)
}

#[cfg(unix)]
fn write_all_at(f: &File, buf: &[u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(f, buf, at)
}

// Windows' positioned reads and writes may stop short: carried on until whole
#[cfg(windows)]
fn read_exact_at(f: &File, mut buf: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        match std::os::windows::fs::FileExt::seek_read(f, buf, at)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => {
                buf = &mut buf[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn write_all_at(f: &File, mut buf: &[u8], mut at: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        match std::os::windows::fs::FileExt::seek_write(f, buf, at)? {
            0 => return Err(std::io::ErrorKind::WriteZero.into()),
            n => {
                buf = &buf[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

fn sealed_len() -> u64 {
    BLOCK + commonty_storage::crypto::OVERHEAD as u64
}

impl Scratch {
    pub fn new(dir: &Path, id: StageId, below: Option<Arc<dyn Below>>) -> Result<Arc<Scratch>, ReadErr> {
        let mut b = std::fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(dir).map_err(ReadErr::io)?;
        let path = dir.join(format!("{:016x}", id.0));
        let mut o = OpenOptions::new();
        o.read(true).write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let file = o.open(&path).map_err(ReadErr::io)?;
        let key = zeroize::Zeroizing::new(commonty_storage::crypto::random_bytes().map_err(|e| ReadErr::Failed(e.to_string()))?);
        let below_len = below.as_ref().map_or(0, |b| b.len());
        Ok(Arc::new(Scratch {
            id,
            path,
            file,
            key,
            st: Mutex::new(St { size: below_len, written: HashMap::new(), below, below_len, count: 0, durable: None, writers: 0 }),
        }))
    }

    fn st(&self) -> std::sync::MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn size(&self) -> u64 {
        self.st().size
    }

    fn aad(&self, i: u64, count: u64) -> Vec<u8> {
        [AAD, &self.id.0.to_le_bytes(), &i.to_le_bytes(), &count.to_le_bytes()].concat()
    }

    // block `i` as it reads now, BLOCK bytes, zeros past what it holds
    fn block(&self, st: &St, i: u64) -> Result<Vec<u8>, ReadErr> {
        if let Some(count) = st.written.get(&i) {
            let mut sealed = vec![0u8; sealed_len() as usize];
            read_exact_at(&self.file, &mut sealed, i * sealed_len()).map_err(ReadErr::io)?;
            return commonty_storage::crypto::open(&self.key, &self.aad(i, *count), &sealed).map_err(|_| ReadErr::Failed("a staged block failed its check".into()));
        }
        let mut out = match &st.below {
            Some(b) if i * BLOCK < st.below_len => b.read(i * BLOCK, BLOCK.min(st.below_len - i * BLOCK))?,
            _ => Vec::new(),
        };
        out.resize(BLOCK as usize, 0);
        Ok(out)
    }

    fn put_block(&self, st: &mut St, i: u64, plain: &[u8]) -> Result<(), ReadErr> {
        st.count += 1;
        let sealed = commonty_storage::crypto::seal(&self.key, &self.aad(i, st.count), plain).map_err(|e| ReadErr::Failed(e.to_string()))?;
        write_all_at(&self.file, &sealed, i * sealed_len()).map_err(ReadErr::io)?;
        st.written.insert(i, st.count);
        Ok(())
    }

    /// [offset, offset+len), cut at its size
    pub fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, ReadErr> {
        let st = self.st();
        let end = offset.saturating_add(len).min(st.size);
        let mut out = Vec::with_capacity(end.saturating_sub(offset) as usize);
        let mut at = offset;
        while at < end {
            let i = at / BLOCK;
            let b = self.block(&st, i)?;
            let from = (at - i * BLOCK) as usize;
            let to = ((end - i * BLOCK).min(BLOCK)) as usize;
            out.extend_from_slice(&b[from..to]);
            at = i * BLOCK + to as u64;
        }
        Ok(out)
    }

    pub fn write(&self, offset: u64, data: &[u8]) -> Result<(), ReadErr> {
        let mut st = self.st();
        let end = offset + data.len() as u64;
        let mut at = offset;
        while at < end {
            let i = at / BLOCK;
            let from = (at - i * BLOCK) as usize;
            let to = ((end - i * BLOCK).min(BLOCK)) as usize;
            let src = &data[(at - offset) as usize..(at - offset) as usize + (to - from)];
            // past the end a block reads as zeros: written blocks are cut
            // there and what is below shows only up to the end
            let mut b = if from == 0 && to == BLOCK as usize { vec![0u8; BLOCK as usize] } else { self.block(&st, i)? };
            b[from..to].copy_from_slice(src);
            self.put_block(&mut st, i, &b)?;
            at = i * BLOCK + to as u64;
        }
        st.size = st.size.max(end);
        Ok(())
    }

    /// Cut or grown to `size`; what it gains reads as zeros
    // a FUSE handle writes in place; Windows copies whole closed files
    #[cfg_attr(windows, allow(dead_code))]
    pub fn truncate(&self, size: u64) -> Result<(), ReadErr> {
        let mut st = self.st();
        if size < st.size {
            // the cut block's tail written as zeros, so growing again shows none of it
            if !size.is_multiple_of(BLOCK) && (st.written.contains_key(&(size / BLOCK)) || size < st.below_len) {
                let i = size / BLOCK;
                let mut b = self.block(&st, i)?;
                b[(size % BLOCK) as usize..].fill(0);
                self.put_block(&mut st, i, &b)?;
            }
            st.written.retain(|i, _| i * BLOCK < size);
            st.below_len = st.below_len.min(size);
        }
        st.size = size;
        Ok(())
    }

    /// Whether anything of it still reads from the boxes
    pub fn waits_on_boxes(&self) -> bool {
        self.st().below.as_ref().is_some_and(|b| b.remote())
    }

    /// Everything still read from below copied in, so a commit reads
    /// nothing but this device's disk
    // a FUSE handle writes in place; Windows copies whole closed files
    #[cfg_attr(windows, allow(dead_code))]
    pub fn settle(&self) -> Result<(), ReadErr> {
        let mut st = self.st();
        let Some(below) = st.below.clone() else { return Ok(()) };
        for i in 0..st.below_len.div_ceil(BLOCK) {
            if st.written.contains_key(&i) {
                continue;
            }
            let mut b = below.read(i * BLOCK, BLOCK.min(st.below_len - i * BLOCK))?;
            b.resize(BLOCK as usize, 0);
            self.put_block(&mut st, i, &b)?;
        }
        st.below = None;
        st.below_len = 0;
        Ok(())
    }

    // a FUSE handle writes in place; Windows copies whole closed files
    #[cfg_attr(windows, allow(dead_code))]
    pub fn sync(&self) -> Result<(), ReadErr> {
        self.file.sync_data().map_err(ReadErr::io)
    }

    // a FUSE handle writes in place; Windows copies whole closed files
    #[cfg_attr(windows, allow(dead_code))]
    pub fn writing(&self, on: bool) {
        let mut st = self.st();
        if on {
            st.writers += 1;
        } else {
            st.writers = st.writers.saturating_sub(1);
        }
    }

    pub fn writers(&self) -> u32 {
        self.st().writers
    }

    pub fn durable(&self) -> Option<(String, String)> {
        self.st().durable.clone()
    }

    pub fn set_durable(&self, item: Option<(String, String)>) {
        self.st().durable = item;
    }

    /// Its bytes from the start, for a commit or a staging item
    pub fn reader(self: &Arc<Self>) -> ScratchReader {
        ScratchReader { s: self.clone(), at: 0 }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Below for Scratch {
    fn len(&self) -> u64 {
        self.size()
    }
    fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, ReadErr> {
        Scratch::read(self, offset, len)
    }
    fn remote(&self) -> bool {
        self.st().below.as_ref().is_some_and(|b| b.remote())
    }
}

pub(crate) struct ScratchReader {
    s: Arc<Scratch>,
    at: u64,
}

impl std::io::Read for ScratchReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let b = self.s.read(self.at, out.len().min(1 << 20) as u64).map_err(|e| std::io::Error::other(e.to_string()))?;
        out[..b.len()].copy_from_slice(&b);
        self.at += b.len() as u64;
        Ok(b.len())
    }
}
