//! What the users Worker shares with the devices, boxes and Workers that talk
//! to it (docs/design/accounts.md, Names and Signing in): the signed requests
//! and their bytes, the log checked, access records and the shapes of its
//! answers. None of the server: `commonty-accounts-worker` is that, and only
//! what runs the server depends on it, so a change to the server rebuilds no
//! client.

#![forbid(unsafe_code)]

pub mod allowance;
pub mod blobs;
pub mod closing;
pub mod content;
pub mod declared;
pub mod fleet;
pub mod guestbook;
pub mod mail;
pub mod mls;
pub mod numbers;
pub mod orgs;
pub mod ownership;
pub mod password;
pub mod removed;
pub mod snapshot;
pub mod sshsig;
pub mod state;
pub mod visibility;
pub mod wire;

// for tests elsewhere that sign the first invite with an admin key
#[doc(hidden)]
pub use ssh_key;
