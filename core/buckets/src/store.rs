//! What a bucket is kept in. The contract the Files store must keep: an object
//! appears whole or not at all, a write's condition is decided in the same
//! step as the write, and a read sees the last write.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

/// A bucket's thing id.
pub type Bucket = [u8; 32];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub data: Arc<Vec<u8>>,
    /// Without quotes.
    pub etag: String,
    pub modified: u64,
    /// Content type and the other headers kept with it.
    pub headers: BTreeMap<String, String>,
    /// The key that wrote it, whose limit its bytes count against.
    pub writer: String,
}

/// What a listing says of an object: no bytes are read for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub size: u64,
    pub etag: String,
    pub modified: u64,
}

/// Why the store did not do it. Nothing changed, unless the answer was lost on
/// the way back, and then asking again is safe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// Not reached, or it did not finish: try again.
    Unavailable,
    /// A name this store cannot hold.
    Name,
}

/// What must be there for a write to happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expect {
    Any,
    Absent,
    Etag(String),
}

pub trait Store: Send + Sync {
    fn get(&self, bucket: &Bucket, name: &str) -> Result<Option<Object>, Failed>;
    /// False: `expect` did not hold, and nothing changed.
    fn put(&self, bucket: &Bucket, name: &str, object: Object, expect: &Expect) -> Result<bool, Failed>;
    /// Deleting what is not there is done.
    fn delete(&self, bucket: &Bucket, name: &str) -> Result<(), Failed>;
    /// Names under `prefix` after `after`, in byte order, at most `most`.
    fn list(&self, bucket: &Bucket, prefix: &str, after: &str, most: usize) -> Result<Vec<(String, Listed)>, Failed>;
    /// Bytes of live objects this key wrote, in every bucket.
    fn stored_by(&self, key: &str) -> Result<u64, Failed>;
}

#[derive(Default)]
struct Held {
    objects: BTreeMap<(Bucket, String), Object>,
    by: HashMap<String, u64>,
}

impl Held {
    fn take(&mut self, at: &(Bucket, String)) {
        if let Some(old) = self.objects.remove(at) {
            if let Some(n) = self.by.get_mut(&old.writer) {
                *n = n.saturating_sub(old.data.len() as u64);
            }
        }
    }
}

/// A store in memory, for tests.
#[derive(Default)]
pub struct Memory(Mutex<Held>);

impl Memory {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Store for Memory {
    fn get(&self, bucket: &Bucket, name: &str) -> Result<Option<Object>, Failed> {
        Ok(self.held().objects.get(&(*bucket, name.into())).cloned())
    }

    fn put(&self, bucket: &Bucket, name: &str, object: Object, expect: &Expect) -> Result<bool, Failed> {
        let mut held = self.held();
        let at = (*bucket, name.to_string());
        let holds = match (expect, held.objects.get(&at)) {
            (Expect::Any, _) => true,
            (Expect::Absent, None) => true,
            (Expect::Etag(e), Some(o)) => *e == o.etag,
            _ => false,
        };
        if holds {
            held.take(&at);
            *held.by.entry(object.writer.clone()).or_default() += object.data.len() as u64;
            held.objects.insert(at, object);
        }
        Ok(holds)
    }

    fn delete(&self, bucket: &Bucket, name: &str) -> Result<(), Failed> {
        self.held().take(&(*bucket, name.into()));
        Ok(())
    }

    fn list(&self, bucket: &Bucket, prefix: &str, after: &str, most: usize) -> Result<Vec<(String, Listed)>, Failed> {
        let held = self.held();
        let from = if after < prefix { prefix } else { after };
        Ok(held.objects
            .range((*bucket, from.to_string())..)
            .take_while(|((b, n), _)| b == bucket && n.starts_with(prefix))
            .filter(|((_, n), _)| n.as_str() > after)
            .take(most)
            .map(|((_, n), o)| (n.clone(), Listed { size: o.data.len() as u64, etag: o.etag.clone(), modified: o.modified }))
            .collect())
    }

    fn stored_by(&self, key: &str) -> Result<u64, Failed> {
        Ok(self.held().by.get(key).copied().unwrap_or(0))
    }
}
