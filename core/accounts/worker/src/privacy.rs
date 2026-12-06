//! Named, prepublished device privacy credentials in the checked accounts log.
//! Enrollment uses their full canonical current roster without a named session.
use crate::{ownership::{self, Knowledge, Member}, service::{Failure, State}};
use commonty_accounts_core::{log::Key, policy::Purpose, signin};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
pub struct Entry { pub signer: Key, pub seq: u64, pub key: Key, pub recipient: Key, pub proof: Knowledge }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Credential { pub account: Key, pub way: Key, pub key: Key, pub recipient: Key, pub seq: u64 }

pub fn possession_bytes(fleet: &Key, entry: &Entry, by: &Key) -> Vec<u8> {
    let mut b = b"commonty device privacy registration v1\0".to_vec();
    for k in [fleet, &entry.signer, by, &entry.key, &entry.recipient] { b.extend_from_slice(k); }
    b.extend_from_slice(&entry.seq.to_be_bytes()); b
}

impl State {
    pub fn privacy_roster(&self) -> Vec<Member> {
        let mut out: Vec<_> = self.privacy.iter().filter(|c| self.privacy_current(c))
            .filter(|c| self.access(&c.account, Purpose::FleetParticipation, 0))
            .map(|c| Member { account: c.account, device: c.key }).collect();
        out.sort_by_key(|m| m.device); out
    }

    pub fn privacy_current(&self, c: &Credential) -> bool {
        signin::find(&self.signin, &c.account).is_some_and(|i|
            self.signin.accounts[i].ways.iter().any(|w| w.key == c.way && w.kind == signin::DEVICE))
            && signin::speaker_ok(&self.signin, &self.names, &c.account, &c.way)
            && signin::may_in(&self.signin, &c.account, &[], &c.way, signin::Power::Grant).is_ok()
    }

    pub(crate) fn register_privacy(&mut self, entry: &Entry, by: &Key) -> Result<(), Failure> {
        let c = Credential { account: entry.signer, way: *by, key: entry.key, recipient: entry.recipient, seq: entry.seq };
        if !self.privacy_current(&c) { return Err(Failure::Access("privacy registration requires a current device".into())); }
        let old = self.privacy.iter().position(|c| c.way == *by);
        let next = old.map_or(Some(1), |i| self.privacy[i].seq.checked_add(1));
        if next != Some(entry.seq) { return Err(Failure::Access("privacy registration revision".into())); }
        if self.privacy.iter().any(|c| c.way != *by && (c.key == entry.key || c.recipient == entry.recipient)) {
            return Err(Failure::Access("privacy credential already registered".into()));
        }
        // Curve validation happens in the proof verifier. All-zero recipient
        // keys are refused here; sealed-box grant validation checks small-order
        // recipient keys and the recipient proves it can open its grant.
        if entry.recipient == [0; 32] { return Err(Failure::Access("empty recipient key".into())); }
        match old { Some(i) => self.privacy[i] = c, None => self.privacy.push(c) }
        Ok(())
    }
}

pub fn verify(fleet: &Key, e: &Entry, by: &Key) -> bool {
    ownership::verify_possession(&e.key, &possession_bytes(fleet, e, by), &e.proof).is_ok()
}
