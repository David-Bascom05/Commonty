//! Signing in (docs/design/accounts.md, Signing in and Losing things): the
//! users Worker's log fetched and checked in full by the client, names held
//! at sign-up, ways in added and removed, invites, passwords through OPAQUE.
//! The app and the `commonty` command build on it; neither trusts the Worker
//! for anything the log does not prove.

#![forbid(unsafe_code)]

pub mod access;
pub mod away;
pub mod budget;
pub mod contacts;
pub mod content;
pub mod ordered;
pub mod codes;
pub mod ownership;
pub mod strength;
pub mod tokens;
pub mod transport;
pub mod users;
pub mod ways;

pub use users::{Speaker, Users};
// the users Worker's types a checker needs (records, access chains)
pub use commonty_accounts_worker as worker;
