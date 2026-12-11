//! The box's own copy of whose it is (feed.md, owner events): at joining the
//! owner's device seals to the box its ownership record (the one sealed to
//! the admins) and its word on the account's storage space, both signed by
//! that device. The controller keeps the copy beside the box, as it keeps the
//! admins' copies, and hands it back in `pair-status`; it cannot open it. The
//! box takes the space only when the record is the one the controller took
//! for it now (`record_digest`), about this box, and the device signed both.
pub use commonty_accounts_worker::ownership::Record;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

/// The sealed copy, base64, at most
pub const MOST: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToBox {
    pub record: Record,
    /// the owner's storage space (its storage owner key, hex)
    pub space: String,
    /// by the record's device over `space_bytes`
    pub signature: String,
}

pub fn space_bytes(fleet: &str, box_key: &str, account: &str, space: &str) -> Vec<u8> {
    let mut b = b"commonty-control/box-owner-space/v1\0".to_vec();
    for f in [fleet, box_key, account, space] {
        b.extend_from_slice(&(f.len() as u64).to_be_bytes());
        b.extend_from_slice(f.as_bytes());
    }
    b
}

fn verify(device: &str, bytes: &[u8], sig: &str) -> bool {
    let (Ok(d), Ok(s)) = (crate::authority::key(device), hex::decode(sig)) else { return false };
    let Ok(s) = Signature::from_slice(&s) else { return false };
    VerifyingKey::from_bytes(&d).is_ok_and(|k| k.verify_strict(bytes, &s).is_ok())
}

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl ToBox {
    /// The copy, its space signed by `sign` (the record's device)
    pub fn new(record: Record, space: &str, sign: impl Fn(&[u8]) -> [u8; 64]) -> ToBox {
        let signature = hex::encode(sign(&space_bytes(&record.fleet, &record.box_key, &record.account, space)));
        ToBox { record, space: space.into(), signature }
    }

    /// The owner's space, once the copy checks for box `box_key` of `fleet`
    /// against the digest the controller keeps for it
    pub fn check(&self, fleet: &str, box_key: &str, digest: &str) -> Result<String, String> {
        let r = &self.record;
        if r.fleet != fleet || r.box_key != box_key {
            return Err("the owner's copy is about another box".into());
        }
        if crate::fleet::record_digest(r)? != digest {
            return Err("the owner's copy is not the record this box joined under".into());
        }
        let (f, b, a, d) = (
            crate::authority::key(&r.fleet)?,
            crate::authority::key(&r.box_key)?,
            crate::authority::key(&r.account)?,
            crate::authority::key(&r.device)?,
        );
        if !verify(&r.device, &Record::bytes(&f, &b, &a, &d, r.names_count), &r.signature) {
            return Err("the owner's record is not its device's".into());
        }
        if !hex64(&self.space) || !verify(&r.device, &space_bytes(fleet, box_key, &r.account, &self.space), &self.signature) {
            return Err("the owner's space is not its device's word".into());
        }
        Ok(self.space.clone())
    }
}

/// A box that joined before its copy: the owner's per-box key asks (an owner
/// request, engine.rs `box-seal`) with the record again, which the
/// controller compares with the digest it keeps and drops, and the copy
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backfill {
    pub box_key: String,
    pub record: Record,
    pub to_box: String,
}
