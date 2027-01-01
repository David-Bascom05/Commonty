//! One shared store for small typed records (docs/design/records.md).
//!
//! Each device appends sealed batches to a log of its own; a [`Replica`] folds
//! the batches it holds into cells, judges who may write by the [`Access`]
//! list, and folds old batches into checkpoints once every writer agrees.
//!
//! Nothing here reads a clock, draws randomness or touches a file: disk and
//! sealing are passed in, so one script of calls runs one way (the simulator,
//! `core/records/sim`).
pub use commonty_records_rules as rules;
pub mod access;
pub mod batch;
pub mod checkpoint;
pub mod codec;
pub mod disk;
pub mod replica;
pub mod state;
pub mod view;
pub mod words;

pub use access::Access;
pub use commonty_storage::lists::Keys as ListKeys;
pub use batch::{Batch, Kind, Op, OpRef};
pub use checkpoint::{Checkpoint, MemPages, PageStore};
pub use disk::Disk;
pub use replica::{Refused, Replica};
pub use state::{Cells, Key, Value};

/// A writer's log: one device in one store, named by 16 random bytes
pub type LogId = [u8; 16];
/// A record within its table: 16 random bytes
pub type RecordId = [u8; 16];
pub type Hash = [u8; 32];

/// How batches and checkpoints are sealed and signed. The store's keys live
/// behind this; `open` must refuse anything its writer did not sign.
pub trait Seal {
    /// seals `plain` as log `log`'s own, bound to `n`
    fn seal(&self, log: &LogId, n: u64, plain: &[u8]) -> Vec<u8>;
    /// the plain bytes, if `sealed` is log `log`'s and was sealed for `n`
    fn open(&self, log: &LogId, n: u64, sealed: &[u8]) -> Option<Vec<u8>>;
    /// seals what stays on this device (checkpoints in the journal)
    fn seal_local(&self, plain: &[u8]) -> Vec<u8>;
    fn open_local(&self, sealed: &[u8]) -> Option<Vec<u8>>;
    /// the keys of a checkpoint's paged list: the same for every writer of the
    /// store, and for as long as it lives
    fn list_keys(&self) -> ListKeys;
}

pub fn hash(bytes: &[u8]) -> Hash {
    *blake3::hash(bytes).as_bytes()
}
