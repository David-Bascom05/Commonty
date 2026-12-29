//! Files an app takes in from the window: on this device's disk, whole and
//! sealed to its key, when `keep` returns, so one waits for no sync and no box;
//! they go to storage behind that, under the names they were given. Pages'
//! files and the pictures in Projects' texts
use crate::device::Device;
use commonty_storage::boxes::sync_dir;
use commonty_storage::keys::{seal_to, DeviceKey, Key};
use commonty_storage::Client;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Error, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const FOLDER: &str = "files";
const PART: &str = "part";
// after the name of one a storage has, before that storage's number
const IN: &str = "in-";
// what is sealed at once, so a file larger than memory passes
const PIECE: usize = 1 << 20;
const SEALED_MOST: usize = PIECE + 1024;

fn say(e: impl std::fmt::Display) -> String { e.to_string() }

// why the last try to store one did not do it, until it is stored
static REFUSED: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());
fn refused() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, String>> { REFUSED.lock().unwrap_or_else(|p| p.into_inner()) }

/// What the file of a name in storage is called here, mostly the random part of
/// the name; None for a name that is not one of the app's
pub type Id = fn(&str) -> Option<String>;

/// What `store` gave to storage, for `leave`
pub type Stored = (Vec<(PathBuf, String)>, Result<(), String>);

/// What opens what `keep` sealed: this device's key, or what `seal` belongs to
pub trait Opens: Send {
    fn opens(&self, sealed: &[u8]) -> Result<Vec<u8>, commonty_storage::Error>;
}
impl Opens for Arc<dyn DeviceKey> {
    fn opens(&self, sealed: &[u8]) -> Result<Vec<u8>, commonty_storage::Error> { self.unseal(sealed) }
}

/// Where one app keeps them
pub struct KeptFiles {
    /// for what is said when something goes wrong
    pub app: &'static str,
    /// the app's own folder on this device
    pub dir: PathBuf,
    pub id: Id,
}

// a piece: whether it is the last, its number, its bytes; the first holds the path
fn write_piece(f: &mut File, seal: &Key, last: bool, n: u64, bytes: &[u8]) -> Result<(), Error> {
    let mut plain = vec![last as u8];
    plain.extend(n.to_le_bytes());
    plain.extend(bytes);
    let sealed = seal_to(seal, &plain).map_err(Error::other)?;
    f.write_all(&(sealed.len() as u32).to_le_bytes())?;
    f.write_all(&sealed)
}

fn write_all(part: &Path, seal: &Key, path: &str, from: &mut dyn Read) -> Result<u64, Error> {
    let mut f = File::create(part)?;
    write_piece(&mut f, seal, false, 0, path.as_bytes())?;
    let (mut size, mut n, mut buf) = (0, 1, Vec::with_capacity(PIECE));
    loop {
        buf.clear();
        (&mut *from).take(PIECE as u64).read_to_end(&mut buf)?;
        size += buf.len() as u64;
        let last = buf.len() < PIECE;
        write_piece(&mut f, seal, last, n, &buf)?;
        if last { break; }
        n += 1;
    }
    f.sync_all()?;
    Ok(size)
}

// a file kept here, read piece by piece
struct Kept {
    from: BufReader<File>,
    key: Box<dyn Opens>,
    path: String,
    n: u64,
    last: bool,
    piece: Vec<u8>,
    at: usize,
}

impl Kept {
    fn open(file: &Path, id: Id, key: impl Opens + 'static) -> Result<Kept, Error> {
        let mut k = Kept { from: BufReader::new(File::open(file)?), key: Box::new(key), path: String::new(), n: 0, last: false, piece: vec![], at: 0 };
        k.piece_in()?;
        k.path = String::from_utf8(std::mem::take(&mut k.piece)).map_err(Error::other)?;
        k.at = 0;
        let of = file.file_name().and_then(|n| n.to_str()).map(|n| n.split_once(&format!(".{IN}")).map_or(n, |n| n.0));
        if id(&k.path).as_deref() != of { return Err(Error::other("another file's")); }
        Ok(k)
    }
    // `len` bytes from `offset`, fewer at its end, the pieces before it not
    // opened: every piece but the last is as long as the first
    fn range(mut self, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let begins = self.from.stream_position()?;
        let mut first = [0u8; 4];
        self.from.read_exact(&mut first)?;
        let (n, long) = (offset / PIECE as u64, 4 + u64::from(u32::from_le_bytes(first)));
        let at = begins.saturating_add(n.saturating_mul(long));
        if at >= self.from.get_ref().metadata()?.len() {
            return Ok(vec![]);
        }
        self.from.seek(SeekFrom::Start(at))?;
        self.n = 1 + n;
        self.piece_in()?;
        self.at = ((offset % PIECE as u64) as usize).min(self.piece.len());
        let mut out = vec![];
        self.take(len).read_to_end(&mut out)?;
        Ok(out)
    }
    fn piece_in(&mut self) -> Result<(), Error> {
        let mut len = [0u8; 4];
        self.from.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len) as usize;
        if len > SEALED_MOST { return Err(Error::other("not a piece")); }
        let mut sealed = vec![0u8; len];
        self.from.read_exact(&mut sealed)?;
        let mut plain = self.key.opens(&sealed).map_err(Error::other)?;
        if plain.len() < 9 || plain[1..9] != self.n.to_le_bytes() { return Err(Error::other("a piece out of its place")); }
        self.last = plain[0] == 1;
        plain.drain(..9);
        (self.n, self.at, self.piece) = (self.n + 1, 0, plain);
        Ok(())
    }
}

impl Read for Kept {
    fn read(&mut self, out: &mut [u8]) -> Result<usize, Error> {
        while self.at == self.piece.len() {
            if self.last { return Ok(0); }
            self.piece_in()?;
        }
        let n = out.len().min(self.piece.len() - self.at);
        out[..n].copy_from_slice(&self.piece[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

// two passes can both have stored one: the second finds it gone already
fn gone(file: PathBuf) -> Result<(), String> {
    refused().remove(&file);
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(say(e)),
        _ => Ok(()),
    }
}

impl KeptFiles {
    /// Keeps what `from` gives, under the random part of `path`: whole, or not at all
    pub fn keep(&self, seal: &Key, path: &str, from: &mut dyn Read) -> Result<u64, String> {
        let dir = self.dir.join(FOLDER);
        let id = (self.id)(path).ok_or("not a file of this app")?;
        std::fs::create_dir_all(&dir).map_err(say)?;
        // its own, as the same file can be added twice at once
        let own = commonty_storage::crypto::random_bytes::<8>().map_err(|e| e.to_string())?;
        let part = dir.join(format!("{id}.{}.{PART}", hex::encode(own)));
        let done = write_all(&part, seal, path, from).and_then(|size| {
            std::fs::rename(&part, dir.join(id))?;
            sync_dir(&dir).map(|()| size)
        });
        done.map_err(|e| {
            let _ = std::fs::remove_file(&part);
            match e.kind() {
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "this device's disk is full".to_string(),
                _ => e.to_string(),
            }
        })
    }

    /// Where `path` is kept here, if it is
    pub fn at(&self, path: &str) -> Option<PathBuf> {
        #[cfg(any(test, feature = "testing"))]
        meanwhile::now("before");
        let at = (self.id)(path).map(|id| self.dir.join(FOLDER).join(id)).filter(|p| p.is_file());
        #[cfg(any(test, feature = "testing"))]
        meanwhile::now("after");
        at
    }

    /// Why `path`, kept here, could not go to storage when that was tried last
    pub fn why(&self, path: &str) -> Option<String> { refused().get(&self.at(path)?).cloned() }

    /// What came of sending `path` where `store` does not (a shared page's files)
    pub fn sent(&self, path: &str, done: &Result<(), String>) {
        let Some(f) = self.at(path) else { return };
        match done { Ok(()) => { refused().remove(&f); } Err(e) => { refused().insert(f, e.clone()); } }
    }

    /// A file kept here, to be read piece by piece; None: it is not here
    pub fn open(&self, path: &str, key: impl Opens + 'static) -> Result<Option<impl Read>, String> {
        let Some(f) = self.at(path) else { return Ok(None) };
        match Kept::open(&f, self.id, key) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            kept => kept.map(Some).map_err(say),
        }
    }

    /// `len` bytes of one from `offset`, fewer at its end; None: it is not here
    pub fn range(&self, path: &str, key: impl Opens + 'static, offset: u64, len: u64) -> Result<Option<Vec<u8>>, String> {
        let Some(f) = self.at(path) else { return Ok(None) };
        match Kept::open(&f, self.id, key).and_then(|k| k.range(offset, len)) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            kept => kept.map(Some).map_err(say),
        }
    }

    /// One let go: whether it was here
    pub(crate) fn let_go(&self, path: &str) -> Result<bool, String> {
        match self.at(path) {
            Some(f) => gone(f).map(|()| true),
            None => Ok(false),
        }
    }

    /// The storage with this number has `file` now, which stays here for
    /// another that takes its place (Forgot PIN) before a box has it: no more
    /// listed or read. No: a person let it go before. An error where that is
    /// not known, as its folder is gone or cannot be looked at
    pub(crate) fn stored_in(&self, file: &Path, storage: u64) -> Result<bool, String> {
        let error = |e: Error| format!("a file kept here, in storage now, is not marked so: {e}");
        match std::fs::rename(file, file.with_extension(format!("{IN}{storage:016x}"))) {
            Err(e) if e.kind() == ErrorKind::NotFound => std::fs::read_dir(self.dir.join(FOLDER)).map(|_| false).map_err(error),
            done => done.map(|()| true).map_err(error),
        }
    }

    /// Those a storage has, each with that storage's number
    pub(crate) fn all_stored(&self) -> Result<Vec<(PathBuf, u64)>, Error> {
        let of = |f: PathBuf| Some((u64::from_str_radix(f.extension()?.to_str()?.strip_prefix(IN)?, 16).ok()?, f)).map(|(n, f)| (f, n));
        Ok(self.list()?.into_iter().filter_map(of).collect())
    }

    /// The name of the one whose random part this is
    pub fn name_of(&self, id: &str, key: impl Opens + 'static) -> Result<String, String> {
        Ok(Kept::open(&self.dir.join(FOLDER).join(id), self.id, key).map_err(say)?.path)
    }

    /// What the folder holds: nothing only where there is none, an unreadable one is an error
    pub fn list(&self) -> Result<Vec<PathBuf>, Error> {
        match std::fs::read_dir(self.dir.join(FOLDER)) {
            Ok(files) => files.map(|f| f.map(|f| f.path())).collect(),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e),
        }
    }

    /// The app ended while one was written, a day ago or more: no text names it
    pub fn tidy(&self) {
        let files = match self.list() {
            Ok(files) => files,
            Err(e) => { eprintln!("{}: the files kept here cannot be listed: {e}", self.app); return; }
        };
        for f in files {
            let old = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d.as_secs() > 86_400));
            if old && f.extension().is_some_and(|e| e == PART) { let _ = std::fs::remove_file(f); }
        }
    }

    /// What is kept here goes to storage: those that are there now, each with its path, to
    /// leave the folder once reads see them there. One that does not go now stays, and is
    /// read from here
    pub fn store(&self, client: &mut Client) -> Result<Stored, String> {
        let mut given = vec![];
        let mut failed = Ok(());
        let files = self.list().map_err(say)?;
        #[cfg(any(test, feature = "testing"))]
        meanwhile::now("listed");
        // not those still being written
        for file in files.into_iter().filter(|p| p.extension().is_none()) {
            let kept = match Kept::open(&file, self.id, client.device_key()) {
                // stored by the pass before this one, which took it out since the folder was read
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                kept => kept.map_err(say),
            };
            let one = kept.and_then(|k| {
                let path = k.path.clone();
                // in storage already, where the app ended before it left the folder
                let there = match client.resolve(&path) {
                    Ok(_) => true,
                    Err(commonty_storage::Error::NotFound(_)) => false,
                    Err(e) => return Err(e.to_string()),
                };
                if !there { client.put_reader(&path, k).map_err(say)?; }
                Ok(path)
            });
            match one {
                Ok(path) => { refused().remove(&file); given.push((file, path)); }
                Err(e) => { refused().insert(file, e.clone()); failed = Err(e); }
            }
        }
        if !given.is_empty() { client.save().map_err(say)?; }
        Ok((given, failed))
    }

    /// Out of the folder goes only what a read that begins now finds in storage
    pub fn leave(&self, d: &Device, (given, failed): Stored) -> Result<(), String> {
        let c = d.read_copy()?;
        for (file, _) in given.into_iter().filter(|(_, path)| c.resolve(path).is_ok()) { gone(file)?; }
        failed
    }

    /// The same for a client that is no device's: nothing reads meanwhile
    #[cfg(any(test, feature = "testing"))]
    pub fn give(&self, client: &mut Client) -> Result<(), String> {
        let (given, failed) = self.store(client)?;
        for (file, _) in given { gone(file)?; }
        failed
    }

    /// The files kept here go to storage. The client is taken only where one waits
    pub fn give_now(&self, d: &Device) {
        if self.list().is_ok_and(|f| f.is_empty()) { return; }
        // reads see what was stored once the client is back, so not before that
        if let Some(Err(e)) = d.with_client_away(|c| self.store(c)).map(|r| r.and_then(|s| self.leave(d, s))) {
            eprintln!("{}: a file is kept here, stored at the next sync: {e}", self.app);
        }
    }

    /// One of them, whole, from here or from storage
    pub fn read(&self, d: &Device, path: &str) -> Result<Vec<u8>, String> {
        let mut out = vec![];
        if let Some(f) = self.at(path) {
            match Kept::open(&f, self.id, d.read_copy()?.device_key()) {
                Ok(mut k) => return k.read_to_end(&mut out).map(|_| out).map_err(say),
                // stored meanwhile, and gone from here: read from storage
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                // storage may have it whole; where it has not, why it is not read here
                Err(e) => return d.get_file(path).map_err(|_| say(e)),
            }
        }
        (self.id)(path).ok_or("not a file of this app")?;
        d.get_file(path)
    }

    /// The same into `to`, never whole in memory
    pub fn read_to(&self, d: &Device, path: &str, to: &mut dyn Write) -> Result<(), String> {
        (self.id)(path).ok_or("not a file of this app")?;
        if let Some(f) = self.at(path) {
            match Kept::open(&f, self.id, d.read_copy()?.device_key()) {
                Ok(mut k) => return std::io::copy(&mut k, to).map(|_| ()).map_err(say),
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => { let c = d.read_copy()?; let mut r = c.reader(path).map_err(|_| say(e))?; return std::io::copy(&mut r, to).map(|_| ()).map_err(say); }
            }
        }
        // taken after the folder was looked in: what has left it is in this one
        let c = d.read_copy()?;
        let mut r = c.reader(path).map_err(say)?;
        std::io::copy(&mut r, to).map(|_| ()).map_err(say)
    }
}

/// What another thread does just before, or just after, a reader looks in the
/// folder, or once it was listed: for tests
#[cfg(any(test, feature = "testing"))]
pub mod meanwhile {
    use std::cell::RefCell;
    type Step = Box<dyn FnOnce()>;
    thread_local! { static STEP: RefCell<Option<(&'static str, Step)>> = const { RefCell::new(None) }; }
    pub fn set(when: &'static str, step: Step) { STEP.with(|m| *m.borrow_mut() = Some((when, step))); }
    pub fn done() -> bool { STEP.with(|m| m.borrow().is_none()) }
    pub(super) fn now(when: &str) {
        let step = STEP.with(|m| m.borrow_mut().take_if(|(w, _)| *w == when));
        if let Some((_, f)) = step { f(); }
    }
}
