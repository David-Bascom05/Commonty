// Big saves while the client is out or the device locked
// (docs/design/files-drive.md, Reading and writing without blocking). The
// inbox (inbox.rs) takes small items whole; staging takes a file of any size
// as it is written, sealed segment by segment to the same inbox key, so it
// needs no secret and no plaintext reaches the disk. Its name, the version
// it was based on and a fresh file key are sealed in its header. It is
// written under a dot name and renamed when whole, so a file cut short by a
// crash is never taken in. The client takes each in (Client::take_staged)
// as a save on its base: a name that moved on meanwhile gets a conflict.
use crate::codec::{Reader, Writer};
use crate::crypto::{self, random_bytes, seal, OVERHEAD};
use crate::inbox;
use crate::keys::{seal_to, Key, Ring};
use crate::Error;
use commonty_storage_core::inbox::takes;
use commonty_storage_core::index::VersionId;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub const STAGING: &str = "staging";
const MAGIC: &[u8; 8] = b"CTYSTG01";
// plaintext held in memory before it is sealed and written
pub const SEGMENT: usize = 1 << 20;
const AAD: &[u8] = b"commonty staging v1";
// a dot file this old is from a writer that is gone (a crash, a quit)
const ABANDONED: u64 = 86_400;

// each segment is bound to its place and to whether it is the last, so
// segments cannot be dropped, reordered or cut off unseen
fn aad(index: u64, last: bool) -> Vec<u8> {
    [AAD, &index.to_le_bytes(), &[last as u8]].concat()
}

/// A staged save being written: whole only after `finish`
pub struct Stager {
    file: Option<File>,
    part: PathBuf,
    dir: PathBuf,
    name: String,
    key: Key,
    buf: Vec<u8>,
    index: u64,
}

/// A save staged in `dir`'s `staging/`, sealed to the account's inbox key:
/// `path`, on the version `base` (None: a new file)
pub fn stage(dir: &Path, path: &str, base: Option<VersionId>, now: u64) -> Result<Stager, Error> {
    let (gen, public) = inbox::locked_key(dir)?;
    let key: Key = random_bytes()?;
    let mut meta = Writer::default();
    meta.raw(&key);
    meta.str(path);
    match base {
        None => meta.bool(false),
        Some(b) => {
            meta.bool(true);
            meta.u64(b.device);
            meta.u64(b.seq);
        }
    }
    let mut head = Writer::default();
    head.raw(MAGIC);
    head.u64(gen);
    head.bytes(&seal_to(&public, &meta.buf)?);
    let seq: [u8; 8] = random_bytes()?;
    let name = format!("{now:016x}-{}", crate::stripe::hex(&seq));
    let staging = dir.join(STAGING);
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(&staging)?;
    let part = staging.join(format!(".{name}"));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&part)?;
    file.write_all(&head.buf)?;
    Ok(Stager {
        file: Some(file),
        part,
        dir: staging,
        name,
        key,
        buf: Vec::with_capacity(SEGMENT),
        index: 0,
    })
}

impl Stager {
    fn segment(&mut self, plain: &[u8], last: bool) -> io::Result<()> {
        let sealed = seal(&self.key, &aad(self.index, last), plain).map_err(io::Error::other)?;
        let mut frame = Vec::with_capacity(sealed.len() + 5);
        frame.push(last as u8);
        frame.extend_from_slice(&(sealed.len() as u32).to_le_bytes());
        frame.extend_from_slice(&sealed);
        self.file.as_mut().ok_or_else(|| io::Error::other("finished"))?.write_all(&frame)?;
        self.index += 1;
        Ok(())
    }

    /// The last segment written, flushed, and the file put under its name:
    /// from now on the client takes it in. Its name.
    pub fn finish(mut self) -> Result<String, Error> {
        let rest = std::mem::take(&mut self.buf);
        self.segment(&rest, true)?;
        let file = self.file.take().ok_or(Error::Corrupt("staged twice"))?;
        file.sync_all()?;
        drop(file);
        fs::rename(&self.part, self.dir.join(&self.name))?;
        #[cfg(unix)]
        File::open(&self.dir)?.sync_all()?;
        Ok(self.name.clone())
    }
}

impl Write for Stager {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let take = data.len().min(SEGMENT - self.buf.len());
        self.buf.extend_from_slice(&data[..take]);
        if self.buf.len() == SEGMENT {
            let full = std::mem::replace(&mut self.buf, Vec::with_capacity(SEGMENT));
            self.segment(&full, false)?;
        }
        Ok(take)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Stager {
    // given up before `finish`: the part goes
    fn drop(&mut self) {
        if self.file.take().is_some() {
            let _ = fs::remove_file(&self.part);
        }
    }
}

const SMALL: &[u8; 8] = b"CTYSML01";

/// A small secret (a drive scratch's key) sealed to the account's inbox key,
/// as a staged save's header is: written with no secret, so while locked
/// too, and opened only after an unlock (`open_small`)
pub fn seal_small(dir: &Path, plain: &[u8]) -> Result<Vec<u8>, Error> {
    let (gen, public) = inbox::locked_key(dir)?;
    let mut head = Writer::default();
    head.raw(SMALL);
    head.u64(gen);
    head.bytes(&seal_to(&public, plain)?);
    Ok(head.buf)
}

/// What `seal_small` sealed, with the account's keys
pub fn open_small(ring: &Ring, b: &[u8]) -> Result<Vec<u8>, Error> {
    let mut r = Reader::new(b);
    if r.raw(8)? != SMALL {
        return Err(Error::Corrupt("a sealed secret"));
    }
    let gen = r.u64()?;
    if !takes(ring.current().0, gen) {
        return Err(Error::Refused(format!("a sealed secret of generation {gen}, newer than this device's keys")));
    }
    let sealed = r.bytes()?;
    if !r.done() {
        return Err(Error::Corrupt("a sealed secret"));
    }
    ring.gen(gen)?.inbox_open(sealed)
}

// the path a space's staged save carries: never a name of one's own files,
// so the client passes it over and the drive takes it to the space
const SPACE: &str = "\u{0}space:";

/// The path to stage a file of space `record` under (the drive's, for a
/// change made in a space while the client was out, the device locked or the
/// boxes away)
pub fn space_path(record: &str, path: &str) -> String {
    format!("{SPACE}{record}/{path}")
}

/// A staged path's space and its path in it; None for one's own file
pub fn space_of(path: &str) -> Option<(&str, &str)> {
    path.strip_prefix(SPACE)?.split_once('/')
}

/// Every whole staged save, oldest first
pub fn items(dir: &Path) -> Result<Vec<String>, Error> {
    let mut names: Vec<String> = match fs::read_dir(dir.join(STAGING)) {
        Ok(rd) => rd
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.'))
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(e.into()),
    };
    names.sort();
    Ok(names)
}

// a staged save that failed its checks, read straight or through a save
pub(crate) fn damaged(e: &Error) -> bool {
    match e {
        Error::Tampered(_) | Error::Corrupt(_) => true,
        Error::Io(io) => match io.get_ref().and_then(|i| i.downcast_ref::<Error>()) {
            Some(inner) => damaged(inner),
            None => io.kind() == io::ErrorKind::UnexpectedEof,
        },
        _ => false,
    }
}

// parts a writer left a day ago and more: it is gone
pub(crate) fn clear_abandoned(dir: &Path, now: u64) {
    let Ok(rd) = fs::read_dir(dir.join(STAGING)) else { return };
    for e in rd.filter_map(|e| e.ok()) {
        if !e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .is_some_and(|t| now.saturating_sub(t.as_secs()) > ABANDONED);
        if old {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// A staged save's bytes, opened segment by segment as they are read; a
/// segment that fails, is out of place, or a file cut before its last
/// segment is an error, never a short file
pub struct StagedReader<R: Read> {
    from: R,
    key: Key,
    index: u64,
    done: bool,
    plain: Vec<u8>,
    at: usize,
}

/// A staged save opened: its path, its base, and its bytes
pub fn open<R: Read>(ring: &Ring, mut from: R) -> Result<(String, Option<VersionId>, StagedReader<R>), Error> {
    let mut fixed = [0u8; 24];
    from.read_exact(&mut fixed)?;
    let mut r = Reader::new(&fixed);
    if r.raw(8)? != MAGIC {
        return Err(Error::Corrupt("staged save"));
    }
    let gen = r.u64()?;
    let len = r.u64()?;
    if !takes(ring.current().0, gen) {
        return Err(Error::Refused(format!(
            "a staged save of generation {gen}, newer than this device's keys"
        )));
    }
    if len > 1 << 16 {
        return Err(Error::Corrupt("staged save"));
    }
    let mut sealed = vec![0u8; len as usize];
    from.read_exact(&mut sealed)?;
    let meta = ring.gen(gen)?.inbox_open(&sealed)?;
    let mut m = Reader::new(&meta);
    let key = m.hash()?;
    let path = m.string()?;
    let base = if m.bool()? {
        Some(VersionId {
            device: m.u64()?,
            seq: m.u64()?,
        })
    } else {
        None
    };
    if !m.done() {
        return Err(Error::Corrupt("staged save"));
    }
    Ok((
        path,
        base,
        StagedReader {
            from,
            key,
            index: 0,
            done: false,
            plain: Vec::new(),
            at: 0,
        },
    ))
}

impl<R: Read> StagedReader<R> {
    fn next_segment(&mut self) -> Result<(), Error> {
        let mut head = [0u8; 5];
        self.from.read_exact(&mut head).map_err(|_| Error::Corrupt("a staged save cut short"))?;
        let last = match head[0] {
            0 => false,
            1 => true,
            _ => return Err(Error::Corrupt("staged save")),
        };
        let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
        if !(OVERHEAD..=SEGMENT + OVERHEAD).contains(&len) {
            return Err(Error::Corrupt("staged save"));
        }
        let mut sealed = vec![0u8; len];
        self.from.read_exact(&mut sealed).map_err(|_| Error::Corrupt("a staged save cut short"))?;
        self.plain = crypto::open(&self.key, &aad(self.index, last), &sealed)?;
        self.at = 0;
        self.index += 1;
        if last {
            let mut more = [0u8; 1];
            if self.from.read(&mut more)? != 0 {
                return Err(Error::Corrupt("bytes after a staged save's end"));
            }
            self.done = true;
        }
        Ok(())
    }
}

impl<R: Read> Read for StagedReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.at == self.plain.len() {
            if self.done {
                return Ok(0);
            }
            self.next_segment().map_err(io::Error::other)?;
        }
        let n = out.len().min(self.plain.len() - self.at);
        out[..n].copy_from_slice(&self.plain[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}
