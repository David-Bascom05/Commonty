// A public job on the box (docs/design/ci.md, Carrying a public job): its
// deliveries read from the submitter's space in the box's store, the source
// bundled by the box at the notice's commit, and its results put back with
// the box's signed check of the run.
use commonty_control_jobs::{digest, objects, Deliveries};
use commonty_control_jobs::checks::{Assignment, Check, Conclusion};
use commonty_control_agent::private::{self, Bundler, CheckStub, Executor};
use commonty_control_worker::jobs::{ObjectRef, PublicNotice};
use commonty_control_worker::protocol::{EffectClass, JobAssignment, ResourceRequest};
use commonty_storage::boxes::{MemStore, PieceStore};
use ed25519_dalek::SigningKey;
use std::collections::BTreeMap;

const ID: &str = "abababababababababababababababababababababababababababababababab";

#[derive(Default)]
struct Exec {
    calls: Vec<(String, serde_json::Value)>,
    blobs: BTreeMap<String, Vec<u8>>,
    state: String,
}
impl Executor for Exec {
    fn call(&mut self, command: &str, input: &[u8]) -> Result<serde_json::Value, String> {
        use base64::Engine;
        let v: serde_json::Value = serde_json::from_slice(input).unwrap_or(serde_json::Value::Null);
        self.calls.push((command.into(), v.clone()));
        Ok(match command {
            "secure-stage" => serde_json::json!({ "id": ID, "job": "x", "source": "y", "public": {
                "revision": "c".repeat(40), "workflow": ".commonty/workflows/ci.yml", "job_name": "test",
                "event": "push", "repository": "ann/tool",
            }}),
            "reconcile" => {
                let result = self.blobs.iter().find(|(_, b)| b.starts_with(b"{")).map(|(d, _)| d.clone());
                serde_json::json!({ "state": self.state, "candidate": { "result": result } })
            }
            "local-read" => {
                let b = &self.blobs[v["digest"].as_str().unwrap()];
                serde_json::json!({ "bytes": base64::engine::general_purpose::STANDARD.encode(b), "eof": true })
            }
            "local-live" => self.blobs.get("live").map_or(serde_json::Value::Null, |b| base64::engine::general_purpose::STANDARD.encode(b).into()),
            _ => serde_json::json!({}),
        })
    }
}

#[test]
fn a_running_jobs_log_is_put_where_its_sender_reads_it_and_goes_with_the_job() {
    let (store, mut exec, a, mut last) = (MemStore::new(1 << 30), Exec::default(), assignment(&"77".repeat(32)), String::new());
    assert!(!private::follow(&a, &mut last, &store, &mut exec).unwrap(), "it printed nothing yet");
    for sealed in [b"one".to_vec(), b"one two".to_vec()] {
        exec.blobs.insert("live".into(), sealed.clone());
        assert!(private::follow(&a, &mut last, &store, &mut exec).unwrap());
        assert!(!private::follow(&a, &mut last, &store, &mut exec).unwrap(), "put once");
        assert_eq!(store.get(&objects::live(&a.job)).unwrap(), sealed);
    }
    private::unfollow(&a.job, &store);
    assert!(store.get(&objects::live(&a.job)).is_err());
}

struct Maker(Vec<(String, String, String)>, bool);
impl Bundler for Maker {
    fn bundle(&mut self, space: &str, repo: &str, commit: &str, out: &std::path::Path) -> Result<(), String> {
        self.0.push((space.into(), repo.into(), commit.into()));
        if !self.1 {
            return Err("the commit is not reachable from a signed tip".into());
        }
        std::fs::write(out, b"bundle").map_err(|e| e.to_string())
    }
}

fn assignment(job: &str) -> JobAssignment {
    JobAssignment {
        id: 7, job: job.into(), subject: "33".repeat(32), attempt: 1, generation: 1, box_id: 2, box_epoch: 1,
        contract: "44".repeat(32), release: "55".repeat(32), manifest: "66".repeat(32),
        architecture: Some("x86_64".into()), capabilities: vec!["ci-image:nixos".into()],
        requirements: ResourceRequest { cpu_millis: 1000, memory_bytes: 1 << 30, scratch_bytes: 1 << 33, named: vec![] },
        grants: vec![], effect: EffectClass::Pure, checkpoint: None, budget_minutes: 60,
    }
}

fn stub_of(runner: &str, commit: &str, repository: &str, workflow: &str, name: &str, event: &str) -> String {
    let device = SigningKey::from_bytes(&[21; 32]);
    let a = Assignment {
        repository: repository.into(), commit: commit.into(), workflow: workflow.into(),
        name: name.into(), run_id: 9, attempt: 1, runner: runner.into(), issued: 100,
        assigner: String::new(), sig: String::new(),
    }
    .sign(&device)
    .unwrap();
    serde_json::to_string(&CheckStub { assignment: a, event: event.into() }).unwrap()
}

fn check_stub(runner: &str, commit: &str) -> String {
    stub_of(runner, commit, "ann/tool", ".commonty/workflows/ci.yml", "test", "push")
}

fn notice(store: &dyn PieceStore, job: &str, runner: &str) -> PublicNotice {
    let d = Deliveries { assignment: assignment(job), prepare: hex::encode(b"prepare"), execute: hex::encode(b"execute") };
    let delivery = objects::put(&[store], &serde_json::to_vec(&d).unwrap()).unwrap();
    PublicNotice {
        job: "11".repeat(32), box_key: runner.into(), space: "22".repeat(32), delivery,
        repo: "tool".into(), commit: "c".repeat(40), assignment: check_stub(runner, &"c".repeat(40)), source: None, sent: 1,
    }
}

#[test]
fn a_public_job_is_bundled_staged_and_checked_on_the_box() {
    let me = SigningKey::from_bytes(&[9; 32]);
    let me_hex = hex::encode(me.verifying_key().to_bytes());
    let store = MemStore::new(1 << 30);
    let work = tempfile::tempdir().unwrap();
    let ready: std::collections::BTreeSet<String> = ["nixos".to_string()].into();
    let n = notice(&store, &"11".repeat(32), &me_hex);

    // deliveries for another job are refused before anything is staged
    let other = notice(&store, &"12".repeat(32), &me_hex);
    let mut wrong = n.clone();
    wrong.delivery = other.delivery;
    let mut exec = Exec::default();
    assert!(private::start_public(&wrong, &store, &mut exec, &mut Maker(vec![], true), work.path(), Some(&ready), 100).is_err());
    assert!(exec.calls.is_empty());
    // its image not ready: it waits
    let none = std::collections::BTreeSet::new();
    assert_eq!(private::start_public(&n, &store, &mut exec, &mut Maker(vec![], true), work.path(), Some(&none), 100).unwrap_err(), private::IMAGE_NOT_READY);
    // a commit no signed tip reaches: never started
    let mut exec = Exec::default();
    assert!(private::start_public(&n, &store, &mut exec, &mut Maker(vec![], false), work.path(), Some(&ready), 100).is_err());
    assert!(!exec.calls.iter().any(|(c, _)| c == "local-bundle"));
    assert_eq!(exec.calls.iter().filter(|(c, _)| c == "secure-stage").count(), 1);

    // the whole way: prepare staged, bundle made and handed over, start staged
    let mut exec = Exec::default();
    let mut maker = Maker(vec![], true);
    let running = private::start_public(&n, &store, &mut exec, &mut maker, work.path(), Some(&ready), 100).unwrap();
    assert_eq!(maker.0, vec![("22".repeat(32), "tool".into(), "c".repeat(40))]);
    let order: Vec<&str> = exec.calls.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(order, ["reconcile", "secure-stage", "local-bundle", "secure-stage", "reconcile"]);
    let handed = &exec.calls[2].1;
    assert_eq!(handed["attempt"], ID);
    assert_eq!(handed["commit"], "c".repeat(40).as_str());
    // the bundle file is gone once handed over
    assert!(!std::path::Path::new(handed["path"].as_str().unwrap()).exists());

    // still running: nothing to report
    exec.state = "running".into();
    assert!(private::poll_public(&running, &store, &mut exec, &me, 200).unwrap().is_none());
    // a candidate: result, log, artifacts and the box's signed check
    let (log, artifacts) = (b"sealed log".to_vec(), b"sealed artifacts".to_vec());
    let output = commonty_control_jobs::Output {
        job: "11".repeat(32), assignment: 7, attempt: 1, generation: 1, box_epoch: 1, input_digest: "77".repeat(32),
        target: commonty_control_jobs::Target { os: commonty_control_jobs::Os::Linux, architecture: commonty_control_jobs::Architecture::X86_64, image: "nixos".into(), entitlements: vec![] },
        image: "88".repeat(32), engine_revision: "7234f17348c43e4f3a228798fcb98f8637687000".into(), verdict: commonty_control_jobs::Verdict::Verified,
        artifacts: digest(&artifacts), log: digest(&log),
    };
    let result = serde_json::to_vec(&output).unwrap();
    exec.blobs = [(digest(&result), result.clone()), (digest(&log), log.clone()), (digest(&artifacts), artifacts.clone())].into();
    exec.state = "candidate".into();
    let report = private::poll_public(&running, &store, &mut exec, &me, 300).unwrap().unwrap();
    assert_eq!(report.state, "candidate");
    let names: Vec<&str> = report.outputs.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["result", "log", "artifacts", "check"]);
    let get = |name: &str| -> Vec<u8> {
        let o: &ObjectRef = &report.outputs.iter().find(|o| o.name == name).unwrap().object;
        objects::get(&store, o).unwrap()
    };
    assert_eq!(get("log"), log);
    let check: Check = serde_json::from_slice(&get("check")).unwrap();
    assert!(check.signatures_hold());
    assert_eq!(check.assignment.runner, me_hex);
    assert_eq!(check.conclusion, Conclusion::Success);
    assert_eq!((check.started, check.finished), (100, 300));

    // an assignment naming another runner, commit, repository, workflow, job
    // or event than the box ran, or one not signed: no check
    let c = "c".repeat(40);
    let w = ".commonty/workflows/ci.yml";
    let mut unsigned: CheckStub = serde_json::from_str(&check_stub(&me_hex, &c)).unwrap();
    unsigned.assignment.sig = "00".repeat(64);
    for stub in [
        check_stub(&"ee".repeat(32), &c),
        check_stub(&me_hex, &"d".repeat(40)),
        stub_of(&me_hex, &c, "ann/other", w, "test", "push"),
        stub_of(&me_hex, &c, "bob/tool", w, "test", "push"),
        stub_of(&me_hex, &c, "ann/tool", ".commonty/workflows/release.yml", "test", "push"),
        stub_of(&me_hex, &c, "ann/tool", w, "deploy", "push"),
        stub_of(&me_hex, &c, "ann/tool", w, "test", "pull_request"),
        serde_json::to_string(&unsigned).unwrap(),
    ] {
        let mut r = running.clone();
        r.notice.assignment = stub;
        let report = private::poll_public(&r, &store, &mut exec, &me, 300).unwrap().unwrap();
        assert!(!report.outputs.iter().any(|o| o.name == "check"), "{}", r.notice.assignment);
    }
    // nor without the signed input's words
    let mut r = running.clone();
    r.signed = None;
    let report = private::poll_public(&r, &store, &mut exec, &me, 300).unwrap().unwrap();
    assert!(!report.outputs.iter().any(|o| o.name == "check"));
}

// a box no one claimed is "left" to the agent: it still takes public jobs,
// never private ones
#[test]
fn only_a_claimed_box_takes_private_jobs() {
    assert!(private::claimed(true, false));
    assert!(!private::claimed(true, true));
    assert!(!private::claimed(false, true));
    assert!(!private::claimed(false, false));
}

// between the agent's rounds, minutes apart, only the box's own executor is
// asked; each job that ended calls for a round once
#[test]
fn a_job_that_ended_is_told_once() {
    let mut told = std::collections::BTreeSet::new();
    let mut exec = Exec { state: "running".into(), ..Default::default() };
    let both = [assignment("a"), assignment("b")];
    assert!(!private::ended(&both, &mut told, &mut exec));
    exec.state = "candidate".into();
    assert!(private::ended(&both, &mut told, &mut exec));
    assert_eq!(exec.calls.len(), 4);
    assert!(exec.calls.iter().all(|(command, v)| command == "reconcile" && v["action"] == "status"));
    // its results could not be taken in: not asked again and again
    assert!(!private::ended(&both, &mut told, &mut exec));
    assert_eq!(exec.calls.len(), 4);
    // gone, and another one ends
    assert!(!private::ended(&[], &mut told, &mut exec));
    assert!(told.is_empty());
    for over in ["accepted", "unknown", "cancelled"] {
        exec.state = over.into();
        assert!(private::ended(&[assignment(over)], &mut told, &mut exec), "{over}");
    }
}
