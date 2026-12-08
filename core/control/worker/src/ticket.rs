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
    pub signature: String,
}

impl Ticket {
    pub fn bytes(&self) -> Vec<u8> {
        let mut b = b"commonty-control/claim-ticket/v1\0".to_vec();
        for f in [&self.fleet, &self.account, &self.device, &self.id] {
            b.extend_from_slice(&(f.len() as u64).to_be_bytes());
            b.extend_from_slice(f.as_bytes());
        }
        b.extend_from_slice(&self.expires.to_be_bytes());
        b
    }
    /// The ticket's own signature by the device it names, for this fleet
    pub fn signed(&self, fleet: &str) -> bool {
        self.fleet == fleet
            && crate::protocol::reference(&self.id)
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
}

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
}
