//! The slower mode: a device's own files kept by the real storage client,
//! with real bytes, chunking and sealing, so the fast mode's mirror of its
//! commit rules is itself tested. Several devices are one account on the same
//! three boxes in memory: the first made it, the others joined with its
//! recovery key, and they learn of each other's files only by their own sync.
//!
//! A file is its sixteen bytes of identity here, unless whole files are asked
//! for: ciphers, hashes and chunking over every byte are most of what a run
//! costs, and the commit rules never look past the identity. The drive is told
//! the size the whole file would have.
use crate::content::Content;
use crate::remote::{Files, Replica};
use commonty_drive::client::{file, Own};
use commonty_drive::store::{DriveStore, Listing, Root, Spot, StageId, StoreError};
use commonty_drive::VersionId;
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::Client;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::sync::Arc;

const UPLOAD_EVERY: u64 = 16;

pub struct Real {
    client: Client,
    gen: u64,
    // each version's content, read back once
    seen: RefCell<std::collections::BTreeMap<VersionId, Content>>,
    // every content a save landed: the client keeps each as a version
    saved: BTreeSet<Content>,
    // every byte of each file, not its identity alone
    whole: bool,
    lone: bool,
    _dir: tempfile::TempDir,
}

impl Real {
    pub fn new() -> Real {
        Real::of(false)
    }

    /// With every byte of each file, so chunking and pieces of real sizes run
    pub fn of(whole: bool) -> Real {
        Account::new(whole).lone()
    }
}

/// One account and its boxes, which its devices share
pub struct Account {
    pub boxes: Vec<Arc<MemStore>>,
    // the first device's, for the next ones
    recovery: Option<String>,
    whole: bool,
}

impl Account {
    pub fn new(whole: bool) -> Account {
        Account { boxes: (0..3).map(|_| Arc::new(MemStore::retaining(1 << 32))).collect(), recovery: None, whole }
    }

    /// Harm to one box: everything on it gone, or a byte of every piece
    pub fn harm(&self, on: usize, wipe: bool, at: usize) {
        let store = &self.boxes[on];
        if wipe {
            store.wipe();
        } else {
            for name in store.list("pieces/").unwrap_or_default() {
                // past the end of a short piece: its first byte
                let _ = store.tamper(&name, at) || store.tamper(&name, 0);
            }
        }
    }

    /// The only device of its account, which uploads now and then by itself
    pub fn lone(&mut self) -> Real {
        let mut only = self.device(1);
        only.lone = true;
        only
    }

    pub fn device(&mut self, n: u64) -> Real {
        one_thread();
        // the client's files in memory where the system has it: its flushes to
        // a disk were half the run
        let dir = if std::path::Path::new("/dev/shm").is_dir() { tempfile::tempdir_in("/dev/shm") } else { tempfile::tempdir() }.expect("a temporary folder");
        let name = format!("d{n}");
        let mut client = match &self.recovery {
            Some(recovery) => Client::recover(dir.path(), &name, recovery).expect("the account's next device"),
            None => {
                let (client, recovery) = Client::init(dir.path(), &name).expect("a new account");
                self.recovery = Some(recovery);
                client
            }
        };
        for (i, b) in self.boxes.iter().enumerate() {
            client.attach(100 + i as u64, "r", &format!("h{i}"), &format!("b{i}"), b.clone());
        }
        // the account and what is in it so far, which a joining device reads
        client.sync().expect("three boxes in memory answer");
        Real { client, gen: 0, seen: RefCell::default(), saved: BTreeSet::new(), whole: self.whole, lone: false, _dir: dir }
    }
}

// the client spreads each save over the process's threads, which every run
// here already fills: handing tiny files between them was two thirds of what
// was left. A pool of this thread alone keeps each run's work where it is.
// A thread already in a pool is left as it is
fn one_thread() {
    thread_local!(static POOL: Option<rayon::ThreadPool> = rayon::ThreadPoolBuilder::new().num_threads(1).use_current_thread().build().ok());
    POOL.with(|_| ());
}

impl Default for Real {
    fn default() -> Real {
        Real::new()
    }
}

// the content its bytes say they are
fn content_of(bytes: &[u8]) -> Content {
    Content::of_token(bytes).unwrap_or(Content { id: 0, len: bytes.len() as u64 })
}

// the client's calls, noting what each save that landed held
struct Kept<'a, S> {
    inner: S,
    staged: &'a HashMap<StageId, Content>,
    saved: &'a mut BTreeSet<Content>,
}

impl<S: DriveStore> DriveStore for Kept<'_, S> {
    fn list(&self, root: &Root) -> Result<Listing, StoreError> {
        self.inner.list(root)
    }
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        let made = self.inner.put_on(at, stage, base)?;
        self.saved.extend(self.staged.get(&stage));
        Ok(made)
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.inner.rename(from, to, over)
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot) -> Result<(), StoreError> {
        self.inner.rename_folder(from, to)
    }
    fn copy(&mut self, from: &Spot, to: &Spot) -> Result<VersionId, StoreError> {
        self.inner.copy(from, to)
    }
    fn delete(&mut self, at: &Spot, folder: bool) -> Result<(), StoreError> {
        self.inner.delete(at, folder)
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        self.inner.make_folder(at)
    }
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError> {
        self.inner.restore(at, version)
    }
}

impl Files for Real {
    fn with_store(&mut self, staged: &HashMap<StageId, Content>, f: &mut dyn FnMut(&mut dyn DriveStore)) {
        let whole = self.whole;
        let reader = |id: StageId| -> std::io::Result<Box<dyn Read>> {
            let c = staged.get(&id).ok_or_else(|| std::io::Error::other("no staged bytes"))?;
            Ok(Box::new(std::io::Cursor::new(if whole { c.bytes() } else { c.token() })))
        };
        f(&mut Kept { inner: Own { client: &mut self.client, staged: &reader }, staged, saved: &mut self.saved });
        self.gen += 1;
        // now and then, everything saved sealed, erasure coded and put on the
        // boxes: an upload costs many times a save and grows with history
        // (tests/years.rs), and nothing held here waits on one. With others on
        // the account, only when the world says: they see what is uploaded
        if self.lone && self.gen % UPLOAD_EVERY == 0 {
            // a box off or two is why it may not go now
            let _ = self.client.flush();
        }
    }
    fn holds(&self, content: Content) -> bool {
        self.saved.contains(&content)
    }
    fn trash(&self) -> Vec<(String, VersionId, Content)> {
        let mut out = Vec::new();
        for l in self.client.deleted() {
            let mut bytes = Vec::new();
            if self.client.reader_of(&l.path, l.version).ok().and_then(|mut r| r.read_to_end(&mut bytes).ok()).is_some() {
                out.push((l.name, l.version, content_of(&bytes)));
            }
        }
        out
    }
    fn generation(&self) -> u64 {
        self.gen
    }
    fn listing(&self) -> Listing {
        let sized = |l| {
            let mut f = file(l);
            // the size the whole file would have, at least the identity's
            if let Some(c) = f.version.and_then(|v| self.content(v)) {
                f.size = c.len.max(16);
            }
            f
        };
        Listing { files: self.client.list().into_iter().map(sized).collect(), folders: self.client.folders().into_iter().map(String::into_bytes).collect() }
    }
    fn content(&self, version: VersionId) -> Option<Content> {
        if let Some(c) = self.seen.borrow().get(&version) {
            return Some(*c);
        }
        // by version, never by name: two conflict copies can share a name
        let l = self.client.list().into_iter().find(|l| l.version == version)?;
        let mut bytes = Vec::new();
        self.client.reader_of(&l.path, version).ok()?.read_to_end(&mut bytes).ok()?;
        let c = content_of(&bytes);
        self.seen.borrow_mut().insert(version, c);
        Some(c)
    }
    fn files(&self) -> Vec<(String, Content, bool)> {
        self.client.list().into_iter().filter_map(|l| Some((l.name, self.content(l.version)?, l.conflict))).collect()
    }
    fn read(&self, path: &str) -> Option<Content> {
        self.client.get(path).ok().map(|b| content_of(&b))
    }
    fn set_time(&mut self, now: u64) {
        self.client.clock = Some(now);
    }
    fn replica(&mut self) -> Option<&mut Replica> {
        None
    }
    fn repair(&mut self) -> bool {
        self.gen += 1;
        matches!(self.client.repair(false), Ok(r) if r.waiting == 0 && r.stuck == 0 && r.no_room == 0)
    }
    fn thin(&mut self) {
        let _ = self.client.thin_history();
        self.gen += 1;
    }
    fn sync(&mut self) {
        // a box off or two: what could not be sent goes at a later sync
        let _ = self.client.flush();
        let _ = self.client.sync();
        self.gen += 1;
    }
}
