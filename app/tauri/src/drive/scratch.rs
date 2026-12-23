//! A file being written in the drive (files-drive.md, Reading and writing
//! without blocking: on Linux a sealed staging file in the storage folder).
//! Its bytes are sealed block by block, so no plaintext reaches the disk; a
//! block not written reads from what the file was (its stored version, or
//! the scratch before it). Readable while staged: a file being committed
//! reads from here until the new version is in the catalog.
//!
//! Kept across a kill (files-drive.md, Durable writes): its key is sealed to
//! the account's inbox key in its header when it is made, as a staged save's
//! is, so it opens only after an unlock; at each fsync and close a small
//! sealed record (its size, and what the program's file is) goes beside the
//! blocks and the file is flushed. A block is never written over in place
//! while the last flushed record may need it: a new write goes to a free
//! place, and the place it left is free only after the next flush. So a kill
//! or a power cut leaves every block as flushed, or newer.
use super::read::ReadErr;
use commonty_drive::store::StageId;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub(crate) const BLOCK: u64 = 64 << 10;
const AAD: &[u8] = b"commonty drive scratch v1";
const RECORD_AAD: &[u8] = b"commonty drive scratch record v1";
const MAGIC: &[u8; 8] = b"CTYSCR02";
// the header: magic, the scratch's own number, its sealed key; then two
// places for the record, written in turn
const HEAD: u64 = 64 << 10;
const RECORD_AT: u64 = 4 << 10;
const RECORD_LEN: u64 = 28 << 10;
// a block's place: its number in the file and its write count in the clear
// (bound into its seal), then the sealed block
const PLACE_HEAD: u64 = 16;

/// What a scratch reads where it was not written
pub(crate) trait Below: Send + Sync {
    fn len(&self) -> u64;
    fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, ReadErr>;
    /// Whether reading it may wait on the boxes
    fn remote(&self) -> bool;
}

/// Seals a scratch's key so it opens only after an unlock
pub(crate) type SealKey<'a> = &'a dyn Fn(&[u8]) -> Result<Vec<u8>, String>;

struct St {
    size: u64,
    // each written block: its write count, bound into its seal, and its place
    written: HashMap<u64, (u64, u64)>,
    below: Option<Arc<dyn Below>>,
    // how much of what is below still shows (a truncation cuts it)
    below_len: u64,
    count: u64,
    // places free to write, and those left since the last flush (free after
    // the next), and the next place never used
    free: Vec<u64>,
    left: Vec<u64>,
    next: u64,
    // the record's number, and whether the folder holds the file's name
    seq: u64,
    named: bool,
    // the storage staging item that keeps it across a quit, once written,
    // and the path it was staged under
    durable: Option<(String, String)>,
    writers: u32,
}

pub(crate) struct Scratch {
    pub id: StageId,
    // the number its seals are bound to: its first id, kept in its header
    own: u64,
    path: PathBuf,
    file: File,
    key: zeroize::Zeroizing<[u8; 32]>,
    // its key sealed in its header: it outlives the app
    kept: bool,
    st: Mutex<St>,
}

fn sealed_len() -> u64 {
    BLOCK + commonty_storage::crypto::OVERHEAD as u64
}

fn place_len() -> u64 {
    PLACE_HEAD + sealed_len()
}

fn place_at(p: u64) -> u64 {
    HEAD + p * place_len()
}

fn new_st(below: Option<Arc<dyn Below>>) -> St {
    let below_len = below.as_ref().map_or(0, |b| b.len());
    St { size: below_len, written: HashMap::new(), below, below_len, count: 0, free: vec![], left: vec![], next: 0, seq: 0, named: false, durable: None, writers: 0 }
}

/// What a scratch kept across a kill says of itself, read back
pub(crate) struct Reopened {
    pub scratch: Arc<Scratch>,
    /// What the drive recorded with it (the file it is, its base)
    pub about: Vec<u8>,
    /// How much of what was below still shows: the caller puts it back
    pub below_len: u64,
}

impl Scratch {
    /// A new scratch; kept across a kill when `seal` seals its key
    pub fn new(dir: &Path, id: StageId, below: Option<Arc<dyn Below>>, seal: Option<SealKey>) -> Result<Arc<Scratch>, ReadErr> {
        let mut b = std::fs::DirBuilder::new();
        b.recursive(true);
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(dir).map_err(ReadErr::io)?;
        let path = dir.join(format!("{:016x}", id.0));
        // never over a file there: a scratch kept from before may have this name
        let file = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path).map_err(ReadErr::io)?;
        let key = zeroize::Zeroizing::new(commonty_storage::crypto::random_bytes().map_err(|e| ReadErr::Failed(e.to_string()))?);
        let kept = match seal.map(|f| f(key.as_slice())) {
            Some(Ok(sealed)) => {
                let mut head = Vec::with_capacity(20 + sealed.len());
                head.extend_from_slice(MAGIC);
                head.extend_from_slice(&id.0.to_le_bytes());
                head.extend_from_slice(&(sealed.len() as u32).to_le_bytes());
                head.extend_from_slice(&sealed);
                if head.len() as u64 > RECORD_AT {
                    return Err(ReadErr::Failed("a sealed key too long".into()));
                }
                file.write_all_at(&head, 0).map_err(ReadErr::io)?;
                true
            }
            Some(Err(e)) => {
                eprintln!("drive: a scratch kept in memory only: {e}");
                false
            }
            None => false,
        };
        Ok(Arc::new(Scratch { id, own: id.0, path, file, key, kept, st: Mutex::new(new_st(below)) }))
    }

    /// A scratch kept from before a kill, with the key `open` unseals; under
    /// a new id. Blocks as flushed, or newer
    pub fn reopen(path: &Path, id: StageId, open: &dyn Fn(&[u8]) -> Result<Vec<u8>, String>) -> Result<Reopened, ReadErr> {
        let file = OpenOptions::new().read(true).write(true).open(path).map_err(ReadErr::io)?;
        let mut head = vec![0u8; HEAD as usize];
        let got = file.read_at(&mut head, 0).map_err(ReadErr::io)?;
        head.truncate(got);
        let bad = || ReadErr::Failed("not a kept scratch".into());
        if head.len() < 20 || &head[..8] != MAGIC {
            return Err(bad());
        }
        let own = u64::from_le_bytes(head[8..16].try_into().map_err(|_| bad())?);
        let n = u32::from_le_bytes(head[16..20].try_into().map_err(|_| bad())?) as usize;
        let sealed = head.get(20..20 + n).ok_or_else(bad)?;
        let key: [u8; 32] = open(sealed).map_err(ReadErr::Failed)?.as_slice().try_into().map_err(|_| bad())?;
        let key = zeroize::Zeroizing::new(key);
        // the newer of the two records that open
        let mut best: Option<(u64, Vec<u8>)> = None;
        for slot in 0..2u64 {
            let at = (RECORD_AT + slot * RECORD_LEN) as usize;
            let Some(len) = head.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or_default()) as usize) else { continue };
            let Some(body) = head.get(at + 4..at + 4 + len) else { continue };
            let aad = [RECORD_AAD, &own.to_le_bytes(), &slot.to_le_bytes()].concat();
            if let Ok(plain) = commonty_storage::crypto::open(&key, &aad, body) {
                if plain.len() >= 8 {
                    let seq = u64::from_le_bytes(plain[..8].try_into().unwrap_or_default());
                    if best.as_ref().is_none_or(|(s, _)| seq > *s) {
                        best = Some((seq, plain));
                    }
                }
            }
        }
        let (seq, record) = best.ok_or_else(|| ReadErr::Failed("a kept scratch never flushed".into()))?;
        let field = |i: usize| record.get(8 + i * 8..16 + i * 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or_default())).ok_or_else(bad);
        let (size, below_len, count) = (field(0)?, field(1)?, field(2)?);
        let about = record.get(32..).unwrap_or_default().to_vec();
        let s = Scratch { id, own, path: path.to_path_buf(), file, key, kept: true, st: Mutex::new(new_st(None)) };
        {
            let mut st = s.st();
            st.size = size;
            st.below_len = below_len;
            st.seq = seq;
            st.named = true;
            st.count = count;
            // every place: the newest block that opens, of each number in the file
            let places = s.file.metadata().map_err(ReadErr::io)?.len().saturating_sub(HEAD).div_ceil(place_len());
            let mut used = vec![false; places as usize];
            for p in 0..places {
                let mut ph = [0u8; PLACE_HEAD as usize];
                if s.file.read_exact_at(&mut ph, place_at(p)).is_err() {
                    continue;
                }
                let i = u64::from_le_bytes(ph[..8].try_into().unwrap_or_default());
                let c = u64::from_le_bytes(ph[8..].try_into().unwrap_or_default());
                if c == 0 || i * BLOCK >= size || st.written.get(&i).is_some_and(|(have, _)| *have >= c) {
                    continue;
                }
                let mut sealed = vec![0u8; sealed_len() as usize];
                if s.file.read_exact_at(&mut sealed, place_at(p) + PLACE_HEAD).is_err() || commonty_storage::crypto::open(&s.key, &s.aad(i, c), &sealed).is_err() {
                    continue;
                }
                if let Some((_, old)) = st.written.insert(i, (c, p)) {
                    used[old as usize] = false;
                }
                used[p as usize] = true;
                st.count = st.count.max(c);
            }
            st.next = places;
            st.free = (0..places).filter(|p| !used[*p as usize]).collect();
        }
        Ok(Reopened { scratch: Arc::new(s), about, below_len })
    }

    fn st(&self) -> std::sync::MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn size(&self) -> u64 {
        self.st().size
    }

    fn aad(&self, i: u64, count: u64) -> Vec<u8> {
        [AAD, &self.own.to_le_bytes(), &i.to_le_bytes(), &count.to_le_bytes()].concat()
    }

    // block `i` as it reads now, BLOCK bytes, zeros past what it holds
    fn block(&self, st: &St, i: u64) -> Result<Vec<u8>, ReadErr> {
        if let Some((count, p)) = st.written.get(&i) {
            let mut sealed = vec![0u8; sealed_len() as usize];
            self.file.read_exact_at(&mut sealed, place_at(*p) + PLACE_HEAD).map_err(ReadErr::io)?;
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
        let p = st.free.pop().unwrap_or_else(|| {
            st.next += 1;
            st.next - 1
        });
        let mut place = Vec::with_capacity(place_len() as usize);
        place.extend_from_slice(&i.to_le_bytes());
        place.extend_from_slice(&st.count.to_le_bytes());
        place.extend_from_slice(&sealed);
        self.file.write_all_at(&place, place_at(p)).map_err(ReadErr::io)?;
        if let Some((_, old)) = st.written.insert(i, (st.count, p)) {
            st.left.push(old);
        }
        Ok(())
    }

    // a block's place given up (a truncation): its number cleared, so it
    // never reads back, and free after the next flush
    fn drop_block(&self, st: &mut St, i: u64) -> Result<(), ReadErr> {
        if let Some((_, p)) = st.written.remove(&i) {
            self.file.write_all_at(&[0u8; PLACE_HEAD as usize], place_at(p)).map_err(ReadErr::io)?;
            st.left.push(p);
        }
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
            let gone: Vec<u64> = st.written.keys().copied().filter(|i| i * BLOCK >= size).collect();
            for i in gone {
                self.drop_block(&mut st, i)?;
            }
            st.below_len = st.below_len.min(size);
        }
        st.size = size;
        Ok(())
    }

    /// Whether anything of it still reads from the boxes
    pub fn waits_on_boxes(&self) -> bool {
        self.st().below.as_ref().is_some_and(|b| b.remote())
    }

    /// Whether what is below it is another scratch, on this device
    pub fn over_local(&self) -> bool {
        self.st().below.as_ref().is_some_and(|b| !b.remote())
    }

    /// What it reads where it was not written, put back after a reopen
    pub fn set_below(&self, below: Option<Arc<dyn Below>>) {
        let mut st = self.st();
        if below.is_none() {
            st.below_len = 0;
        }
        st.below = below;
    }

    /// Everything still read from below copied in, so a commit reads
    /// nothing but this device's disk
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

    /// What `bytes` holds copied in where nothing was written and what was
    /// below still shows (a reopened scratch whose stored version is read
    /// whole)
    pub fn fill_below(&self, bytes: &[u8]) -> Result<(), ReadErr> {
        let mut st = self.st();
        for i in 0..st.below_len.div_ceil(BLOCK) {
            if st.written.contains_key(&i) {
                continue;
            }
            let from = (i * BLOCK) as usize;
            let to = ((i * BLOCK + BLOCK).min(st.below_len) as usize).min(bytes.len());
            let mut b = bytes.get(from..to).unwrap_or_default().to_vec();
            b.resize(BLOCK as usize, 0);
            self.put_block(&mut st, i, &b)?;
        }
        st.below = None;
        st.below_len = 0;
        Ok(())
    }

    /// Flushed: the blocks and, for a kept scratch, the record `about` (what
    /// the drive needs to give it back after a kill) on the disk before this
    /// returns
    pub fn sync(&self, about: &[u8]) -> Result<(), ReadErr> {
        let mut st = self.st();
        if self.kept {
            st.seq += 1;
            let slot = st.seq % 2;
            let mut plain = Vec::with_capacity(32 + about.len());
            plain.extend_from_slice(&st.seq.to_le_bytes());
            plain.extend_from_slice(&st.size.to_le_bytes());
            plain.extend_from_slice(&st.below_len.to_le_bytes());
            plain.extend_from_slice(&st.count.to_le_bytes());
            plain.extend_from_slice(about);
            let aad = [RECORD_AAD, &self.own.to_le_bytes(), &slot.to_le_bytes()].concat();
            let sealed = commonty_storage::crypto::seal(&self.key, &aad, &plain).map_err(|e| ReadErr::Failed(e.to_string()))?;
            if sealed.len() as u64 + 4 > RECORD_LEN {
                return Err(ReadErr::Failed("a scratch record too long".into()));
            }
            let mut rec = (sealed.len() as u32).to_le_bytes().to_vec();
            rec.extend_from_slice(&sealed);
            self.file.write_all_at(&rec, RECORD_AT + slot * RECORD_LEN).map_err(ReadErr::io)?;
        }
        self.file.sync_data().map_err(ReadErr::io)?;
        if self.kept && !st.named {
            // its name in the folder, once
            if let Some(dir) = self.path.parent() {
                File::open(dir).and_then(|d| d.sync_all()).map_err(ReadErr::io)?;
            }
            st.named = true;
        }
        // what the flushed record no longer needs is free to write
        let left = std::mem::take(&mut st.left);
        st.free.extend(left);
        Ok(())
    }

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

/// Whether a file in the scratch folder is a scratch kept across a kill
/// (else it is one kept in memory only, of a process gone: nothing in it
/// opens)
pub(crate) fn is_kept(path: &Path) -> bool {
    let mut magic = [0u8; 8];
    File::open(path).and_then(|f| f.read_exact_at(&mut magic, 0)).is_ok() && &magic == MAGIC
}

/// The number a scratch file is named by
pub(crate) fn number(path: &Path) -> Option<u64> {
    u64::from_str_radix(path.file_name()?.to_str()?, 16).ok()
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
