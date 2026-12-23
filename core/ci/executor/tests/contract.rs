//! commonty-ci-executor promises: the guest seals outputs under the scope the
//! owner's client opens and names attempts as the client does; remote actions
//! run only pinned; event text never becomes an expression; the guest's result
//! stream and engine plan are taken only whole, bounded and matching the job.

use commonty_ci_client::{attempt_id, private::output_scope, Input, Output, ENGINE_REV};
use commonty_ci_executor::{adapter, atomic_write, engine, guest};
use commonty_control_worker::protocol::JobAssignment;

fn input() -> Input {
    serde_json::from_value(serde_json::json!({
        "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
        "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
        "workflow_digest": "d".repeat(64), "job_name": "test",
        "engine_revision": ENGINE_REV,
        "target": {"os": "Linux", "architecture": "X86_64", "image": "commonty", "entitlements": []},
        "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
        "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
        "network": "Outbound", "effect": "Unknown", "event": "push", "branch": "main",
        "secrets": []
    }))
    .unwrap()
}

fn assignment(i: &Input) -> JobAssignment {
    JobAssignment {
        id: 1,
        job: i.job.clone(),
        subject: "9".repeat(64),
        attempt: 1,
        generation: 1,
        box_id: 1,
        box_epoch: 1,
        contract: "6".repeat(64),
        release: "7".repeat(64),
        manifest: "8".repeat(64),
        architecture: Some(i.architecture()),
        capabilities: i.capabilities(),
        requirements: i.requirements.clone(),
        grants: vec![],
        effect: i.effect,
        checkpoint: None,
        budget_minutes: 1,
    }
}

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn output(artifacts: &[u8], log: &[u8]) -> Output {
    let i = input();
    Output {
        job: i.job.clone(),
        assignment: 1,
        attempt: 1,
        generation: 1,
        box_epoch: 1,
        input_digest: "f".repeat(64),
        target: i.target.clone(),
        image: "3".repeat(64),
        engine_revision: ENGINE_REV.into(),
        verdict: commonty_ci_client::Verdict::Verified,
        artifacts: guest::stream_hash(artifacts).unwrap(),
        log: guest::stream_hash(log).unwrap(),
    }
}

fn stream(artifacts: &[u8], log: &[u8], report: &Output) -> Vec<u8> {
    let mut w = b"CMTCIO01".to_vec();
    for part in [artifacts, log] {
        w.extend((part.len() as u64).to_le_bytes());
        w.extend(part);
    }
    let r = serde_json::to_vec(report).unwrap();
    w.extend((r.len() as u32).to_le_bytes());
    w.extend(r);
    w
}

#[test]
fn the_guest_seals_outputs_under_the_scope_the_owners_client_opens() {
    for purpose in ["result", "log", "artifacts"] {
        assert_eq!(guest::blob_scope(&"a".repeat(64), purpose), output_scope(&"a".repeat(64), purpose));
    }
    assert_ne!(guest::blob_scope("a", "log"), guest::blob_scope("a", "artifacts"));
}

#[test]
fn an_attempts_unit_is_named_as_the_client_names_the_attempt() {
    let a = assignment(&input());
    assert_eq!(adapter::id(&a), attempt_id(&a));
}

#[test]
fn remote_actions_run_only_pinned_to_an_exact_commit_or_digest() {
    let ok = |s: &str| engine::check_actions(&yaml_serde::from_str(s).unwrap()).is_ok();
    assert!(ok("steps: [{uses: ./local/action}]"));
    assert!(ok(&format!("steps: [{{uses: 'owner/repo@{}'}}]", "a".repeat(40))));
    assert!(ok(&format!("steps: [{{uses: 'docker://alpine@sha256:{}'}}]", "b".repeat(64))));
    assert!(!ok("steps: [{uses: actions/checkout@v4}]"));
    assert!(!ok("steps: [{uses: docker://alpine:latest}]"));
    assert!(!ok("steps: [{uses: ../../escape}]"));
    assert!(!ok(&format!("jobs: {{a: {{steps: [{{uses: 'github.com/o/r@{}'}}]}}}}", "a".repeat(40))));
    assert!(!ok("steps: [{uses: [not, a, string]}]"));
}

#[test]
fn event_text_holding_an_expression_never_enters_the_evaluated_env() {
    assert!(engine::inert("feature/login"));
    assert!(!engine::inert("x${{ secrets.TOKEN }}"));
    assert!(!engine::inert("tail }}"));
}

#[test]
fn an_engine_plan_runs_only_the_assigned_job_without_os_substitution_or_missing_secrets() {
    let i = input();
    let good = serde_json::json!({
        "type": "plan", "kind": "github", "would_run": true,
        "jobs": [{"id": "test"}], "unverified": [], "missing_secrets": []
    });
    assert!(engine::check_plan(&good, &i).is_ok());
    let mut other_job = good.clone();
    other_job["jobs"] = serde_json::json!([{"id": "deploy"}]);
    let mut two_jobs = good.clone();
    two_jobs["jobs"] = serde_json::json!([{"id": "test"}, {"id": "test"}]);
    let mut substituted = good.clone();
    substituted["unverified"] = serde_json::json!(["windows-latest"]);
    let mut missing = good.clone();
    missing["missing_secrets"] = serde_json::json!(["TOKEN"]);
    let mut dynamic = good.clone();
    dynamic["jobs"][0]["matrix"] = serde_json::json!({"dynamic": true});
    for bad in [other_job, two_jobs, substituted, missing, dynamic, serde_json::json!({})] {
        assert!(engine::check_plan(&bad, &i).is_err());
    }
}

#[test]
fn a_guest_result_is_taken_only_whole_within_capacity_and_matching_its_digests() {
    let (artifacts, log) = (b"tarball".to_vec(), b"build ok\n".to_vec());
    let report = output(&artifacts, &log);
    let wire = stream(&artifacts, &log, &report);

    let tmp = scratch();
    let dir = tmp.path();
    assert_eq!(guest::receive(&wire[..], dir, 1 << 20).unwrap(), report);
    assert_eq!(std::fs::read(dir.join(&report.log)).unwrap(), log);

    assert!(guest::receive(&wire[..wire.len() - 1], scratch().path(), 1 << 20).is_err());
    assert!(guest::receive(&wire[..], scratch().path(), 10).is_err());
    let mut lying = report.clone();
    lying.log = guest::stream_hash(&b"other"[..]).unwrap();
    assert!(guest::receive(&stream(&artifacts, &log, &lying)[..], scratch().path(), 1 << 20).is_err());
    assert!(guest::receive(&b"NOTMAGIC"[..], scratch().path(), 1 << 20).is_err());

    // a failed step is told ahead of the result, once
    let early = [&guest::FAILING[..], &wire].concat();
    let mut told = 0;
    assert_eq!(guest::receive_telling(&early[..], scratch().path(), 1 << 20, &mut || told += 1).unwrap(), report);
    assert_eq!(told, 1);
    let twice = [&guest::FAILING[..], &early].concat();
    assert!(guest::receive(&twice[..], scratch().path(), 1 << 20).is_err());
}

#[test]
fn a_local_message_over_the_bound_or_malformed_is_refused() {
    let tmp = scratch();
    let dir = tmp.path();
    let big = dir.join("big.json");
    std::fs::write(&big, vec![b' '; commonty_ci_client::MAX_MANIFEST * 4 + 1]).unwrap();
    assert!(adapter::read_json::<serde_json::Value>(&big).is_err());
    let bad = dir.join("bad.json");
    std::fs::write(&bad, b"{\"a\":").unwrap();
    assert!(adapter::read_json::<serde_json::Value>(&bad).is_err());
}

#[test]
fn an_atomic_write_leaves_the_whole_new_bytes() {
    let tmp = scratch();
    let dir = tmp.path();
    let path = dir.join("journal.json");
    atomic_write(&path, b"first version, longer").unwrap();
    atomic_write(&path, b"second").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"second");
}

#[test]
fn a_box_publishes_its_machine_less_the_hosts_part() {
    let c = commonty_ci_executor::transport::capacity(16, "MemTotal:       65536000 kB\nMemFree: 1 kB\n", None);
    assert_eq!((c.cpu_millis, c.memory_bytes, c.jobs), (16000, 65536000 * 1024 - (4 << 30), 4));
    let unknown = commonty_ci_executor::transport::capacity(2, "", Some(0));
    assert_eq!((unknown.memory_bytes, unknown.jobs), (0, 1));
}

#[test]
fn a_bad_result_stream_says_what_was_there() {
    let why = |wire: &[u8]| guest::receive(wire, scratch().path(), 1 << 20).unwrap_err();
    assert_eq!(why(&[0; 512]), "invalid guest result stream: nothing was written");
    assert_eq!(why(b"CMTCIF01\0\0\0\0\0\0\0\0"), "invalid guest result stream after saying a step failed: nothing was written");
    assert_eq!(why(b"garbage\x01"), "invalid guest result stream: found garbage\\x01");
    assert!(why(b"").starts_with("no guest result stream: "));
}

#[test]
fn a_windows_guests_stage_is_read_back_as_plain_text() {
    let sector = guest::mark_sector(7, "running the job's steps");
    assert_eq!(&sector[..8], commonty_ci_executor::vm::WINDOWS_OUTPUT);
    assert_eq!(guest::read_mark(&sector).as_deref(), Some("running the job's steps"));
    assert_eq!(guest::read_mark(&guest::mark_sector(7, "a\x1b[2J\nb")).as_deref(), Some("a[2Jb"));
    assert_eq!(guest::read_mark(&[0; 512]), None);
}
