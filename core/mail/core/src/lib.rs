//! The pure rules of Commonty mail (docs/design/email.md): which address is
//! whose, aliases and their limits, the order sealed pieces open in, and when
//! the hold drops a message.
//!
//! No input or output, no crypto, no outside crates: plain structs, vectors and
//! loops in the subset Aeneas translates to Lean (proofs/code/SUBSET.md).
//! Signatures and encryption are the caller's (`commonty-mail`, the mail
//! Worker); here a request is the fact "signed by this account".

#![forbid(unsafe_code)]
#![allow(
    clippy::manual_range_contains,
    clippy::match_like_matches_macro,
    clippy::redundant_pattern_matching,
    clippy::manual_map,
    clippy::question_mark,
    clippy::single_match,
    clippy::implicit_saturating_sub,
    clippy::ptr_arg,
    clippy::needless_range_loop,
    clippy::len_zero,
    clippy::manual_unwrap_or
)]

pub mod address;
pub mod directory;
pub mod hold;
pub mod stream;
