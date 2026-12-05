//! Key sets that follow grants (docs/design/accounts.md, Keys follow
//! grants): each key set of an access record is one MLS (RFC 9420) group,
//! MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519, whose members are the ways
//! in of exactly the accounts the record gives the set to. A member's MLS
//! signature key is its way key, and its credential names that key, so each
//! leaf is a way of the names log and nobody else can stand in for it.
//!
//! The users Worker only orders each group's bundles (worker/src/mls.rs).
//! Every device checks each commit against the access record and the names
//! log at the place the commit names, and takes the set's key for a record
//! epoch from the first commit made for that epoch: a commit that removes
//! everyone who lost the set before the key exists. A commit whose
//! membership is wrong is refused by every honest device alike, so they stay
//! together and the stranger's branch is left alone.
//!
//! Older keys reach a new member sealed in the group: every bundle carries,
//! encrypted in the epoch its commit starts, every key of the set its sender
//! holds. Joiners read it right after their Welcome; members check it against
//! what they derived themselves.

#![forbid(unsafe_code)]

mod net;
mod ring;
mod truth;
mod wire;

pub use net::Mls;
pub use ring::{KeyRing, SetState, Synced, CIPHERSUITE, KEY_LABEL};
pub use truth::Truth;
pub use wire::{Bundle, KeysMsg, Tag};
