//! Names changed here and not sent yet (a folder made, a name deleted, a
//! rename), kept across a kill and a power cut as written files are
//! (files-drive.md, Durable writes): appended to a sealed log before the call
//! returns, flushed with the closes and at a folder's fsync, read back at the
//! unlock and made again before the files are put back; emptied once nothing
//! waits to be sent. The log opens only after an unlock: its key is the
//! scratches' key, sealed in its header.
use super::scratch::{own_key, KeptKey, OpenKey};
use commonty_drive::store::{Root, Spot};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAGIC: &[u8; 8] = b"CTYFLD01";
const AAD: &[u8] = b"commonty drive folder log v1";

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Change {
    Made(Spot),
    Deleted(Spot),
    Renamed(Spot, Spot),
}

struct Open {
    file: File,
    index: u64,
    key: zeroize::Zeroizing<[u8; 32]>,
    sealed_to: (u64, [u8; 32]),
    entries: u64,
}

pub(crate) struct Log {
    dir: PathBuf,
    open: Mutex<Option<Open>>,
    dirty: Mutex<bool>,
}

fn put(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

fn spot_bytes(out: &mut Vec<u8>, s: &Spot) {
    match &s.root {
        Root::Own => put(out, b""),
        Root::Space(r) => put(out, r.as_bytes()),
    }
    put(out, s.path.as_bytes());
}

fn encode(c: &Change) -> Vec<u8> {
    let mut out = Vec::new();
    match c {
        Change::Made(s) => {
            out.push(0);
            spot_bytes(&mut out, s);
        }
        Change::Deleted(s) => {
            out.push(1);
            spot_bytes(&mut out, s);
        }
        Change::Renamed(a, b) => {
            out.push(2);
            spot_bytes(&mut out, a);
            spot_bytes(&mut out, b);
        }
    }
    out
}

fn decode(b: &[u8]) -> Option<Change> {
    let mut at = 1usize;
    let mut take = |n: usize| -> Option<Vec<u8>> {
        let s = b.get(at..at + n)?.to_vec();
        at += n;
        Some(s)
    };
    let mut string = || -> Option<String> {
        let n = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        String::from_utf8(take(n)?).ok()
    };
    let mut spot = || -> Option<Spot> {
        let root = string()?;
        let path = string()?;
        Some(if root.is_empty() { Spot::own(&path) } else { Spot::space(&root, &path) })
    };
    match b.first()? {
        0 => Some(Change::Made(spot()?)),
        1 => Some(Change::Deleted(spot()?)),
        2 => {
            let a = spot()?;
            Some(Change::Renamed(a, spot()?))
        }
        _ => None,
    }
}

fn index_of(p: &Path) -> Option<u64> {
    p.file_name()?.to_str()?.strip_prefix("folders-")?.parse().ok()
}

impl Log {
    pub fn new(dir: &Path) -> Log {
        Log { dir: dir.to_path_buf(), open: Mutex::new(None), dirty: Mutex::new(false) }
    }

    fn files(&self) -> Vec<(u64, PathBuf)> {
        let mut out: Vec<(u64, PathBuf)> = match std::fs::read_dir(&self.dir) {
            Ok(rd) => rd.flatten().filter_map(|e| Some((index_of(&e.path())?, e.path()))).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => {
                eprintln!("drive: the folder log not listed: {e}");
                vec![]
            }
        };
        out.sort();
        out
    }

    /// A change appended, written to the system before this returns (a kill
    /// after it loses nothing); flushed with the closes (`flush`)
    pub fn append(&self, kept: &KeptKey, c: &Change) -> std::io::Result<()> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if open.as_ref().is_none_or(|o| o.sealed_to != kept.sealed_to) {
            // a new log under the key now (the first, or the keys moved on),
            // after every one there
            let index = self.files().last().map_or(1, |(i, _)| i + 1);
            std::fs::create_dir_all(&self.dir)?;
            let path = self.dir.join(format!("folders-{index:06}"));
            let mut file = OpenOptions::new().read(true).append(true).create_new(true).mode(0o600).open(&path)?;
            let mut head = MAGIC.to_vec();
            head.extend_from_slice(&index.to_le_bytes());
            put(&mut head, &kept.sealed);
            file.write_all(&head)?;
            File::open(&self.dir)?.sync_all()?;
            *open = Some(Open { file, index, key: own_key(&kept.key, index), sealed_to: kept.sealed_to, entries: 0 });
        }
        let o = open.as_mut().ok_or_else(|| std::io::Error::other("no log"))?;
        o.entries += 1;
        let aad = [AAD, &o.index.to_le_bytes(), &o.entries.to_le_bytes()].concat();
        let sealed = commonty_storage::crypto::seal(&o.key, &aad, &encode(c)).map_err(|e| std::io::Error::other(e.to_string()))?;
        let mut rec = Vec::new();
        put(&mut rec, &sealed);
        o.file.write_all(&rec)?;
        *self.dirty.lock().unwrap_or_else(|e| e.into_inner()) = true;
        Ok(())
    }

    /// What was appended, on the disk
    pub fn flush(&self) -> std::io::Result<()> {
        let mut dirty = self.dirty.lock().unwrap_or_else(|e| e.into_inner());
        if !*dirty {
            return Ok(());
        }
        if let Some(o) = self.open.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            o.file.sync_data()?;
        }
        *dirty = false;
        Ok(())
    }

    /// Every change kept from before, in the order made (logs by number,
    /// each in order; a torn last entry is one never flushed)
    pub fn read_back(&self, open: OpenKey) -> Vec<Change> {
        let mut out = Vec::new();
        for (index, path) in self.files() {
            let mut b = Vec::new();
            if let Err(e) = File::open(&path).and_then(|mut f| f.read_to_end(&mut b)) {
                eprintln!("drive: a folder log not read: {e}");
                continue;
            }
            if b.len() < 20 || &b[..8] != MAGIC {
                continue;
            }
            let n = u32::from_le_bytes(b[16..20].try_into().unwrap_or_default()) as usize;
            let Some(sealed) = b.get(20..20 + n) else { continue };
            let master: [u8; 32] = match open(sealed).map(|m| m.as_slice().try_into()) {
                Ok(Ok(m)) => m,
                _ => {
                    eprintln!("drive: a folder log whose key does not open");
                    continue;
                }
            };
            let key = own_key(&master, index);
            let mut at = 20 + n;
            let mut entry = 0u64;
            while let Some(len) = b.get(at..at + 4).map(|l| u32::from_le_bytes(l.try_into().unwrap_or_default()) as usize) {
                let Some(body) = b.get(at + 4..at + 4 + len) else { break };
                entry += 1;
                let aad = [AAD, &index.to_le_bytes(), &entry.to_le_bytes()].concat();
                match commonty_storage::crypto::open(&key, &aad, body).ok().and_then(|p| decode(&p)) {
                    Some(c) => out.push(c),
                    None => break,
                }
                at += 4 + len;
            }
        }
        out
    }

    /// Nothing waits to be sent: the logs go
    pub fn clear(&self) {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        *open = None;
        for (_, p) in self.files() {
            let _ = std::fs::remove_file(p);
        }
    }

    /// Whether a log is there from before
    pub fn any(&self) -> bool {
        !self.files().is_empty()
    }
}
