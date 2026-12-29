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
pub use commonty_control_jobs::checks::{Assignment, Check, Conclusion};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The controller's signed answer to "is runner B owned by author X", made
/// when asked from the keyed tag it keeps beside each box (it keeps no list
/// of who owns which; core/control/worker/src/engine.rs, runner-owner). It
/// says that one fact about that one author, and nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ownership {
    pub fleet: String,
    /// the runner's key (hex)
    pub runner: String,
    /// the author's username
    pub author: String,
    pub owned: bool,
    /// when the controller said so
    pub at: u64,
    pub signature: String,
}

impl Ownership {
    pub fn bytes(&self) -> Vec<u8> {
        let mut b = b"commonty-control/runner-owner/v1\0".to_vec();
        for f in [&self.fleet, &self.runner, &self.author] {
            b.extend_from_slice(&(f.len() as u64).to_be_bytes());
            b.extend_from_slice(f.as_bytes());
        }
        b.push(u8::from(self.owned));
        b.extend_from_slice(&self.at.to_be_bytes());
        b
    }
    /// Signed by the fleet's pinned controller key, for this fleet
    pub fn verify(&self, controller: &str, fleet: &str) -> bool {
        self.fleet == fleet
            && key_of(controller).zip(hex::decode(&self.signature).ok().and_then(|s| Signature::from_slice(&s).ok()))
                .is_some_and(|(k, sig)| k.verify_strict(&self.bytes(), &sig).is_ok())
    }
}

/// From statements of the controller (`controller`, the fleet's pinned key),
/// for each runner: whether `author` owns it, and when that was said. Only
/// statements that verify, for this fleet and this author; a runner with
/// none is taken as the author's (fails closed).
pub fn owners(statements: &[Ownership], controller: &str, fleet: &str, author: &str) -> BTreeMap<String, (bool, u64)> {
    let mut out: BTreeMap<String, (bool, u64)> = BTreeMap::new();
    for s in statements.iter().filter(|s| s.author == author && s.verify(controller, fleet)) {
        // the newest statement about a runner stands
        if out.get(&s.runner).is_none_or(|(_, at)| *at < s.at) {
            out.insert(s.runner.clone(), (s.owned, s.at));
        }
    }
    out
}

fn key_of(hex_key: &str) -> Option<VerifyingKey> {
    let b: [u8; 32] = hex::decode(hex_key).ok()?.try_into().ok()?;
    VerifyingKey::from_bytes(&b).ok()
}

fn facts(c: &Check, repository: &str, commit: &str, assigners: &BTreeSet<String>, authors_machine: bool, elsewhere: bool) -> CheckFacts {
    let a = &c.assignment;
    CheckFacts {
        signed_by_assigned_runner: c.signed_by_runner(),
        assignment_trusted: assigners.contains(&a.assigner) && a.valid(),
        matches_assignment: a.repository == repository && a.commit == commit,
        passed: matches!(c.conclusion, Conclusion::Success | Conclusion::Skipped | Conclusion::Neutral),
        authors_machine,
        elsewhere_required: elsewhere,
    }
}

/// What branch protection reads for one commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counted {
    pub name: String,
    pub workflow: String,
    pub passed: bool,
    pub authors_machine: bool,
    /// when its run was assigned
    pub issued: u64,
}

/// Per (workflow, name), the newest assigned run and attempt whose check
/// holds (a re-run replaces an older one, by the assigner's numbers), and
/// whether it passed under the rule: `owners` says, for each runner, whether
/// the pull request's author owns it and when the controller said so
/// (`owners()`): a runner with no statement, or one said before the run was
/// assigned (stale), is taken as the author's; `elsewhere` is the rule's "a
/// machine the pull request's author doesn't own".
pub fn for_commit(
    checks: &[Check],
    repository: &str,
    commit: &str,
    author: &str,
    assigners: &BTreeSet<String>,
    owners: &BTreeMap<String, (bool, u64)>,
    elsewhere: bool,
) -> Vec<Counted> {
    type Newest<'c> = BTreeMap<(String, String), ((u64, u64), &'c Check, bool)>;
    let mut newest: Newest = BTreeMap::new();
    for c in checks {
        let a = &c.assignment;
        let _ = author;
        let authors_machine = owners.get(&a.runner).is_none_or(|(owned, at)| *owned || *at < a.issued);
        let mut facts = facts(c, repository, commit, assigners, authors_machine, elsewhere);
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
            passed: check_counts(facts(c, repository, commit, assigners, authors_machine, elsewhere)),
            authors_machine,
            issued: c.assignment.issued,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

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

    const FLEET: &str = "fleet";
    // the controller's signed statement about a runner and an author
    fn says(controller: &SigningKey, runner: &SigningKey, author: &str, owned: bool, at: u64) -> Ownership {
        let mut o = Ownership {
            fleet: FLEET.into(), runner: hex::encode(runner.verifying_key().as_bytes()), author: author.into(),
            owned, at, signature: String::new(),
        };
        o.signature = hex::encode(controller.sign(&o.bytes()).to_bytes());
        o
    }

    #[test]
    fn only_assigned_runs_count() {
        let controller = SigningKey::from_bytes(&[1; 32]);
        let home1 = SigningKey::from_bytes(&[2; 32]);
        let other_box = SigningKey::from_bytes(&[3; 32]);
        let assigners = BTreeSet::from([hex::encode(controller.verifying_key().as_bytes())]);
        let ckey = hex::encode(controller.verifying_key().as_bytes());
        // david owns home1, lingyun the other box: as the controller says when asked
        let said = [
            says(&controller, &home1, "david", true, 5),
            says(&controller, &home1, "lingyun", false, 5),
            says(&controller, &other_box, "lingyun", true, 5),
        ];
        let of = |author: &str| owners(&said, &ckey, FLEET, author);
        let commit = "a".repeat(40);
        let failed = check(assignment(&home1, 5, 1, &controller), Conclusion::Failure, &home1);
        let passed = check(assignment(&home1, 5, 2, &controller), Conclusion::Success, &home1);
        let got = for_commit(&[failed.clone(), passed.clone()], "david/tool", &commit, "lingyun", &assigners, &of("lingyun"), false);
        assert_eq!(got.len(), 1);
        assert!(got[0].passed && !got[0].authors_machine);
        // a runner cannot sign a check for a run assigned to another
        let theirs = assignment(&home1, 9, 1, &controller);
        assert!(Check { assignment: theirs.clone(), event: "push".into(), conclusion: Conclusion::Success, started: 1, finished: 2, sig: String::new() }
            .sign(&other_box)
            .is_err());
        // nor make up an assignment with a big run number: it is not the controller's
        let made_up = check(assignment(&other_box, 1_000_000, 1, &other_box), Conclusion::Success, &other_box);
        let got = for_commit(&[failed.clone(), made_up], "david/tool", &commit, "x", &assigners, &of("x"), false);
        assert!(!got[0].passed);
        // a changed conclusion breaks the runner's signature
        let mut changed = failed.clone();
        changed.conclusion = Conclusion::Success;
        assert!(for_commit(&[changed], "david/tool", &commit, "x", &assigners, &of("x"), false).is_empty());
        // another commit's check does not count here
        assert!(for_commit(std::slice::from_ref(&passed), "david/tool", &"b".repeat(40), "x", &assigners, &of("x"), false).is_empty());
        // the rule "not on the author's machine": the author owns home1
        let got = for_commit(std::slice::from_ref(&passed), "david/tool", &commit, "david", &assigners, &of("david"), true);
        assert!(got[0].authors_machine && !got[0].passed);
        let got = for_commit(std::slice::from_ref(&passed), "david/tool", &commit, "david", &assigners, &of("david"), false);
        assert!(got[0].passed);
        // lingyun's pull request checked on home1, which she does not own: met
        let got = for_commit(std::slice::from_ref(&passed), "david/tool", &commit, "lingyun", &assigners, &of("lingyun"), true);
        assert!(got[0].passed && !got[0].authors_machine);
    }

    #[test]
    fn the_rule_fails_closed_without_a_good_statement() {
        let controller = SigningKey::from_bytes(&[1; 32]);
        let home1 = SigningKey::from_bytes(&[2; 32]);
        let stranger = SigningKey::from_bytes(&[9; 32]);
        let assigners = BTreeSet::from([hex::encode(controller.verifying_key().as_bytes())]);
        let ckey = hex::encode(controller.verifying_key().as_bytes());
        let commit = "a".repeat(40);
        let passed = check(assignment(&home1, 5, 1, &controller), Conclusion::Success, &home1);
        let run = |said: &[Ownership]| {
            for_commit(std::slice::from_ref(&passed), "david/tool", &commit, "lingyun", &assigners, &owners(said, &ckey, FLEET, "lingyun"), true)[0].passed
        };
        // none at all
        assert!(!run(&[]));
        // signed by someone else, for another fleet, for another author, or altered
        assert!(!run(&[says(&stranger, &home1, "lingyun", false, 5)]));
        let mut other_fleet = says(&controller, &home1, "lingyun", false, 5);
        other_fleet.fleet = "elsewhere".into();
        assert!(!run(&[other_fleet]));
        assert!(!run(&[says(&controller, &home1, "ravi", false, 5)]));
        let mut altered = says(&controller, &home1, "lingyun", true, 5);
        altered.owned = false;
        assert!(!run(&[altered]));
        // said before the run was assigned (stale): not enough
        assert!(!run(&[says(&controller, &home1, "lingyun", false, 0)]));
        // the newest statement stands: owned since, so not met
        assert!(!run(&[says(&controller, &home1, "lingyun", false, 5), says(&controller, &home1, "lingyun", true, 7)]));
        // a good one: met
        assert!(run(&[says(&controller, &home1, "lingyun", false, 5)]));
    }

    // the controller signs these bytes (core/control/worker, runner-owner):
    // both sides hold this vector
    #[test]
    fn the_statement_bytes_are_fixed() {
        let o = Ownership { fleet: "f".into(), runner: "r".into(), author: "a".into(), owned: true, at: 7, signature: String::new() };
        assert_eq!(hex::encode(o.bytes()), "636f6d6d6f6e74792d636f6e74726f6c2f72756e6e65722d6f776e65722f763100000000000000000166000000000000000172000000000000000161010000000000000007");
    }
}
