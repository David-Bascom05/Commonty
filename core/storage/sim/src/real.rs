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
use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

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

/// A box as a device reaches it, over a network that may hold what is sent: a
/// write held is answered as not done, and lands on the box later
pub struct Reached {
    pub inner: Arc<MemStore>,
    // writes still to hold, and those held, in the order sent
    hold: AtomicU32,
    held: Mutex<Vec<(String, Option<Vec<u8>>)>>,
    // whether what names a device's files is held too
    lists: bool,
    // run before each call, on the thread that makes it
    before: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Reached {
    fn new(lists: bool) -> Reached {
        Reached { inner: Arc::new(MemStore::retaining(1 << 32)), hold: AtomicU32::new(0), held: Mutex::default(), lists, before: None }
    }

    /// One device's way to a box others reach too: `before` runs ahead of
    /// each of its calls (tests/together.rs takes turns there)
    pub fn through(inner: Arc<MemStore>, before: Box<dyn Fn() + Send + Sync>) -> Reached {
        Reached { inner, hold: AtomicU32::new(0), held: Mutex::default(), lists: false, before: Some(before) }
    }

    fn reach(&self) -> &MemStore {
        if let Some(before) = &self.before {
            before();
        }
        &self.inner
    }

    /// The next `n` writes land only when `land` is called
    pub fn hold(&self, n: u32) {
        self.hold.store(n, Ordering::SeqCst);
    }

    /// No more writes are held; those held still wait
    pub fn stop_holding(&self) {
        self.hold.store(0, Ordering::SeqCst);
    }

    /// Every write held now lands, and no more are held; how many landed
    pub fn land(&self) -> u64 {
        self.hold.store(0, Ordering::SeqCst);
        let held = std::mem::take(&mut *self.held.lock().unwrap_or_else(|e| e.into_inner()));
        let n = held.len() as u64;
        for (name, bytes) in held {
            // the box may refuse it, as it may any write
            let _ = match bytes {
                Some(bytes) => self.inner.put(&name, &bytes),
                None => self.inner.delete(&name),
            };
        }
        n
    }

    fn held_back(&self, name: &str, bytes: Option<&[u8]>) -> io::Result<()> {
        // index/ is what names a device's files: its list, and the mark beside it
        let list = name.starts_with("index/");
        let up = !self.inner.offline.load(Ordering::SeqCst);
        if up && (self.lists || !list) && self.hold.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
            self.held.lock().unwrap_or_else(|e| e.into_inner()).push((name.into(), bytes.map(<[u8]>::to_vec)));
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no answer"));
        }
        Ok(())
    }
}

impl PieceStore for Reached {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.held_back(name, Some(bytes))?;
        self.reach().put(name, bytes)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.held_back(name, None)?;
        self.reach().delete(name)
    }
    fn protection_receipt(&self, namespace:&str) -> io::Result<Vec<u8>> {
        self.reach().protection_receipt(namespace)
    }
    fn shared_challenge(&self, namespace: &str) -> io::Result<[u8; 32]> {
        self.reach().shared_challenge(namespace)
    }
    fn authorize_shared(&self, namespace: &str, commit: [u8; 32], authorization: &[u8]) -> io::Result<()> {
        self.reach().authorize_shared(namespace, commit, authorization)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.reach().get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.reach().get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.reach().exists(name)
    }
    fn retention_capability(&self) -> io::Result<bool> {
        self.reach().retention_capability()
    }
    fn retention_protected(&self, namespace: &str) -> io::Result<bool> {
        self.reach().retention_protected(namespace)
    }
    fn latch_protection(&self, namespace: &str) -> io::Result<()> {
        self.reach().latch_protection(namespace)
    }
    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8; 32])]) -> io::Result<()> {
        self.reach().commit_recovery(name, bytes, dependencies)
    }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &commonty_storage::recovery_list::ListRef) -> io::Result<()> {
        self.reach().commit_recovery_listed(name, bytes, list)
    }
    fn authority_key(&self) -> io::Result<[u8; 32]> {
        self.reach().authority_key()
    }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> io::Result<Vec<u8>> {
        self.reach().recovery_receipt(name, epoch)
    }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.reach().admit_recovery_certificate(name, bytes)
    }
    fn reserve_capacity(&self, namespace: &str, desired_total_bytes: u64) -> io::Result<u64> {
        self.reach().reserve_capacity(namespace, desired_total_bytes)
    }
    fn capacity_grant(&self, namespace: &str) -> io::Result<u64> {
        self.reach().capacity_grant(namespace)
    }
    fn charged_usage(&self, namespace: &str) -> io::Result<u64> {
        self.reach().charged_usage(namespace)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.reach().list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        self.reach().free()
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.reach().space()
    }
    fn list_page(&self,prefix:&str,after:&str,limit:usize) -> io::Result<Vec<String>> {
        self.reach().list_page(prefix, after, limit)
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.reach().disks()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.reach().takes_checkpoints()
    }
    fn retirement_proof(&self, name: &str) -> io::Result<Vec<u8>> {
        self.reach().retirement_proof(name)
    }
}

/// One account and its boxes, which its devices share
pub struct Account {
    pub boxes: Vec<Arc<Reached>>,
    // the first device's, for the next ones
    recovery: Option<String>,
    whole: bool,
}

impl Account {
    pub fn new(whole: bool) -> Account {
        Account::holding(whole, false)
    }

    /// `lists`: a box that holds writes holds what names a device's files too
    pub fn holding(whole: bool, lists: bool) -> Account {
        Account { boxes: (0..3).map(|_| Arc::new(Reached::new(lists))).collect(), recovery: None, whole }
    }

    /// Harm to one box: everything on it gone, or a byte of every piece
    pub fn harm(&self, on: usize, wipe: bool, at: usize) {
        let store = &self.boxes[on].inner;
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
