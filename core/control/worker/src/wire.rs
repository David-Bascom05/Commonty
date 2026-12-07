//! Bounded, domain-separated protocol. Sign the exact payload bytes, not a
//! reserialized JSON value. All names, sequence/epoch and recipient are signed.
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
pub const MAX_WIRE: usize = 65536;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub fleet: String,
    pub audience: String,
    pub sender: u64,
    pub epoch: u64,
    pub sequence: u64,
    pub expires: u64,
    pub operation: String,
    pub payload: String,
    pub signature: String,
}
pub fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
/// How far ahead of the receiver a sender's clock may be
pub const CLOCK_SKEW: u64 = 30;
impl Envelope {
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        if self.fleet.len() != 64
            || self.audience.len() > 96
            || self.operation.len() > 32
            || self.payload.len() > MAX_WIRE / 2
        {
            return Err("invalid envelope bounds".into());
        }
        let mut out = b"commonty-control/v1\0".to_vec();
        for text in [&self.fleet, &self.audience, &self.operation, &self.payload] {
            out.extend_from_slice(&(text.len() as u32).to_be_bytes());
            out.extend_from_slice(text.as_bytes());
        }
        for value in [self.sender, self.epoch, self.sequence, self.expires] {
            out.extend_from_slice(&value.to_be_bytes());
        }
        Ok(out)
    }
    pub fn sign(mut self, key: &SigningKey) -> Result<Self, String> {
        self.signature = hex::encode(key.sign(&self.bytes()?).to_bytes());
        Ok(self)
    }
    pub fn verify(&self, key: &str, fleet: &str, audience: &str, now: u64) -> Result<(), String> {
        if self.fleet != fleet
            || self.audience != audience
            || self.expires < now
            // the sender's clock may run a little ahead of this one
            || self.expires > now.saturating_add(120 + CLOCK_SKEW)
        {
            return Err("wrong scope or expired".into());
        }
        let key: [u8; 32] = hex::decode(key)
            .map_err(|_| "key encoding")?
            .try_into()
            .map_err(|_| "key length")?;
        let sig =
            Signature::from_slice(&hex::decode(&self.signature).map_err(|_| "signature encoding")?)
                .map_err(|_| "signature length")?;
        VerifyingKey::from_bytes(&key)
            .map_err(|_| "invalid key")?
            .verify_strict(&self.bytes()?, &sig)
            .map_err(|_| "bad signature".into())
    }
}
