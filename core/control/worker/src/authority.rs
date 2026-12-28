//! Fresh, purpose-bound admission. No host report is an ownership proof.
use crate::admin::refuse;
use crate::{
    protocol::AttemptResult,
    scheduler::{JobScope, State},
    wire::digest,
};
use commonty_accounts_worker::service::State as Accounts;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub fn key(value: &str) -> Result<[u8; 32], String> {
    if !crate::protocol::reference(value) {
        return Err("noncanonical key encoding".into());
    }
    hex::decode(value)
        .map_err(|_| "invalid key encoding")?
        .try_into()
        .map_err(|_| "invalid key length".into())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientRequest {
    pub subject: String,
    pub nonce: String,
    pub expires: u64,
    pub operation: String,
    pub payload: String,
    pub signature: String,
}
impl ClientRequest {
    pub fn bytes(&self, fleet: &str) -> Result<Vec<u8>, String> {
        if self.payload.len() > 32768 || self.operation.len() > 32 {
            return Err("request bounds".into());
        }
        let mut bytes = b"commonty-control/client/v2\0".to_vec();
        for field in [
            fleet,
            &self.subject,
            &self.nonce,
            &self.operation,
            &self.payload,
        ] {
            bytes.extend_from_slice(&(field.len() as u64).to_be_bytes());
            bytes.extend_from_slice(field.as_bytes());
        }
        bytes.extend_from_slice(&self.expires.to_be_bytes());
        Ok(bytes)
    }
    pub fn verify(&self, fleet: &str, now: u64) -> Result<(), String> {
        // a request stands 30 seconds; the sender's clock may run a little
        // ahead (a box just booted, before its clock is synchronised)
        if self.expires <= now || self.expires > now.saturating_add(30 + crate::wire::CLOCK_SKEW) {
            return Err("expired request".into());
        }
        let sig =
            Signature::from_slice(&hex::decode(&self.signature).map_err(|_| "signature encoding")?)
                .map_err(|_| "signature length")?;
        VerifyingKey::from_bytes(&key(&self.subject)?)
            .map_err(|_| "subject key")?
            .verify_strict(&self.bytes(fleet)?, &sig)
            .map_err(|_| "request signature".into())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Challenge {
    pub subject: String,
    pub nonce: String,
    pub expires: u64,
    /// the network the request came from (glue.rs, observed_source): in
    /// memory only, never saved
    #[serde(skip)]
    pub source: String,
}
/// Challenges waiting at once, from one network source and in all: they are
/// free to ask for, so they are capped before they can crowd the state.
pub const CHALLENGES_PER_SOURCE: usize = 8;
pub const CHALLENGES_MAX: usize = 1024;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Challenges {
    pub counter: u64,
    pub pending: BTreeMap<String, Challenge>,
}
impl Challenges {
    /// Signature-derived nonce is unpredictable without the controller secret.
    /// Issuance requires a valid client signature and is bounded globally.
    pub fn issue(
        &mut self,
        subject: &str,
        fleet: &str,
        source: &str,
        now: u64,
        signer: &SigningKey,
    ) -> Result<Challenge, String> {
        key(subject)?;
        self.pending.retain(|_, c| c.expires > now);
        if source.is_empty()
            // one read back from saved state has no source (it is never
            // saved): it counts against every source until it expires, so
            // the cap holds across a reload
            || self.pending.values().filter(|c| c.source == source || c.source.is_empty()).count() >= CHALLENGES_PER_SOURCE
            || self.pending.len() >= CHALLENGES_MAX
        {
            return Err(refuse(429, "slow-down", "too many requests from this network at once; try again in 30 s"));
        }
        self.counter = self
            .counter
            .checked_add(1)
            .ok_or("challenge sequence exhausted")?;
        let bytes = format!(
            "commonty-control/challenge/v2\0{fleet}:{subject}:{}:{now}",
            self.counter
        );
        let nonce = digest(&signer.sign(bytes.as_bytes()).to_bytes());
        let challenge = Challenge {
            subject: subject.into(),
            nonce: nonce.clone(),
            expires: now.saturating_add(30),
            source: source.into(),
        };
        self.pending.insert(nonce, challenge.clone());
        Ok(challenge)
    }
    pub fn consume(&mut self, subject: &str, nonce: &str, now: u64) -> Result<(), String> {
        let challenge = self
            .pending
            .get(nonce)
            .ok_or_else(|| refuse(409, "challenge-spent", "unknown or consumed challenge; ask again"))?;
        if challenge.subject != subject || challenge.expires <= now {
            return Err(refuse(409, "challenge-spent", "the challenge is another's or has run out; ask again"));
        }
        self.pending.remove(nonce);
        Ok(())
    }
}

/// The grant every public job's targets carry: any box may run a public job
/// that holds no secret (docs/design/ci.md, Where jobs run).
pub fn public_grant() -> String {
    digest(b"commonty public CI on any box v1")
}

/// How long a submission's check against the names log stays good for
/// placement; a retry after that needs the client to renew it.
pub const SCOPE_SECONDS: u64 = 15 * 60;

/// A public job's scope: the device that signed the request speaks for
/// `account` in the replayed names log and the account may start jobs (a
/// banned account may not); every active box is a target.
pub fn scope(
    state: &State,
    accounts: &Accounts,
    account: &str,
    device: &str,
    digest: &str,
    budget: u64,
    now: u64,
) -> Result<JobScope, String> {
    member(accounts, account, device, commonty_accounts_core::policy::Purpose::JobSubmit, now)?;
    let grant = public_grant();
    let mut targets = BTreeMap::new();
    let mut target_grants = BTreeMap::new();
    for node in state.nodes.values().filter(|n| n.lifecycle == crate::scheduler::Lifecycle::Active) {
        targets.insert(node.id, node.epoch);
        target_grants.insert(node.id, grant.clone());
    }
    Ok(JobScope {
        submission: digest.into(),
        targets,
        target_grants,
        expires: now.saturating_add(SCOPE_SECONDS),
        resource_targets: Default::default(),
        budget_minutes: budget,
        grants: vec![grant],
        effect: crate::protocol::EffectClass::Unknown,
        result_key: device.into(),
        account: account.into(),
    })
}

/// `device` speaks for `account` in the replayed log, and the account's
/// policy allows `purpose` (the request itself was signed by `device`).
pub fn member(
    accounts: &Accounts,
    account: &str,
    device: &str,
    purpose: commonty_accounts_core::policy::Purpose,
    now: u64,
) -> Result<(), String> {
    member_asks(accounts, account, device, purpose, false, now)
}

/// The same for a request (`open`: `asks`)
pub fn member_asks(
    accounts: &Accounts,
    account: &str,
    device: &str,
    purpose: commonty_accounts_core::policy::Purpose,
    open: bool,
    now: u64,
) -> Result<(), String> {
    let (account, device) = (key(account)?, key(device)?);
    if !accounts.access(&account, purpose, now) {
        return Err("this account may not do that".into());
    }
    asks(accounts, &account, &device, open)
}

/// The same for what a device began earlier and a box now carries out (a
/// running job's grant, oidc.rs): it goes on while the device still speaks
/// for the account, its removal asked meanwhile or not
pub fn began(
    accounts: &Accounts,
    account: &str,
    device: &str,
    purpose: commonty_accounts_core::policy::Purpose,
    now: u64,
) -> Result<(), String> {
    let (account, device) = (key(account)?, key(device)?);
    if !accounts.access(&account, purpose, now) {
        return Err("this account may not do that".into());
    }
    speaks(accounts, &account, &device)
}

fn speaks(accounts: &Accounts, account: &[u8; 32], device: &[u8; 32]) -> Result<(), String> {
    if !commonty_accounts_core::signin::speaker_ok(&accounts.signin, &accounts.names, account, device) {
        return Err("signing device does not speak for this account".into());
    }
    Ok(())
}

/// What a device whose removal waits is told
pub const REMOVING: &str = "This device is being removed. Until that is decided it can list and stop what runs, nothing else. To keep it, decide the removal with your recovery key (Settings, Removals waiting).";

/// What a device may still ask while its removal waits: to see what the
/// account has and to stop it (accounts.md, Who may do what). Every operation
/// has its place here by name, some by what they are to do; one that is not
/// named is not open. A member winding down (`Purpose::ReadExisting`) may
/// more: delete, restore, take back.
pub fn stays_open(operation: &str, payload: &str) -> bool {
    let read = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap_or_default();
    match operation {
        // lists and states
        "computers" | "games" | "image-builds" | "box-status" | "job-status" | "job-placed" | "inspect" | "inspect-effect"
        | "target" | "runner-owner" | "git-placement" | "ticket-pending" | "pin-unowned"
        | "site-domains" => true,
        // an end to what runs
        "job-stop" | "cancel" | "oidc-end" => true,
        "computer-change" | "game-change" => read(payload)["do"] == "stop",
        "box-owner" => read(payload)["body"].as_str().is_some_and(|body| read(body)["change"] == "pause"),
        _ => false,
    }
}

/// What a device that was removed is told
pub const REMOVED: &str = "This device was removed from its account. Set it up again to use it.";

/// `device` speaks for `account` in the replayed log, and no removal of it
/// waits. Every place that takes a person's device asks here, and nowhere
/// else reads the sign-in list (tests/devices.rs).
pub fn current(accounts: &Accounts, account: &[u8; 32], device: &[u8; 32]) -> Result<(), String> {
    asks(accounts, account, device, false)
}

/// The same for a request: `open`, one that stays open while its removal waits
pub fn asks(accounts: &Accounts, account: &[u8; 32], device: &[u8; 32], open: bool) -> Result<(), String> {
    use commonty_accounts_core::signin;
    speaks(accounts, account, device)?;
    if open {
        return Ok(());
    }
    signin::may_in(&accounts.signin, account, &[], device, signin::Power::Grant).map_err(|_| REMOVING.into())
}

/// The account `device` speaks for now, allowed `purpose` (`open`: `asks`)
pub fn account_of(accounts: &Accounts, device: &[u8; 32], purpose: commonty_accounts_core::policy::Purpose, open: bool, now: u64) -> Option<[u8; 32]> {
    let w = accounts.signin.accounts.iter().find(|w| commonty_accounts_core::signin::speaks(w, device))?;
    (accounts.access(&w.account, purpose, now) && asks(accounts, &w.account, device, open).is_ok()).then_some(w.account)
}

/// The key an account's storage goes by
pub fn storage_of(accounts: &Accounts, account: &[u8; 32]) -> Result<[u8; 32], String> {
    accounts.signin.accounts.iter().find(|w| w.account == *account).map(|w| w.storage).ok_or_else(|| "no such account".into())
}

/// Before any request by `device` is read: refused in words once it is
/// removed, and while its removal waits unless the request stays `open`. A
/// key of no account (a box, an owner's per-box key) passes.
pub fn not_removed(accounts: &Accounts, device: &[u8; 32], open: bool) -> Result<(), String> {
    use commonty_accounts_core::signin;
    for w in &accounts.signin.accounts {
        if w.removed.contains(device) {
            return Err(crate::admin::refuse(403, "device-removed", REMOVED));
        }
        if !open && signin::pending_since(&w.pending, device).is_some() {
            return Err(crate::admin::refuse(403, "being-removed", REMOVING));
        }
    }
    Ok(())
}

/// The device that sent a job asks about it, or cancels it: only while it
/// speaks for the job's own account, its removal asked or not (`stays_open`),
/// and never with the names log away. What its account may still submit is not asked: a member winding
/// down reads and cancels what they have.
pub fn own_job(accounts: Option<(&Accounts, u64)>, state: &State, job: &str, device: &str) -> Result<(), String> {
    use crate::admin::refuse;
    let (accounts, _) = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
    let job = state.jobs.get(job).filter(|j| j.scope.result_key == device).ok_or("not this job's subject")?;
    asks(accounts, &key(&job.scope.account)?, &key(device)?, true).map_err(|e| refuse(403, "not-speaker", &e))
}

pub fn approval_scope(result: &AttemptResult) -> Result<String, String> {
    Ok(digest(&result.verification_bytes()?))
}

#[cfg(test)]
mod source_tests {
    use super::*;

    // a challenge's source is never saved; read back, it counts against
    // every source until it expires, so the per-source cap fails closed
    #[test]
    fn the_per_source_cap_holds_across_a_reload() {
        let signer = SigningKey::from_bytes(&[1; 32]);
        let subject = hex::encode(SigningKey::from_bytes(&[2; 32]).verifying_key().to_bytes());
        let mut c = Challenges::default();
        for _ in 0..CHALLENGES_PER_SOURCE {
            c.issue(&subject, "fleet", "a", 100, &signer).unwrap();
        }
        assert!(c.issue(&subject, "fleet", "a", 100, &signer).is_err());
        let saved = serde_json::to_string(&c).unwrap();
        assert!(!saved.contains("\"source\""), "a source saved");
        let mut back: Challenges = serde_json::from_str(&saved).unwrap();
        assert!(back.issue(&subject, "fleet", "a", 100, &signer).is_err(), "the cap opened after a reload");
        assert!(back.issue(&subject, "fleet", "b", 100, &signer).is_err(), "read back, they count for every source");
        // once they expire, the cap is as before
        assert!(back.issue(&subject, "fleet", "a", 200, &signer).is_ok());
    }
}
