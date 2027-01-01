//! Device backups (docs/design/device-backups.md): the snapshot record, trees,
//! block images of partitions and the used-block maps they are cut from,
//! restore planning, retention, the size and time estimates, the checks and
//! the erase permit the box installer needs. Platform-neutral; storage is
//! reached through the `BackupStore` trait.

pub mod bytes;
pub mod check;
pub mod chunker;
pub mod computer;
#[cfg(target_os = "linux")]
pub mod container;
pub mod enc;
pub mod estimate;
pub mod files;
#[cfg(target_os = "linux")]
pub mod freeze;
pub mod image;
pub mod parttable;
pub mod paths;
pub mod permit;
pub mod pieced;
pub mod restore;
pub mod retention;
#[cfg(target_os = "linux")]
pub mod running;
#[cfg(windows)]
pub mod shadow;
pub mod snapshot;
pub mod still;
pub mod store;
pub mod tree;
pub mod usedmap;
pub mod walk;

pub use store::{BackupStore, ChunkId, ChunkRef};

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    // a record, header or on-disk structure that does not parse
    Corrupt(String),
    // a chunk that failed its keyed hash at every source
    Altered(ChunkId),
    Missing(ChunkId),
    // a plan or a permit the rules do not allow, with the reason shown
    Refused(String),
    Store(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Corrupt(what) => write!(f, "corrupt: {what}"),
            Error::Altered(id) => write!(f, "chunk {} failed its check at every source", hex(id)),
            Error::Missing(id) => write!(f, "chunk {} is missing", hex(id)),
            Error::Refused(why) => write!(f, "{why}"),
            Error::Store(why) => write!(f, "storage: {why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn corrupt<T>(what: impl Into<String>) -> Result<T> {
    Err(Error::Corrupt(what.into()))
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
