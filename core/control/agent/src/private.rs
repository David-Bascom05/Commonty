//! A private job on this box (docs/design/ci.md, Carrying a private job): its
//! sealed deliveries and source read from the owner's space in this box's
//! store, handed to the installed CI executor, and its sealed results put
//! back there for the owner's app. Nothing here can read any of it.
use commonty_ci_client::{objects, private::Deliveries, transport::CHUNK};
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
    Ok(Running { notice: notice.clone(), assignment: a })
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

/// How a started job is: None while it runs; its report once it ended,
/// its sealed results put in the owner's space here
pub fn poll(job: &Running, store: &dyn PieceStore, exec: &mut impl Executor) -> Result<Option<JobReport>, String> {
    let status = attempt(exec, &job.assignment, "status")?;
    let state = status["state"].as_str().unwrap_or("unknown");
    let report = |state: &str, outputs| JobReport { job: job.notice.job.clone(), state: state.into(), outputs, at: 0 };
    match state {
        "candidate" | "accepted" => {
            let id = commonty_ci_client::attempt_id(&job.assignment);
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
