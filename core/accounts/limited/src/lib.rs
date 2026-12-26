//! Limited keys (docs/design/limited-keys.md): the one kind of key for
//! programs and agents, for every service of Commonty.
//!
//! A key is not a second authority. It acts for its maker and only narrows:
//! every check asks the access rules (`commonty_accounts_core::access`) for
//! the maker as they stand now, then the key's own limits. It carries no key
//! set and opens nothing by itself: it is permission to ask a checker that can
//! already do the thing.
//!
//! A service declares its actions once ([`services`]), and its code takes a
//! [`check::Permit`], which only [`check::check`] makes. A new service writes
//! no code of its own for making, listing, ending, cancelling, last use or
//! proofs; [`testing::conformance`] is the one test it must pass.

pub mod asks;
pub mod check;
pub mod level;
pub mod list;
pub mod ordered;
pub mod proof;
pub mod rules;
pub mod services;
pub mod space;
pub mod store;
pub mod testing;
pub mod token;
pub mod tv;
