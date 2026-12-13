//! Portable, fail-closed verification of repository CI evidence. This consumes
//! the existing CI result-approval wire protocol. It does not trust a candidate
//! to choose its required checks or authority. Signing and installation must
//! supply their own pinned Policy and exact expected Candidate independently.
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const DOMAIN: &[u8] = b"commonty/ci/result-approval/v1\0";
const MAX_PAYLOAD: usize = 1024 * 1024;

pub fn digest(bytes: &[u8]) -> String { hex::encode(Sha256::digest(bytes)) }
pub fn canonical_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    let mut value = serde_json::to_value(value).map_err(|e| e.to_string())?;
    // Feature unification with a GUI dependency may enable preserve_order.
    // Canonical signatures must not depend on the rest of the binary graph.
    value.sort_all_objects();
    serde_json::to_vec(&value).map_err(|e| e.to_string())
}
pub fn canonical_digest<T: Serialize>(value: &T) -> Result<String, String> {
    Ok(digest(&canonical_bytes(value)?))
}
fn hash(s: &str) -> bool { s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) }
fn identifier(s: &str) -> bool { !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)) }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub version: u32,
    pub public_key: [u8; 32],
    pub engine_revision: String,
    pub required_checks: Vec<String>,
    pub artifact_check: String,
    pub artifact_consumers: Vec<String>,
}
impl Policy {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 || self.engine_revision.is_empty() || self.required_checks.is_empty()
            || self.required_checks.len() > 4096 || !self.required_checks.iter().all(|s| identifier(s))
            || self.required_checks.iter().collect::<BTreeSet<_>>().len() != self.required_checks.len()
            || !self.required_checks.contains(&self.artifact_check) || self.artifact_consumers.is_empty()
            || self.artifact_consumers.iter().collect::<BTreeSet<_>>().len() != self.artifact_consumers.len()
            || !self.artifact_consumers.iter().all(|id| id != &self.artifact_check && self.required_checks.contains(id)) {
            return Err("invalid installed CI policy".into());
        }
        VerifyingKey::from_bytes(&self.public_key).map_err(|_| "invalid CI authority key")?;
        Ok(())
    }
    pub fn digest(&self) -> Result<String, String> { self.validate()?; canonical_digest(self) }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub revision: String,
    /// Names identify exact release artifacts; values are their SHA-256 or the
    /// release protocol's SHA-256 digest of a complete Nix closure.
    pub artifacts: BTreeMap<String, String>,
}
impl Candidate {
    pub fn validate(&self) -> Result<(), String> {
        if self.revision.is_empty() || self.revision.len() > 128 || self.artifacts.is_empty()
            || self.artifacts.len() > 4096 || !self.artifacts.iter().all(|(name, value)| !name.is_empty() && name.len() <= 512 && !name.chars().any(char::is_control) && hash(value)) {
            return Err("invalid candidate artifact identity".into());
        }
        Ok(())
    }
}

/// Base64 envelope, exactly the existing commonty_ci_client::Signed encoding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval { pub payload: String, pub signature: String }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check { pub id: String, pub input_digest: String, pub approval: Approval }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Statement {
    pub version: u32,
    pub policy_digest: String,
    pub candidate: Candidate,
    pub checks: Vec<Check>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle { pub statement: Statement, pub approval: Approval }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target { pub os: String, pub architecture: String, pub image: String, pub entitlements: Vec<String> }
/// Field-compatible with the existing CI Output. No independent signature
/// namespace or alternate signing authority is introduced by this crate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub job: String, pub assignment: u64, pub attempt: u64, pub generation: u64, pub box_epoch: u64,
    pub input_digest: String, pub target: Target, pub image: String,
    pub engine_revision: String, pub verdict: String, pub artifacts: String, pub log: String,
}

pub fn verify_approval(approval: &Approval, public_key: &[u8; 32]) -> Result<Report, String> {
    if approval.payload.len() > MAX_PAYLOAD * 2 || approval.signature.len() > 128 { return Err("CI approval too large".into()); }
    let payload = STANDARD.decode(&approval.payload).map_err(|_| "invalid payload encoding")?;
    if payload.len() > MAX_PAYLOAD { return Err("CI payload too large".into()); }
    let signature = STANDARD.decode(&approval.signature).map_err(|_| "invalid signature encoding")?;
    let signature = Signature::from_slice(&signature).map_err(|_| "invalid CI signature shape")?;
    let key = VerifyingKey::from_bytes(public_key).map_err(|_| "invalid CI authority")?;
    let mut message = DOMAIN.to_vec(); message.extend_from_slice(&payload);
    key.verify_strict(&message, &signature).map_err(|_| "invalid CI authority signature")?;
    serde_json::from_slice(&payload).map_err(|e| format!("invalid CI report: {e}"))
}
fn passing(report: &Report, policy: &Policy) -> bool {
    report.verdict == "Verified" && report.engine_revision == policy.engine_revision
        && report.attempt > 0 && report.assignment > 0 && report.generation > 0 && report.box_epoch > 0
        && hash(&report.input_digest) && hash(&report.artifacts) && hash(&report.log)
        && hash(&report.image) && report.target.image == report.image
        && matches!(report.target.os.as_str(), "Linux" | "Windows" | "MacOs")
        && matches!(report.target.architecture.as_str(), "X86_64" | "Aarch64")
}

/// Validate all individual approvals before aggregation or installation. This
/// cannot infer their applicability to release artifacts by itself; the trusted
/// aggregate authority signs that binding after consulting its current journal.
pub fn verify_statement(statement: &Statement, policy: &Policy, expected: &Candidate) -> Result<(), String> {
    policy.validate()?; expected.validate()?;
    if statement.version != 1 || statement.policy_digest != policy.digest()? || statement.candidate != *expected {
        return Err("CI policy or exact release artifacts do not match".into());
    }
    let required: BTreeSet<_> = policy.required_checks.iter().map(String::as_str).collect();
    let actual: BTreeSet<_> = statement.checks.iter().map(|check| check.id.as_str()).collect();
    if statement.checks.len() != required.len() || actual != required { return Err("required CI checks are missing, duplicated or unexpected".into()); }
    for check in &statement.checks {
        let report = verify_approval(&check.approval, &policy.public_key)?;
        if !passing(&report, policy) || report.input_digest != check.input_digest
            || report.job != digest(format!("repository-ci/{}", check.id).as_bytes()) {
            return Err(format!("{} has no applicable passing approval", check.id));
        }
        if check.id == policy.artifact_check && report.artifacts != canonical_digest(&expected.artifacts)? {
            return Err("artifact-producing check does not certify these artifact bytes".into());
        }
    }
    Ok(())
}

/// The trusted aggregator signs this using commonty_ci_client::sign_approval
/// after verifying current journal state and artifact/input applicability.
pub fn aggregate_report(statement: &Statement, policy: &Policy) -> Result<Report, String> {
    verify_statement(statement, policy, &statement.candidate)?;
    let image = policy.digest()?;
    Ok(Report { job: digest(b"repository-ci/aggregate/v1"), assignment: 1, attempt: 1, generation: 1, box_epoch: 1,
        input_digest: canonical_digest(statement)?, target: Target { os:"Linux".into(), architecture:"X86_64".into(), image:image.clone(), entitlements:vec![] },
        image, engine_revision:policy.engine_revision.clone(), verdict:"Verified".into(),
        artifacts:canonical_digest(&statement.candidate.artifacts)?, log:canonical_digest(&statement.checks)? })
}

/// Call independently before production signing AND before installation, using
/// installed/local policy, never a policy supplied by the release candidate.
pub fn verify_bundle(bundle: &Bundle, policy: &Policy, expected: &Candidate) -> Result<(), String> {
    verify_statement(&bundle.statement, policy, expected)?;
    let actual = verify_approval(&bundle.approval, &policy.public_key)?;
    let wanted = aggregate_report(&bundle.statement, policy)?;
    if actual != wanted { return Err("aggregate CI approval does not bind this complete candidate".into()); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    fn sign(report: &Report, key: &SigningKey) -> Approval {
        let payload = serde_json::to_vec(report).unwrap();
        let mut message = DOMAIN.to_vec(); message.extend_from_slice(&payload);
        Approval { payload:STANDARD.encode(payload), signature:STANDARD.encode(key.sign(&message).to_bytes()) }
    }
    fn fixture() -> (Bundle, Policy, Candidate) {
        let key = SigningKey::from_bytes(&[7;32]);
        let policy = Policy { version:1, public_key:key.verifying_key().to_bytes(), engine_revision:"engine".into(), required_checks:vec!["artifact-build".into(),"storage".into()], artifact_check:"artifact-build".into(), artifact_consumers:vec!["storage".into()] };
        let candidate = Candidate { revision:"commit".into(), artifacts:BTreeMap::from([("box".into(), "a".repeat(64))]) };
        let report = Report { job:digest(b"repository-ci/storage"), assignment:1, attempt:1, generation:1, box_epoch:1,
            input_digest:"b".repeat(64), target:Target { os:"Linux".into(),architecture:"X86_64".into(),image:"c".repeat(64),entitlements:vec![] },
            image:"c".repeat(64),engine_revision:"engine".into(),verdict:"Verified".into(),artifacts:"d".repeat(64),log:"e".repeat(64) };
        let mut producer=report.clone(); producer.job=digest(b"repository-ci/artifact-build"); producer.artifacts=canonical_digest(&candidate.artifacts).unwrap();
        let statement = Statement { version:1, policy_digest:policy.digest().unwrap(), candidate:candidate.clone(),
            checks:vec![Check {id:"artifact-build".into(),input_digest:producer.input_digest.clone(),approval:sign(&producer,&key)},
                        Check {id:"storage".into(),input_digest:report.input_digest.clone(),approval:sign(&report,&key)}] };
        let approval = sign(&aggregate_report(&statement,&policy).unwrap(),&key);
        (Bundle {statement,approval},policy,candidate)
    }
    #[test] fn valid_complete_bundle_matches_only_exact_artifacts() {
        let (bundle,policy,mut candidate)=fixture();
        assert!(verify_bundle(&bundle,&policy,&candidate).is_ok());
        candidate.artifacts.insert("box".into(),"f".repeat(64));
        assert!(verify_bundle(&bundle,&policy,&candidate).is_err());
    }
    #[test] fn missing_duplicate_and_weakened_policy_cannot_pass() {
        let (bundle,mut policy,candidate)=fixture();
        let mut missing=bundle.clone(); missing.statement.checks.clear();
        assert!(verify_bundle(&missing,&policy,&candidate).is_err());
        let mut duplicate=bundle.clone(); duplicate.statement.checks.push(duplicate.statement.checks[0].clone());
        assert!(verify_bundle(&duplicate,&policy,&candidate).is_err());
        policy.required_checks.push("retention".into());
        assert!(verify_bundle(&bundle,&policy,&candidate).is_err());
    }
    #[test] fn individual_and_aggregate_forgery_fail() {
        let (bundle,policy,candidate)=fixture();
        let mut changed=bundle.clone(); changed.statement.checks[0].input_digest="f".repeat(64);
        assert!(verify_bundle(&changed,&policy,&candidate).is_err());
        let mut changed=bundle.clone(); changed.approval.signature=STANDARD.encode([0u8;64]);
        assert!(verify_bundle(&changed,&policy,&candidate).is_err());
    }
    #[test] fn correctly_signed_failure_is_not_validation() {
        let (mut bundle,policy,candidate)=fixture();
        let key=SigningKey::from_bytes(&[7;32]);
        let mut report=verify_approval(&bundle.statement.checks[0].approval,&policy.public_key).unwrap();
        report.verdict="Failed".into(); bundle.statement.checks[0].approval=sign(&report,&key);
        assert!(verify_bundle(&bundle,&policy,&candidate).is_err());
        assert!(aggregate_report(&bundle.statement,&policy).is_err());
    }
}
