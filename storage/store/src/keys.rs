use crate::Error;
use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};

pub type Key = [u8; 32];

// Every key an owner uses, derived from one master key with BLAKE3's key
// derivation mode. The master key, written out, is the recovery key.
#[derive(Clone)]
pub struct Keys {
    master: Key,
    pub chunk_id: Key,
    pub data: Key,
    pub index: Key,
    // seals each device's own key, so the recovery key recovers those too
    pub device_wrap: Key,
    signing: SigningKey,
}

const CONTEXT_CHUNK_ID: &str = "commonty storage 2026-12 chunk id";
const CONTEXT_DATA: &str = "commonty storage 2026-12 chunk encryption";
const CONTEXT_INDEX: &str = "commonty storage 2026-12 index encryption";
const CONTEXT_SIGNING: &str = "commonty storage 2026-12 stripe signing";
const CONTEXT_DEVICE_WRAP: &str = "commonty storage 2026-12 device key wrapping";
const RECOVERY_PREFIX: &str = "CRK1";
// Crockford's base32: no I, L, O or U to misread
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl Keys {
    pub fn from_master(master: Key) -> Keys {
        Keys {
            master,
            chunk_id: blake3::derive_key(CONTEXT_CHUNK_ID, &master),
            data: blake3::derive_key(CONTEXT_DATA, &master),
            index: blake3::derive_key(CONTEXT_INDEX, &master),
            device_wrap: blake3::derive_key(CONTEXT_DEVICE_WRAP, &master),
            signing: SigningKey::from_bytes(&blake3::derive_key(CONTEXT_SIGNING, &master)),
        }
    }

    pub fn generate() -> Result<Keys, Error> {
        let mut master = [0u8; 32];
        getrandom::getrandom(&mut master)
            .map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
        Ok(Keys::from_master(master))
    }

    pub fn master(&self) -> &Key {
        &self.master
    }

    pub fn owner(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }

    // a short form of the owner key, shown on both devices when one approves
    // the other, so a box swapping in another owner's answer is noticed
    pub fn fingerprint(&self) -> String {
        show_fingerprint(&self.fingerprint_bytes())
    }

    // 128 bits of the owner key's hash: what the fingerprint shows
    pub fn fingerprint_bytes(&self) -> [u8; 16] {
        let h = blake3::hash(&self.owner());
        let mut out = [0u8; 16];
        out.copy_from_slice(&h.as_bytes()[..16]);
        out
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing.sign(message).to_bytes()
    }

    // the master key and a 2-byte check, base32 in groups of five
    pub fn recovery_key(&self) -> String {
        let mut bytes = self.master.to_vec();
        bytes.extend_from_slice(&blake3::hash(&self.master).as_bytes()[..2]);
        let mut out = String::from(RECOVERY_PREFIX);
        for (i, c) in base32(&bytes).chars().enumerate() {
            if i % 5 == 0 {
                out.push('-');
            }
            out.push(c);
        }
        out
    }

    pub fn from_recovery(text: &str) -> Result<Keys, Error> {
        let body: String = text
            .trim()
            .strip_prefix(RECOVERY_PREFIX)
            .ok_or(Error::BadRecoveryKey)?
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect();
        let bytes = unbase32(&body).ok_or(Error::BadRecoveryKey)?;
        if bytes.len() != 34 {
            return Err(Error::BadRecoveryKey);
        }
        let mut master = [0u8; 32];
        master.copy_from_slice(&bytes[..32]);
        if blake3::hash(&master).as_bytes()[..2] != bytes[32..] {
            return Err(Error::BadRecoveryKey);
        }
        Ok(Keys::from_master(master))
    }
}

pub fn verify(owner: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    match VerifyingKey::from_bytes(owner) {
        Ok(key) => key
            .verify(message, &ed25519_dalek::Signature::from_bytes(signature))
            .is_ok(),
        Err(_) => false,
    }
}

pub fn show_fingerprint(fp: &[u8; 16]) -> String {
    grouped(&base32(fp))
}

pub(crate) fn grouped(text: &str) -> String {
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(c);
    }
    out
}

pub(crate) fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &b in bytes {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub(crate) fn unbase32(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in text.chars() {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        let v = ALPHABET.iter().position(|&a| a as char == c)? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_key_round_trips_and_catches_typos() {
        let keys = Keys::generate().unwrap();
        let text = keys.recovery_key();
        let back = Keys::from_recovery(&text).unwrap();
        assert_eq!(back.master(), keys.master());
        assert_eq!(back.owner(), keys.owner());
        // lower case and misread letters still work
        assert!(Keys::from_recovery(&text.to_lowercase().replace("crk1", "CRK1")).is_ok());
        let mut typo: Vec<char> = text.chars().collect();
        let at = typo.len() - 3;
        typo[at] = if typo[at] == 'A' { 'B' } else { 'A' };
        let typo: String = typo.into_iter().collect();
        assert!(Keys::from_recovery(&typo).is_err());
    }
}
