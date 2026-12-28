//! How a NAS is let in. The owner's app makes a text to paste into the NAS;
//! in it is a joining key, good for an hour and for one NAS. With it the NAS
//! waits at our relays; the app, which made the key and so knows its number,
//! calls it there, shows the NAS's name and real key, and once the person
//! allows it hands over what the NAS needs.
use crate::pass::Pass;
use crate::Key;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const ALPN: &[u8] = b"commonty/nas-join/1";

/// Our relays, as the owner's device goes through them
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relays {
    pub urls: Vec<String>,
    /// those of our boxes with a certificate of their own (`RelaySpec`)
    pub pinned: Vec<String>,
}

impl Relays {
    pub fn specs(&self) -> Vec<commonty_transport::RelaySpec> {
        self.pinned.iter().filter_map(|s| commonty_transport::RelaySpec::parse(s)).collect()
    }
}

/// What the text carries
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Joining {
    /// the joining key's secret, hex
    pub seed: String,
    /// the joining key's own pass
    pub pass: String,
    pub relays: Relays,
}

impl Joining {
    pub fn encode(&self) -> String {
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).unwrap_or_default())
    }

    pub fn decode(s: &str) -> Option<Joining> {
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(s.trim()).ok()?).ok()
    }

    pub fn key(&self) -> Option<SigningKey> {
        crate::key_of(&self.seed).map(|s| SigningKey::from_bytes(&s))
    }

    pub fn pass(&self) -> Option<Pass> {
        Pass::parse(&self.pass)
    }
}

/// The NAS's word on its real key, over the joining key it was called by
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hello {
    pub key: String,
    pub name: String,
    /// the folders its owner gave the container
    pub folders: Vec<String>,
    pub sig: String,
}

fn message(joining: &Key, nas: &Key) -> Vec<u8> {
    format!("commonty nas join v1\n{}\n{}", hex::encode(joining), hex::encode(nas)).into_bytes()
}

impl Hello {
    pub fn of(joining: &Key, nas: &SigningKey, name: &str, folders: Vec<String>) -> Hello {
        let key = nas.verifying_key().to_bytes();
        Hello { key: hex::encode(key), name: name.into(), folders, sig: hex::encode(nas.sign(&message(joining, &key)).to_bytes()) }
    }

    /// The NAS's real key, when it holds it
    pub fn proven(&self, joining: &Key) -> Option<Key> {
        let key = crate::key_of(&self.key)?;
        let mut sig = [0; 64];
        hex::decode_to_slice(&self.sig, &mut sig).ok()?;
        let vk = VerifyingKey::from_bytes(&key).ok().filter(|v| !v.is_weak())?;
        vk.verify_strict(&message(joining, &key), &Signature::from_bytes(&sig)).ok()?;
        Some(key)
    }
}
