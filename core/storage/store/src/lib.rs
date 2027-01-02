//! Commonty storage: the owner's files cut into chunks, sealed, packed into
//! bundles, split into pieces and spread over boxes that cannot read them
//! (docs/design/storage.md). The rules come from `commonty-storage-core`.

// The retention authority, its RPC and the pin audits run on boxes, which
// are Linux; a device elsewhere (the app on Windows and macOS) builds the
// same crate without them reachable, and they are dead code there.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_mut, unreachable_code))]

pub mod account;
pub mod adder;
pub mod adding;
pub mod boxes;
pub mod catalog;
pub mod cli;
pub mod client;
pub mod codec;
pub mod crypto;
pub mod dropped;
pub mod erasure;
pub mod folder;
pub mod health;
pub mod homes;
pub mod inbox;
pub mod keeps;
pub mod kept;
pub mod keys;
pub mod left;
pub mod lists;
pub mod locate;
pub mod merged;
pub mod mine;
pub mod piece;
pub mod pieces;
pub mod pipeline;
pub mod protection;
pub mod public;
pub mod reader;
pub mod repair;
pub mod restore;
pub mod round;
pub mod recovery;
pub mod recovery_list;
pub mod recovery_certificate;
pub mod nofollow;
pub mod paged;
pub mod paged_set;
pub mod pin_ledger;
pub mod retention;
pub mod retention_rpc;
pub mod sending;
pub mod shared;
pub mod shelf;
pub mod spot;
pub mod stripe;
pub mod time_evidence;

pub use client::Client;
pub use client::FleetConfig;
pub use commonty_storage_core::index::{Version, VersionId};

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Crypto,
    Tampered(&'static str),
    Corrupt(&'static str),
    BadRecoveryKey,
    BadRatio,
    NotEnoughPieces { have: usize, need: usize },
    NoRoom { pieces: u64 },
    /// no box said how much room it has: away, or not reached yet
    BoxesAway { asked: usize },
    /// a box answered and refused this device: one that has not yet read the
    /// account list naming it, or a device taken off the account
    BoxesRefused { asked: usize },
    NotFound(String),
    NotUploaded(String),
    /// a file saved on another device whose contents cannot be read yet,
    /// with no earlier version to give (arrival.rs)
    OnItsWay(String),
    Refused(String),
}

impl Error {
    /// A box was not asked (`boxes::NotAsked`): nothing is known of what it holds
    pub fn not_asked(&self) -> bool {
        matches!(self, Error::Io(e) if boxes::not_asked(e))
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Crypto => write!(f, "encryption failed"),
            Error::Tampered(what) => write!(f, "tampered data: {what}"),
            Error::Corrupt(what) => write!(f, "corrupt file: {what}"),
            Error::BadRecoveryKey => write!(f, "that is not a valid recovery key"),
            Error::BadRatio => write!(f, "a ratio needs k >= 1 and k + m <= 255"),
            Error::NotEnoughPieces { have, need } => {
                write!(f, "only {have} pieces could be read, {need} are needed")
            }
            Error::NoRoom { pieces } => write!(f, "no room on the boxes for {pieces} pieces"),
            Error::BoxesAway { asked: 0 } => write!(f, "no boxes known yet to upload to"),
            Error::BoxesAway { asked } => write!(f, "none of the {asked} boxes answered: the upload waits for them"),
            Error::BoxesRefused { asked } => write!(f, "the boxes refused this device ({asked} asked): the upload waits and is tried again"),
            Error::NotFound(p) => write!(f, "no such file: {p}"),
            Error::NotUploaded(p) => {
                write!(f, "{p} is saved on another device and not uploaded yet")
            }
            Error::OnItsWay(p) => write!(f, "{p} is still on its way from another device"),
            Error::Refused(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}

pub mod retention_lifecycle;
pub mod purge;

pub mod shared_recovery;

mod shared_authority;

pub mod coverage;

#[cfg(target_os="linux")]
mod usage_index;
/// The store changed `path`: its accounting cache re-examines it on the next
/// slice. Every writer of a store's disk calls this after it writes, renames
/// or removes; a slow background walk catches anything missed.
pub fn note_change(path: &std::path::Path) {
    #[cfg(target_os="linux")] usage_index::note(path);
    #[cfg(not(target_os="linux"))] let _ = path;
}

pub mod reference_index;

pub mod outbox;
pub mod unsent;
pub mod writes;
