//! A member's keys, and when a checker may trust its copy of them.
//!
//! The member's devices write the list; its head (number and digest) is
//! ordered by the users Worker, which learns nothing else about it. A checker
//! honours a key only while the list it holds is the one a head it asked for
//! seconds ago names, so cancelling reaches every checker within [`FRESH`]
//! seconds, and a checker that cannot ask refuses.

use crate::rules::{Grant, Malformed, MAX_LIFE};
use crate::token::id_ok;
use commonty_accounts_core::access::Thing;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// How long a checker may act on an answer about the list's head.
pub const FRESH: u64 = 10;
/// Keys a member holds at once.
pub const MAX_KEYS: usize = 1024;

/// How its holder shows it holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Auth {
    /// A plain secret, for programs that know only a password or an S3 key
    /// pair. Never here in the clear: each checker's public key (hex) to the
    /// secret sealed to it alone (hex).
    Secret { sealed: BTreeMap<String, String> },
    /// A key pair (crate::proof), for our own programs: the public half (hex).
    Proof { public: String },
}

/// One key, as the list keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub grant: Grant,
    pub auth: Auth,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyList {
    /// One more with every change.
    pub number: u64,
    /// By key id.
    pub keys: BTreeMap<String, Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Make { id: String, entry: Entry },
    Cancel { id: String },
    /// One press: `old` stops, and a new id and secret have the same powers
    /// for as long again as `old` was made for.
    Replace { old: String, id: String, auth: Auth },
    /// The key keeps the rest of what it reaches, or goes with the last of it.
    Unreach { id: String, service: String, thing: Thing },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Id,
    Taken,
    Unknown,
    Full,
    Malformed(Malformed),
    Exhausted,
}

impl KeyList {
    /// The only way the list changes. No change gives a key that is there
    /// anything: one only takes a thing away.
    pub fn apply(&mut self, change: &Change, now: u64) -> Result<(), Refused> {
        let number = self.number.checked_add(1).ok_or(Refused::Exhausted)?;
        match change {
            Change::Make { id, entry } => {
                self.room_for(id, now)?;
                entry.grant.check().map_err(Refused::Malformed)?;
                if entry.grant.ends <= now {
                    return Err(Refused::Malformed(Malformed::Life));
                }
                self.drop_ended(now);
                self.keys.insert(id.clone(), entry.clone());
            }
            Change::Cancel { id } => {
                self.keys.remove(id).ok_or(Refused::Unknown)?;
            }
            Change::Replace { old, id, auth } => {
                if !id_ok(id) {
                    return Err(Refused::Id);
                }
                if self.keys.contains_key(id) {
                    return Err(Refused::Taken);
                }
                let mut entry = self.keys.remove(old).ok_or(Refused::Unknown)?;
                let life = entry.grant.ends.saturating_sub(entry.grant.made).min(MAX_LIFE);
                entry.grant.made = now;
                entry.grant.ends = now.saturating_add(life);
                entry.auth = auth.clone();
                self.keys.insert(id.clone(), entry);
            }
            Change::Unreach { id, service, thing } => {
                let entry = self.keys.get_mut(id).ok_or(Refused::Unknown)?;
                if !entry.grant.names(service, thing) {
                    return Err(Refused::Unknown);
                }
                match entry.grant.without(service, thing) {
                    Some(left) => entry.grant = left,
                    None => drop(self.keys.remove(id)),
                }
            }
        }
        self.number = number;
        Ok(())
    }

    fn room_for(&self, id: &str, now: u64) -> Result<(), Refused> {
        if !id_ok(id) {
            return Err(Refused::Id);
        }
        if self.keys.contains_key(id) {
            return Err(Refused::Taken);
        }
        if self.keys.values().filter(|e| e.grant.ends > now).count() >= MAX_KEYS {
            return Err(Refused::Full);
        }
        Ok(())
    }

    fn drop_ended(&mut self, now: u64) {
        self.keys.retain(|_, e| e.grant.ends > now);
    }

    /// What the head names.
    pub fn digest(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"commonty limited keys v1\0");
        // maps are ordered and fields fixed: one list, one serialisation
        h.update(serde_json::to_vec(self).expect("key list serialisation"));
        h.finalize().into()
    }

    pub fn head(&self) -> Head {
        Head { number: self.number, digest: self.digest() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub number: u64,
    pub digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stale {
    /// No answer within the last [`FRESH`] seconds.
    Old,
    /// The head names another list: fetch it.
    Changed,
    /// The head is older than one seen: whoever answered went back.
    Back,
}

/// A checker's memory of the head.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    head: Option<Head>,
    asked: u64,
}

impl Seen {
    /// Takes an answer to a question sent at `asked` (the caller has checked
    /// the signature over its own nonce). A head never goes back.
    pub fn answer(&mut self, head: Head, asked: u64) -> Result<(), Stale> {
        if let Some(h) = self.head {
            if head.number < h.number || (head.number == h.number && head.digest != h.digest) {
                return Err(Stale::Back);
            }
        }
        self.head = Some(head);
        self.asked = self.asked.max(asked);
        Ok(())
    }

    /// Whether `list` may be acted on now.
    pub fn current(&self, list: &KeyList, now: u64) -> Result<(), Stale> {
        let head = self.head.ok_or(Stale::Old)?;
        if now < self.asked || now - self.asked >= FRESH {
            return Err(Stale::Old);
        }
        if list.head() != head {
            return Err(Stale::Changed);
        }
        Ok(())
    }
}
