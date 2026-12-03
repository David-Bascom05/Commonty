//! The pure rules of Commonty storage (docs/design/storage.md).
//!
//! No input or output, no async, no unsafe, no floating point and no outside
//! crates: plain structs, vectors and loops, kept in the subset Aeneas can
//! translate to Lean. Everything that touches disks, keys or the network lives
//! in `commonty-storage`, which calls these functions.

#![forbid(unsafe_code)]
// plain matches and subtractions over std helpers, so Aeneas sees simple code
#![allow(
    clippy::implicit_saturating_sub,
    clippy::manual_range_contains,
    clippy::manual_unwrap_or_default,
    clippy::question_mark
)]

pub mod durable;
pub mod gc;
pub mod history;
pub mod index;
pub mod order;
pub mod place;
pub mod ratio;
pub mod repair;
pub mod spot;
