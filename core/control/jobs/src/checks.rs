//! A job's result as a check on its commit (docs/design/ci.md, Checks): the
//! assigner's signed assignment of a run to a runner, and the runner's signed
//! check carrying it. Which checks count is the reader's rule
//! (commonty_ci_workflow::checks)
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

const ASSIGNMENT_DOMAIN: &[u8] = b"commonty/ci/check-assignment/v1\0";
const CHECK_DOMAIN: &[u8] = b"commonty/ci/check/v2\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Conclusion {
    Success,
    Failure,
    Cancelled,
    Skipped,
    Neutral,
    TimedOut,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    /// owner/name
    pub repository: String,
    pub commit: String,
    pub workflow: String,
    /// the job's name as GitHub shows it: its `name:`, else its id
    pub name: String,
    pub run_id: u64,
    pub attempt: u64,
    /// the runner's key (hex ed25519)
    pub runner: String,
    pub issued: u64,
    pub assigner: String,
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub assignment: Assignment,
    pub event: String,
    pub conclusion: Conclusion,
    pub started: u64,
    pub finished: u64,
    pub sig: String,
}

fn commit_ok(c: &str) -> bool {
    c.len() == 40 && c.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn plain(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}

fn signed(domain: &[u8], body: &impl Serialize) -> Vec<u8> {
    let mut m = domain.to_vec();
    m.extend_from_slice(&serde_json::to_vec(body).unwrap_or_default());
    m
}

fn verify_hex(key: &str, message: &[u8], sig: &str) -> bool {
    let Some(key) = hex::decode(key).ok().and_then(|k| <[u8; 32]>::try_from(k).ok()) else { return false };
    let Some(sig) = hex::decode(sig).ok().and_then(|s| Signature::from_slice(&s).ok()) else { return false };
    VerifyingKey::from_bytes(&key).is_ok_and(|k| k.verify_strict(message, &sig).is_ok())
}

impl Assignment {
    fn message(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.sig.clear();
        signed(ASSIGNMENT_DOMAIN, &unsigned)
    }

    pub fn sign(self, assigner: &SigningKey) -> Result<Assignment, String> {
        self.sign_with(assigner.verifying_key().to_bytes(), &|m| assigner.sign(m).to_bytes())
    }

    /// Signed by a key held elsewhere (a device's, in its key store)
    pub fn sign_with(mut self, public: [u8; 32], sign: &dyn Fn(&[u8]) -> [u8; 64]) -> Result<Assignment, String> {
        self.assigner = hex::encode(public);
        self.sig.clear();
        if !self.shape() {
            return Err("invalid check assignment".into());
        }
        self.sig = hex::encode(sign(&self.message()));
        Ok(self)
    }

    fn shape(&self) -> bool {
        commit_ok(&self.commit)
            && self.repository.split_once('/').is_some_and(|(o, r)| !o.is_empty() && !r.is_empty() && !r.contains('/'))
            && plain(&self.repository)
            && plain(&self.workflow)
            && plain(&self.name)
            && self.attempt > 0
            && self.run_id > 0
    }

    pub fn valid(&self) -> bool {
        self.shape() && verify_hex(&self.assigner, &self.message(), &self.sig)
    }
}

impl Check {
    fn message(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.sig.clear();
        signed(CHECK_DOMAIN, &unsigned)
    }

    /// Signed by the runner the assignment names, and only that one.
    pub fn sign(self, runner: &SigningKey) -> Result<Check, String> {
        self.sign_with(runner.verifying_key().to_bytes(), &|m| runner.sign(m).to_bytes())
    }

    /// Signed by the runner's key held elsewhere (a box's TPM)
    pub fn sign_with(mut self, public: [u8; 32], sign: &dyn Fn(&[u8]) -> [u8; 64]) -> Result<Check, String> {
        if hex::encode(public) != self.assignment.runner {
            return Err("only the assigned runner signs its check".into());
        }
        if !plain(&self.event) || self.finished < self.started {
            return Err("invalid check".into());
        }
        self.sig.clear();
        self.sig = hex::encode(sign(&self.message()));
        Ok(self)
    }

    /// The check's own signature and its assignment's, and nothing else:
    /// whether the assigner and runner count is the reader's (for_commit)
    pub fn signatures_hold(&self) -> bool {
        self.assignment.valid() && self.signed_by_runner()
    }

    /// The check's own signature, by the runner its assignment names
    pub fn signed_by_runner(&self) -> bool {
        plain(&self.event) && self.finished >= self.started && verify_hex(&self.assignment.runner, &self.message(), &self.sig)
    }
}
