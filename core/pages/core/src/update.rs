// The signed header of every update a device stores or sends live
// (docs/design/pages.md, Storage and sync; Threats T4, T5, T6, T19, T20).
// The engine's bytes stay opaque here: the receiver reads from them the peer
// IDs they carry and whether they create pages, and this decides.

use crate::access::{allows, Action, Kind, Level};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

pub type DocId = [u8; 16];
pub type DeviceKey = [u8; 32];

// an update larger than this is refused before the engine parses it
pub const MAX_UPDATE: usize = 4 << 20;
// a live frame's sealed body (feed `live`)
pub const MAX_LIVE: usize = 16 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocKind {
    Page,
    Database,
    Sidebar,
    Comments,
    Inbox,
}

pub fn needs(k: DocKind) -> Action {
    match k {
        DocKind::Page | DocKind::Database | DocKind::Sidebar => Action::Edit,
        DocKind::Comments | DocKind::Inbox => Action::Comment,
    }
}

// a device's peer ID in one document, so an update can be tied to its signer
pub fn peer_id(device: &DeviceKey, doc: &DocId) -> u64 {
    let mut k = Vec::with_capacity(48);
    k.extend_from_slice(device);
    k.extend_from_slice(doc);
    let h = blake3::derive_key("commonty pages peer v1", &k);
    // engines keep peer IDs below 2^53 (Yjs-compatible client IDs); stay inside
    u64::from_le_bytes(h[..8].try_into().unwrap()) & ((1 << 53) - 1)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub doc: DocId,
    pub kind: DocKind,
    pub device: DeviceKey,
    pub seq: u64,
    // the access record position the device wrote at
    pub at: u64,
    pub body_len: u64,
    pub body_hash: [u8; 32],
}

impl Header {
    fn message(&self) -> Vec<u8> {
        let mut m = b"commonty pages update v1\0".to_vec();
        m.extend_from_slice(&self.doc);
        m.push(self.kind as u8);
        m.extend_from_slice(&self.device);
        m.extend_from_slice(&self.seq.to_le_bytes());
        m.extend_from_slice(&self.at.to_le_bytes());
        m.extend_from_slice(&self.body_len.to_le_bytes());
        m.extend_from_slice(&self.body_hash);
        m
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub header: Header,
    #[serde(with = "sig")]
    pub sig: [u8; 64],
}

mod sig {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &[u8; 64], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(v)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 64], D::Error> {
        let v: Vec<u8> = Vec::deserialize(d)?;
        v.try_into().map_err(|_| serde::de::Error::custom("signature length"))
    }
}

pub fn seal(doc: DocId, kind: DocKind, seq: u64, at: u64, body: &[u8], key: &SigningKey) -> Signed {
    let header = Header {
        doc,
        kind,
        device: key.verifying_key().to_bytes(),
        seq,
        at,
        body_len: body.len() as u64,
        body_hash: *blake3::keyed_hash(&blake3::derive_key("commonty pages body v1", &doc), body).as_bytes(),
    };
    let sig = key.sign(&header.message()).to_bytes();
    Signed { header, sig }
}

// what the receiving device knows from the access record and its devices
pub trait Record {
    // the signer's level and account kind at the boundary at position `at`,
    // None when the device was not listed then
    fn level_at(&self, device: &DeviceKey, at: u64) -> Option<(Level, Kind)>;
    // the position of the revoke that removed this device, if any
    fn revoked_at(&self, device: &DeviceKey) -> Option<u64>;
}

// what the engine crate read from the body before importing it
pub struct Read<'a> {
    pub peers: &'a [u64],
    pub creates_pages: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    TooLarge,
    BadSignature,
    BodyMismatch,
    WrongDoc,
    ForeignPeer,
    NotListed,
    AfterRevoke,
    BelowLevel,
    GuestCreates,
}

pub fn check(s: &Signed, doc: &DocId, body: &[u8], read: &Read, rec: &impl Record) -> Result<(), Refusal> {
    let h = &s.header;
    if body.len() > MAX_UPDATE || h.body_len as usize != body.len() {
        return Err(Refusal::TooLarge);
    }
    if &h.doc != doc {
        return Err(Refusal::WrongDoc);
    }
    let vk = VerifyingKey::from_bytes(&h.device).map_err(|_| Refusal::BadSignature)?;
    vk.verify(&h.message(), &Signature::from_bytes(&s.sig)).map_err(|_| Refusal::BadSignature)?;
    let want = blake3::keyed_hash(&blake3::derive_key("commonty pages body v1", doc), body);
    if want.as_bytes() != &h.body_hash {
        return Err(Refusal::BodyMismatch);
    }
    let me = peer_id(&h.device, doc);
    if read.peers.iter().any(|p| *p != me) {
        return Err(Refusal::ForeignPeer);
    }
    if let Some(r) = rec.revoked_at(&h.device) {
        if h.at >= r {
            return Err(Refusal::AfterRevoke);
        }
    }
    let (level, kind) = rec.level_at(&h.device, h.at).ok_or(Refusal::NotListed)?;
    if read.creates_pages && !allows(Some(level), kind, Action::Create) {
        return Err(if kind == Kind::Guest { Refusal::GuestCreates } else { Refusal::BelowLevel });
    }
    if !allows(Some(level), kind, needs(h.kind)) {
        return Err(Refusal::BelowLevel);
    }
    Ok(())
}
