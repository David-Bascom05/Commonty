//! The Cloudflare artifact registry is an actual destination enforcing both
//! immutable operation keys and exact fences. It does not fence arbitrary APIs.
use crate::{
    authority::key,
    protocol::{reference, EffectClass},
    scheduler::State,
    wire::digest,
};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub const RECIPIENT: &str = "artifact-registry-v1";
pub fn operation_id(job: &str) -> String {
    digest(format!("commonty-artifact-manifest/v1/{job}").as_bytes())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub fleet: String,
    pub recipient: String,
    pub job: String,
    pub assignment: u64,
    pub attempt: u64,
    pub epoch: u64,
    pub generation: u64,
    pub operation: String,
    pub object: String,
    pub expires: u64,
    pub signature: String,
}
impl Grant {
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let mut grant = self.clone();
        grant.signature.clear();
        let mut bytes = b"commonty-control/effect-grant/v2\0".to_vec();
        bytes.extend_from_slice(&serde_json::to_vec(&grant).map_err(|e| e.to_string())?);
        Ok(bytes)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fence {
    pub epoch: u64,
    pub generation: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Commit {
    pub object: String,
    pub bytes: Vec<u8>,
    pub job: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Registry {
    pub fences: BTreeMap<String, Fence>,
    pub commits: BTreeMap<String, Commit>,
}
impl Registry {
    pub fn install_fence(&mut self, job: &str, epoch: u64, generation: u64) -> Result<(), String> {
        if self.fences.get(job).is_some_and(|old| {
            !commonty_control_core::advance_fence(old.epoch, old.generation, epoch, generation)
        }) {
            return Err("recipient fence regression".into());
        }
        if !self.fences.contains_key(job) && self.fences.len() >= 4096 {
            return Err("recipient fence capacity".into());
        }
        self.fences.insert(job.into(), Fence { epoch, generation });
        Ok(())
    }

    /// Runs in the same durable transaction as the authoritative assignment.
    /// Accepted bytes are the immutable object itself, not a promise to upload.
    pub fn commit(
        &mut self,
        state: &State,
        fleet: &str,
        grant: &Grant,
        bytes: Vec<u8>,
        now: u64,
    ) -> Result<String, String> {
        if grant.fleet != fleet
            || grant.recipient != RECIPIENT
            || grant.operation != operation_id(&grant.job)
            || !reference(&grant.object)
            || !commonty_control_core::grant_live(
                now,
                grant.expires,
                false,
                true,
                grant.recipient == RECIPIENT,
            )
            || grant.expires > now.saturating_add(30)
            || bytes.len() > 16 * 1024
            || digest(&bytes) != grant.object
        {
            return Err("effect scope, expiry or object mismatch".into());
        }
        let job = state.jobs.get(&grant.job).ok_or("unknown effect job")?;
        let signature = Signature::from_slice(
            &hex::decode(&grant.signature).map_err(|_| "effect signature encoding")?,
        )
        .map_err(|_| "effect signature size")?;
        VerifyingKey::from_bytes(&key(&job.scope.result_key)?)
            .map_err(|_| "effect subject key")?
            .verify_strict(&grant.bytes()?, &signature)
            .map_err(|_| "effect grant signature")?;
        let assignment = state
            .assignments
            .get(&grant.assignment)
            .ok_or("unknown effect assignment")?;
        let execution = assignment.job.as_ref().ok_or("not an effect job")?;
        if !assignment.desired
            || job.assignment != Some(assignment.id)
            || execution.job != grant.job
            || execution.attempt != grant.attempt
            || !matches!(
                execution.effect,
                EffectClass::Idempotent | EffectClass::Fenced
            )
            || !commonty_control_core::fence_matches(
                state.epoch,
                assignment.generation,
                grant.epoch,
                grant.generation,
            )
        {
            return Err("effect belongs to stale or unauthorized attempt".into());
        }
        let committed_fence = self
            .fences
            .get(&grant.job)
            .ok_or("recipient fence not installed")?;
        if !commonty_control_core::fence_matches(
            committed_fence.epoch,
            committed_fence.generation,
            grant.epoch,
            grant.generation,
        ) {
            return Err("stale recipient grant".into());
        }
        if let Some(fence) = self.fences.get(&grant.job) {
            if !commonty_control_core::advance_fence(
                fence.epoch,
                fence.generation,
                grant.epoch,
                grant.generation,
            ) {
                return Err("recipient fence cannot regress".into());
            }
        }
        if let Some(old) = self.commits.get(&grant.operation) {
            if old.object != grant.object || old.job != grant.job {
                return Err("operation already committed different bytes".into());
            }
            return Ok(old.object.clone());
        }
        if self.commits.len() >= 4096 || self.fences.len() >= 4096 {
            return Err("recipient ledger capacity".into());
        }
        self.fences.insert(
            grant.job.clone(),
            Fence {
                epoch: grant.epoch,
                generation: grant.generation,
            },
        );
        self.commits.insert(
            grant.operation.clone(),
            Commit {
                object: grant.object.clone(),
                bytes,
                job: grant.job.clone(),
            },
        );
        Ok(grant.object.clone())
    }
}
