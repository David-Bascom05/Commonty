//! Reading the public names log from outside the users Worker. The control
//! Worker replays the signed log itself (pages from GET /v1/log), checking
//! every entry's signature and rules, and keeps a count/head pin so the log
//! cannot be rolled back under it. Admin commands are checked against that
//! replayed state, never against a role string in a request.

use crate::service::State;
use commonty_accounts_core::{log::Key, signin};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const FRESH_SECONDS: u64 = 30;

/// A checked prefix of the public names log. Pages may come from any
/// transport: each entry's client signature and rules are checked here.
#[derive(Clone)]
pub struct AuthorityCache {
    fleet: Key,
    admins: Vec<String>,
    state: State,
    count: u64,
    head: Key,
    pin: Option<(u64, Key)>,
}

impl AuthorityCache {
    pub fn new(fleet: Key, admins: Vec<String>) -> Self {
        Self { fleet, admins, state: State::new(fleet), count: 0, head: [0; 32], pin: None }
    }
    pub fn count(&self) -> u64 { self.count }
    pub fn head(&self) -> Key { self.head }
    pub fn state(&self) -> &State { &self.state }
    /// The persisted count/head of an earlier replay: a later replay must
    /// pass through the same entry there, so history cannot be rewritten.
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
    /// The replayed state, once the replay has reached the persisted pin.
    pub fn current(&self) -> Result<&State, String> {
        if self.pin.is_some_and(|(count, _)| self.count < count) { return Err("accounts log is behind its persisted pin".into()); }
        Ok(&self.state)
    }
}

fn signature(key: &Key, bytes: &[u8], sig: &str) -> Result<(), String> {
    let raw = hex::decode(sig).map_err(|_| "invalid signature encoding")?;
    let sig = Signature::from_slice(&raw).map_err(|_| "invalid signature size")?;
    VerifyingKey::from_bytes(key).map_err(|_| "invalid signing key")?
        .verify_strict(bytes, &sig).map_err(|_| "invalid signature".into())
}

fn fresh(issued: u64, expires: u64, now: u64) -> bool {
    commonty_accounts_core::admission::fresh(issued, expires, now, FRESH_SECONDS)
}

/// One device of a current member, speaking for its account: the signature
/// is checked against the replayed log, and the account must be a member
/// whose policy allows `purpose` (a banned account is export-only).
pub fn verify_member(
    state: &State, account: &Key, device: &Key, bytes: &[u8], sig: &str,
    purpose: commonty_accounts_core::policy::Purpose, now: u64,
) -> Result<(), String> {
    if !state.access(account, purpose, now) { return Err("account may not do this".into()); }
    if !signin::speaker_ok(&state.signin, &state.names, account, device) {
        return Err("signing key does not speak for this account".into());
    }
    signin::may_in(&state.signin, account, &[], device, signin::Power::Use)
        .map_err(|_| "signing device is no longer authorized")?;
    signature(device, bytes, sig)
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

/// `state` must come from the complete signature-checked names log replayed
/// up to `checked_count`. Successful acceptance must atomically store the
/// new per-admin sequence floor.
#[allow(clippy::too_many_arguments)]
pub fn verify_admin(
    state: &State, a: &AdminCommand, fleet: &Key, checked_count: u64,
    scope: &Key, now: u64, last_sequence: u64,
) -> Result<(), String> {
    if a.fleet != *fleet || a.scope != *scope || a.names_count > checked_count || a.sequence <= last_sequence ||
        !fresh(a.issued_at, a.expires_at, now) { return Err("admin order is stale or for another action".into()); }
    if !state.current_admin(&a.account) { return Err("signer is not a current admin".into()); }
    if !signin::speaker_ok(&state.signin, &state.names, &a.account, &a.by) {
        return Err("signing key does not speak for this admin".into());
    }
    signin::may_in(&state.signin, &a.account, &[], &a.by, signin::Power::Grant)
        .map_err(|_| "admin signing credential is no longer authorized")?;
    signature(&a.by, &admin_bytes(a), &a.signature)
}
