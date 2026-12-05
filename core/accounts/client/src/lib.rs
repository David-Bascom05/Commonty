//! Signing in (docs/design/accounts.md, Signing in and Losing things): the
//! users Worker's log fetched and checked in full by the client, names held
//! at sign-up, ways in added and removed, invites, passwords through OPAQUE.
//! The app and the `commonty` command build on it; neither trusts the Worker
//! for anything the log does not prove.

#![forbid(unsafe_code)]

pub mod access;
pub mod codes;
pub mod strength;
pub mod transport;
pub mod users;
pub mod ways;

pub use users::{Speaker, Users};
