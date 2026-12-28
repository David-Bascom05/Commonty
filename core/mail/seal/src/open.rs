// Opening a message on the member's device, and what of it is believed.
//
// - Signed by the mail Worker's hold (a key in `Me::hold_keys`, published in
//   fleet.json): mail from outside. Its From header and sender checks are
//   shown as the hold saw them; Reply is greyed out (summary::NO_REPLY).
// - Signed by a device the names table lists now for a member's account, to
//   this member's own mail key and one of their addresses: mail from that
//   member, end to end. The sender shown is the member's username, never the
//   summary's From; there are no sender checks.
// - Anything else: shown as unverified, with no From and no checks.

use crate::member::signed_part;
use crate::sealed::{open, Error, Id, Key, Sealed};
use crate::summary::{hold_signed, Checks, Envelope, Proof, Summary};
use ed25519_dalek::{Signature, VerifyingKey};

pub struct Me<'a> {
    // the mail key the message was sealed to (keys::mail_public of its generation)
    pub public: Key,
    // the member's usernames, old ones included, and aliases
    pub addresses: &'a [String],
    // the mail Worker's keys
    pub hold_keys: &'a [Key],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Outside,
    Member(Key),
    Unverified,
}

#[derive(Clone, Debug)]
pub struct Opened {
    pub id: Id,
    pub summary: Summary,
    pub origin: Origin,
    // of one that is unverified: the member whose device it says signed it, and
    // that device, when its signature is sound. The names table asked did not
    // list the device for them, which a newer one may
    pub claimed: Option<(Key, Key)>,
    pub raw: Vec<u8>,
}

impl Opened {
    // Reply works only for mail from members; elsewhere it is greyed out with NO_REPLY
    pub fn can_reply(&self) -> bool {
        matches!(self.origin, Origin::Member(_))
    }
}

fn verify(key: &Key, message: &[u8], sig: &[u8; 64]) -> bool {
    VerifyingKey::from_bytes(key)
        .and_then(|k| k.verify_strict(message, &Signature::from_bytes(sig)))
        .is_ok()
}

pub fn open_mail(
    secret: &Key,
    sealed: &Sealed,
    me: &Me,
    devices_of: impl Fn(&Key) -> Vec<Key>,
) -> Result<Opened, Error> {
    let (envelope, raw) = open(secret, sealed)?;
    let envelope = Envelope::decode(&envelope)?;
    let id = sealed.head.id;
    let mut summary = Summary::decode(&envelope.json).unwrap_or_default();
    let addressed = me.addresses.iter().any(|a| a == &summary.to);
    let mut claimed = None;
    let origin = match envelope.proof {
        Proof::Hold { key, sig }
            if me.hold_keys.contains(&key)
                && addressed
                && verify(&key, &hold_signed(&id, &me.public, &envelope.json), &sig) =>
        {
            Origin::Outside
        }
        Proof::Member {
            account,
            device,
            sig,
        } if addressed
            && verify(
                &device,
                &signed_part(&id, &account, &me.public, &summary.to, &envelope.json, &raw),
                &sig,
            ) =>
        {
            if devices_of(&account).contains(&device) {
                Origin::Member(account)
            } else {
                claimed = Some((account, device));
                Origin::Unverified
            }
        }
        _ => Origin::Unverified,
    };
    if origin != Origin::Outside {
        summary.checks = Checks::default();
        summary.from = String::new();
        summary.from_address = String::new();
        summary.sender = String::new();
    }
    summary.size = raw.len() as u64;
    Ok(Opened {
        id,
        summary,
        origin,
        claimed,
        raw,
    })
}
