//! The slower mode: a device's own files kept by the real storage client,
//! with real bytes, chunking and sealing, so the fast mode's mirror of its
//! commit rules is itself tested. One device: several would need accounts
//! and boxes, which the storage client keeps on real files.
use crate::content::Content;
use crate::remote::{Files, Replica};
use commonty_drive::client::{file, Own};
use commonty_drive::store::{DriveStore, Listing, Root, Spot, StageId, StoreError};
use commonty_drive::VersionId;
use commonty_storage::boxes::MemStore;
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
    _dir: tempfile::TempDir,
}

impl Real {
    pub fn new() -> Real {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let (mut client, _) = Client::init(dir.path(), "sim").expect("a new account");
        for i in 0..3 {
            client.attach(100 + i, "r", &format!("h{i}"), &format!("b{i}"), Arc::new(MemStore::retaining(1 << 32)));
        }
        Real { client, gen: 0, seen: RefCell::default(), saved: BTreeSet::new(), _dir: dir }
    }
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
        let reader = |id: StageId| -> std::io::Result<Box<dyn Read>> {
            let c = staged.get(&id).ok_or_else(|| std::io::Error::other("no staged bytes"))?;
            Ok(Box::new(std::io::Cursor::new(c.bytes())))
        };
        f(&mut Kept { inner: Own { client: &mut self.client, staged: &reader }, staged, saved: &mut self.saved });
        self.gen += 1;
        // now and then, everything saved sealed, erasure coded and put on the
        // boxes: an upload costs many times a save and grows with history
        // (tests/years.rs), and nothing held here waits on one
        if self.gen.is_multiple_of(UPLOAD_EVERY) {
            self.client.flush().expect("three boxes in memory take every upload");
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
        Listing { files: self.client.list().into_iter().map(file).collect(), folders: self.client.folders().into_iter().map(String::into_bytes).collect() }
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
}
