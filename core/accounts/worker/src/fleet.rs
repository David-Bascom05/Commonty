//! Bounded fleet authorization envelopes. Ownership enrollment is verified at
//! the users authority; controllers receive scoped box epochs, never owner IDs.
//! The authority's ordering/time/freshness is a Cloudflare trust assumption.
//! Admin commands additionally require a current client signature; a receipt
//! alone is never an admin command or an OS release signature.

use crate::service::State;
use commonty_accounts_core::{log::Key, signin};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const AUTHORIZATION_MAX: usize = 16 * 1024;
pub const TARGETS_MAX: usize = 32;
pub const FRESH_SECONDS: u64 = 30;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub fleet: Key,
    pub count: u64,
    pub head: Key,
    pub issued_at: u64,
    pub expires_at: u64,
    pub nonce: Key,
    pub signature: String,
}

pub fn checkpoint_bytes(c: &Checkpoint) -> Vec<u8> {
    let mut b = b"commonty current accounts checkpoint v1\0".to_vec();
    b.extend_from_slice(&c.fleet); b.extend_from_slice(&c.count.to_be_bytes()); b.extend_from_slice(&c.head);
    b.extend_from_slice(&c.issued_at.to_be_bytes()); b.extend_from_slice(&c.expires_at.to_be_bytes()); b.extend_from_slice(&c.nonce); b
}

/// A controller maintains this checked prefix and persists count/head floors.
/// Pages may arrive from any transport; each entry's client signature and
/// rules are checked. Only `finish` makes the snapshot current for an action.
pub struct AuthorityCache {
    fleet: Key,
    admins: Vec<String>,
    names_key: Key,
    state: State,
    count: u64,
    head: Key,
    pin: Option<(u64, Key)>,
}

impl AuthorityCache {
    pub fn new(fleet: Key, admins: Vec<String>, names_key: Key) -> Self {
        Self { fleet, admins, names_key, state: State::new(fleet), count: 0, head: [0; 32], pin: None }
    }
    pub fn count(&self) -> u64 { self.count }
    pub fn pin(&mut self, count: u64, head: Key) -> Result<(), String> {
        if self.count != 0 || (count == 0 && head != [0; 32]) { return Err("set the persisted accounts pin before replay".into()); }
        self.pin = Some((count, head)); Ok(())
    }
    pub fn append(&mut self, records: &[crate::wire::Record]) -> Result<(), String> {
        let mut state = self.state.clone(); let mut head = self.head;
        crate::service::check_more(self.fleet, &self.admins, &mut state, &mut head, self.count, records).map_err(|e| e.message())?;
        if let Some((count, expected)) = self.pin {
            if count > self.count && count <= self.count.saturating_add(records.len() as u64) {
                let at = usize::try_from(count - self.count - 1).map_err(|_| "accounts pin index")?;
                if records[at].hash != hex::encode(expected) { return Err("accounts history changed before its persisted pin".into()); }
            }
        }
        self.count = self.count.checked_add(records.len() as u64).ok_or("accounts log count overflow")?;
        self.state = state; self.head = head; Ok(())
    }
    pub fn finish(&self, c: &Checkpoint, nonce: &Key, now: u64, floor: u64) -> Result<&State, String> {
        if c.fleet != self.fleet || c.nonce != *nonce || c.count != self.count || c.head != self.head || c.count < floor || self.pin.is_some_and(|(count, _)| c.count < count) ||
            !fresh(c.issued_at, c.expires_at, now) { return Err("accounts checkpoint is stale or does not bind this checked prefix".into()); }
        signature(&self.names_key, &checkpoint_bytes(c), &c.signature)?;
        Ok(&self.state)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub box_key: Key,
    pub epoch: u64,
    pub grant_digest: Key,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quota {
    pub bucket: Key,
    pub period: u64,
    pub limit_minutes: u64,
    pub reserved_minutes: u64,
    pub owner_only: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authorization {
    pub fleet: Key,
    pub subject: Key,
    // Hash of the exact job/effect/resources request, including its id.
    pub scope: Key,
    pub targets: Vec<Target>,
    pub policy_revision: u64,
    pub issued_at: u64,
    pub expires_at: u64,
    // Fresh challenge chosen by the consuming controller, never the subject.
    pub nonce: Key,
    pub quota: Option<Quota>,
    pub signature: String,
}

pub fn authorization_bytes(a: &Authorization) -> Vec<u8> {
    let mut b = b"commonty fleet scoped authorization v1\0".to_vec();
    b.extend_from_slice(&a.fleet);
    b.extend_from_slice(&a.subject);
    b.extend_from_slice(&a.scope);
    b.extend_from_slice(&(a.targets.len() as u64).to_be_bytes());
    for t in &a.targets {
        b.extend_from_slice(&t.box_key);
        b.extend_from_slice(&t.epoch.to_be_bytes());
        b.extend_from_slice(&t.grant_digest);
    }
    b.extend_from_slice(&a.policy_revision.to_be_bytes());
    b.extend_from_slice(&a.issued_at.to_be_bytes());
    b.extend_from_slice(&a.expires_at.to_be_bytes());
    b.extend_from_slice(&a.nonce);
    match &a.quota {
        None => b.push(0),
        Some(q) => {
            b.push(1); b.extend_from_slice(&q.bucket);
            for n in [q.period, q.limit_minutes, q.reserved_minutes] { b.extend_from_slice(&n.to_be_bytes()); }
            b.push(u8::from(q.owner_only));
        }
    }
    b
}

fn signature(key: &Key, bytes: &[u8], sig: &str) -> Result<(), String> {
    let raw = hex::decode(sig).map_err(|_| "invalid signature encoding")?;
    let sig = Signature::from_slice(&raw).map_err(|_| "invalid signature size")?;
    VerifyingKey::from_bytes(key).map_err(|_| "invalid signing key")?
        .verify_strict(bytes, &sig).map_err(|_| "invalid signature".into())
}

fn fresh(issued: u64, expires: u64, now: u64) -> bool {
    issued <= now && now < expires && expires.checked_sub(issued).is_some_and(|n| n <= FRESH_SECONDS)
}

/// The caller consumes the challenge once and persists its revision floor.
/// Retaining an old receipt is not evidence that a box is still eligible.
#[allow(clippy::too_many_arguments)]
pub fn verify_authorization(
    a: &Authorization, authority_key: &Key, fleet: &Key, subject: &Key,
    scope: &Key, nonce: &Key, now: u64, minimum_revision: u64,
) -> Result<Vec<Target>, String> {
    if a.fleet != *fleet || a.subject != *subject || a.scope != *scope || a.nonce != *nonce {
        return Err("authorization belongs to another request".into());
    }
    if !fresh(a.issued_at, a.expires_at, now) || a.policy_revision < minimum_revision {
        return Err("authorization is stale".into());
    }
    if a.targets.is_empty() || a.targets.len() > TARGETS_MAX ||
        serde_json::to_vec(a).map_err(|_| "invalid authorization")?.len() > AUTHORIZATION_MAX {
        return Err("authorization exceeds the bounded target envelope".into());
    }
    // Canonical sorted targets: duplicates cannot count as independent boxes.
    if a.targets.windows(2).any(|w| w[0].box_key >= w[1].box_key) {
        return Err("authorization targets are not unique and sorted".into());
    }
    signature(authority_key, &authorization_bytes(a), &a.signature)?;
    Ok(a.targets.clone())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminCommand {
    pub fleet: Key,
    pub account: Key,
    pub by: Key,
    pub names_count: u64,
    pub sequence: u64,
    pub issued_at: u64,
    pub expires_at: u64,
    pub scope: Key,
    pub signature: String,
}

pub fn admin_bytes(a: &AdminCommand) -> Vec<u8> {
    let mut b = b"commonty fleet current admin v1\0".to_vec();
    for k in [&a.fleet, &a.account, &a.by, &a.scope] { b.extend_from_slice(k); }
    for n in [a.names_count, a.sequence, a.issued_at, a.expires_at] { b.extend_from_slice(&n.to_be_bytes()); }
    b
}

/// `state` must come from the complete signature-checked current accounts log
/// with a fresh challenge-bound ordering checkpoint, not a caller's snapshot.
/// Successful acceptance atomically stores the new per-admin sequence floor.
#[allow(clippy::too_many_arguments)]
pub fn verify_admin(
    state: &State, a: &AdminCommand, fleet: &Key, checked_count: u64,
    scope: &Key, now: u64, last_sequence: u64,
) -> Result<(), String> {
    if a.fleet != *fleet || a.scope != *scope || a.names_count != checked_count || a.sequence <= last_sequence ||
        !fresh(a.issued_at, a.expires_at, now) { return Err("admin order is stale or for another action".into()); }
    if !state.current_admin(&a.account) { return Err("signer is not a current admin".into()); }
    if !signin::speaker_ok(&state.signin, &state.names, &a.account, &a.by) {
        return Err("signing key does not speak for this admin".into());
    }
    signin::may_in(&state.signin, &a.account, &[], &a.by, signin::Power::Grant)
        .map_err(|_| "admin signing credential is no longer authorized")?;
    signature(&a.by, &admin_bytes(a), &a.signature)
}

/// A current admin may attest contextual owner distinctness after opening both
/// moderation records locally. This digest neither identifies owners nor
/// grants repository writes. Consumers verify `AdminCommand` over this scope.
pub fn distinct_scope(fleet: &Key, a: &Target, b: &Target, result_digest: &Key) -> Result<Key, String> {
    use sha2::{Digest, Sha256};
    if a.box_key >= b.box_key { return Err("distinctness targets must be sorted and different".into()); }
    let mut h = Sha256::new();
    h.update(b"commonty distinct owners for result v1\0");
    h.update(fleet);
    for t in [a, b] { h.update(t.box_key); h.update(t.epoch.to_be_bytes()); h.update(t.grant_digest); }
    h.update(result_digest);
    Ok(h.finalize().into())
}
