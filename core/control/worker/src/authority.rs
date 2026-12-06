//! Fresh, purpose-bound admission. No host report is an ownership proof.
use crate::{
    protocol::{AttemptResult, JobSubmission},
    scheduler::{JobScope, State},
    wire::digest,
};
use commonty_accounts_worker::fleet::{Authorization, verify_authorization};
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
        if self.expires <= now || self.expires > now.saturating_add(30) {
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
}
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
        now: u64,
        signer: &SigningKey,
    ) -> Result<Challenge, String> {
        key(subject)?;
        self.pending.retain(|_, c| c.expires > now);
        if self.pending.len() >= 4096 {
            return Err("challenge capacity; retry later".into());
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
        };
        self.pending.insert(nonce, challenge.clone());
        Ok(challenge)
    }
    pub fn consume(&mut self, subject: &str, nonce: &str, now: u64) -> Result<(), String> {
        let challenge = self
            .pending
            .get(nonce)
            .ok_or("unknown or consumed challenge")?;
        if challenge.subject != subject || challenge.expires <= now {
            return Err("challenge scope or expiry".into());
        }
        self.pending.remove(nonce);
        Ok(())
    }
}

/// Caller commits challenge consumption, revision, quota and job together.
#[allow(clippy::too_many_arguments)]
pub fn scope(
    state: &State,
    proof: &Authorization,
    authority: &str,
    fleet: &str,
    subject: &str,
    nonce: &str,
    digest: &str,
    now: u64,
) -> Result<JobScope, String> {
    let targets = verify_authorization(
        proof,
        &key(authority)?,
        &key(fleet)?,
        &key(subject)?,
        &key(digest)?,
        &key(nonce)?,
        now,
        state.authority_revision,
    )?;
    let mut boxes = BTreeMap::new();
    let mut grants = Vec::new();
    let mut target_grants = BTreeMap::new();
    for target in targets {
        let target_key = hex::encode(target.box_key);
        // Unknown admitted identity is not silently converted to an eligible
        // target. Queueing an empty eligible set is allowed by the engine.
        if let Some(node) = state.nodes.values().find(|n| {
            n.key == target_key
                && n.epoch == target.epoch
                && n.lifecycle == crate::scheduler::Lifecycle::Active
        }) {
            boxes.insert(node.id, node.epoch);
            target_grants.insert(node.id, hex::encode(target.grant_digest));
        }
        grants.push(hex::encode(target.grant_digest));
    }
    Ok(JobScope {
        submission: digest.into(),
        targets: boxes,
        target_grants,
        expires: proof.expires_at,
        resource_targets: Default::default(),
        budget_minutes: proof.quota.as_ref().map_or(0, |q| q.reserved_minutes),
        grants,
        effect: crate::protocol::EffectClass::Unknown,
        result_key: subject.into(),
    })
}

pub fn submission_proof(submission: &JobSubmission) -> Result<Authorization, String> {
    serde_json::from_slice(&submission.authorization)
        .map_err(|_| "invalid authorization envelope".into())
}
pub fn approval_scope(result: &AttemptResult) -> Result<String, String> {
    Ok(digest(&result.verification_bytes()?))
}
