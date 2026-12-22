//! Using a key by proof, for our own programs: the program holds a key pair,
//! the list holds only the public half, and no secret is ever sent or kept by
//! a checker. So any box, or a Worker, may check it.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::collections::BTreeMap;

/// How far the signer's time may be from the checker's.
pub const WINDOW: u64 = 60;

/// What is signed: for one checker, one key, one request, once.
#[derive(Clone, Copy)]
pub struct Signed<'a> {
    pub checker: &'a [u8; 32],
    pub key: &'a str,
    pub time: u64,
    pub nonce: &'a [u8; 16],
    /// The hash of the whole request, body and all.
    pub request: &'a [u8; 32],
}

fn bytes(s: &Signed) -> Vec<u8> {
    let mut b = b"commonty limited key proof v1\0".to_vec();
    b.extend(s.checker);
    b.extend((s.key.len() as u64).to_be_bytes());
    b.extend(s.key.as_bytes());
    b.extend(s.time.to_be_bytes());
    b.extend(s.nonce);
    b.extend(s.request);
    b
}

pub fn sign(seed: &[u8; 32], s: &Signed) -> [u8; 64] {
    SigningKey::from_bytes(seed).sign(&bytes(s)).to_bytes()
}

pub fn public(seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

/// A checker's memory of the proofs it took, so none is taken twice.
#[derive(Default)]
pub struct Taken {
    nonces: BTreeMap<(u64, [u8; 16]), String>,
}

/// Proofs remembered at once; past it a checker refuses until they age.
const MOST: usize = 100_000;

impl Taken {
    pub fn verify(&mut self, public: &[u8; 32], s: &Signed, signature: &[u8; 64], now: u64) -> bool {
        if s.time.abs_diff(now) > WINDOW {
            return false;
        }
        let good = VerifyingKey::from_bytes(public)
            .is_ok_and(|k| k.verify_strict(&bytes(s), &Signature::from_bytes(signature)).is_ok());
        if !good {
            return false;
        }
        self.nonces.retain(|(time, _), _| time.saturating_add(WINDOW) >= now);
        let replay = self.nonces.iter().any(|((_, n), k)| n == s.nonce && k == s.key);
        if replay || self.nonces.len() >= MOST {
            return false;
        }
        self.nonces.insert((s.time, *s.nonce), s.key.into());
        true
    }
}
