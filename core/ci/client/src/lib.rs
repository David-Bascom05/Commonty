//! Signed CI input and output manifests. Controller placement is not authority
//! to decrypt private inputs or publish a release.

use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use commonty_control_worker::protocol::{reference, EffectClass, JobAssignment, ResourceRequest};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod b64;
pub mod blob;
pub mod objects;
pub mod private;
pub mod public;
pub mod oidc;
pub mod start;
pub mod transport;

pub const ENGINE_REV: &str = "7234f17348c43e4f3a228798fcb98f8637687000";
pub const MAX_MANIFEST: usize = 1024 * 1024;
const INPUT_DOMAIN: &[u8] = b"commonty/ci/input/v1\0";
const GRANT_DOMAIN: &[u8] = b"commonty/ci/attempt-grant/v1\0";
const RESULT_DOMAIN: &[u8] = b"commonty/ci/result-approval/v1\0";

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
pub struct Input {
    pub version: u32,
    pub job: String,
    pub source: String,
    pub revision: String,
    pub workflow: String,
    pub workflow_digest: String,
    pub job_name: String,
    pub engine_revision: String,
    pub target: Target,
    pub requirements: ResourceRequest,
    pub timeout_seconds: u64,
    pub private: bool,
    pub deployment: bool,
    pub fork: bool,
    /// Only `None` and `Outbound` are executable by this VM adapter. A pure
    /// retry requires None, which the hypervisor enforces, not a job assertion.
    pub network: Network,
    pub effect: EffectClass,
    pub event: String,
    pub branch: String,
    /// Secret references are resolved by the owner client/broker after checking
    /// the current owner-to-target grant; the controller never resolves them.
    pub secrets: Vec<String>,
    /// The run's `github` context and how the engine is given it
    /// (commonty_ci_workflow::context). Absent in inputs made before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<commonty_ci_workflow::context::Context>,
    /// The repository's action lock: every remote `uses:` pinned to an
    /// exact commit of a Commonty repository or Commonty's copy of GitHub's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<commonty_ci_workflow::actions::Lock>,
    /// What the device worked out for a job that `needs` others or is a
    /// matrix leg (commonty_ci_workflow::graph): the guest fills it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<commonty_ci_workflow::graph::Resolved>,
    /// The repository whose cache disk on the owner's box the job reads, and
    /// whether this run may keep what it writes there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache: Option<Cache>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Cache {
    pub repo: String,
    pub write: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Network {
    None,
    Outbound,
}

pub fn relative_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 4096
        && !path.starts_with('/')
        && !path.contains(['\\', '\0', ':'])
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}

impl Input {
    pub fn architecture(&self) -> String {
        match self.target.architecture {
            Architecture::X86_64 => "x86_64",
            Architecture::Aarch64 => "aarch64",
        }
        .into()
    }
    /// A public job's source: the commit itself (`git:<revision>`), which the
    /// box bundles from the public repository; nothing is sealed
    pub fn git_source(&self) -> bool {
        self.source.strip_prefix("git:") == Some(self.revision.as_str())
    }
    pub fn capabilities(&self) -> Vec<String> {
        vec![format!("ci-image:{}", self.target.image)]
    }
    pub fn validate(&self) -> Result<(), String> {
        self.requirements.validate()?;
        if self.version != 1
            || !reference(&self.job)
            || !(reference(&self.source) || (!self.private && self.git_source()))
            || !reference(&self.workflow_digest)
            || !(reference(&self.target.image) || image_label(&self.target.image))
            || self.engine_revision != ENGINE_REV
            || !relative_path(&self.workflow)
            || !self.workflow.split_once("/workflows/").is_some_and(|(folder, name)| {
                commonty_ci_workflow::folder_ok(folder) && !name.contains('/')
            })
            // only the box owner's own code reads or writes its cache
            || self.cache.as_ref().is_some_and(|c| !self.private || self.fork || c.repo.is_empty() || c.repo.len() > 100)
            || self.job_name.is_empty()
            || self.job_name.len() > 256
            || self.revision.len() != 40
            || !self.revision.bytes().all(|b| b.is_ascii_hexdigit())
            || self.timeout_seconds == 0
            || self.timeout_seconds > 24 * 3600
            || self.requirements.cpu_millis % 1000 != 0
            || self.requirements.memory_bytes % (1024 * 1024) != 0
            || self.requirements.memory_bytes < 512 * 1024 * 1024
            || self.target.entitlements.len() > 64
            || self.target.entitlements.iter().any(|s| !reference(s))
            || self.secrets.len() > 64
            || self.secrets.iter().any(|s| !reference(s))
            || self
                .secrets
                .iter()
                .enumerate()
                .any(|(i, s)| self.secrets[..i].contains(s))
            || (self.fork && !self.secrets.is_empty())
            || (self.target.os == Os::Windows && self.target.entitlements.is_empty())
            || !commonty_ci_workflow::workflow::known(&self.event)
            || self.event == "workflow_call"
            || self.context.as_ref().is_some_and(|c| !c.valid())
            || self.resolved.as_ref().is_some_and(|r| {
                serde_json::to_vec(r).map_or(true, |b| b.len() > MAX_MANIFEST / 2)
            })
            || self.branch.is_empty()
            || self.branch.len() > 1024
            || self.branch.contains(['\0', '\n', '\r'])
        {
            return Err("invalid CI input manifest".into());
        }
        match self.effect {
            EffectClass::Pure
                if self.network == Network::None
                    && self.secrets.is_empty()
                    && self.requirements.named.is_empty()
                    && !self.deployment => {}
            EffectClass::Unknown => {}
            // Recipient fencing needs a separate installed adapter, not a
            // promise from arbitrary shell code in a workflow.
            _ => return Err("CI effect class is not enforced by this executor".into()),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    #[serde(with = "b64")]
    pub payload: Vec<u8>,
    #[serde(with = "b64")]
    pub signature: Vec<u8>,
}

impl zeroize::Zeroize for Signed {
    fn zeroize(&mut self) {
        self.payload.zeroize();
        self.signature.zeroize();
    }
}

/// Who signs a job's input, grants and deliveries: a key made for the job,
/// or the device's own (a public job's subject speaks for the account)
pub mod subject {
    pub use commonty_storage_pieces::KeySigner as Subject;
}
use subject::Subject;

fn sign<T: Serialize>(domain: &[u8], value: &T, key: &dyn Subject) -> Result<Signed, String> {
    let payload = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if payload.len() > MAX_MANIFEST {
        return Err("CI manifest too large".into());
    }
    let mut message = domain.to_vec();
    message.extend_from_slice(&payload);
    Ok(Signed {
        payload,
        signature: key.sign(&message).to_vec(),
    })
}

fn verify<T: serde::de::DeserializeOwned>(
    domain: &[u8],
    signed: &Signed,
    key: &VerifyingKey,
) -> Result<T, String> {
    if signed.payload.len() > MAX_MANIFEST {
        return Err("CI manifest too large".into());
    }
    let signature = Signature::from_slice(&signed.signature).map_err(|e| e.to_string())?;
    let mut message = domain.to_vec();
    message.extend_from_slice(&signed.payload);
    key.verify_strict(&message, &signature)
        .map_err(|_| "invalid CI signature".to_string())?;
    serde_json::from_slice(&signed.payload).map_err(|e| e.to_string())
}

pub fn sign_input(input: &Input, key: &dyn Subject) -> Result<Signed, String> {
    input.validate()?;
    sign(INPUT_DOMAIN, input, key)
}

pub fn verify_input(signed: &Signed, key: &VerifyingKey) -> Result<Input, String> {
    let input: Input = verify(INPUT_DOMAIN, signed, key)?;
    input.validate()?;
    Ok(input)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub assignment: JobAssignment,
    pub input_digest: String,
    pub target_key: String,
    pub issued: u64,
    pub expires: u64,
    /// Exact current fleet owner eligibility receipt. It is verified by the
    /// authority adapter before the owner client releases the encrypted input.
    pub eligibility_receipt: String,
}

pub fn sign_grant(grant: &Grant, key: &dyn Subject) -> Result<Signed, String> {
    sign(GRANT_DOMAIN, grant, key)
}

/// `key` is the submission subject authenticated by the fleet receipt, never a
/// key supplied alongside this signature by an untrusted runner.
/// A grant stands two minutes at most: long enough for a private job the
/// owner's app sent through storage to be taken by its box (the agent looks
/// every half minute), never longer than the permit it is bound to
pub const MOST_GRANT_SECONDS: u64 = 120;

pub fn verify_grant(
    signed: &Signed,
    key: &VerifyingKey,
    assignment: &JobAssignment,
    target_key: &str,
    input_bytes: &[u8],
    now: u64,
) -> Result<Grant, String> {
    let grant: Grant = verify(GRANT_DOMAIN, signed, key)?;
    if &grant.assignment != assignment
        || grant.target_key != target_key
        || !reference(target_key)
        || !reference(&grant.eligibility_receipt)
        || grant.input_digest != digest(input_bytes)
        || grant.issued > now
        || grant.expires <= now
        || grant.expires.saturating_sub(grant.issued) > MOST_GRANT_SECONDS
    {
        return Err("CI grant does not authorize this attempt".into());
    }
    Ok(grant)
}

/// Encrypt before storing or submitting. The key is delivered separately only
/// to a target authorized by the current owner grant (or public input policy).
pub fn seal_input(plaintext: &[u8], key: &[u8; 32], job: &str) -> Result<Vec<u8>, String> {
    if !reference(job) || plaintext.len() > MAX_MANIFEST {
        return Err("invalid input envelope".into());
    }
    let mut nonce = [0u8; 24];
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    let mut result = nonce.to_vec();
    result.extend(
        XChaCha20Poly1305::new(key.into())
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: job.as_bytes(),
                },
            )
            .map_err(|_| "input encryption failed".to_string())?,
    );
    Ok(result)
}

pub fn open_input(ciphertext: &[u8], key: &[u8; 32], job: &str) -> Result<Vec<u8>, String> {
    if !reference(job) || ciphertext.len() < 40 || ciphertext.len() > MAX_MANIFEST + 40 {
        return Err("invalid input envelope".into());
    }
    XChaCha20Poly1305::new(key.into())
        .decrypt(
            XNonce::from_slice(&ciphertext[..24]),
            Payload {
                msg: &ciphertext[24..],
                aad: job.as_bytes(),
            },
        )
        .map_err(|_| "input authentication failed".into())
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

impl Output {
    /// Shape/binding validation is deliberately separate from trust in the
    /// bytes. Callers must independently verify output before signing it.
    /// `image`: the SHA-256 of the image the host chose and booted (its
    /// attempt journal's), never the guest's word for it
    pub fn matches(&self, assignment: &JobAssignment, input: &Input, input_digest: &str, image: &str) -> bool {
        let attempt = |job: &str, assignment, attempt, generation, box_epoch| {
            let mut hash = [0u8; 32];
            hex::decode_to_slice(job, &mut hash).ok()?;
            Some(commonty_ci_core::Attempt {
                job: hash,
                assignment,
                attempt,
                generation,
                box_epoch,
            })
        };
        let Some(current) = attempt(
            &assignment.job,
            assignment.id,
            assignment.attempt,
            assignment.generation,
            assignment.box_epoch,
        ) else {
            return false;
        };
        let Some(result) = attempt(
            &self.job,
            self.assignment,
            self.attempt,
            self.generation,
            self.box_epoch,
        ) else {
            return false;
        };
        commonty_ci_core::same_attempt(current, result)
            && self.job == input.job
            && self.target == input.target
            && reference(image)
            && self.image == image
            && (image_label(&input.target.image) || image == input.target.image)
            && self.input_digest == input_digest
            && self.engine_revision == ENGINE_REV
            && reference(&self.artifacts)
            && reference(&self.log)
    }
}

/// A runner image's label: lowercase letters, digits and dashes, never a
/// SHA-256 (which names one image)
pub fn image_label(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && s.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && !reference(s)
}

pub fn sign_approval(output: &Output, key: &dyn Subject) -> Result<Signed, String> {
    // Approval authenticates a terminal report, including a genuine failure.
    // It is not permission to publish a release or mark a check successful.
    sign(RESULT_DOMAIN, output, key)
}

pub fn verify_approval(signed: &Signed, key: &VerifyingKey) -> Result<Output, String> {
    let output: Output = verify(RESULT_DOMAIN, signed, key)?;
    Ok(output)
}

/// Sign only after applying the input/result verification policy. This is the
/// scheduler's exact domain-separated message; the box candidate signature is
/// a different authority and cannot stand in for it.
pub fn approve_candidate(
    result: &mut commonty_control_worker::protocol::AttemptResult,
    key: &dyn Subject,
) -> Result<(), String> {
    result.validate()?;
    result.verification = key.sign(&result.verification_bytes()?).to_vec();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_inputs_bind_job_and_reject_tampering() {
        let key = [7; 32];
        let job = "aa".repeat(32);
        let mut sealed = seal_input(b"private source", &key, &job).unwrap();
        assert_eq!(open_input(&sealed, &key, &job).unwrap(), b"private source");
        assert!(open_input(&sealed, &key, &"bb".repeat(32)).is_err());
        sealed[30] ^= 1;
        assert!(open_input(&sealed, &key, &job).is_err());
    }
    #[test]
    fn no_workflow_path_escape() {
        for path in [
            "/etc/passwd",
            "../key",
            "a/../../key",
            "C:/key",
            "a\\key",
            "a//key",
            "a/./key",
        ] {
            assert!(!relative_path(path), "{path}");
        }
        assert!(relative_path(".commonty/workflows/test.yml"));
    }
    // the output names the image the host chose: for a labelled job any
    // hash, for a pinned job only the pinned one; never the guest's other word
    #[test]
    fn the_output_names_the_image_the_host_chose() {
        let input = |image: &str| -> Input {
            serde_json::from_value(serde_json::json!({
                "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
                "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
                "workflow_digest": "d".repeat(64), "job_name": "test",
                "engine_revision": ENGINE_REV,
                "target": {"os": "Linux", "architecture": "X86_64", "image": image, "entitlements": []},
                "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
                "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
                "network": "Outbound", "effect": "Unknown", "event": "push", "branch": "main",
                "secrets": []
            }))
            .unwrap()
        };
        let assignment = |i: &Input| JobAssignment {
            id: 1, job: i.job.clone(), attempt: 1, generation: 1, box_id: 1, box_epoch: 1,
            contract: "6".repeat(64), release: "7".repeat(64), manifest: "8".repeat(64),
            architecture: Some(i.architecture()), capabilities: i.capabilities(),
            requirements: i.requirements.clone(), grants: vec![], effect: i.effect,
            checkpoint: None, budget_minutes: 1, subject: "9".repeat(64),
        };
        let output = |i: &Input, image: &str| Output {
            job: i.job.clone(), assignment: 1, attempt: 1, generation: 1, box_epoch: 1,
            input_digest: "f".repeat(64), target: i.target.clone(), image: image.into(),
            engine_revision: ENGINE_REV.into(), verdict: Verdict::Verified,
            artifacts: "1".repeat(64), log: "2".repeat(64),
        };
        let (h1, h2) = ("3".repeat(64), "4".repeat(64));
        let labelled = input("commonty");
        let a = assignment(&labelled);
        let d = "f".repeat(64);
        assert!(output(&labelled, &h1).matches(&a, &labelled, &d, &h1));
        // the guest names another image than the host booted
        assert!(!output(&labelled, &h2).matches(&a, &labelled, &d, &h1));
        // a pinned job runs only on its hash
        let pinned = input(&h1);
        let a = assignment(&pinned);
        assert!(output(&pinned, &h1).matches(&a, &pinned, &d, &h1));
        assert!(!output(&pinned, &h2).matches(&a, &pinned, &d, &h2));
        assert!(image_label("ubuntu-slim") && !image_label(&h1) && !image_label("Ubuntu") && !image_label(""));
    }
    #[test]
    fn signatures_are_domain_separated() {
        let key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        let signed = sign(INPUT_DOMAIN, &serde_json::json!({"test":1}), &key).unwrap();
        assert!(verify::<serde_json::Value>(GRANT_DOMAIN, &signed, &key.verifying_key()).is_err());
    }
}
