//! What a NAS shows our relays: its owner's account chain, and a word on the
//! NAS's key signed by a device of that chain, with an end. It lets the key
//! be carried and nothing else.
use crate::{now, Key};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use commonty_storage::account::{Account, MOST_ACCOUNT_BYTES};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const PREFIX: &str = "nas.";
/// how long a pass lasts: a NAS nobody called that long is let in anew
pub const LASTS: u64 = 90 * 24 * 3600;
/// how long a joining key's lasts
pub const JOINING: u64 = 3600;
// a clock a little behind the one that signed
const SLACK: u64 = 3600;

/// One device's word on a NAS's key
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    pub until: u64,
    pub device: String,
    pub sig: String,
}

fn message(owner: &Key, nas: &Key, until: u64) -> String {
    format!("commonty nas relay pass v1\n{}\n{}\n{until}", hex::encode(owner), hex::encode(nas))
}

impl Word {
    pub fn sign(owner: &Key, nas: &Key, until: u64, device: Key, sign: impl Fn(&[u8]) -> [u8; 64]) -> Word {
        Word { until, device: hex::encode(device), sig: hex::encode(sign(message(owner, nas, until).as_bytes())) }
    }

    pub fn by(&self) -> Option<Key> {
        crate::key_of(&self.device)
    }

    /// signed, for this key and account, and neither over nor for ever
    pub fn holds(&self, owner: &Key, nas: &Key, at: u64) -> bool {
        let ok = || {
            let vk = VerifyingKey::from_bytes(&self.by()?).ok().filter(|v| !v.is_weak())?;
            let mut sig = [0; 64];
            hex::decode_to_slice(&self.sig, &mut sig).ok()?;
            vk.verify_strict(message(owner, nas, self.until).as_bytes(), &Signature::from_bytes(&sig)).ok()
        };
        self.until > at && self.until <= at + LASTS + SLACK && ok().is_some()
    }
}

/// What a joining key shows instead of a pass, as it travels in the pasted
/// text: the account's key and one device's word, and nothing of the chain,
/// which tells of every device. The relay looks the chain up itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub owner: Key,
    pub word: Word,
}

impl Ticket {
    pub const PREFIX: &'static str = "nas-join.";

    pub fn token(&self) -> String {
        let word = serde_json::to_vec(&self.word).unwrap_or_default();
        format!("{}{}.{}", Self::PREFIX, URL_SAFE_NO_PAD.encode(word), hex::encode(self.owner))
    }

    pub fn parse(token: &str) -> Option<Ticket> {
        if token.len() > 1024 {
            return None;
        }
        let (word, owner) = token.strip_prefix(Self::PREFIX)?.split_once('.')?;
        let word = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(word).ok()?).ok()?;
        Some(Ticket { owner: crate::key_of(owner)?, word })
    }

    /// The device that signed it for this joining key, while it holds, which
    /// is an hour. Whether the device is the account's is for whoever has
    /// the chain
    pub fn by(&self, joining: &Key) -> Option<Key> {
        let at = now();
        (self.word.until <= at + JOINING + SLACK && self.word.holds(&self.owner, joining, at)).then(|| self.word.by())?
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    /// the account's chain, encoded
    pub chain: Vec<u8>,
    pub word: Word,
}

impl Pass {
    /// As the relay's token
    pub fn token(&self) -> String {
        let word = serde_json::to_vec(&self.word).unwrap_or_default();
        format!("{PREFIX}{}.{}", URL_SAFE_NO_PAD.encode(word), URL_SAFE_NO_PAD.encode(&self.chain))
    }

    pub fn parse(token: &str) -> Option<Pass> {
        if token.len() > MOST_ACCOUNT_BYTES * 4 / 3 + 1024 {
            return None;
        }
        let (word, chain) = token.strip_prefix(PREFIX)?.split_once('.')?;
        let word = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(word).ok()?).ok()?;
        Some(Pass { chain: URL_SAFE_NO_PAD.decode(chain).ok()?, word })
    }

    /// The account chain shown, where the word on `nas` holds now and is by
    /// a device of that chain. Whether the chain is the newest, and the
    /// account a member, is for whoever knows more
    pub fn checked(&self, nas: &Key) -> Option<Account> {
        let a = Account::decode(&self.chain).ok().filter(|a| !a.is_empty() && a.valid())?;
        (self.word.holds(&a.owner, nas, now()) && a.member(&self.word.by()?).is_some()).then_some(a)
    }
}
