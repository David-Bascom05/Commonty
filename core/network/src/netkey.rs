//! A device's network key (docs/design/network-locked.md, The key): a key it
//! uses for the private networks and nothing else, so that they can stay up
//! while the device's own key is locked away. The device signs which it is,
//! and the key signs too, so nobody names a key they do not hold. A record
//! without a key says that the device knows such records and is still carried
//! by its own key.
//!
//! It is numbered by the time it was signed and ends 30 days after at most;
//! the keeper (`kept`) takes only a higher number than any before, and only
//! while the account's newest chain lists the device.

use crate::kept::{Rec, Refused};
use crate::records::Key;
use base64::Engine;
use commonty_transport::NodeKey;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

const DEVICE: &[u8] = b"commonty network key v1\0";
const OWN: &[u8] = b"commonty network key itself v1\0";
/// a record's life at most, seconds
pub const LASTS: u64 = 30 * 24 * 3600;
/// how far past a node's clock its number may lie
pub const AHEAD: u64 = 24 * 3600;
const MOST_BODY: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetKey {
    pub account: Key,
    /// the device's own key, which signed it
    pub device: Key,
    pub key: Option<NodeKey>,
    pub number: u64,
    pub until: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    account: String,
    device: String,
    key: Option<String>,
    number: u64,
    until: u64,
}

fn unhex(s: &str) -> Option<Key> {
    let mut k = [0; 32];
    hex::decode_to_slice(s, &mut k).ok()?;
    Some(k)
}

fn said(domain: &[u8], body: &str) -> Vec<u8> {
    [domain, body.as_bytes()].concat()
}

fn checks(by: &Key, domain: &[u8], body: &str, sig: &str) -> Result<(), Refused> {
    let mut s = [0; 64];
    hex::decode_to_slice(sig, &mut s).map_err(|_| Refused::Malformed)?;
    let k = VerifyingKey::from_bytes(by).ok().filter(|k| !k.is_weak()).ok_or(Refused::Forged)?;
    k.verify_strict(&said(domain, body), &Signature::from_bytes(&s)).map_err(|_| Refused::Forged)
}

/// The record, for as long as one may last: signed by the device (`by`, its
/// own key, maybe in a keystore) and by the network key itself
pub fn sign(account: Key, device: Key, by: impl Fn(&[u8]) -> [u8; 64], own: Option<&SigningKey>, number: u64) -> Rec {
    sign_until(account, device, by, own, number, number.saturating_add(LASTS))
}

pub fn sign_until(account: Key, device: Key, by: impl Fn(&[u8]) -> [u8; 64], own: Option<&SigningKey>, number: u64, until: u64) -> Rec {
    let b = Body { account: hex::encode(account), device: hex::encode(device), key: own.map(|k| hex::encode(k.verifying_key().to_bytes())), number, until };
    let body = serde_json::to_string(&b).expect("a record serialises");
    Rec::NetKey { sig: hex::encode(by(&said(DEVICE, &body))), own: own.map(|k| hex::encode(k.sign(&said(OWN, &body)).to_bytes())), body }
}

const TOKEN: &str = "net.";

/// What a relay is shown with a network key: the account's chain and the
/// device's record
pub fn token(chain: &[u8], rec: &Rec) -> String {
    let e = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
    format!("{TOKEN}{}.{}", e(chain), e(&rec.encode()))
}

pub fn is_token(t: &str) -> bool {
    t.starts_with(TOKEN)
}

/// The chain shown, not checked, and the record, checked
pub fn from_token(t: &str, now: u64) -> Option<(Vec<u8>, NetKey)> {
    let d = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).ok();
    let (chain, rec) = t.strip_prefix(TOKEN)?.split_once('.')?;
    let Rec::NetKey { body, sig, own } = Rec::decode(&d(rec)?)? else { return None };
    Some((d(chain)?, check(&body, &sig, own.as_deref(), now).ok()?))
}

/// What a record says, if both signatures are right and it stands at `now`.
/// Whose device it is, and whether a newer one came, is the keeper's to ask
pub fn check(body: &str, sig: &str, own: Option<&str>, now: u64) -> Result<NetKey, Refused> {
    if body.len() > MOST_BODY {
        return Err(Refused::Malformed);
    }
    let b: Body = serde_json::from_str(body).map_err(|_| Refused::Malformed)?;
    // one record has one text
    if serde_json::to_string(&b).ok().as_deref() != Some(body) {
        return Err(Refused::Malformed);
    }
    let hexed = |s: &str| unhex(s).filter(|k| hex::encode(k) == s).ok_or(Refused::Malformed);
    let (account, device) = (hexed(&b.account)?, hexed(&b.device)?);
    let key = b.key.as_deref().map(hexed).transpose()?;
    checks(&device, DEVICE, body, sig)?;
    match (&key, own) {
        (Some(k), Some(own)) => checks(k, OWN, body, own)?,
        (None, None) => {}
        _ => return Err(Refused::Forged),
    }
    if b.until <= b.number || b.until - b.number > LASTS {
        return Err(Refused::Forged);
    }
    if b.number > now.saturating_add(AHEAD) {
        return Err(Refused::Ahead);
    }
    if b.until <= now {
        return Err(Refused::Stale);
    }
    Ok(NetKey { account, device, key: key.map(NodeKey), number: b.number, until: b.until })
}
