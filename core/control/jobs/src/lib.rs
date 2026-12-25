//! What a box's agent and CI say to each other of a job (docs/design/ci.md):
//! its deliveries, its objects in the owner's space, the box's transport
//! record, its result and its check. The agent carries a job by these and
//! knows nothing else of CI
use commonty_control_worker::protocol::{reference, JobAssignment};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod checks;
pub mod objects;

/// A sealed source or result between the agent and the executor, at a time
pub const CHUNK: usize = 256 * 1024;

/// Stable per-attempt unit identity: input grant refreshes do not launch
/// another unit (the executor's attempt id; the box agent names attempts by it)
pub fn attempt_id(a: &JobAssignment) -> String {
    digest(
        format!(
            "commonty-ci-attempt/v1\0{}:{}:{}:{}:{}",
            a.job, a.id, a.attempt, a.generation, a.box_epoch
        )
        .as_bytes(),
    )
}

pub fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Os {
    Linux,
    Windows,
    MacOs,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Architecture {
    X86_64,
    Aarch64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub os: Os,
    pub architecture: Architecture,
    /// The runner image: a label (`commonty`, `ubuntu-slim`: the box runs
    /// its current image for it, and the output names which), or one image's
    /// SHA-256 (only a box with exactly that image takes the job)
    pub image: String,
    /// License/device grants are opaque digests, never plaintext product keys.
    pub entitlements: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub job: String,
    pub assignment: u64,
    pub attempt: u64,
    pub generation: u64,
    pub box_epoch: u64,
    pub input_digest: String,
    pub target: Target,
    /// the SHA-256 of the image the job ran on (the label's current image)
    pub image: String,
    pub engine_revision: String,
    pub verdict: Verdict,
    pub artifacts: String,
    pub log: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Verdict {
    Verified,
    Failed,
    Partial,
    NothingChecked,
}

/// The delivery object in storage: two deliveries sealed to the box (hex),
/// the first to stage the job (preparation only), the second to start it;
/// and the assignment they are for, in the clear (identifiers only), which
/// the box sets up before it opens either
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deliveries {
    pub assignment: JobAssignment,
    pub prepare: String,
    pub execute: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransportInfo {
    pub fleet: String,
    pub box_key: String,
    pub box_epoch: u64,
    pub release: String,
    pub encryption_key: String,
    pub protocol: u32,
    pub signature: String,
}
impl TransportInfo {
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let mut unsigned = self.clone();
        unsigned.signature.clear();
        let mut bytes = b"commonty-ci/transport/v1\0".to_vec();
        bytes.extend(serde_json::to_vec(&unsigned).map_err(|e| e.to_string())?);
        Ok(bytes)
    }
    pub fn verify(
        &self,
        fleet: &str,
        target: &str,
        assignment: &JobAssignment,
    ) -> Result<[u8; 32], String> {
        if self.fleet != fleet
            || self.box_key != target
            || self.box_epoch != assignment.box_epoch
            || self.release != assignment.release
            || self.protocol != 1
            || !reference(&self.encryption_key)
        {
            return Err("CI transport is not the assigned box incarnation".into());
        }
        verify_signature(&self.bytes()?, &self.signature, target)?;
        key(&self.encryption_key)
    }
}
fn key(s: &str) -> Result<[u8; 32], String> {
    hex::decode(s)
        .map_err(|e| e.to_string())?
        .try_into()
        .map_err(|_| "key length".into())
}
pub fn verify_signature(bytes: &[u8], signature: &str, subject: &str) -> Result<(), String> {
    let sig = Signature::from_slice(&hex::decode(signature).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    VerifyingKey::from_bytes(&key(subject)?)
        .map_err(|e| e.to_string())?
        .verify_strict(bytes, &sig)
        .map_err(|_| "invalid CI transport signature".into())
}
