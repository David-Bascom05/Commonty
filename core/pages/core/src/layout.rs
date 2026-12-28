// Where a document's objects live in its namespace, when a device flushes,
// and when it compacts (docs/design/pages.md, Storage and sync).

use crate::update::{DeviceKey, DocId};

pub type NamingKey = [u8; 32];

fn keyed(k: &NamingKey, label: &str, bytes: &[u8]) -> String {
    let mut h = blake3::Hasher::new_keyed(k);
    h.update(label.as_bytes());
    h.update(&[0]);
    h.update(bytes);
    hex(&h.finalize().as_bytes()[..16])
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

// a box sees these names only: neither the document nor the device
pub fn update_name(k: &NamingKey, doc: &DocId, device: &DeviceKey, seq: u64) -> String {
    format!("pages/{}/u/{}/{seq:016x}", keyed(k, "doc", doc), keyed(k, "device", device))
}

pub fn snapshot_name(k: &NamingKey, doc: &DocId, version_hash: &[u8; 32]) -> String {
    format!("pages/{}/s/{}", keyed(k, "doc", doc), hex(&version_hash[..16]))
}

pub fn comment_name(k: &NamingKey, doc: &DocId, device: &DeviceKey, seq: u64) -> String {
    format!("pages/{}/c/{}/{seq:016x}", keyed(k, "doc", doc), keyed(k, "device", device))
}

pub fn version_name(k: &NamingKey, doc: &DocId, at_ms: u64) -> String {
    format!("pages/{}/v/{at_ms:016x}", keyed(k, "doc", doc))
}

pub fn doc_prefix(k: &NamingKey, doc: &DocId) -> String {
    format!("pages/{}/", keyed(k, "doc", doc))
}

// a commenter's ticket covers only these (shared-content.md rule 6, the
// comment ticket class)
pub fn comment_ticket_covers(name: &str) -> bool {
    let p: Vec<&str> = name.split('/').collect();
    p.len() == 5 && p[0] == "pages" && p[2] == "c" && p[1].len() == 32 && p[3].len() == 32 && p[4].len() == 16
}

pub const FLUSH_IDLE_MS: u64 = 2_000;
pub const FLUSH_MAX_MS: u64 = 10_000;
pub const SESSION_IDLE_MS: u64 = 10 * 60_000;

// when a device writes what it typed to storage
#[derive(Clone, Debug, Default)]
pub struct Flusher {
    first_unflushed: Option<u64>,
    last_edit: u64,
}

impl Flusher {
    pub fn edited(&mut self, now: u64) {
        self.first_unflushed.get_or_insert(now);
        self.last_edit = now;
    }
    pub fn due(&self, now: u64) -> bool {
        match self.first_unflushed {
            None => false,
            Some(f) => now.saturating_sub(self.last_edit) >= FLUSH_IDLE_MS || now.saturating_sub(f) >= FLUSH_MAX_MS,
        }
    }
    // the page closed or the app went to the background
    pub fn must_now(&self) -> bool {
        self.first_unflushed.is_some()
    }
    pub fn flushed(&mut self) {
        self.first_unflushed = None;
    }
    // a version of the page is kept when an editing session ends
    pub fn session_over(&self, now: u64) -> bool {
        self.last_edit > 0 && now.saturating_sub(self.last_edit) >= SESSION_IDLE_MS
    }
}

pub const COMPACT_OBJECTS: usize = 200;
pub const COMPACT_BYTES: u64 = 1 << 20;
pub const KEEP_COVERED_MS: u64 = 30 * 24 * 3600 * 1000;

/// The same in a shared content, whose list of objects has room for a few thousand of
/// everybody's: `own` objects of this device's that no snapshot covers yet, in a document whose
/// snapshot would be `whole` bytes, of the `all` in the list. Twenty for a small page, more for a
/// large one, whose snapshot costs more to send; three once the list is a third full
pub fn should_compact_shared(own: usize, whole: impl FnOnce() -> usize, all: usize) -> bool {
    own > if all > SHARED_CROWDED { 2 } else if own <= SHARED_FEW { return false } else { (whole() / 8192).clamp(SHARED_FEW, COMPACT_OBJECTS) }
}
pub const SHARED_FEW: usize = 20;
pub const SHARED_CROWDED: usize = 1_000;

pub fn should_compact(objects: usize, bytes: u64) -> bool {
    objects > COMPACT_OBJECTS || bytes > COMPACT_BYTES
}

// an update object a snapshot covers is deleted only 30 days after that
// snapshot was stored, so offline devices and checkers still find it
pub fn may_delete_covered(snapshot_stored_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(snapshot_stored_ms) >= KEEP_COVERED_MS
}
