// Mail between members (docs/design/email.md, Between members): the
// sender's app seals the message to the recipient's mail key itself, so
// nothing between them can read it, and signs it with its device key so the
// recipient's app knows which member sent it. The sealed message reaches the
// recipient's hold (workers/mail, /mail/deliver), which only keeps it for
// their boxes; it is opened nowhere but on the recipient's devices.

use crate::sealed::{keys_to, Error, Id, Key, Sealed, Sealer};
use crate::summary::{Member, Summary};
use commonty_storage::keys::KeySigner;
use ed25519_dalek::{Signature, VerifyingKey};

const CONTEXT: &[u8] = b"commonty mail member v1\0";

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || s.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

// what the sender's device signs: the message, to whom, from which account
pub fn signed_part(id: &Id, account: &Key, to: &str, raw: &[u8]) -> Vec<u8> {
    let mut m = CONTEXT.to_vec();
    m.extend_from_slice(id);
    m.extend_from_slice(account);
    m.extend_from_slice(&(to.len() as u64).to_le_bytes());
    m.extend_from_slice(to.as_bytes());
    m.extend_from_slice(blake3::hash(raw).as_bytes());
    m
}

// `summary` as the sender's app fills it (from, to, subject, date, size);
// `member` is set here
pub fn seal_for_member(
    recipient: &Key,
    gen: u64,
    account: &Key,
    device: &dyn KeySigner,
    mut summary: Summary,
    raw: &[u8],
) -> Result<Sealed, Error> {
    let id = crate::sealed::random_id()?;
    let sig = device.sign(&signed_part(&id, account, &summary.to, raw));
    summary.size = raw.len() as u64;
    summary.member = Some(Member {
        account: hex(account),
        device: hex(&device.public()),
        sig: hex(&sig),
    });
    let (enc, keys) = keys_to(recipient, &id)?;
    let mut s = Sealer::with_keys(id, gen, enc, keys, &summary.encode())?;
    s.write(raw)?;
    s.finish()
}

// Whether opened mail came from the member it names: signed by a device
// `devices_of` lists for that account now (the names table), for this
// message, to this address. Anything else is shown as from outside.
pub fn from_member(
    id: &Id,
    summary: &Summary,
    raw: &[u8],
    devices_of: impl Fn(&Key) -> Vec<Key>,
) -> Option<Key> {
    let m = summary.member.as_ref()?;
    let account: Key = unhex(&m.account)?.try_into().ok()?;
    let device: Key = unhex(&m.device)?.try_into().ok()?;
    let sig: [u8; 64] = unhex(&m.sig)?.try_into().ok()?;
    if !devices_of(&account).contains(&device) {
        return None;
    }
    let key = VerifyingKey::from_bytes(&device).ok()?;
    key.verify_strict(
        &signed_part(id, &account, &summary.to, raw),
        &Signature::from_bytes(&sig),
    )
    .ok()
    .map(|_| account)
}
