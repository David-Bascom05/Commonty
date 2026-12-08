// A job's result as a check on its commit (docs/design/ci.md, Checks). The
// run is first assigned: an assigner the reader trusts (the controller for
// a placed job, the repository owner's device for one sent to the owner's
// own box) signs which runner runs which repository, commit, workflow, job,
// run and attempt. The runner signs the check carrying that assignment.
// Readers count a check only by commonty_ci_core::checks::check_counts, and
// rank re-runs by the assignment's numbers, never the runner's. The fold
// gives branch protection's required checks what they read (git.md:
// `CheckRun { name, workflow, passed, authors_machine }`).

use commonty_ci_core::checks::{check_counts, CheckFacts};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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
        self.assignment.valid() && plain(&self.event) && self.finished >= self.started && verify_hex(&self.assignment.runner, &self.message(), &self.sig)
    }

    fn facts(&self, repository: &str, commit: &str, assigners: &BTreeSet<String>, authors_machine: bool, elsewhere: bool) -> CheckFacts {
        let a = &self.assignment;
        CheckFacts {
            signed_by_assigned_runner: plain(&self.event)
                && self.finished >= self.started
                && verify_hex(&a.runner, &self.message(), &self.sig),
            assignment_trusted: assigners.contains(&a.assigner) && a.valid(),
            matches_assignment: a.repository == repository && a.commit == commit,
            passed: matches!(self.conclusion, Conclusion::Success | Conclusion::Skipped | Conclusion::Neutral),
            authors_machine,
            elsewhere_required: elsewhere,
        }
    }
}

/// What branch protection reads for one commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counted {
    pub name: String,
    pub workflow: String,
    pub passed: bool,
    pub authors_machine: bool,
}

/// Per (workflow, name), the newest assigned run and attempt whose check
/// holds (a re-run replaces an older one, by the assigner's numbers), and
/// whether it passed under the rule: `machines` maps a runner's key to the
/// account that owns it; `elsewhere` is the rule's "a machine the pull
/// request's author doesn't own".
pub fn for_commit(
    checks: &[Check],
    repository: &str,
    commit: &str,
    author: &str,
    assigners: &BTreeSet<String>,
    machines: &BTreeMap<String, String>,
    elsewhere: bool,
) -> Vec<Counted> {
    type Newest<'c> = BTreeMap<(String, String), ((u64, u64), &'c Check, bool)>;
    let mut newest: Newest = BTreeMap::new();
    for c in checks {
        let a = &c.assignment;
        let authors_machine = machines.get(&a.runner).is_some_and(|o| o == author);
        let mut facts = c.facts(repository, commit, assigners, authors_machine, elsewhere);
        // a check that does not hold is not a run at all; one that failed is
        facts.passed = true;
        facts.elsewhere_required = false;
        if !check_counts(facts) {
            continue;
        }
        let key = (a.workflow.clone(), a.name.clone());
        let rank = (a.run_id, a.attempt);
        if newest.get(&key).is_none_or(|(have, _, _)| *have < rank) {
            newest.insert(key, (rank, c, authors_machine));
        }
    }
    newest
        .into_values()
        .map(|(_, c, authors_machine)| Counted {
            name: c.assignment.name.clone(),
            workflow: c.assignment.workflow.clone(),
            passed: check_counts(c.facts(repository, commit, assigners, authors_machine, elsewhere)),
            authors_machine,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assignment(runner: &SigningKey, run_id: u64, attempt: u64, controller: &SigningKey) -> Assignment {
        Assignment {
            repository: "david/tool".into(),
            commit: "a".repeat(40),
            workflow: ".commonty/workflows/ci.yml".into(),
            name: "test".into(),
            run_id,
            attempt,
            runner: hex::encode(runner.verifying_key().as_bytes()),
            issued: 1,
            assigner: String::new(),
            sig: String::new(),
        }
        .sign(controller)
        .unwrap()
    }

    fn check(a: Assignment, conclusion: Conclusion, runner: &SigningKey) -> Check {
        Check { assignment: a, event: "pull_request".into(), conclusion, started: 1, finished: 2, sig: String::new() }
            .sign(runner)
            .unwrap()
    }

    #[test]
    fn only_assigned_runs_count() {
        let controller = SigningKey::from_bytes(&[1; 32]);
        let home1 = SigningKey::from_bytes(&[2; 32]);
        let other_box = SigningKey::from_bytes(&[3; 32]);
        let assigners = BTreeSet::from([hex::encode(controller.verifying_key().as_bytes())]);
        let machines = BTreeMap::from([
            (hex::encode(home1.verifying_key().as_bytes()), "david".to_string()),
            (hex::encode(other_box.verifying_key().as_bytes()), "lingyun".to_string()),
        ]);
        let commit = "a".repeat(40);
        let failed = check(assignment(&home1, 5, 1, &controller), Conclusion::Failure, &home1);
        let passed = check(assignment(&home1, 5, 2, &controller), Conclusion::Success, &home1);
        let got = for_commit(&[failed.clone(), passed.clone()], "david/tool", &commit, "lingyun", &assigners, &machines, false);
        assert_eq!(got.len(), 1);
        assert!(got[0].passed && !got[0].authors_machine);
        // a runner cannot sign a check for a run assigned to another
        let theirs = assignment(&home1, 9, 1, &controller);
        assert!(Check { assignment: theirs.clone(), event: "push".into(), conclusion: Conclusion::Success, started: 1, finished: 2, sig: String::new() }
            .sign(&other_box)
            .is_err());
        // nor make up an assignment with a big run number: it is not the controller's
        let made_up = check(assignment(&other_box, 1_000_000, 1, &other_box), Conclusion::Success, &other_box);
        let got = for_commit(&[failed.clone(), made_up], "david/tool", &commit, "x", &assigners, &machines, false);
        assert!(!got[0].passed);
        // a changed conclusion breaks the runner's signature
        let mut changed = failed.clone();
        changed.conclusion = Conclusion::Success;
        assert!(for_commit(&[changed], "david/tool", &commit, "x", &assigners, &machines, false).is_empty());
        // another commit's check does not count here
        assert!(for_commit(std::slice::from_ref(&passed), "david/tool", &"b".repeat(40), "x", &assigners, &machines, false).is_empty());
        // the rule "not on the author's machine": the author owns home1
        let got = for_commit(std::slice::from_ref(&passed), "david/tool", &commit, "david", &assigners, &machines, true);
        assert!(got[0].authors_machine && !got[0].passed);
        let got = for_commit(&[passed], "david/tool", &commit, "david", &assigners, &machines, false);
        assert!(got[0].passed);
    }
}
