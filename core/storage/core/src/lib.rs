//! The pure rules of Commonty storage (docs/design/storage.md).
//!
//! No input or output, no async, no unsafe, no floating point and no outside
//! crates: plain structs, vectors and loops, kept in the subset Aeneas can
//! translate to Lean. Everything that touches disks, keys or the network lives
//! in `commonty-storage`, which calls these functions.

#![forbid(unsafe_code)]
// plain matches, subtractions and hand-written impls over std helpers and
// derives, so Aeneas sees only code it has models for (proofs/code/SUBSET.md)
#![allow(
    clippy::derivable_impls,
    clippy::manual_map,
    clippy::manual_unwrap_or,
    clippy::manual_saturating_arithmetic,
    clippy::redundant_pattern_matching,
    clippy::implicit_saturating_sub,
    clippy::manual_range_contains,
    clippy::manual_unwrap_or_default,
    clippy::question_mark,
    clippy::too_many_arguments,
    clippy::single_match
)]

pub mod account;
pub mod disks;
pub mod durable;
pub mod gc;
pub mod history;
pub mod inbox;
pub mod index;
pub mod nearest;
pub mod order;
pub mod pad;
pub mod place;
pub mod ratio;
pub mod repair;
pub mod retention;
pub mod spot;
pub mod throttle;
pub mod waiting;
