//! The box's side of private jobs, each tick of the agent's connection
//! (docs/design/ci.md, Carrying a private job): the box's CI key published
//! for its owner, notices taken, jobs started from the store and polled, and
//! their reports sent. Only a box added to an account takes any.
use commonty_control_agent::{private, v2::{Config, Journal}};
use commonty_control_worker::jobs::{JobNotice, JobReport};
use ed25519_dalek::{Signer, SigningKey};
use std::{path::Path, sync::Arc};

const EXECUTOR: &str = "/run/current-system/sw/bin/commonty-ci-executor";

fn store(config: &Config, space: &str) -> Result<commonty_storage::boxes::Scoped, String> {
    let space: [u8; 32] = hex::decode(space).ok().and_then(|v| v.try_into().ok()).ok_or("space encoding")?;
    let dir = commonty_storage::boxes::DirStore::open(Path::new(&config.storage_dir)).map_err(|e| e.to_string())?;
    Ok(commonty_storage::boxes::Scoped::new(Arc::new(dir), &space))
}

/// Results written here are the storage service's to serve: owned by its user
fn hand_to_storage(config: &Config) {
    let _ = std::process::Command::new("chown")
        .args(["-R", "--from=root:root", "commonty-storage:commonty-storage", &config.storage_dir])
        .status();
}

fn report(config: &Config, key: &SigningKey, r: &JobReport) -> Result<(), String> {
    super::enrollment::call(config, "job-report", serde_json::to_string(r).map_err(|e| e.to_string())?, key).map(|_| ())
}

pub fn tick(config: &Config, journal: &Journal, journal_path: &Path, key: &SigningKey) -> Result<(), String> {
    if config.storage_dir.is_empty() || !Path::new(EXECUTOR).exists() || journal.owner.is_none() || journal.left {
        return Ok(());
    }
    let running_path = journal_path.with_file_name("private-jobs.json");
    let mut running: Vec<private::Running> = std::fs::read(&running_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut exec = super::Installed(EXECUTOR.into());
    publish(config, journal, &journal_path.with_file_name("ci-transport.json"), key, &mut exec)?;
    let waiting: Vec<JobNotice> =
        serde_json::from_str(&super::enrollment::call(config, "job-take", "null".into(), key)?).map_err(|e| e.to_string())?;
    for notice in waiting.into_iter().take(4) {
        if running.iter().any(|r| r.notice.job == notice.job) {
            continue;
        }
        match store(config, &notice.space).and_then(|s| private::start(&notice, &s, &mut exec)) {
            Ok(r) => {
                report(config, key, &JobReport { job: notice.job.clone(), state: "running".into(), outputs: vec![], at: 0 })?;
                running.push(r);
            }
            Err(e) => {
                eprintln!("private job {}: {e}", &notice.job[..12]);
                report(config, key, &JobReport { job: notice.job.clone(), state: "failed".into(), outputs: vec![], at: 0 })?;
            }
        }
    }
    let mut still = Vec::new();
    for job in running {
        match store(config, &job.notice.space).and_then(|s| private::poll(&job, &s, &mut exec)) {
            Ok(Some(r)) => {
                hand_to_storage(config);
                report(config, key, &r)?;
            }
            Ok(None) => still.push(job),
            Err(e) => {
                eprintln!("private job {}: {e}", &job.notice.job[..12]);
                still.push(job);
            }
        }
    }
    commonty_control_agent::save_value(&running_path, &still)
}

/// The box's CI transport record, signed with the box's key, for its owner's
/// app to seal jobs to (with the CI images it has)
/// Sent again only when it changes, or every ten minutes (the controller
/// keeps the last)
fn publish(config: &Config, journal: &Journal, sent: &Path, key: &SigningKey, exec: &mut impl private::Executor) -> Result<(), String> {
    let info = exec.call("transport-info", b"")?;
    let release = journal
        .releases
        .admitted
        .get(&config.box_name)
        .map(|r| r.release.clone())
        .ok_or("no release of this box yet")?;
    let mut t = commonty_ci_client::transport::TransportInfo {
        fleet: config.fleet.clone(),
        box_key: hex::encode(key.verifying_key().to_bytes()),
        box_epoch: config.box_epoch,
        release,
        encryption_key: info["encryption_key"].as_str().ok_or("no CI key")?.into(),
        protocol: info["protocol"].as_u64().unwrap_or(1) as u32,
        signature: String::new(),
    };
    t.signature = hex::encode(key.sign(&t.bytes()?).to_bytes());
    let images: Vec<String> = config
        .capabilities
        .iter()
        .filter_map(|c| c.strip_prefix("ci-image:").map(str::to_string))
        .collect();
    let payload = serde_json::json!({ "info": t, "images": images }).to_string();
    let now = super::now()?;
    let last: Option<(String, u64)> = std::fs::read(sent).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some((was, at)) = last {
        if was == payload && now < at.saturating_add(600) {
            return Ok(());
        }
    }
    super::enrollment::call(config, "ci-transport", payload.clone(), key)?;
    commonty_control_agent::save_value(sent, &(payload, now))
}
