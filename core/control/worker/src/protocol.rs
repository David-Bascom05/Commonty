//! Version-two control messages. These are data, never executable commands or
//! plaintext ownership/credential records. Exact envelope bytes are signed.
use serde::{Deserialize, Serialize};

pub const SCHEMA: u32 = 2;
pub const GIT_SERVICE: u64 = 1;
pub const STORAGE_SERVICE: u64 = 2;
pub const MAIL_SERVICE: u64 = 3;
pub const CI_SERVICE: u64 = 4;
pub const MAX_ITEMS: usize = 64;
pub const MAX_PROOF: usize = 16 * 1024;

pub fn reference(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ResourceRequest {
    pub cpu_millis: u64,
    pub memory_bytes: u64,
    pub scratch_bytes: u64,
    pub named: Vec<ResourceUse>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ResourceUse {
    /// Opaque resource identity, not a device/product-key/owner name.
    pub id: String,
    pub units: u64,
    pub grant: Option<String>,
}
impl ResourceRequest {
    pub fn validate(&self) -> Result<(), String> {
        if self.cpu_millis == 0 || self.memory_bytes == 0 || self.named.len() > MAX_ITEMS {
            return Err("invalid resource request".into());
        }
        for (i, resource) in self.named.iter().enumerate() {
            if !reference(&resource.id)
                || resource.units == 0
                || resource.grant.as_ref().is_some_and(|g| !reference(g))
                || self.named[..i].iter().any(|r| r.id == resource.id)
            {
                return Err("invalid or duplicate named resource".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum EffectClass {
    /// Only an executor-enforced, verified sandbox manifest may request this.
    Pure,
    /// Only with a recipient enforcing the authenticated operation key.
    Idempotent,
    /// Only with a recipient enforcing the authenticated assignment fence.
    Fenced,
    #[default]
    Unknown,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum EffectOutcome {
    NotStarted,
    KnownSucceeded,
    /// Proven no commit, not merely a nonzero process exit or lost connection.
    KnownFailed,
    #[default]
    Unknown,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JobSubmission {
    pub id: String,
    pub service: u64,
    /// Encrypted manifest/artifact reference; no source or secret in the plan.
    pub manifest: String,
    pub architecture: Option<String>,
    pub capabilities: Vec<String>,
    pub requirements: ResourceRequest,
    pub effect: EffectClass,
    /// Authority adapter verifies this proof. Opaque does not imply unlinkability.
    #[serde(with = "authorization_bytes")]
    pub authorization: Vec<u8>,
}
impl JobSubmission {
    /// The authorization signs this digest; its own bytes must not be included.
    pub fn scope_digest(&self) -> Result<String, String> {
        let mut scoped = self.clone();
        scoped.authorization.clear();
        Ok(crate::wire::digest(
            &serde_json::to_vec(&scoped).map_err(|e| e.to_string())?,
        ))
    }
    pub fn validate(&self) -> Result<(), String> {
        if !reference(&self.id)
            || !reference(&self.manifest)
            || self.service != CI_SERVICE
            || self.architecture.as_ref().is_some_and(|a| {
                a.is_empty()
                    || a.len() > 32
                    || !a
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
            || !capabilities_valid(&self.capabilities)
            || self.authorization.is_empty()
            || self.authorization.len() > MAX_PROOF
        {
            return Err("invalid job submission".into());
        }
        self.requirements.validate()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JobAssignment {
    pub id: u64,
    pub job: String,
    /// Per-job verifier key from the verified authority receipt, never a box claim.
    pub subject: String,
    pub attempt: u64,
    pub generation: u64,
    pub box_id: u64,
    pub box_epoch: u64,
    pub contract: String,
    pub release: String,
    pub manifest: String,
    pub architecture: Option<String>,
    pub capabilities: Vec<String>,
    pub requirements: ResourceRequest,
    pub grants: Vec<String>,
    pub effect: EffectClass,
    /// Only a verifier-approved checkpoint bound to this exact manifest.
    pub checkpoint: Option<String>,
    /// Enforced execution ceiling from the signed quota hold.
    pub budget_minutes: u64,
}

/// Dedicated target encryption key authenticated by the already enrolled box
/// signing identity. Neither a controller signature nor a TLS certificate may
/// replace this attestation when the client releases private job material.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BoxTransport {
    pub fleet: String,
    pub box_key: String,
    pub box_epoch: u64,
    pub release: String,
    pub encryption_key: String,
    pub protocol: u32,
    pub signature: String,
}
impl BoxTransport {
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let mut transport = self.clone();
        transport.signature.clear();
        let mut bytes = b"commonty-ci/transport/v1\0".to_vec();
        bytes.extend_from_slice(&serde_json::to_vec(&transport).map_err(|e| e.to_string())?);
        Ok(bytes)
    }
    pub fn verify(
        &self,
        fleet: &str,
        box_key: &str,
        epoch: u64,
        release: &str,
    ) -> Result<(), String> {
        if self.protocol != 1
            || self.fleet != fleet
            || self.box_key != box_key
            || self.box_epoch != epoch
            || self.release != release
            || !reference(&self.encryption_key)
            || self.encryption_key == "0".repeat(64)
        {
            return Err("invalid or wrong target encryption attestation".into());
        }
        let sig = ed25519_dalek::Signature::from_slice(
            &hex::decode(&self.signature).map_err(|_| "transport signature encoding")?,
        )
        .map_err(|_| "transport signature size")?;
        ed25519_dalek::VerifyingKey::from_bytes(&crate::authority::key(box_key)?)
            .map_err(|_| "transport identity key")?
            .verify_strict(&self.bytes()?, &sig)
            .map_err(|_| "transport signature invalid".into())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AttemptResult {
    pub job: String,
    pub assignment: u64,
    pub attempt: u64,
    pub generation: u64,
    pub result: String,
    pub artifacts: String,
    pub verification: Vec<u8>,
    pub effect_outcome: EffectOutcome,
}
impl AttemptResult {
    /// Owner/client result approval. The worker's report signature is separate.
    /// Use these exact bytes; the signature itself is excluded from the body.
    pub fn verification_bytes(&self) -> Result<Vec<u8>, String> {
        let mut result = self.clone();
        result.verification.clear();
        let mut bytes = b"commonty-control/result-approval/v2\0".to_vec();
        bytes.extend_from_slice(&serde_json::to_vec(&result).map_err(|e| e.to_string())?);
        Ok(bytes)
    }
    pub fn validate(&self) -> Result<(), String> {
        if !reference(&self.job)
            || !reference(&self.result)
            || !reference(&self.artifacts)
            || self.assignment == 0
            || self.attempt == 0
            || self.generation == 0
            || self.verification.len() > MAX_PROOF
        {
            Err("invalid bounded attempt result".into())
        } else {
            Ok(())
        }
    }
}

/// Fresh execution receipt scope: exact attempt, resources, subject and input.
pub fn start_scope(assignment: &JobAssignment, input_digest: &str) -> Result<String, String> {
    if !reference(input_digest) {
        return Err("invalid input digest".into());
    }
    let mut bytes = b"commonty-control/start/v2\0".to_vec();
    bytes.extend_from_slice(&serde_json::to_vec(assignment).map_err(|e| e.to_string())?);
    bytes.extend_from_slice(input_digest.as_bytes());
    Ok(crate::wire::digest(&bytes))
}

mod authorization_bytes {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let encoded = String::deserialize(deserializer)?;
        if encoded.len() > 4 * super::MAX_PROOF.div_ceil(3) {
            return Err(serde::de::Error::custom("authorization bounds"));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(serde::de::Error::custom)?;
        if bytes.len() > super::MAX_PROOF {
            return Err(serde::de::Error::custom("authorization bounds"));
        }
        Ok(bytes)
    }
}

pub fn capabilities_valid(values: &[String]) -> bool {
    values.len() <= 64
        && values.windows(2).all(|w| w[0] < w[1])
        && values.iter().all(|v| {
            !v.is_empty()
                && v.len() <= 96
                && v.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b':' || b == b'.'
                })
        })
}
