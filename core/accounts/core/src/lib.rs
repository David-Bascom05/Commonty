//! The pure rules of Commonty accounts (docs/design/accounts.md): the username
//! rule, the names log, name holds at sign-up, ways in, password guesses,
//! organisations, access (the ladder, grants, key sets) and storage limits.
//!
//! No input or output, no crypto, no outside crates: plain structs, vectors and
//! loops in the subset Aeneas translates to Lean (proofs/code/SUBSET.md). Signatures
//! are checked by the caller (the Worker, a client replaying the log); here an
//! entry is the fact "signed by this key".

#![forbid(unsafe_code)]
// plain matches and loops over std helpers, so Aeneas sees only code it has
// models for (proofs/code/SUBSET.md)
#![allow(
    clippy::manual_range_contains,
    clippy::match_like_matches_macro,
    clippy::redundant_pattern_matching,
    clippy::manual_map,
    clippy::question_mark,
    clippy::single_match,
    clippy::implicit_saturating_sub,
    clippy::manual_div_ceil,
    clippy::ptr_arg,
    clippy::collapsible_match,
    clippy::vec_init_then_push,
    clippy::manual_filter,
    clippy::manual_unwrap_or,
    clippy::len_zero
)]

pub mod access;
pub mod content;
pub mod admission;
pub mod quota;
pub mod guess;
pub mod hold;
pub mod log;
pub mod org;
pub mod policy;
pub mod signin;
pub mod usage;
pub mod username;
