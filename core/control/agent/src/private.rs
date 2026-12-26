//! A private job on this box (docs/design/ci.md, Carrying a private job): its
//! sealed deliveries and source read from the owner's space in this box's
//! store, handed to the installed CI executor, and its sealed results put
//! back there for the owner's app. Nothing here can read any of it.
use commonty_control_jobs::{objects, Deliveries, CHUNK};
use commonty_control_worker::jobs::{JobNotice, JobReport, NamedObject};
use commonty_control_worker::protocol::JobAssignment;
use commonty_storage::boxes::PieceStore;
use serde::{Deserialize, Serialize};

/// The installed executor's local commands (`commonty-ci-executor <cmd>`,
/// JSON on stdin and stdout)
pub trait Executor {
    fn call(&mut self, command: &str, input: &[u8]) -> Result<serde_json::Value, String>;
}

/// A job this box started, kept until it reported it done
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Running {
    pub notice: JobNotice,
    pub assignment: JobAssignment,
    #[serde(default)]
    pub started: u64,
    /// the job's own words, from its signed input
    #[serde(default)]
    pub signed: Option<Signed>,
    /// its failed step has been reported
    #[serde(default)]
    pub failing: bool,
}

fn attempt(exec: &mut impl Executor, a: &JobAssignment, action: &str) -> Result<serde_json::Value, String> {
    let req = serde_json::json!({ "assignment": a, "subject": a.subject, "action": action });
    exec.call("reconcile", &serde_json::to_vec(&req).map_err(|e| e.to_string())?)
}

fn staged_id(staged: serde_json::Value) -> Result<String, String> {
    staged["id"].as_str().map(str::to_string).ok_or_else(|| "the executor staged nothing".into())
}

/// Stage and start a job: its assignment set up, the preparation delivery
/// staged, the sealed source stored, the start delivery staged, and the
/// attempt started. The executor checks the owner's permits and the source's
/// digest; this only moves bytes.
/// What `start` says when the job's image is not ready on this box yet: the
/// notice is left waiting, never failed and never run without it
pub const IMAGE_NOT_READY: &str = "the job's image is not ready on this box";

/// `ready`: the images this box has made ready, by SHA-256 and by the label
/// of each current one, when it says; a job needing another one waits
pub fn start(
    notice: &JobNotice,
    store: &dyn PieceStore,
    exec: &mut impl Executor,
    ready: Option<&std::collections::BTreeSet<String>>,
) -> Result<Running, String> {
    let deliveries: Deliveries =
        serde_json::from_slice(&objects::get(store, &notice.delivery)?).map_err(|e| e.to_string())?;
    let a = deliveries.assignment;
    if a.job != notice.job {
        return Err("the deliveries are for another job".into());
    }
    if let Some(ready) = ready {
        let wanted = a.capabilities.iter().filter_map(|c| c.strip_prefix("ci-image:"));
        if wanted.clone().count() == 0 || !wanted.into_iter().all(|i| ready.contains(i)) {
            return Err(IMAGE_NOT_READY.into());
        }
    }
    attempt(exec, &a, "ensure")?;
    let prepare = hex::decode(&deliveries.prepare).map_err(|_| "delivery encoding")?;
    let staged = exec.call("secure-stage", &prepare)?;
    let signed: Option<Signed> = serde_json::from_value(staged["public"].clone()).ok();
    let id = staged_id(staged)?;
    let source = objects::get(store, &notice.source)?;
    let mut offset = 0usize;
    for chunk in source.chunks(CHUNK) {
        let req = serde_json::json!({
            "attempt": id, "offset": offset as u64,
            "bytes": base64_encode(chunk), "expires": 0, "signature": "",
        });
        exec.call("local-store", &serde_json::to_vec(&req).map_err(|e| e.to_string())?)?;
        offset += chunk.len();
    }
    let execute = hex::decode(&deliveries.execute).map_err(|_| "delivery encoding")?;
    exec.call("secure-stage", &execute)?;
    attempt(exec, &a, "ensure")?;
    Ok(Running { notice: notice.clone(), assignment: a, started: 0, signed, failing: false })
}

fn read_all(exec: &mut impl Executor, id: &str, digest: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let req = serde_json::json!({
            "attempt": id, "digest": digest, "offset": out.len() as u64,
            "limit": CHUNK as u32, "expires": 0, "signature": "",
        });
        let part = exec.call("local-read", &serde_json::to_vec(&req).map_err(|e| e.to_string())?)?;
        out.extend(base64_decode(part["bytes"].as_str().ok_or("read encoding")?)?);
        if part["eof"] == true {
            return Ok(out);
        }
        if out.len() as u64 > objects::MOST {
            return Err("result bounds".into());
        }
    }
}

/// The report that a running job has a failed step, the first time it does
pub fn failing(assignment: &JobAssignment, job: &str, told: &mut bool, exec: &mut impl Executor) -> Option<JobReport> {
    if *told || attempt(exec, assignment, "status").ok()?["failing"] != true {
        return None;
    }
    *told = true;
    Some(JobReport { job: job.into(), state: "failing".into(), outputs: vec![], at: 0, ran_seconds: None })
}

/// The log so far of a job running here, put where its sender reads it:
/// sealed by the job's guest, so this only moves it. `last` is what was put
/// before; whether anything new was
pub fn follow(assignment: &JobAssignment, last: &mut String, store: &dyn PieceStore, exec: &mut impl Executor) -> Result<bool, String> {
    let id = serde_json::to_vec(&commonty_control_jobs::attempt_id(assignment)).map_err(|e| e.to_string())?;
    let answer = exec.call("local-live", &id)?;
    let Some(sealed) = answer.as_str().filter(|s| *s != last.as_str()) else { return Ok(false) };
    store.put(&objects::live(&assignment.job), &base64_decode(sealed)?).map_err(|e| e.to_string())?;
    *last = sealed.into();
    Ok(true)
}

/// A job that is over is followed no more: its whole log is its result
pub fn unfollow(job: &str, store: &dyn PieceStore) {
    let _ = store.delete(&objects::live(job));
}

/// Ends a job its owner stopped
pub fn stop(assignment: &JobAssignment, exec: &mut impl Executor) -> Result<(), String> {
    attempt(exec, assignment, "cancel").map(|_| ())
}

/// Whether a job running here ended since the last look, which asks this box's
/// executor and nobody else. Each is told once: one whose results could not be
/// taken in waits for the agent's next round, as does any other
pub fn ended(running: &[JobAssignment], told: &mut std::collections::BTreeSet<String>, exec: &mut impl Executor) -> bool {
    told.retain(|job| running.iter().any(|a| a.job == *job));
    let mut any = false;
    for a in running.iter().filter(|a| !told.contains(&a.job)).collect::<Vec<_>>() {
        let over = attempt(exec, a, "status").is_ok_and(|s| matches!(s["state"].as_str(), Some("candidate" | "accepted" | "unknown" | "cancelled")));
        if over {
            told.insert(a.job.clone());
            any = true;
        }
    }
    any
}

/// How a started job is: None while it runs; its report once it ended,
/// its sealed results put in the owner's space here
pub fn poll(job: &Running, store: &dyn PieceStore, exec: &mut impl Executor) -> Result<Option<JobReport>, String> {
    let status = attempt(exec, &job.assignment, "status")?;
    let state = status["state"].as_str().unwrap_or("unknown");
    let report = |state: &str, outputs| JobReport { job: job.notice.job.clone(), state: state.into(), outputs, at: 0, ran_seconds: None };
    match state {
        "candidate" | "accepted" => {
            let id = commonty_control_jobs::attempt_id(&job.assignment);
            let result_digest = status["candidate"]["result"].as_str().ok_or("candidate without a result")?;
            let result = read_all(exec, &id, result_digest)?;
            let output: serde_json::Value = serde_json::from_slice(&result).map_err(|e| e.to_string())?;
            let mut outputs = vec![NamedObject { name: "result".into(), object: objects::put(&[store], &result)? }];
            for name in ["log", "artifacts"] {
                let d = output[name].as_str().ok_or("result without its outputs")?;
                let bytes = read_all(exec, &id, d)?;
                outputs.push(NamedObject { name: name.into(), object: objects::put(&[store], &bytes)? });
            }
            Ok(Some(report("candidate", outputs)))
        }
        "unknown" | "cancelled" => Ok(Some(report("failed", vec![]))),
        _ => Ok(None),
    }
}

fn base64_encode(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(b)
}
fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(s).map_err(|e| e.to_string())
}

/// Whether the box takes its owner's private jobs: added to an account and
/// not seen leaving it since. Any box the controller places work on takes
/// public jobs, claimed or not (the agent marks a box never joined as left)
pub fn claimed(owner: bool, left: bool) -> bool {
    owner && !left
}

/// A public job this box started (docs/design/ci.md, Carrying a public job)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicRunning {
    pub notice: commonty_control_worker::jobs::PublicNotice,
    pub assignment: JobAssignment,
    pub started: u64,
    /// the job's own words, as the executor read them from its signed input
    /// (`secure-stage`): the box's check must name them
    #[serde(default)]
    pub signed: Option<Signed>,
    /// its failed step has been reported
    #[serde(default)]
    pub failing: bool,
}

/// What the executor reports of a public job's signed input
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Signed {
    pub revision: String,
    pub workflow: String,
    pub job_name: String,
    /// the matrix leg's name, when not the job's id
    #[serde(default)]
    pub name: Option<String>,
    pub event: String,
    pub repository: Option<String>,
}

/// What a public notice's `assignment` holds: the run's check assignment,
/// signed by the submitter's device, and the event it ran for
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckStub {
    pub assignment: commonty_control_jobs::checks::Assignment,
    pub event: String,
}

/// Makes a public job's source: `commonty-git-box bundle` (the box's scan of
/// signed tips, docs/design/ci.md), given the space, repository, commit and
/// the file to write
pub trait Bundler {
    fn bundle(&mut self, space: &str, repo: &str, commit: &str, out: &std::path::Path) -> Result<(), String>;
}

/// Stage and start a public job: its deliveries read from the submitter's
/// space here, the preparation staged, the source bundled by the box from
/// the public repository at the commit, the start staged, and the attempt
/// started. The executor checks the controller's permits; this moves bytes.
#[allow(clippy::too_many_arguments)]
pub fn start_public(
    notice: &commonty_control_worker::jobs::PublicNotice,
    store: &dyn PieceStore,
    exec: &mut impl Executor,
    bundler: &mut impl Bundler,
    work: &std::path::Path,
    ready: Option<&std::collections::BTreeSet<String>>,
    now: u64,
) -> Result<PublicRunning, String> {
    let deliveries: Deliveries =
        serde_json::from_slice(&objects::get(store, &notice.delivery)?).map_err(|e| e.to_string())?;
    let a = deliveries.assignment;
    if a.job != notice.job {
        return Err("the deliveries are for another job".into());
    }
    if let Some(ready) = ready {
        let wanted = a.capabilities.iter().filter_map(|c| c.strip_prefix("ci-image:"));
        if wanted.clone().count() == 0 || !wanted.into_iter().all(|i| ready.contains(i)) {
            return Err(IMAGE_NOT_READY.into());
        }
    }
    attempt(exec, &a, "ensure")?;
    let prepare = hex::decode(&deliveries.prepare).map_err(|_| "delivery encoding")?;
    let staged = exec.call("secure-stage", &prepare)?;
    let signed: Option<Signed> = serde_json::from_value(staged["public"].clone()).ok();
    let id = staged_id(staged)?;
    std::fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let out = work.join(format!("{id}.bundle"));
    let made = bundler.bundle(&notice.space, &notice.repo, &notice.commit, &out).and_then(|()| {
        let req = serde_json::json!({ "attempt": id, "commit": notice.commit, "path": out });
        exec.call("local-bundle", &serde_json::to_vec(&req).map_err(|e| e.to_string())?)
    });
    let _ = std::fs::remove_file(&out);
    made?;
    let execute = hex::decode(&deliveries.execute).map_err(|_| "delivery encoding")?;
    exec.call("secure-stage", &execute)?;
    attempt(exec, &a, "ensure")?;
    Ok(PublicRunning { notice: notice.clone(), assignment: a, started: now, signed, failing: false })
}

/// How a started public job is: None while it runs; its report once it
/// ended, its sealed results and the box's signed check put in the
/// submitter's space here
pub fn poll_public(
    job: &PublicRunning,
    store: &dyn PieceStore,
    exec: &mut impl Executor,
    key: &ed25519_dalek::SigningKey,
    now: u64,
) -> Result<Option<JobReport>, String> {
    let running = Running {
        notice: JobNotice {
            job: job.notice.job.clone(),
            box_key: job.notice.box_key.clone(),
            space: job.notice.space.clone(),
            delivery: job.notice.delivery.clone(),
            source: job.notice.delivery.clone(),
            sent: job.notice.sent,
            assignment: String::new(),
            once: false,
        },
        assignment: job.assignment.clone(),
        started: job.started,
        signed: job.signed.clone(),
        failing: false,
    };
    let Some(mut report) = poll(&running, store, exec)? else { return Ok(None) };
    // the check names the repository this box bundled
    let bundled = serde_json::from_str::<CheckStub>(&job.notice.assignment)
        .is_ok_and(|s| s.assignment.repository.split_once('/').is_some_and(|(_, r)| r == job.notice.repo) && s.assignment.commit == job.notice.commit);
    if bundled {
        add_check(&mut report, store, &job.notice.assignment, job.signed.as_ref(), job.started, key, now)?;
    }
    Ok(Some(report))
}

/// A finished private job's report with the box's check, when its owner's
/// device sent a check assignment with the job
pub fn checked(job: &Running, mut report: JobReport, store: &dyn PieceStore, key: &ed25519_dalek::SigningKey, now: u64) -> Result<JobReport, String> {
    add_check(&mut report, store, &job.notice.assignment, job.signed.as_ref(), job.started, key, now)?;
    Ok(report)
}

fn add_check(
    report: &mut JobReport,
    store: &dyn PieceStore,
    stub: &str,
    signed: Option<&Signed>,
    started: u64,
    key: &ed25519_dalek::SigningKey,
    now: u64,
) -> Result<(), String> {
    if report.state != "candidate" || stub.is_empty() {
        return Ok(());
    }
    let result = report.outputs.iter().find(|o| o.name == "result").ok_or("no result")?;
    let output: commonty_control_jobs::Output =
        serde_json::from_slice(&objects::get(store, &result.object)?).map_err(|e| e.to_string())?;
    if let Some(check) = check(&report.job, stub, signed, &output, started, key, now) {
        let bytes = serde_json::to_vec(&check).map_err(|e| e.to_string())?;
        report.outputs.push(NamedObject { name: "check".into(), object: objects::put(&[store], &bytes)? });
    }
    Ok(())
}

/// The box's check of the run, signed with its key, carrying the
/// submitter's assignment: only when the assignment names this box as its
/// runner and the job's own commit
fn check(
    job: &str,
    stub: &str,
    signed: Option<&Signed>,
    output: &commonty_control_jobs::Output,
    started: u64,
    key: &ed25519_dalek::SigningKey,
    now: u64,
) -> Option<commonty_control_jobs::checks::Check> {
    use commonty_control_jobs::checks::{Check, Conclusion};
    let stub: CheckStub = serde_json::from_str(stub).ok()?;
    // the check names only what this box ran: the signed input's revision,
    // workflow, job (by its id or the leg's name), event and repository
    let signed = signed?;
    let a = &stub.assignment;
    if !a.valid()
        || a.commit != signed.revision
        || a.workflow != signed.workflow
        || !(a.name == signed.job_name || signed.name.as_deref() == Some(a.name.as_str()))
        || stub.event != signed.event
        || signed.repository.as_deref() != Some(a.repository.as_str())
        || output.job != job
    {
        return None;
    }
    let conclusion = match output.verdict {
        commonty_control_jobs::Verdict::Verified => Conclusion::Success,
        _ => Conclusion::Failure,
    };
    Check { assignment: stub.assignment, event: stub.event, conclusion, started, finished: now.max(started), sig: String::new() }
        .sign(key)
        .ok()
}
