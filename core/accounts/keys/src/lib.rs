//! Key sets that follow grants (docs/design/accounts.md, Keys follow
//! grants): each key set of an access record is one MLS (RFC 9420) group,
//! MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519, whose members are the ways
//! in of exactly the accounts the record gives the set to. A member's MLS
//! signature key is its way key, and its credential names that key, so each
//! leaf is a way of the names log and nobody else can stand in for it.
//!
//! The users Worker only orders each group's bundles (worker/src/mls.rs).
//! Every device checks each commit against the access record and the names
//! log at the place the commit names. A set's key is named by the record's
//! epoch and a generation: the first commit of an epoch starts generation 0,
//! and every commit that removes a leaf (someone losing the set, a way
//! revoked, an account gone from the fleet) starts the next, each an MLS
//! exporter secret of the group after it, so whoever it removed never derives
//! it. New data is sealed under the newest. A commit whose
//! membership is wrong is refused by every honest device alike, so they stay
//! together and the stranger's branch is left alone.
//!
//! Older keys reach a new member sealed in the group: every bundle carries,
//! encrypted in the epoch its commit starts, every key of the set its sender
//! holds, never one after the commit's own. Members check it against what
//! they derived themselves; a joiner derives the commit's own key when that
//! commit started it, and otherwise takes it from the committer, a holder of
//! it at that place in the record (a lie there denies the joiner, never
//! leaks a key).

#![forbid(unsafe_code)]

mod net;
pub mod content;
mod ring;
mod truth;
mod wire;

pub use net::{Mls, Page, Posted};
pub use ring::{KeyRing, SetState, Synced, CIPHERSUITE, KEY_LABEL};
pub use truth::Truth;
pub use wire::{Bundle, KeyId, KeysMsg, Tag};
