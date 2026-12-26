//! What this device has of the boxes' files, to be read with none of them:
//! what the person keeps on it, and what was opened lately (docs/design/
//! storage.md, Kept on this device). Each chunk is held as the boxes hold it,
//! sealed under its own key, in `here/` under its name, so it opens only with
//! the catalog, is checked at every read as a box's answer is, and can never
//! be another version's.
//!
//! What is kept (`keep_only`) never goes to make room. The rest does, the
//! least recently read first, within `Client::lately_most`. Until it is said
//! what is kept, nothing goes at all.
//!
//! `keep/` is another folder: an earlier version cuts that one to 32 MB.
use super::*;

const HERE: &str = "here";

/// One chunk of a file, by its name and what it takes on the disk
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Piece {
    pub id: Hash,
    pub sealed: u64,
}

/// Shared by a client, its read copies and its plans
#[derive(Default)]
pub(crate) struct Here(Mutex<State>);

#[derive(Default)]
struct State {
    // the folder was read
    read: bool,
    // each chunk's size on the disk, and when it was last read (a count)
    chunks: HashMap<Hash, (u64, u64)>,
    by_use: BTreeMap<u64, Hash>,
    count: u64,
    // none: not said yet
    kept: Option<HashSet<Hash>>,
    // bytes of the chunks that are not kept
    lately: u64,
    most: u64,
    // this device left the account: nothing is written any more
    gone: bool,
}

fn parsed(name: &str) -> Option<Hash> {
    let mut id = Hash::default();
    let bytes = name.as_bytes();
    if bytes.len() != 2 * id.len() {
        return None;
    }
    for (i, b) in id.iter_mut().enumerate() {
        *b = u8::from_str_radix(name.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(id)
}

impl State {
    fn is_kept(&self, id: &Hash) -> bool {
        self.kept.as_ref().is_none_or(|k| k.contains(id))
    }

    fn used(&mut self, id: &Hash) {
        self.count += 1;
        let now = self.count;
        if let Some((_, at)) = self.chunks.get_mut(id) {
            self.by_use.remove(at);
            *at = now;
            self.by_use.insert(now, *id);
        }
    }

    fn add(&mut self, id: Hash, size: u64) {
        self.drop_of(&id);
        self.count += 1;
        self.chunks.insert(id, (size, self.count));
        self.by_use.insert(self.count, id);
        if !self.is_kept(&id) {
            self.lately += size;
        }
    }

    fn drop_of(&mut self, id: &Hash) {
        if let Some((size, at)) = self.chunks.remove(id) {
            self.by_use.remove(&at);
            if !self.is_kept(id) {
                self.lately = self.lately.saturating_sub(size);
            }
        }
    }

    // the folder as it is on the disk, once: the oldest read first
    fn load(&mut self, dir: &Path) {
        if self.read {
            return;
        }
        let all = match fs::read_dir(dir.join(HERE)) {
            Ok(all) => all,
            // nothing was brought here yet
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.read = true;
                return;
            }
            // looked at again the next time, never taken for empty
            Err(e) => {
                eprintln!("kept here: not read: {e}");
                return;
            }
        };
        self.read = true;
        let mut found: Vec<_> = all
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((m.modified().ok()?, parsed(e.file_name().to_str()?)?, m.len()))
            })
            .collect();
        found.sort();
        for (_, id, size) in found {
            self.add(id, size);
        }
    }
}

impl Here {
    fn state(&self, dir: &Path) -> std::sync::MutexGuard<'_, State> {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.load(dir);
        s
    }

    /// A chunk's sealed bytes, if they are here and as many as they should be
    pub(crate) fn get(&self, dir: &Path, id: &Hash, sealed: u64) -> Option<Vec<u8>> {
        let path = dir.join(HERE).join(hex(id));
        if self.state(dir).chunks.get(id)?.0 != sealed {
            return None;
        }
        let bytes = match crate::kept::read(&path) {
            Ok(b) => b.filter(|b| b.len() as u64 == sealed)?,
            // a box is asked for it
            Err(e) => {
                eprintln!("kept here: a chunk not read: {e}");
                return None;
            }
        };
        self.state(dir).used(id);
        // the order outlives a restart
        if let Ok(f) = File::options().append(true).open(&path) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
        Some(bytes)
    }

    pub(crate) fn has(&self, dir: &Path, id: &Hash, sealed: u64) -> bool {
        self.state(dir).chunks.get(id).is_some_and(|c| c.0 == sealed)
    }

    // written whole, flushed only for what is kept: a chunk read lately that
    // a power cut spoils is refused at its next read and asked for again
    fn put(&self, dir: &Dir, id: &Hash, sealed: &[u8], kept: bool) -> std::io::Result<()> {
        // before the disk is touched: only the folder's newest opening writes
        drop(dir.writing()?);
        let name = format!("{HERE}/{}", hex(id));
        if kept {
            atomic_write(dir, &name, sealed, None)?;
        } else {
            crate::boxes::write_unflushed(dir, &name, sealed)?;
        }
        let mut s = self.state(dir);
        if s.gone {
            // written as the folder was removed
            let _ = fs::remove_file(dir.join(name));
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        s.add(*id, sealed.len() as u64);
        Ok(())
    }

    /// One that was read just now, held within the limit
    pub(crate) fn lately(&self, dir: &Dir, id: &Hash, sealed: &[u8]) {
        let most = self.state(dir).most;
        if most >= sealed.len() as u64 && self.put(dir, id, sealed, false).is_ok() {
            self.trim(dir, most);
        }
    }

    // what is not kept, down to `most` bytes: the least recently read go
    fn trim(&self, dir: &Dir, most: u64) -> u64 {
        let mut s = self.state(dir);
        if s.kept.is_none() || s.lately <= most {
            return 0;
        }
        let mut over = s.lately - most;
        let going: Vec<(Hash, u64)> = s
            .by_use
            .values()
            .filter(|id| !s.is_kept(id))
            .map_while(|id| {
                let size = s.chunks.get(id)?.0;
                (over > 0).then(|| {
                    over = over.saturating_sub(size);
                    (*id, size)
                })
            })
            .collect();
        let mut went = 0;
        for (id, size) in going {
            let gone = dir.remove(dir.join(HERE).join(hex(&id)));
            if gone.is_ok() || gone.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
                s.drop_of(&id);
                went += size;
            }
        }
        went
    }

    pub(crate) fn forget(&self, dir: &Path, id: &Hash) {
        self.state(dir).drop_of(id);
    }
}

impl Client {
    /// The chunks of `name`'s current version. One that is in none of the
    /// boxes' bundles yet is left out: it is on this device alone
    pub fn pieces_of(&self, name: &str) -> Result<Vec<Piece>, Error> {
        let refs = self.manifest(self.resolve(name)?)?;
        Ok(refs.iter().filter_map(|r| Some(Piece { id: r.id, sealed: self.cat.chunks.get(&r.id)?.sealed as u64 })).collect())
    }

    /// Those of `name`'s chunks no read could have without a box
    pub fn not_here(&self, name: &str) -> Result<Vec<ChunkRef>, Error> {
        let refs = self.manifest(self.resolve(name)?)?;
        Ok(refs.iter().filter(|r| !self.has_here(&r.id)).copied().collect())
    }

    fn has_here(&self, id: &Hash) -> bool {
        self.cat.chunks.get(id).is_some_and(|l| self.here.has(&self.dir, id, l.sealed as u64))
    }

    /// One chunk brought here, checked as a read's is: from this device where
    /// it is still in the cache of what went up, else from the boxes
    pub fn bring_here(&self, r: &ChunkRef) -> Result<(), Error> {
        self.still_open()?;
        if self.has_here(&r.id) {
            return Ok(());
        }
        let loc = self.cat.chunks.get(&r.id).ok_or_else(|| Error::NotUploaded(hex(&r.id)[..12].to_string()))?;
        let sealed = self.read_sealed(&loc.bundle, loc.offset, loc.sealed as u64)?;
        let gen = self.cat.bundles.get(&loc.bundle).ok_or(Error::Corrupt("bundle"))?.gen;
        let key = match &loc.key {
            Some(k) => k,
            None => &self.ring.gen(gen)?.data,
        };
        let mut out = vec![0u8; r.len as usize];
        crypto::open_chunk(key, self.ring.naming(), &r.id, &mut sealed.clone(), &mut out)?;
        self.still_open()?;
        Ok(self.here.put(&self.dir, &r.id, &sealed, true)?)
    }

    /// What is kept from now on: these never go to make room, and what was
    /// kept and is not among them counts as read lately
    pub fn keep_only(&self, kept: HashSet<Hash>) {
        let mut s = self.here.state(&self.dir);
        s.lately = s.chunks.iter().filter(|(id, _)| !kept.contains(*id)).map(|(_, c)| c.0).sum();
        s.kept = Some(kept);
        let most = s.most;
        drop(s);
        self.here.trim(&self.dir, most);
    }

    /// How much may stay of what was opened lately
    pub fn lately_most(&self, bytes: u64) {
        self.here.state(&self.dir).most = bytes;
        self.here.trim(&self.dir, bytes);
    }

    /// Of what was opened lately, `bytes` let go (or all there is); how many went
    pub fn let_go_lately(&self, bytes: u64) -> u64 {
        let held = self.here.state(&self.dir).lately;
        self.here.trim(&self.dir, held.saturating_sub(bytes))
    }

    /// What is here in bytes: of what is kept, and of what was opened lately
    pub fn here_bytes(&self) -> (u64, u64) {
        let s = self.here.state(&self.dir);
        let all: u64 = s.chunks.values().map(|c| c.0).sum();
        (all - s.lately.min(all), s.lately)
    }

    /// This device is no longer the account's: nothing of it stays, nor what
    /// is being written as this is called
    pub fn forget_here(&self) -> std::io::Result<()> {
        let mut s = self.here.state(&self.dir);
        *s = State { read: true, gone: true, ..State::default() };
        forget_here(&self.dir)
    }

    /// A read that a person asked for, its chunks here for the next one: as
    /// `get`, for a file small beside what may stay
    pub fn get_opened(&self, name: &str) -> Result<Vec<u8>, Error> {
        let v = self.resolve(name)?;
        self.read_version_as(v, self.stays(v))
    }

    /// Whether a file stays once it was opened. One large file would push out
    /// all the others
    pub(crate) fn stays(&self, v: &Version) -> bool {
        v.size <= self.here.state(&self.dir).most / 4 && !self.cached_apart.iter().any(|p| v.path.starts_with(p.as_bytes()))
    }
}

/// One file that is whole on this device, to be read after the lock: it holds
/// that file's own chunk keys and nothing else, and asks no box. Whoever holds
/// one lets go of it as its design says (music.md, Playing while locked)
pub struct HereFile {
    dir: PathBuf,
    parts: Vec<(ChunkRef, u64, zeroize::Zeroizing<Hash>)>,
}

impl HereFile {
    pub fn len(&self) -> u64 {
        self.parts.iter().map(|p| p.0.len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bytes from `at` into `buf`, as many as one chunk has; 0 at the end
    pub fn read_at(&self, at: u64, buf: &mut [u8]) -> Result<usize, Error> {
        let mut begins = 0;
        for (r, size, key) in &self.parts {
            if at < begins + r.len {
                let mut sealed = fs::read(self.dir.join(HERE).join(hex(&r.id)))?;
                if sealed.len() as u64 != *size {
                    return Err(Error::Corrupt("a chunk on this device"));
                }
                let mut out = zeroize::Zeroizing::new(vec![0u8; r.len as usize]);
                crypto::open_chunk_keyed(key, &r.id, &mut sealed, &mut out)?;
                let from = (at - begins) as usize;
                let n = buf.len().min(out.len() - from);
                buf[..n].copy_from_slice(&out[from..from + n]);
                return Ok(n);
            }
            begins += r.len;
        }
        Ok(0)
    }
}

impl Client {
    /// `name` to be read after the lock; None unless all of it is here. Not
    /// for a file from before chunks had keys of their own: its key opens
    /// others too
    pub fn here_file(&self, name: &str) -> Result<Option<HereFile>, Error> {
        self.still_open()?;
        let refs = self.manifest(self.resolve(name)?)?;
        let part = |r: &ChunkRef| {
            let loc = self.cat.chunks.get(&r.id).filter(|_| self.has_here(&r.id))?;
            Some((*r, loc.sealed as u64, zeroize::Zeroizing::new(loc.key?)))
        };
        Ok(refs.iter().map(part).collect::<Option<Vec<_>>>().map(|parts| HereFile { dir: self.dir.to_path_buf(), parts }))
    }
}

/// `Client::forget_here` where no client is open
pub fn forget_here(dir: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(dir.join(HERE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
