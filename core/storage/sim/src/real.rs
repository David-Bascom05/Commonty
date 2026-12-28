//! The slower mode: a device's own files kept by the real storage client,
//! with real bytes, chunking and sealing, so the fast mode's mirror of its
//! commit rules is itself tested. One device: several would need accounts
//! and boxes, which the storage client keeps on real files.
use crate::content::Content;
use crate::remote::{Files, Replica};
use commonty_drive::client::{file, Own};
use commonty_drive::store::{DriveStore, Listing, StageId};
use commonty_drive::VersionId;
use commonty_storage::boxes::MemStore;
use commonty_storage::Client;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;

pub struct Real {
    client: Client,
    // each version's content, read back once
    seen: RefCell<std::collections::BTreeMap<VersionId, Content>>,
    _dir: tempfile::TempDir,
}

impl Real {
    pub fn new() -> Real {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let (mut client, _) = Client::init(dir.path(), "sim").expect("a new account");
        for i in 0..3 {
            client.attach(100 + i, "r", &format!("h{i}"), &format!("b{i}"), Arc::new(MemStore::retaining(1 << 32)));
        }
        Real { client, seen: RefCell::default(), _dir: dir }
    }
}

impl Default for Real {
    fn default() -> Real {
        Real::new()
    }
}

// the content its bytes say they are
fn content_of(bytes: &[u8]) -> Content {
    Content::of_token(bytes).unwrap_or(Content { id: 0, len: bytes.len() as u64, file: 0 })
}

impl Files for Real {
    fn with_store(&mut self, staged: &BTreeMap<StageId, Content>, f: &mut dyn FnMut(&mut dyn DriveStore)) {
        let reader = |id: StageId| -> std::io::Result<Box<dyn Read>> {
            let c = staged.get(&id).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no staged bytes"))?;
            Ok(Box::new(std::io::Cursor::new(c.bytes())))
        };
        f(&mut Own { client: &mut self.client, staged: &reader });
        // everything just saved sealed, erasure coded and put on the boxes
        self.client.flush().expect("three boxes in memory take every upload");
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
    fn follow(&self, version: VersionId) -> Option<VersionId> {
        self.client.became(version)
    }
}
