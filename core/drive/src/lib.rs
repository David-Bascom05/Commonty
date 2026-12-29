//! The Files drive's shared core (docs/design/files-drive.md): a Commonty
//! folder in the system's own file manager, the same on every system. No
//! system calls of its own: the platform layers in the app (Cloud Files,
//! File Provider, FUSE, the DocumentsProvider) ask it what to show, tell
//! it what happened, and carry out its plans.
//!
//! - `tree`: the folder built from what the device holds, swapped in whole
//! - `names`: stored names mapped to what each system allows, and back
//! - `stage`: changes made in the folder, planned and committed
//! - `commit`: the calls' order across the two stores, and the saves a quit
//!   leaves on the disk
//! - `quit`: the calls sent before a quit, and what became of them
//! - `guard`: mass deletions stopped and asked about
//! - `store`: what the drive asks of storage; `client`, the storage client;
//!   `space`, a space's shared content
pub mod client;
pub mod commit;
pub mod guard;
pub mod names;
pub mod quit;
pub mod space;
pub mod stage;
pub mod store;
pub mod tree;

/// A file's version, as storage names it
pub use commonty_storage_core::index::VersionId;
