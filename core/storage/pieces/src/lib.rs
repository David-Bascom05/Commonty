//! The seams of storage that others build on without its client: what a box
//! offers (`PieceStore`) and what signs with a device's key (`KeySigner`).
//! Apart from commonty-storage, which re-exports all of it at its old paths,
//! so that a change to storage rebuilds none of what only needs these (CI's
//! machines).

#![forbid(unsafe_code)]

use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use std::io;

pub type Key = [u8; 32];

// Something that signs with an Ed25519 key: a key in a file today, the
// device's secure hardware later.
pub trait KeySigner: Send + Sync {
    fn public(&self) -> Key;
    fn sign(&self, message: &[u8]) -> [u8; 64];
}

impl KeySigner for SigningKey {
    fn public(&self) -> Key {
        self.verifying_key().to_bytes()
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        Signer::sign(self, message).to_bytes()
    }
}

// What a box offers: named blobs it stores and returns, nothing more. It never
// sees a key; everything it holds is pieces, signed stripe records and sealed
// indexes. Names are relative paths such as "pieces/ab/<bundle>.0".
/// A store's own word that it holds no such name: a box's authenticated
/// answer, a local disk's, never the path's. Repair counts a holder as having
/// lost a piece only on this (or on bytes that fail their fingerprint);
/// anything else, a forged or unreadable answer or a transport error among
/// them, is silence
#[derive(Debug)]
pub struct Absent(pub String);
impl std::fmt::Display for Absent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: not held", self.0)
    }
}
impl std::error::Error for Absent {}

pub fn absent(name: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, Absent(name.to_string()))
}

/// Whether an error is a store's own word that the name is absent: `absent`,
/// or the local file system's (an OS error)
pub fn says_absent(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
        && (e.raw_os_error().is_some() || e.get_ref().is_some_and(|i| i.is::<Absent>()))
}

/// This device's or box's own word that it did not ask: its allowance for the
/// relay is spent (relay_budget.rs in core/storage/net). It says nothing of the
/// store it was for, which is neither silent nor gone nor full by it
#[derive(Debug)]
pub struct NotAsked(pub String);
impl std::fmt::Display for NotAsked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for NotAsked {}

/// WouldBlock, as before the marker; other errors of that kind (a busy box, an
/// index being rebuilt) are answers and carry none
pub fn unasked(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, NotAsked(why))
}

pub fn not_asked(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|i| i.is::<NotAsked>())
}

/// The answers of a store that keeps no retention: every question about
/// commits, pins, grants and receipts is "no". For stores that really are
/// none (a directory of join mail, a test's memory); a store that wraps
/// another passes each question on instead, and the trait has no defaults so
/// that one which forgets does not compile.
#[macro_export]
macro_rules! no_retention {
    () => {
        fn retention_capability(&self) -> std::io::Result<bool> { Ok(false) }
        fn commit_recovery(&self, _: &str, _: &[u8], _: &[(String, [u8; 32])]) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "store has no recovery admission authority"))
        }
        fn commit_recovery_listed(&self, _: &str, _: &[u8], _: &$crate::ListRef) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "store has no chunked recovery admission"))
        }
        fn retention_protected(&self, _: &str) -> std::io::Result<bool> { Ok(false) }
        fn latch_protection(&self, _: &str) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "store has no protection policy authority"))
        }
        fn protection_receipt(&self, _: &str) -> std::io::Result<Vec<u8>> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no signed protection latch"))
        }
        fn authority_key(&self) -> std::io::Result<[u8; 32]> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no retention authority"))
        }
        fn shared_challenge(&self, _: &str) -> std::io::Result<[u8; 32]> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no shared retention authority"))
        }
        fn authorize_shared(&self, _: &str, _: [u8; 32], _: &[u8]) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no shared retention authority"))
        }
        fn retirement_proof(&self, _: &str) -> std::io::Result<Vec<u8>> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no verified expiry inventory"))
        }
        fn recovery_receipt(&self, _: &str, _: u64) -> std::io::Result<Vec<u8>> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no durable receipt authority"))
        }
        fn admit_recovery_certificate(&self, _: &str, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no recovery certificate authority"))
        }
        fn reserve_capacity(&self, _: &str, _: u64) -> std::io::Result<u64> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no capacity authority"))
        }
        fn capacity_grant(&self, _: &str) -> std::io::Result<u64> { Ok(0) }
        fn charged_usage(&self, _: &str) -> std::io::Result<u64> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no authoritative usage"))
        }
    };
}

/// A page of `names` (PieceStore::list_page) for a store that lists whole
pub fn page_of(mut names: Vec<String>, after: &str, limit: usize) -> io::Result<Vec<String>> {
    if limit == 0 || limit > 1024 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "inventory page limit must be 1..=1024"));
    }
    names.sort();
    names.dedup();
    Ok(names.into_iter().filter(|n| n.as_str() > after).take(limit).collect())
}

pub trait PieceStore: Send + Sync {
    // whole or not at all: a crash leaves the old blob or none, never part
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()>;
    fn get(&self, name: &str) -> io::Result<Vec<u8>>;
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>>;
    fn exists(&self, name: &str) -> io::Result<bool>;
    fn delete(&self, name: &str) -> io::Result<()>;
    // names under a directory prefix such as "stripes/"
    fn list(&self, prefix: &str) -> io::Result<Vec<String>>;
    /// Lexical page; callers use the last name as the next exclusive cursor.
    /// Mutating inventories require a new pass to observe earlier insertions.
    fn list_page(&self,prefix:&str,after:&str,limit:usize)->io::Result<Vec<String>>;

    fn free(&self) -> io::Result<u64>;
    // free and total bytes; a total of 0 is a box that does not say
    fn space(&self) -> io::Result<(u64, u64)>;
    // a box's other disks than this one: each number, free and total bytes,
    // and whether it is up; none for a store of one disk, and for a box too
    // old to say (commonty_storage_core::disks::disks_or_one)
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>>;
    // whether the store takes account chains from a checkpoint (CTYACCT2,
    // storage.md, Checkpoints): a box says so (`FEATURE_CHECKPOINTS`), one
    // too old to read them answers without saying; an error is neither (ask
    // again). A store that checks no chain takes any
    fn takes_checkpoints(&self) -> io::Result<bool>;
    fn retention_capability(&self) -> io::Result<bool>;
    fn commit_recovery(&self, _name: &str, _bytes: &[u8], _dependencies: &[(String, [u8; 32])]) -> io::Result<()>;
    /// The same commit with its pins as a chunk list (recovery_list::split of
    /// the sorted pins, names relative to the commit's namespace), each chunk
    /// already stored there under `recovery/metadata/`. A list of any length
    /// travels as its small index.
    fn commit_recovery_listed(&self, _name: &str, _bytes: &[u8], _list: &crate::ListRef) -> io::Result<()>;
    fn retention_protected(&self, _namespace: &str) -> io::Result<bool>;
    fn latch_protection(&self, _namespace: &str) -> io::Result<()>;
    fn protection_receipt(&self, _namespace:&str)->io::Result<Vec<u8>>;
    fn authority_key(&self) -> io::Result<[u8; 32]>;
    fn shared_challenge(&self, _namespace: &str) -> io::Result<[u8; 32]>;
    fn authorize_shared(&self, _namespace: &str, _commit: [u8; 32], _authorization: &[u8]) -> io::Result<()>;
    fn retirement_proof(&self, _name: &str) -> io::Result<Vec<u8>>;
    fn recovery_receipt(&self, _name: &str, _epoch: u64) -> io::Result<Vec<u8>>;
    fn admit_recovery_certificate(&self, _name: &str, _bytes: &[u8]) -> io::Result<()>;
    fn reserve_capacity(&self, _namespace: &str, _desired_total_bytes: u64) -> io::Result<u64>;
    fn capacity_grant(&self, _namespace: &str) -> io::Result<u64>;
    fn charged_usage(&self, _namespace: &str) -> io::Result<u64>;
}

/// Where a recovery list's chunks are stored (commonty-storage, recovery.rs)
pub const METADATA_PREFIX: &str = "recovery/metadata/";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MetadataChunk {
    pub digest: [u8; 32],
    pub len: u32,
}
impl MetadataChunk {
    pub fn name(&self) -> String {
        format!("{METADATA_PREFIX}{}", hex::encode(self.digest))
    }
}

/// A list kept in chunks outside the object that signs it
/// (commonty-storage, recovery_list.rs)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ListRef {
    pub count: u64,
    pub chunks: Vec<MetadataChunk>,
}
