//! Members' entitlements (control-plane.md, Requirement model; ci.md, Where
//! jobs run). A member confirms once that they hold a Windows licence of an
//! edition: an attestation one of their devices signs (account, kind,
//! edition, when), checked against the names log when given, with no admin
//! approval (David's decision: self-attestation). The controller keeps the
//! signed attestation itself, so it can be audited and the member can take
//! it back. It counts only while its device is still a current way of the
//! account and the account may submit jobs: every names-log advance drops
//! the ones that no longer check (Engine::accounts_changed). A job names the
//! reference, never a key, and only the account's own jobs may use it.
//! Placement adds the box's own licence and its one Windows slot
//! (scheduler.rs, satisfies).
use crate::protocol::Edition;
use commonty_accounts_core::{policy::Purpose, signin};
use commonty_accounts_worker::service::State as Accounts;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const KINDS: &[&str] = &["windows"];
pub const MOST: usize = 4096;
/// How far an attestation's time may be from the controller's when given
pub const FRESH: u64 = 300;

/// What a member's device signs and sends (`entitlement`)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Attestation {
    pub account: String,
    pub kind: String,
    pub edition: Edition,
    pub at: u64,
    pub device: String,
    pub signature: String,
}

/// The attestation as kept: auditable as it was signed
pub type Entitlement = Attestation;

impl Attestation {
    pub fn bytes(&self, fleet: &str) -> Vec<u8> {
        let mut b = b"commonty-control/entitlement/v1\0".to_vec();
        let edition = format!("{:?}", self.edition);
        for f in [fleet, &self.account, &self.kind, &edition] {
            b.extend_from_slice(&(f.len() as u64).to_be_bytes());
            b.extend_from_slice(f.as_bytes());
        }
        b.extend_from_slice(&self.at.to_be_bytes());
        b
    }
    /// Signed by its device, which is still a current way of the account
    /// with power to grant, and the account may submit jobs.
    pub fn check(&self, fleet: &str, accounts: &Accounts, now: u64) -> Result<(), String> {
        let account = crate::authority::key(&self.account)?;
        let device = crate::authority::key(&self.device)?;
        if !KINDS.contains(&self.kind.as_str()) {
            return Err("no such kind of entitlement".into());
        }
        let sig = Signature::from_slice(&hex::decode(&self.signature).map_err(|_| "attestation signature encoding")?)
            .map_err(|_| "attestation signature size")?;
        VerifyingKey::from_bytes(&device)
            .and_then(|k| k.verify_strict(&self.bytes(fleet), &sig))
            .map_err(|_| "the attestation is not signed by its device")?;
        if !signin::speaker_ok(&accounts.signin, &accounts.names, &account, &device)
            || signin::may_in(&accounts.signin, &account, &[], &device, signin::Power::Grant).is_err()
        {
            return Err("the attesting device is not a current way of the account".into());
        }
        if !accounts.access(&account, Purpose::JobSubmit, now) {
            return Err("the account may not submit jobs".into());
        }
        Ok(())
    }
}

/// An entitlement's reference: one per account and kind, so confirming
/// again replaces it
pub fn reference(fleet: &str, account: &str, kind: &str) -> String {
    crate::wire::digest(format!("commonty-control/entitlement/v1\0{fleet}\0{account}\0{kind}").as_bytes())
}

/// What a member's device sends to take an entitlement back
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revoke {
    pub account: String,
    pub kind: String,
}
