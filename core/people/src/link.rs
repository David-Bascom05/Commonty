//! A friend link, or its QR code: `https://commonty.org/friend#<code>`. The
//! code names its maker's account and carries a secret; the maker's boxes know
//! only the public key the secret makes, open for one answer. Making the link
//! is its maker's yes, so whoever opens it needs no request.

use crate::{Id, Key, DAY};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};

pub const LIFE: u64 = DAY;
pub const ADDRESS: &str = "https://commonty.org/friend#";
/// Links a person may have open at once
pub const MOST_OPEN: usize = 20;
const VERSION: u8 = 1;

/// What the code says
#[derive(Clone, PartialEq, Eq)]
pub struct Code {
    pub maker: Key,
    pub secret: [u8; 16],
}

// never printed whole: the secret opens it
impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Code({}..)", hex::encode(&self.maker[..4]))
    }
}

impl Code {
    pub fn new(maker: Key) -> Result<Code, String> {
        Ok(Code { maker, secret: crate::random()? })
    }

    pub fn address(&self) -> String {
        let bytes = [&[VERSION][..], &self.maker, &self.secret].concat();
        format!("{ADDRESS}{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    /// From the whole address, or the code alone, as someone pastes it
    pub fn parse(text: &str) -> Option<Code> {
        let t = text.trim();
        let b = URL_SAFE_NO_PAD.decode(t.strip_prefix(ADDRESS).unwrap_or(t)).ok()?;
        if b.len() != 49 || b[0] != VERSION {
            return None;
        }
        Some(Code { maker: b[1..33].try_into().ok()?, secret: b[33..].try_into().ok()? })
    }

    fn material(&self) -> Vec<u8> {
        [&self.maker[..], &self.secret].concat()
    }

    /// The key that writes the one answer
    pub fn slot(&self) -> ed25519_dalek::SigningKey {
        ed25519_dalek::SigningKey::from_bytes(&blake3::derive_key("commonty friend link slot v1", &self.material()))
    }

    /// What the answer names
    pub fn id(&self) -> Id {
        let mut id = [0; 16];
        id.copy_from_slice(&blake3::derive_key("commonty friend link id v1", &self.material())[..16]);
        id
    }
}

/// A link its maker keeps, until it is answered, closed or old
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub address: String,
    pub made: u64,
    /// answered, or taken back
    pub closed: bool,
}

impl Link {
    pub fn new(maker: Key, now: u64) -> Result<Link, String> {
        Ok(Link { address: Code::new(maker)?.address(), made: now, closed: false })
    }
    pub fn code(&self) -> Option<Code> {
        Code::parse(&self.address)
    }
    pub fn open(&self, now: u64) -> bool {
        !self.closed && now < self.made + LIFE
    }
    /// The same link from two devices: closed on one is closed
    pub fn merge(&self, other: &Link) -> Link {
        Link { closed: self.closed || other.closed, ..self.clone() }
    }
}
