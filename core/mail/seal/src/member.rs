// Mail between members (docs/design/email.md, Between members): the
// sender's app seals the message to the recipient's mail key itself, so
// nothing between them can read it, and signs it with its device key. The
// signature covers the summary's exact bytes, the body, the message id, the
// address and the recipient's mail key, so neither the summary nor the
// message can be changed, or replayed into another member's inbox. The
// sealed message reaches the recipient's hold (workers/mail, /mail/deliver),
// which only keeps it for their boxes.

use crate::sealed::{keys_to, Error, Id, Key, Sealed, Sealer};
use crate::summary::{Checks, Envelope, Proof, Summary};
use commonty_storage::keys::KeySigner;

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

// what the sender's device signs
pub fn signed_part(
    id: &Id,
    account: &Key,
    recipient: &Key,
    to: &str,
    json: &[u8],
    raw: &[u8],
) -> Vec<u8> {
    let mut m = CONTEXT.to_vec();
    m.extend_from_slice(id);
    m.extend_from_slice(account);
    m.extend_from_slice(recipient);
    m.extend_from_slice(&(to.len() as u64).to_le_bytes());
    m.extend_from_slice(to.as_bytes());
    m.extend_from_slice(blake3::hash(json).as_bytes());
    m.extend_from_slice(blake3::hash(raw).as_bytes());
    m
}

// `summary` as the sender's app fills it (to, subject, date); sender checks
// are the hold's alone and are left empty
pub fn seal_for_member(
    recipient: &Key,
    gen: u64,
    account: &Key,
    device: &dyn KeySigner,
    summary: Summary,
    raw: &[u8],
) -> Result<Sealed, Error> {
    seal_for_member_as(crate::sealed::random_id()?, recipient, gen, account, device, summary, raw)
}

/// The same under an id the sender chose: a send tried again is then the same
/// message to the hold and to the recipient, who keeps one. The keys are fresh
/// each time, so an id used twice reuses none
pub fn seal_for_member_as(
    id: Id,
    recipient: &Key,
    gen: u64,
    account: &Key,
    device: &dyn KeySigner,
    mut summary: Summary,
    raw: &[u8],
) -> Result<Sealed, Error> {
    summary.size = raw.len() as u64;
    summary.checks = Checks::default();
    let json = summary.encode();
    let sig = device.sign(&signed_part(
        &id,
        account,
        recipient,
        &summary.to,
        &json,
        raw,
    ));
    let envelope = Envelope {
        json,
        proof: Proof::Member {
            account: *account,
            device: device.public(),
            sig,
        },
    };
    let (enc, keys) = keys_to(recipient, &id)?;
    let mut s = Sealer::with_keys(id, gen, enc, keys, &envelope.encode())?;
    s.write(raw)?;
    s.finish()
}
