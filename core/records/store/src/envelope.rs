//! One object as a box holds it: who signed it, under which key generation,
//! and the sealed bytes. The signature covers the name it is kept under, so a
//! box checks a put with the signer's public key alone, and nothing can be
//! moved to another name.
use commonty_records::codec::{Reader, Writer};
use commonty_storage::keys::KeySigner;
use ed25519_dalek::{Signature, VerifyingKey};

const MAGIC: &[u8; 4] = b"CRE1";
const CONTEXT: &[u8] = b"commonty records v1\0";
/// The most an object may be
pub const MOST: usize = 24 << 20;

pub struct Envelope<'a> {
    pub generation: u64,
    pub signer: [u8; 32],
    pub sealed: &'a [u8],
}

fn message(name: &str, body: &[u8]) -> Vec<u8> {
    let mut m = CONTEXT.to_vec();
    m.extend_from_slice(commonty_records::hash(name.as_bytes()).as_slice());
    m.extend_from_slice(&commonty_records::hash(body));
    m
}

/// What the sealed bytes are bound to
pub fn bound(name: &str, generation: u64, signer: &[u8; 32]) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(CONTEXT);
    w.bytes(name.as_bytes());
    w.varint(generation);
    w.raw(signer);
    w.0
}

pub fn write(name: &str, generation: u64, key: &dyn KeySigner, sealed: &[u8]) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(MAGIC);
    w.varint(generation);
    w.raw(&key.public());
    w.bytes(sealed);
    let sig = key.sign(&message(name, &w.0));
    w.raw(&sig);
    w.0
}

/// The envelope, if it is whole and its signer signed it for this name
pub fn read<'a>(name: &str, bytes: &'a [u8]) -> Option<Envelope<'a>> {
    if bytes.len() > MOST {
        return None;
    }
    let body = bytes.get(..bytes.len().checked_sub(64)?)?;
    let sig: [u8; 64] = bytes[body.len()..].try_into().ok()?;
    let mut r = Reader(body);
    if r.raw(4)? != MAGIC {
        return None;
    }
    let generation = r.varint()?;
    let signer: [u8; 32] = r.array()?;
    let sealed = r.bytes()?;
    if !r.done() || !commonty_storage::keys::canonical_sig(&signer, &sig) {
        return None;
    }
    VerifyingKey::from_bytes(&signer).ok()?.verify_strict(&message(name, body), &Signature::from_bytes(&sig)).ok()?;
    Some(Envelope { generation, signer, sealed })
}
