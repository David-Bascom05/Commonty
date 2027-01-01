//! The users Worker (docs/design/accounts.md, Names and Signing in), at
//! users.commonty.org: one Durable Object holds
//! the log of names and ways in and applies `commonty-accounts-core` to each signed request,
//! one at a time. `service` is the whole logic and runs anywhere; `glue` is
//! the Cloudflare part, built only for wasm32.

#![forbid(unsafe_code)]

#[cfg(not(target_arch = "wasm32"))]
pub mod local;
pub mod allowance;
pub mod held;
pub mod limits;
pub mod answers;
pub mod content;
pub mod declared;
pub mod fleet;
pub mod guestbook;
pub mod mailside;
pub mod mls;
pub mod numbers;
pub mod orgs;
pub mod ownership;
pub mod password;
pub mod removed;
pub mod service;
pub mod snapshot;
pub mod sshsig;
pub mod ordered;
pub mod visibility;
pub mod wire;

#[cfg(all(target_arch = "wasm32", not(feature = "library")))]
mod glue;

// for tests elsewhere that sign the first invite with an admin key
#[doc(hidden)]
pub use ssh_key;

pub mod blobs;
pub mod closing;
pub mod contact_parts;
pub mod recovery_contacts;
