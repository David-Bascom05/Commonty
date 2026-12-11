//! Claim by stick (docs/design/os.md, Joining): the member's app signs a
//! claim ticket with one of the account's devices (account, device, ticket
//! id, expiry of a few days) and puts it on the install stick. The box
//! installed from it offers the ticket over its own outward connection; the
//! controller checks it against the names log and holds the claim for that
//! device, by ticket id. The member's app, unlocked, completes it: an
//! ownership record sealed to every current admin and a key made for the box,
//! as for a box added by its code. No screen, no code, no admin.
//!
//! A ticket is used once: offered by one box, completed once, never offered
//! again. Only the device it names completes it, for the account it names.
//! The controller keeps a pending claim (ticket id, box, device, ticket
//! digest) until the ticket expires, and the account not at all.
use crate::{authority::key, wire::digest};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The longest a ticket may stand
pub const MOST_SECONDS: u64 = 7 * 24 * 60 * 60;
/// Claims waiting at once
pub const MOST_PENDING: usize = 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    pub fleet: String,
    pub account: String,
    pub device: String,
    pub id: String,
    pub expires: u64,
    /// sha256 of the one-time secret the stick carries beside the ticket:
    /// a box offering the ticket shows the secret
    pub secret: String,
    /// the box's key, when the member's device saw it at install: only that
    /// box may offer the ticket
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound: Option<String>,
    pub signature: String,
}

/// What the stick carries, and a box offers: the signed ticket and its secret
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub ticket: Ticket,
    pub secret: String,
}

impl Ticket {
    pub fn bytes(&self) -> Vec<u8> {
        let mut b = b"commonty-control/claim-ticket/v2\0".to_vec();
        let bound = self.bound.clone().unwrap_or_default();
        for f in [&self.fleet, &self.account, &self.device, &self.id, &self.secret, &bound] {
            b.extend_from_slice(&(f.len() as u64).to_be_bytes());
            b.extend_from_slice(f.as_bytes());
        }
        b.extend_from_slice(&self.expires.to_be_bytes());
        b
    }
    /// The box holds the stick's secret, and is the box the ticket is bound
    /// to when it is bound
    pub fn held_by(&self, box_key: &str, secret: &str) -> bool {
        crate::protocol::reference(secret)
            && digest(secret.as_bytes()) == self.secret
            && self.bound.as_deref().is_none_or(|b| b == box_key)
    }
    /// The ticket's own signature by the device it names, for this fleet
    pub fn signed(&self, fleet: &str) -> bool {
        self.fleet == fleet
            && crate::protocol::reference(&self.id)
            && crate::protocol::reference(&self.secret)
            && self.bound.as_deref().is_none_or(|b| key(b).is_ok())
            && key(&self.account).is_ok()
            && key(&self.device).is_ok_and(|d| {
                hex::decode(&self.signature)
                    .ok()
                    .and_then(|s| Signature::from_slice(&s).ok())
                    .is_some_and(|sig| {
                        VerifyingKey::from_bytes(&d).is_ok_and(|k| k.verify_strict(&self.bytes(), &sig).is_ok())
                    })
            })
    }
    pub fn digest(&self) -> String {
        digest(&self.bytes())
    }
}

/// A claim the controller holds for the device a ticket names
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Pending {
    pub box_key: String,
    pub device: String,
    pub digest: String,
    pub expires: u64,
    /// completed: the ticket is spent, kept until it expires so it is never
    /// offered again
    pub used: bool,
    /// the ticket named the box it was installed on (the device saw its key)
    #[serde(default)]
    pub bound: bool,
    /// a tag of the ticket's account only this controller can make (as
    /// beside joined boxes): one member's waiting tickets are counted
    /// together, and the account itself is not kept
    #[serde(default)]
    pub account_tag: String,
}

/// Waiting tickets one device may hold, beside its account's allowance
pub const PER_DEVICE: usize = 4;

/// By ticket id
pub type Tickets = BTreeMap<String, Pending>;

/// The app completes a claim with the ticket it signed, and the box's
/// ownership as for a code
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Completion {
    pub ticket: Ticket,
    pub box_key: String,
    pub owner_key: String,
    pub record: commonty_accounts_worker::ownership::Record,
    pub sealed: Vec<commonty_accounts_worker::ownership::Sealed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_box: Option<String>,
}
