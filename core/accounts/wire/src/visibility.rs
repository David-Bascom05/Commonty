// The order of Git repository records (docs/design/git.md, Public and
// private): one chain per repository of an account, kept as its current
// head, each place signed with the names key. A repository is known here
// only by an opaque hash of its owner and name, a record only by its number,
// its id and whether it says public. A device writes in the clear only when
// the head, read with a fresh nonce, says public and is the newest record it
// holds (commonty_accounts_order::visibility), so one box away never stops a public
// push and a device that missed the repository going private publishes
// nothing.
//
// Heads are stored under `~v:<account>:<repo>` and an account's "every
// repository ordered" under `~vm:<account>`, read when first asked for (a
// cold start loads nothing of them). Only a device of the account orders or
// reads.

use crate::wire::hex32;
pub use commonty_accounts_order::visibility as rule;
use rule::Head;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

type Key = [u8; 32];

// a head as stored and sent, hex
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HeadJson {
    pub index: u64,
    pub seq: u64,
    pub meta: String,
    pub public: bool,
    pub prev: String,
    // the names key's signature over its place (rule::place_bytes)
    pub attest: String,
}

impl HeadJson {
    pub fn head(&self) -> Option<Head> {
        Some(Head { index: self.index, seq: self.seq, meta: hex32(&self.meta).ok()?, public: self.public, prev: hex32(&self.prev).ok()? })
    }
}

// the hash of a place, which the next place names as the one before it
pub fn place_hash(fleet: &Key, account: &Key, repo: &Key, h: &Head) -> Key {
    Sha256::digest(rule::place_bytes(fleet, account, repo, h)).into()
}
