//! A private job from the owner's app to one of the owner's own boxes
//! (docs/design/ci.md, Carrying a private job). The app makes everything here
//! and keeps the keys; the box gets ciphertext only, through storage.
use crate::{
    digest, seal_input, sign_grant, sign_input, Grant, Input, Output,
    start::{Evidence, Permit, Pins},
    transport::{self, Delivery, Stage, TransportInfo},
};
pub use commonty_control_jobs::Deliveries;
use commonty_control_worker::{
    protocol::{start_scope, JobAssignment},
    wire::Envelope,
};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// How long the owner's permits stand: the box stages and starts the job
/// within this of the app sending it (a box away has the app send again)
pub const PERMIT_SECONDS: u64 = 110;

/// What the app keeps to read the job's results
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    pub job: String,
    pub assignment: JobAssignment,
    pub input: Input,
    pub output_key: [u8; 32],
}

/// What the app writes and sends: the deliveries' bytes (JSON of
/// Deliveries), the sealed source, and what it keeps
pub struct Prepared {
    pub deliveries: Vec<u8>,
    pub source: Vec<u8>,
    pub kept: Kept,
}

fn random<const N: usize>() -> Result<Zeroizing<[u8; N]>, String> {
    let mut b = Zeroizing::new([0u8; N]);
    getrandom::getrandom(b.as_mut()).map_err(|e| e.to_string())?;
    Ok(b)
}

/// The scope an output blob is sealed under (the executor's guest seals
/// with the same: guest::blob_scope)
pub fn output_scope(job: &str, purpose: &str) -> [u8; 32] {
    Sha256::digest(format!("commonty-ci-output/v1\0{job}\0{purpose}").as_bytes()).into()
}

/// Everything for one private job. `input` is the job as the workflow says
/// it (its `job` and `source` are filled here); `bundle` the repository at
/// the commit as a git bundle; `subject` the key the job's results answer to
/// (made by the app for this job); `owner` the key this device made for the
/// box when it added it; `info` the box's CI transport record, `pins` the
/// fleet's and the box's (target = the box's key).
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    mut input: Input,
    bundle: &[u8],
    subject: &dyn crate::subject::Subject,
    owner: &SigningKey,
    info: &TransportInfo,
    pins: &Pins,
    sequence: u64,
    now: u64,
    // what the job may read, sealed with the delivery to the owner's box
    secrets: &[(String, zeroize::Zeroizing<String>, String)],
) -> Result<Prepared, String> {
    // a job every device names the same keeps the name it came with
    let job_bytes = match crate::public::named(&input.job) {
        Some(id) => zeroize::Zeroizing::new(id),
        None => random::<32>()?,
    };
    let job = hex::encode(*job_bytes);
    input.job = job.clone();
    input.secrets = secrets.iter().map(|s| s.2.clone()).collect();
    let source_key = random::<32>()?;
    let output_key = random::<32>()?;
    let manifest_key = random::<32>()?;
    let mut source = Vec::new();
    crate::blob::seal(bundle, &mut source, &source_key, &job_bytes)?;
    input.source = digest(&source);
    let signed = sign_input(&input, subject)?;
    let manifest = seal_input(&serde_json::to_vec(&signed).map_err(|e| e.to_string())?, &manifest_key, &job)?;
    let subject_hex = hex::encode(subject.public());
    let owner_hex = hex::encode(owner.verifying_key().as_bytes());
    let assignment = JobAssignment {
        id: 1,
        job: job.clone(),
        subject: subject_hex.clone(),
        attempt: 1,
        generation: 1,
        box_id: 1,
        box_epoch: info.box_epoch,
        contract: digest(b"commonty private ci v1"),
        release: info.release.clone(),
        manifest: digest(&manifest),
        architecture: Some(input.architecture()),
        capabilities: input.capabilities(),
        requirements: input.requirements.clone(),
        grants: vec![],
        effect: input.effect,
        checkpoint: None,
        budget_minutes: input.timeout_seconds.div_ceil(60).clamp(1, 10080),
    };
    let input_hash = digest(&serde_json::to_vec(&signed).map_err(|e| e.to_string())?);
    let evidence = |execute: bool| -> Result<Evidence, String> {
        let permit = Envelope {
            fleet: pins.fleet.clone(),
            audience: subject_hex.clone(),
            sender: 0,
            epoch: 1,
            sequence: now,
            expires: now + PERMIT_SECONDS,
            operation: "owner-direct".into(),
            payload: serde_json::to_string(&Permit {
                assignment: assignment.id,
                execute,
                input: input_hash.clone(),
                scope: start_scope(&assignment, &input_hash)?,
                target: Some(pins.target.clone()),
                box_epoch: Some(assignment.box_epoch),
                // a new number for each permit: the box takes each once
                sequence: Some(sequence * 2 + u64::from(execute)),
            })
            .map_err(|e| e.to_string())?,
            signature: String::new(),
        }
        .sign(owner)?;
        let grant = sign_grant(
            &Grant {
                assignment: assignment.clone(),
                input_digest: input_hash.clone(),
                target_key: pins.target.clone(),
                issued: now,
                expires: now + PERMIT_SECONDS,
                eligibility_receipt: digest(permit.payload.as_bytes()),
            },
            subject,
        )?;
        Ok(Evidence { permit, input: signed.clone(), grant })
    };
    let delivery = |execute: bool| -> Result<String, String> {
        let d = Delivery {
            assignment: assignment.clone(),
            stage: Stage {
                manifest: manifest.clone(),
                manifest_key: *manifest_key,
                evidence: evidence(execute)?,
                source_length: source.len() as u64,
                source_key: *source_key,
                output_key: *output_key,
                secrets: secrets
                    .iter()
                    .map(|(name, value, reference)| crate::transport::Material { reference: reference.clone(), name: name.clone(), value: value.to_string() })
                    .collect(),
            },
        };
        let sealed = transport::seal(&d, subject, info, pins, Some(&owner_hex), now)?;
        Ok(hex::encode(sealed))
    };
    let deliveries = serde_json::to_vec(&Deliveries { assignment: assignment.clone(), prepare: delivery(false)?, execute: delivery(true)? })
        .map_err(|e| e.to_string())?;
    Ok(Prepared {
        deliveries,
        source,
        kept: Kept { job, assignment, input, output_key: *output_key },
    })
}

/// The end of a running job's log, as its sender follows it
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Live {
    pub text: String,
    /// its start is left out
    pub cut: bool,
}
/// The most a sealed `Live` is (the guest keeps 64 KB of text, which its JSON
/// may make longer)
pub const MOST_LIVE: usize = 512 << 10;

/// Sealed in the job's guest with the key only the sender has
pub fn seal_live(output_key: &[u8; 32], job: &str, text: &str, cut: bool) -> Result<Vec<u8>, String> {
    let plain = Zeroizing::new(serde_json::to_vec(&Live { text: text.into(), cut }).map_err(|e| e.to_string())?);
    let mut sealed = Vec::new();
    crate::blob::seal(&plain[..], &mut sealed, output_key, &output_scope(job, "live"))?;
    if sealed.len() > MOST_LIVE {
        return Err("live log bounds".into());
    }
    Ok(sealed)
}

pub fn open_live(kept: &Kept, sealed: &[u8]) -> Result<Live, String> {
    open_live_with(&kept.output_key, &kept.job, sealed)
}

pub fn open_live_with(output_key: &[u8; 32], job: &str, sealed: &[u8]) -> Result<Live, String> {
    if sealed.len() > MOST_LIVE {
        return Err("live log bounds".into());
    }
    let mut plain = Zeroizing::new(Vec::new());
    crate::blob::open(sealed, &mut *plain, output_key, &output_scope(job, "live"))?;
    serde_json::from_slice(&plain).map_err(|e| e.to_string())
}

/// The job's report (`result` from the box: the executor's Output, signed
/// by nobody but checked here against what the app sent), and its log and
/// artifacts opened with the output key
pub fn open_results(kept: &Kept, result: &[u8], log: &[u8], artifacts: &[u8]) -> Result<(Output, Vec<u8>, Vec<u8>), String> {
    let output: Output = serde_json::from_slice(result).map_err(|e| e.to_string())?;
    if output.job != kept.job || output.log != digest(log) || output.artifacts != digest(artifacts) {
        return Err("the box's results are not this job's".into());
    }
    let mut plain_log = Vec::new();
    crate::blob::open(log, &mut plain_log, &kept.output_key, &output_scope(&kept.job, "log"))?;
    let mut plain_artifacts = Vec::new();
    crate::blob::open(artifacts, &mut plain_artifacts, &kept.output_key, &output_scope(&kept.job, "artifacts"))?;
    Ok((output, plain_log, plain_artifacts))
}
