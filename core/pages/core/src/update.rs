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
    seal_with(doc, kind, seq, at, body, key.verifying_key().to_bytes(), &|m| key.sign(m).to_bytes())
}

// the same with a device key that signs where it is kept (a TPM, a keystore)
pub fn seal_with(doc: DocId, kind: DocKind, seq: u64, at: u64, body: &[u8], device: DeviceKey, sign: &dyn Fn(&[u8]) -> [u8; 64]) -> Signed {
    let header = Header {
        doc,
        kind,
        device,
        seq,
        at,
        body_len: body.len() as u64,
        body_hash: *blake3::keyed_hash(&blake3::derive_key("commonty pages body v1", &doc), body).as_bytes(),
    };
    let sig = sign(&header.message());
    Signed { header, sig }
}

// what the receiving device knows from the access record and its devices
pub trait Record {
    // the signer's level and account kind at the boundary at position `at`,
    // None when the device was not listed then
    fn level_at(&self, device: &DeviceKey, at: u64) -> Option<(Level, Kind)>;
    // the position of the revoke that removed this device, if any
    fn revoked_at(&self, device: &DeviceKey) -> Option<u64>;
    // the newest access record position this receiver holds
    fn now_at(&self) -> u64;
}

// What this receiver has taken from each device in one document: the newest
// position it wrote at and its highest sequence number. A device never claims
// a position older than one it already used (T20)
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    devices: std::collections::BTreeMap<DeviceKey, Taken>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Taken {
    last_at: u64,
    last_seq: u64,
    revoked: bool,
}

impl Ledger {
    pub fn last_at(&self, d: &DeviceKey) -> u64 {
        self.devices.get(d).map_or(0, |t| t.last_at)
    }
    pub fn last_seq(&self, d: &DeviceKey) -> u64 {
        self.devices.get(d).map_or(0, |t| t.last_seq)
    }
    // the receiver learnt of a device's revoke: nothing more is taken from it,
    // even if a later copy of the record misses the revoke
    pub fn revoked(&mut self, d: &DeviceKey) {
        self.devices.entry(*d).or_default().revoked = true;
    }
    // after `check` passed and the update was imported
    pub fn took(&mut self, h: &Header) {
        let t = self.devices.entry(h.device).or_default();
        t.last_at = t.last_at.max(h.at);
        t.last_seq = t.last_seq.max(h.seq);
    }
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
    WrongKind,
    ForeignPeer,
    NotListed,
    AfterRevoke,
    Backdated,
    Ahead,
    BelowLevel,
    GuestCreates,
}

// whether the device the header names signed it, and for this document
pub fn signed_by_its_device(s: &Signed, doc: &DocId) -> Result<(), Refusal> {
    if &s.header.doc != doc {
        return Err(Refusal::WrongDoc);
    }
    let vk = VerifyingKey::from_bytes(&s.header.device).map_err(|_| Refusal::BadSignature)?;
    vk.verify(&s.header.message(), &Signature::from_bytes(&s.sig)).map_err(|_| Refusal::BadSignature)
}

/// Signed by the device it names, with this body and no other
pub fn is_signed(s: &Signed, doc: &DocId, body: &[u8]) -> bool {
    signed_by_its_device(s, doc).is_ok() && s.header.body_len as usize == body.len()
        && *blake3::keyed_hash(&blake3::derive_key("commonty pages body v1", doc), body).as_bytes() == s.header.body_hash
}

// `doc` and `kind` come from the receiver's own records of the document,
// never from the header
pub fn check(s: &Signed, doc: &DocId, kind: DocKind, body: &[u8], read: &Read, rec: &impl Record, ledger: &Ledger) -> Result<(), Refusal> {
    let h = &s.header;
    if body.len() > MAX_UPDATE || h.body_len as usize != body.len() {
        return Err(Refusal::TooLarge);
    }
    signed_by_its_device(s, doc)?;
    if h.kind != kind {
        return Err(Refusal::WrongKind);
    }
    let want = blake3::keyed_hash(&blake3::derive_key("commonty pages body v1", doc), body);
    if want.as_bytes() != &h.body_hash {
        return Err(Refusal::BodyMismatch);
    }
    let me = peer_id(&h.device, doc);
    if read.peers.iter().any(|p| *p != me) {
        return Err(Refusal::ForeignPeer);
    }
    // nothing at all from a revoked device: what it sent before was taken
    // then, and an update the receiver never had cannot be told from new
    // content under an old number
    if rec.revoked_at(&h.device).is_some() || ledger.devices.get(&h.device).is_some_and(|t| t.revoked) {
        return Err(Refusal::AfterRevoke);
    }
    if h.at > rec.now_at() {
        return Err(Refusal::Ahead);
    }
    if h.at < ledger.last_at(&h.device) {
        return Err(Refusal::Backdated);
    }
    // the right is needed both where the device says it wrote and now: a
    // lowered device cannot write by naming a position from before its
    // lowering (its edits from then that arrive after are refused, as a
    // revoked device's are)
    for at in [h.at, rec.now_at()] {
        let (level, who) = rec.level_at(&h.device, at).ok_or(Refusal::NotListed)?;
        if read.creates_pages && !allows(Some(level), who, Action::Create) {
            return Err(if who == Kind::Guest { Refusal::GuestCreates } else { Refusal::BelowLevel });
        }
        if !allows(Some(level), who, needs(kind)) {
            return Err(Refusal::BelowLevel);
        }
    }
    Ok(())
}

const MAGIC: &[u8; 4] = b"CPU1";
const PACKED_HEAD: usize = 4 + 16 + 1 + 32 + 8 + 8 + 8 + 32 + 64;

fn kind_byte(k: DocKind) -> u8 {
    k as u8
}
fn byte_kind(b: u8) -> Option<DocKind> {
    Some(match b {
        0 => DocKind::Page,
        1 => DocKind::Database,
        2 => DocKind::Sidebar,
        3 => DocKind::Comments,
        4 => DocKind::Inbox,
        _ => return None,
    })
}

// one stored object or live frame: the signed header, then the engine's bytes
pub fn pack(s: &Signed, body: &[u8]) -> Vec<u8> {
    let h = &s.header;
    let mut out = Vec::with_capacity(PACKED_HEAD + body.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&h.doc);
    out.push(kind_byte(h.kind));
    out.extend_from_slice(&h.device);
    out.extend_from_slice(&h.seq.to_le_bytes());
    out.extend_from_slice(&h.at.to_le_bytes());
    out.extend_from_slice(&h.body_len.to_le_bytes());
    out.extend_from_slice(&h.body_hash);
    out.extend_from_slice(&s.sig);
    out.extend_from_slice(body);
    out
}

// read back what `pack` wrote; nothing is trusted until `check` passes
pub fn unpack(bytes: &[u8]) -> Result<(Signed, &[u8]), Refusal> {
    if bytes.len() < PACKED_HEAD || &bytes[..4] != MAGIC {
        return Err(Refusal::TooLarge);
    }
    if bytes.len() - PACKED_HEAD > MAX_UPDATE {
        return Err(Refusal::TooLarge);
    }
    let mut at = 4;
    let mut take = |n: usize| {
        let s = &bytes[at..at + n];
        at += n;
        s
    };
    let doc: DocId = take(16).try_into().unwrap();
    let kind = byte_kind(take(1)[0]).ok_or(Refusal::WrongKind)?;
    let device: DeviceKey = take(32).try_into().unwrap();
    let u = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap());
    let seq = u(take(8));
    let at_pos = u(take(8));
    let body_len = u(take(8));
    let body_hash: [u8; 32] = take(32).try_into().unwrap();
    let sig: [u8; 64] = take(64).try_into().unwrap();
    let body = &bytes[PACKED_HEAD..];
    if body_len != body.len() as u64 {
        return Err(Refusal::BodyMismatch);
    }
    Ok((Signed { header: Header { doc, kind, device, seq, at: at_pos, body_len, body_hash }, sig }, body))
}
