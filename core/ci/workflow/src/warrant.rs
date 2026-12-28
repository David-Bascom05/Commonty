//! A device's signed word on what one run may do (docs/design/ci.md, Runs on
//! the box): which boxes, which repository and commit, which jobs, what each
//! may read and write, and until when. The box has no other authority, so
//! the app need not be there. Whether a job starts and whether a record
//! counts is decided in commonty_ci_core::warrant, from facts found here.

use crate::Planned;
use commonty_ci_core::trigger::{Secrets, TriggerDecision};
use commonty_ci_core::warrant::{box_may_try_again, may_start, record_counts, RecordFacts, StartFacts};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const DOMAIN: &[u8] = b"commonty/ci/warrant/v1\0";
/// How long a standing pack lasts without a push
pub const LONGEST: u64 = 366 * 86_400;
/// How far a device's clock may be ahead of the box's
pub const AHEAD: u64 = 600;
const MOST_JOBS: usize = 1000;
const MOST_BOXES: usize = 100;
const MOST_NAMED: usize = 100;

/// Something a job may write besides its own result
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Write {
    /// a release on this tag
    Release(String),
    /// a version of this package (`npm/name`)
    Package(String),
    /// commits to this branch, never forced
    Push(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub workflow: String,
    pub job: String,
    /// the names of the secrets it may ask for
    pub secrets: BTreeSet<String>,
    pub writes: BTreeSet<Write>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Warrant {
    /// `owner/name`
    pub repository: String,
    pub public: bool,
    pub commit: String,
    /// 128 random bits, hex: no two devices ever pick the same
    pub number: String,
    /// the run's boxes, by their signing keys (hex)
    pub boxes: BTreeSet<String>,
    /// each workflow file the run may read, with its bytes' SHA-256
    pub workflows: BTreeMap<String, String>,
    pub jobs: Vec<Job>,
    pub outsider: bool,
    pub issued: u64,
    pub ends: u64,
    pub signer: [u8; 32],
    pub sig: String,
}

/// A job a box is about to start, as the box itself worked it out
pub struct Start<'a> {
    pub this_box: &'a str,
    pub own_box: bool,
    pub repository: &'a str,
    pub commit: &'a str,
    pub workflow: &'a str,
    /// of the workflow file the box has
    pub workflow_digest: &'a str,
    pub job: &'a str,
    pub secrets: &'a BTreeSet<String>,
    pub now: u64,
}

/// A record a box signed, as its reader checked it
pub struct Record<'a> {
    /// the key its signature holds under
    pub by: &'a str,
    pub own_box: bool,
    /// the run's number, as the record's signature covers it
    pub number: &'a str,
    pub repository: &'a str,
    pub commit: &'a str,
    pub workflow: &'a str,
    pub workflow_digest: &'a str,
    pub job: &'a str,
    pub newest_attempt: bool,
    /// None: the job's result or check
    pub write: Option<&'a Write>,
}

fn hex_of(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn plain(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}

/// A new run's number
pub fn number() -> Result<String, String> {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
    Ok(hex::encode(b))
}

/// The jobs of a plan that may run, each with what it may read and write:
/// `secrets` and `writes` say so for a (workflow, job), and are asked for no
/// job the trigger rules (commonty_ci_core::trigger) gave none
pub fn jobs(plan: &[Planned], secrets: &dyn Fn(&str, &str) -> BTreeSet<String>, writes: &dyn Fn(&str, &str) -> BTreeSet<Write>) -> Vec<Job> {
    plan.iter()
        .filter_map(|p| {
            let TriggerDecision::Run(_, given) = p.decision else { return None };
            Some(Job {
                workflow: p.workflow.clone(),
                job: p.job.clone(),
                secrets: if given == Secrets::None { BTreeSet::new() } else { secrets(&p.workflow, &p.job) },
                writes: writes(&p.workflow, &p.job),
            })
        })
        .collect()
}

impl Warrant {
    fn message(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.sig.clear();
        let mut m = DOMAIN.to_vec();
        // a map of strings and numbers: it cannot fail, and an empty message
        // would verify nowhere
        m.extend_from_slice(&serde_json::to_vec(&unsigned).unwrap_or_default());
        m
    }

    pub fn sign(self, device: &SigningKey) -> Warrant {
        self.sign_by(device.verifying_key().to_bytes(), &|m| device.sign(m).to_bytes())
    }

    /// Signed by a key held elsewhere (the device's key in the app)
    pub fn sign_by(mut self, public: [u8; 32], sign: &dyn Fn(&[u8]) -> [u8; 64]) -> Warrant {
        self.signer = public;
        self.sig.clear();
        self.sig = hex::encode(sign(&self.message()));
        self
    }

    /// Its signature holds under the key it names. Whether that key counts
    /// is the reader's to say, by the account's chain
    pub fn signed(&self) -> bool {
        let sig = hex::decode(&self.sig).ok().and_then(|s| Signature::from_slice(&s).ok());
        VerifyingKey::from_bytes(&self.signer).ok().zip(sig).is_some_and(|(k, s)| k.verify_strict(&self.message(), &s).is_ok())
    }

    pub fn shape_ok(&self) -> bool {
        let named: BTreeSet<(&str, &str)> = self.jobs.iter().map(|j| (j.workflow.as_str(), j.job.as_str())).collect();
        self.repository.split_once('/').is_some_and(|(o, r)| plain(o) && plain(r) && !r.contains('/'))
            && hex_of(&self.commit, 40)
            && hex_of(&self.number, 32)
            && (1..=MOST_BOXES).contains(&self.boxes.len())
            && self.boxes.iter().all(|b| hex_of(b, 64))
            && self.workflows.iter().all(|(p, d)| plain(p) && hex_of(d, 64))
            && (1..=MOST_JOBS).contains(&self.jobs.len())
            && named.len() == self.jobs.len()
            && self.jobs.iter().all(|j| {
                plain(&j.job)
                    && self.workflows.contains_key(&j.workflow)
                    && j.secrets.len() <= MOST_NAMED
                    && j.writes.len() <= MOST_NAMED
                    && j.secrets.iter().all(|s| plain(s))
                    && j.writes.iter().all(|w| match w {
                        Write::Release(n) | Write::Package(n) | Write::Push(n) => plain(n),
                    })
            })
            && self.issued < self.ends
            && self.ends - self.issued <= LONGEST
    }

    pub fn job(&self, workflow: &str, job: &str) -> Option<&Job> {
        self.jobs.iter().find(|j| j.workflow == workflow && j.job == job)
    }

    fn same_source(&self, repository: &str, commit: &str, workflow: &str, digest: &str) -> bool {
        self.repository == repository && self.commit == commit && self.workflows.get(workflow).is_some_and(|d| d == digest)
    }

    /// Whether the box may start this job now. `counts`: the signer is a
    /// device the repository's owner lets start runs, at this moment
    pub fn may_start(&self, s: &Start, counts: &dyn Fn(&[u8; 32]) -> bool) -> Result<(), String> {
        let job = self.job(s.workflow, s.job);
        let f = StartFacts {
            signer_counts: self.shape_ok() && self.signed() && counts(&self.signer),
            names_this_box: self.boxes.contains(s.this_box),
            own_box: s.own_box,
            public: self.public,
            same_source: self.same_source(s.repository, s.commit, s.workflow, s.workflow_digest),
            job_listed: job.is_some(),
            over: s.now >= self.ends || s.now.saturating_add(AHEAD) < self.issued,
            outsider: self.outsider,
            wants_secret: !s.secrets.is_empty(),
            secrets_listed: job.is_some_and(|j| s.secrets.is_subset(&j.secrets)),
        };
        if may_start(f) {
            return Ok(());
        }
        Err(match f {
            StartFacts { signer_counts: false, .. } => "no current device of the owner's signed this run",
            StartFacts { names_this_box: false, .. } => "the run is for another box",
            StartFacts { own_box: false, public: false, .. } => "private code runs only on its owner's boxes",
            StartFacts { same_source: false, .. } => "the run is of another commit or workflow",
            StartFacts { job_listed: false, .. } => "the run has no such job",
            StartFacts { over: true, .. } => "the run's time is over",
            _ => "the job asks for a secret it was not given",
        }
        .into())
    }

    /// Whether a box's record counts. `counted`: the signer was such a
    /// device when it made the warrant, by what the account keeps of a device
    /// that left: `issued` is the signer's own word and proves nothing
    pub fn counts(&self, r: &Record, counted: &dyn Fn(&[u8; 32]) -> bool) -> bool {
        let job = self.job(r.workflow, r.job);
        record_counts(RecordFacts {
            signer_counted: self.shape_ok() && self.signed() && counted(&self.signer),
            by_a_named_box: self.boxes.contains(r.by),
            own_box: r.own_box,
            same_run: r.number == self.number,
            same_source: self.same_source(r.repository, r.commit, r.workflow, r.workflow_digest),
            job_listed: job.is_some(),
            outsider: self.outsider,
            newest_attempt: r.newest_attempt,
            writes: r.write.is_some(),
            write_listed: r.write.is_some_and(|w| job.is_some_and(|j| j.writes.contains(w))),
        })
    }

    /// Whether the box may run the job once more by itself, after a power
    /// cut or for a retry
    pub fn may_try_again(&self, workflow: &str, job: &str) -> bool {
        self.job(workflow, job).is_some_and(|j| box_may_try_again(!j.secrets.is_empty(), !j.writes.is_empty()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // what it is called, and what it does to a warrant
    type Change = (&'static str, &'static dyn Fn(&mut Warrant));

    const FLOW: &str = ".commonty/workflows/ci.yml";
    fn set<T: Ord>(all: impl IntoIterator<Item = T>) -> BTreeSet<T> {
        all.into_iter().collect()
    }
    fn device() -> SigningKey {
        SigningKey::from_bytes(&[1; 32])
    }
    fn warrant() -> Warrant {
        Warrant {
            repository: "ann/tool".into(),
            public: false,
            commit: "a".repeat(40),
            number: "0f".repeat(16),
            boxes: set(["b".repeat(64)]),
            workflows: [(FLOW.to_string(), "d".repeat(64))].into(),
            jobs: vec![
                Job { workflow: FLOW.into(), job: "test".into(), secrets: set([]), writes: set([]) },
                Job { workflow: FLOW.into(), job: "ship".into(), secrets: set(["NPM".to_string()]), writes: set([Write::Release("v1".into())]) },
            ],
            outsider: false,
            issued: 1_000,
            ends: 2_000,
            signer: [0; 32],
            sig: String::new(),
        }
    }
    fn hers(k: &[u8; 32]) -> bool {
        *k == device().verifying_key().to_bytes()
    }
    struct Asked {
        this_box: String,
        own_box: bool,
        repository: &'static str,
        commit: String,
        workflow: &'static str,
        digest: String,
        job: &'static str,
        secrets: BTreeSet<String>,
        now: u64,
    }
    fn asked() -> Asked {
        Asked { this_box: "b".repeat(64), own_box: true, repository: "ann/tool", commit: "a".repeat(40), workflow: FLOW, digest: "d".repeat(64), job: "ship", secrets: set(["NPM".to_string()]), now: 1_500 }
    }
    fn start(w: &Warrant, a: &Asked) -> Result<(), String> {
        w.may_start(
            &Start { this_box: &a.this_box, own_box: a.own_box, repository: a.repository, commit: &a.commit, workflow: a.workflow, workflow_digest: &a.digest, job: a.job, secrets: &a.secrets, now: a.now },
            &hers,
        )
    }

    #[test]
    fn only_what_the_warrant_names_starts() {
        let w = warrant().sign(&device());
        start(&w, &asked()).unwrap();
        start(&w, &Asked { job: "test", secrets: set([]), ..asked() }).unwrap();
        for (what, a) in [
            ("another box", Asked { this_box: "c".repeat(64), ..asked() }),
            ("not the owner's box", Asked { own_box: false, job: "test", secrets: set([]), ..asked() }),
            ("another repository", Asked { repository: "ann/other", ..asked() }),
            ("another commit", Asked { commit: "e".repeat(40), ..asked() }),
            ("another workflow", Asked { workflow: ".commonty/workflows/x.yml", ..asked() }),
            ("a changed workflow", Asked { digest: "e".repeat(64), ..asked() }),
            ("a job that is not there", Asked { job: "deploy", secrets: set([]), ..asked() }),
            ("another job's secret", Asked { job: "test", ..asked() }),
            ("one secret more", Asked { secrets: set(["NPM".to_string(), "AWS".to_string()]), ..asked() }),
            ("after its end", Asked { now: 2_000, ..asked() }),
            ("long before it was made", Asked { now: 1_000 - AHEAD - 1, ..asked() }),
        ] {
            assert!(start(&w, &a).is_err(), "{what}");
        }
        start(&w, &Asked { now: 1_000 - AHEAD, ..asked() }).unwrap();
    }

    #[test]
    fn only_the_owners_devices_are_heard() {
        // unsigned, signed by another, or a removed device
        assert!(start(&warrant(), &asked()).is_err());
        assert!(start(&warrant().sign(&SigningKey::from_bytes(&[2; 32])), &asked()).is_err());
        let w = warrant().sign(&device());
        let a = asked();
        let s = Start { this_box: &a.this_box, own_box: true, repository: a.repository, commit: &a.commit, workflow: FLOW, workflow_digest: &a.digest, job: "ship", secrets: &a.secrets, now: 1_500 };
        assert_eq!(w.may_start(&s, &|_| false).unwrap_err(), "no current device of the owner's signed this run");
        // her key named, another's signature
        let mut forged = warrant().sign(&SigningKey::from_bytes(&[2; 32]));
        forged.signer = device().verifying_key().to_bytes();
        assert!(!forged.signed());
    }

    // whatever a box changes in it, it starts nothing
    #[test]
    fn a_changed_warrant_starts_nothing() {
        let w = warrant().sign(&device());
        let changes: [Change; 9] = [
            ("another repository", &|w| w.repository = "ann/other".into()),
            ("public", &|w| w.public = true),
            ("commit", &|w| w.commit = "e".repeat(40)),
            ("number", &|w| w.number = "1f".repeat(16)),
            ("a box", &|w| { w.boxes.insert("c".repeat(64)); }),
            ("a workflow", &|w| { w.workflows.insert(FLOW.into(), "e".repeat(64)); }),
            ("a secret", &|w| { w.jobs[0].secrets.insert("NPM".into()); }),
            ("a write", &|w| { w.jobs[0].writes.insert(Write::Push("main".into())); }),
            ("its end", &|w| w.ends += 1),
        ];
        for (what, change) in changes {
            let mut bad = w.clone();
            change(&mut bad);
            assert!(!bad.signed(), "{what}");
            assert!(start(&bad, &asked()).is_err(), "{what}");
        }
        // and through JSON it is the same warrant
        let back: Warrant = serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert!(back.signed() && back == w);
    }

    #[test]
    fn a_warrant_of_no_shape_starts_nothing() {
        let bad: [Change; 7] = [
            ("no box", &|w| w.boxes.clear()),
            ("a job twice", &|w| { let j = Job { writes: set([Write::Push("main".into())]), ..w.jobs[0].clone() }; w.jobs.push(j); }),
            ("a job of a workflow it does not have", &|w| w.jobs[0].workflow = "x.yml".into()),
            ("over before it began", &|w| w.ends = w.issued),
            ("for ever", &|w| w.ends = u64::MAX),
            ("a short number", &|w| w.number = "0f".into()),
            ("a name with a line break", &|w| { w.jobs[1].writes.insert(Write::Push("a\nb".into())); }),
        ];
        for (what, change) in bad {
            let mut w = warrant();
            change(&mut w);
            let w = w.sign(&device());
            assert!(w.signed() && !w.shape_ok(), "{what}");
            assert!(start(&w, &asked()).is_err(), "{what}");
        }
    }

    #[test]
    fn an_outsiders_run_gets_no_secret_and_writes_only_results() {
        let w = Warrant { outsider: true, public: true, ..warrant() }.sign(&device());
        assert!(start(&w, &asked()).is_err());
        start(&w, &Asked { job: "test", secrets: set([]), own_box: false, ..asked() }).unwrap();
        let (by, commit, digest, release) = ("b".repeat(64), "a".repeat(40), "d".repeat(64), Write::Release("v1".into()));
        let r = |write| Record { by: &by, own_box: true, number: &w.number, repository: "ann/tool", commit: &commit, workflow: FLOW, workflow_digest: &digest, job: "ship", newest_attempt: true, write };
        assert!(w.counts(&r(None), &hers));
        assert!(!w.counts(&r(Some(&release)), &hers));
    }

    #[test]
    fn a_record_past_its_warrant_counts_for_nobody() {
        let w = warrant().sign(&device());
        let (by, other, commit, digest) = ("b".repeat(64), "c".repeat(64), "a".repeat(40), "d".repeat(64));
        let (v1, v2, push) = (Write::Release("v1".into()), Write::Release("v2".into()), Write::Push("main".into()));
        let r = |job: &'static str, write| Record { by: &by, own_box: true, number: &w.number, repository: "ann/tool", commit: &commit, workflow: FLOW, workflow_digest: &digest, job, newest_attempt: true, write };
        assert!(w.counts(&r("ship", Some(&v1)), &hers) && w.counts(&r("test", None), &hers));
        assert!(!w.counts(&r("ship", Some(&v2)), &hers), "another tag");
        assert!(!w.counts(&r("ship", Some(&push)), &hers), "a push it may not make");
        assert!(!w.counts(&r("test", Some(&v1)), &hers), "another job's release");
        assert!(!w.counts(&Record { by: &other, ..r("ship", None) }, &hers), "a box it does not name");
        assert!(!w.counts(&Record { own_box: false, ..r("ship", Some(&v1)) }, &hers), "anothers box makes no release");
        let again = Warrant { number: "1e".repeat(16), ..warrant() }.sign(&device());
        assert!(!again.counts(&r("ship", Some(&v1)), &hers), "another run of the same commit");
        assert!(!w.counts(&Record { newest_attempt: false, ..r("ship", None) }, &hers), "an older attempt");
        assert!(!w.counts(&r("ship", None), &|_| false), "a device that never counted");
        assert!(w.may_try_again(FLOW, "test") && !w.may_try_again(FLOW, "ship") && !w.may_try_again(FLOW, "none"));
    }

    // the trigger rules stand above what the device would give
    #[test]
    fn a_job_that_waits_is_not_in_it_and_one_without_secrets_gets_none() {
        use crate::{event::{Event, Repo}, plan, Facts, Settings, Who};
        use commonty_ci_core::trigger::SecretMode;
        let repo = Repo { owner: "ann".into(), name: "tool".into(), default_branch: "main".into(), public: true };
        let flow = b"on: [push, pull_request]\njobs:\n  a:\n    runs-on: nixos\n    steps: [{run: make}]\n  b:\n    runs-on: nixos\n    steps: [{run: make, env: {K: '${{ secrets.NPM }}'}}]\n".to_vec();
        let files = [(FLOW.to_string(), flow)];
        let made = |event: &Event, writer, approved| {
            let settings = Settings::default();
            let facts = Facts { repo: &repo, settings: &settings, account_mode: SecretMode::Broker, who: Who { writer, approved }, allowance_left: true, run_id: 1, run_number: 1 };
            jobs(&plan(&facts, &files, event).jobs, &|_, _| set(["NPM".to_string()]), &|_, _| set([]))
        };
        let push = Event::push(&repo, "refs/heads/main", &"0".repeat(40), &"a".repeat(40), false, "ann", None, vec![]);
        let given = |j: &[Job]| j.iter().map(|j| (j.job.clone(), j.secrets.len())).collect::<Vec<_>>();
        assert_eq!(given(&made(&push, true, false)), [("a".to_string(), 0), ("b".to_string(), 1)]);
        let theirs = Event { name: "pull_request".into(), action: Some("opened".into()), base_ref: Some("main".into()), fork: true, ..push };
        assert!(made(&theirs, false, false).is_empty());
        assert_eq!(given(&made(&theirs, false, true)), [("a".to_string(), 0), ("b".to_string(), 0)]);
    }

    #[test]
    fn two_devices_number_two_runs() {
        let (a, b) = (number().unwrap(), number().unwrap());
        assert!(a != b && Warrant { number: a, ..warrant() }.shape_ok());
    }
}
