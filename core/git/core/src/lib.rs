//! The pure rules of Commonty git (docs/design/git.md): which repository and
//! ref names are taken, which of a branch's signed tip records is its
//! tip, what a Git LFS pointer names, when a device may write in the clear
//! (`visibility`), and collaboration: the records issues
//! and pull requests are made of and their fold, branch protection, and
//! stacked pull requests.
//!
//! No input or output, no crypto, no outside crates (what the users Worker
//! orders and numbers too is `commonty-accounts-order`): plain structs, vectors and
//! loops in the subset Aeneas translates to Lean (proofs/code/SUBSET.md).
//! Signatures are the caller's (`commonty-git`, the box); a `Tip` here is the
//! fact "signed by a device the owner's account lists".

#![forbid(unsafe_code)]
#![allow(
    clippy::manual_range_contains,
    clippy::match_like_matches_macro,
    clippy::needless_range_loop,
    clippy::len_zero,
    clippy::ptr_arg
)]

pub mod collab;
pub mod glob;
pub mod lfs;
pub use commonty_accounts_order::name;
pub mod protect;
pub mod queue;
pub mod rules;
pub mod stack;
pub mod tips;
pub use commonty_accounts_order as visibility;
pub mod wire;
