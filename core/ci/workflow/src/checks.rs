// A job's result as a check on its commit (docs/design/ci.md, Checks): a
// record signed by the machine that ran it, naming the repository, commit,
// workflow and job. Branch protection's required checks count only these
// (git.md, Branch protection): a reader keeps a check only when its signer
// is a machine the fleet knows, and learns from the same fleet whose
// machine it is, for "checks must run on a machine the author doesn't own".

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const CHECK_DOMAIN: &[u8] = b"commonty/ci/check/v1\0";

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
pub struct Check {
    /// owner/name
    pub repository: String,
    pub commit: String,
    pub workflow: String,
    /// the job's name as GitHub shows it: its `name:`, else its id
    pub name: String,
    pub event: String,
    pub conclusion: Conclusion,
    pub run_id: u64,
    pub attempt: u64,
    pub started: u64,
    pub finished: u64,
    /// the machine that ran it (hex ed25519): it signs
    pub machine: String,
    pub sig: String,
}

fn commit_ok(c: &str) -> bool {
    c.len() == 40 && c.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Check {
    fn message(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.sig.clear();
        let mut m = CHECK_DOMAIN.to_vec();
        m.extend_from_slice(&serde_json::to_vec(&unsigned).unwrap_or_default());
        m
    }

    pub fn sign(mut self, machine: &SigningKey) -> Result<Check, String> {
        self.machine = hex::encode(machine.verifying_key().as_bytes());
        self.sig.clear();
        self.shape()?;
        self.sig = hex::encode(machine.sign(&self.message()).to_bytes());
        Ok(self)
    }

    fn shape(&self) -> Result<(), String> {
        let plain = |s: &str| !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control);
        if !commit_ok(&self.commit)
            || !self.repository.split_once('/').is_some_and(|(o, r)| !o.is_empty() && !r.is_empty())
            || !plain(&self.repository)
            || !plain(&self.workflow)
            || !plain(&self.name)
            || !plain(&self.event)
            || self.finished < self.started
            || self.attempt == 0
        {
            return Err("invalid check".into());
        }
        Ok(())
    }

    /// Signed by the machine it names; `machines` is what the reader knows
    /// of the fleet: machine key to the account that owns it.
    pub fn verify<'a>(&self, machines: &'a BTreeMap<String, String>) -> Option<&'a String> {
        self.shape().ok()?;
        let owner = machines.get(&self.machine)?;
        let key: [u8; 32] = hex::decode(&self.machine).ok()?.try_into().ok()?;
        let sig = Signature::from_slice(&hex::decode(&self.sig).ok()?).ok()?;
        VerifyingKey::from_bytes(&key).ok()?.verify_strict(&self.message(), &sig).ok()?;
        Some(owner)
    }
}

/// What branch protection reads for one commit: per check name, the newest
/// attempt's result from a known machine (a re-run replaces an older one),
/// and whether it ran on a machine `author` owns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counted {
    pub name: String,
    pub workflow: String,
    pub passed: bool,
    pub authors_machine: bool,
}

pub fn for_commit(checks: &[Check], repository: &str, commit: &str, author: &str, machines: &BTreeMap<String, String>) -> Vec<Counted> {
    // (workflow, name) -> ((run, attempt, finished), check, its machine's owner)
    type Newest<'c> = BTreeMap<(String, String), ((u64, u64, u64), &'c Check, &'c String)>;
    let mut newest: Newest = BTreeMap::new();
    for c in checks {
        if c.repository != repository || c.commit != commit {
            continue;
        }
        let Some(owner) = c.verify(machines) else { continue };
        let k = (c.workflow.clone(), c.name.clone());
        let rank = (c.run_id, c.attempt, c.finished);
        if newest.get(&k).is_none_or(|(have, _, _)| *have < rank) {
            newest.insert(k, (rank, c, owner));
        }
    }
    newest
        .into_values()
        .map(|(_, c, owner)| Counted {
            name: c.name.clone(),
            workflow: c.workflow.clone(),
            passed: matches!(c.conclusion, Conclusion::Success | Conclusion::Skipped | Conclusion::Neutral),
            authors_machine: owner == author,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(conclusion: Conclusion, attempt: u64) -> Check {
        Check {
            repository: "david/tool".into(),
            commit: "a".repeat(40),
            workflow: ".commonty/workflows/ci.yml".into(),
            name: "test".into(),
            event: "pull_request".into(),
            conclusion,
            run_id: 1,
            attempt,
            started: 10,
            finished: 20,
            machine: String::new(),
            sig: String::new(),
        }
    }

    #[test]
    fn only_known_machines_count_and_reruns_replace() {
        let home1 = SigningKey::from_bytes(&[1; 32]);
        let stranger = SigningKey::from_bytes(&[2; 32]);
        let mut machines = BTreeMap::new();
        machines.insert(hex::encode(home1.verifying_key().as_bytes()), "david".to_string());
        let failed = check(Conclusion::Failure, 1).sign(&home1).unwrap();
        let passed = check(Conclusion::Success, 2).sign(&home1).unwrap();
        let forged = check(Conclusion::Success, 3).sign(&stranger).unwrap();
        let all = vec![passed.clone(), failed.clone(), forged];
        let got = for_commit(&all, "david/tool", &"a".repeat(40), "lingyun", &machines);
        assert_eq!(got.len(), 1);
        assert!(got[0].passed && !got[0].authors_machine);
        // the author's own machine is marked so
        let mine = for_commit(&all, "david/tool", &"a".repeat(40), "david", &machines);
        assert!(mine[0].authors_machine);
        // a changed result breaks the signature
        let mut changed = failed.clone();
        changed.conclusion = Conclusion::Success;
        assert!(changed.verify(&machines).is_none());
        // another commit's check does not count
        assert!(for_commit(&all, "david/tool", &"b".repeat(40), "x", &machines).is_empty());
    }
}
