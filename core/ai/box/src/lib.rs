//! AI on a member's own box (docs/design/ai.md, A box of your own). Two
//! services, each on a socket only the storage service reaches, which has
//! checked that a device of the box's owner asks
//! (`commonty_storage_net::ai`):
//!
//! - `answer`: a chat's next answer, by the model in a process of its own.
//!   It has no network and writes nothing
//! - `files`: which model suits the box, and its download. It never sees a
//!   chat
//!
//! `ask` is what a device sends, checked; `model` the models a box may run.
pub mod ask;
pub mod model;

#[cfg(unix)]
pub mod answer;
#[cfg(unix)]
pub mod files;
#[cfg(unix)]
pub mod socket;
