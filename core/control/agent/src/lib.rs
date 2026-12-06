//! Cooperative agent. A hostile host can ignore every instruction; recipients
//! must enforce data verification and fencing independently of this process.
use commonty_control_core::plan_allowed;
use commonty_control_worker::{
    service::{Contract, Plan},
    wire::{digest, Envelope},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub fleet: String,
    pub box_id: u64,
    pub box_epoch: u64,
    pub controller_epoch: u64,
    pub controller_key: String,
    pub endpoint: String,
    pub release: String,
    pub contracts: Vec<Contract>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Journal {
    pub sequence: u64,
    pub high_water: u64,
    pub plan_digest: String,
    pub config_digest: String,
    pub pending_request: Option<Envelope>,
    pub desired: Option<Plan>,
    pub applied: Vec<u64>,
    pub stopped: Vec<u64>,
    pub owns_git: bool,
}
/// Atomic rename plus fsync of file and parent. A journal loss cannot safely be
/// treated as a fresh enrolment: the service requires an explicit init command.
pub fn save(path: &Path, journal: &Journal) -> Result<(), String> {
    save_value(path, journal)
}
pub fn save_value(path: &Path, journal: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(journal).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("new");
    let mut out = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    out.write_all(&bytes).map_err(|e| e.to_string())?;
    out.sync_all().map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    File::open(path.parent().ok_or("journal parent")?)
        .and_then(|d| d.sync_all())
        .map_err(|e| e.to_string())
}
pub fn verify_plan(
    config: &Config,
    journal: &Journal,
    response: &Envelope,
    now: u64,
) -> Result<Plan, String> {
    response.verify(
        &config.controller_key,
        &config.fleet,
        &format!("box:{}", config.box_id),
        now,
    )?;
    if response.sender != 0 || response.operation != "plan" || response.sequence != journal.sequence
    {
        return Err("unsolicited plan".into());
    }
    let plan: Plan = serde_json::from_str(&response.payload).map_err(|e| e.to_string())?;
    if !plan_allowed(
        config.controller_epoch,
        response.epoch,
        journal.high_water,
        plan.generation,
        true,
    ) {
        return Err("plan replay or wrong epoch".into());
    }
    if plan.generation == journal.high_water
        && digest(response.payload.as_bytes()) != journal.plan_digest
    {
        return Err("conflicting generation".into());
    }
    if plan.assignments.len() > 64 || plan.stop.len() > 64 || plan.queued.len() > 64 {
        return Err("plan bounds".into());
    }
    for (i, a) in plan.assignments.iter().enumerate() {
        let c = config
            .contracts
            .iter()
            .find(|c| c.id == a.service)
            .ok_or("uninstalled service")?;
        if c.private
            || c.adapter != "public-git-v1"
            || a.box_id != config.box_id
            || a.box_epoch != config.box_epoch
            || a.contract != c.digest
            || a.release != config.release
            || a.release != c.release
            || a.cpu != c.cpu
            || a.memory != c.memory
            || a.id == 0
            || a.generation > plan.generation
            || !a.desired
            || plan.stop.contains(&a.id)
            || plan.assignments[..i]
                .iter()
                .any(|old| old.id == a.id || old.service == a.service)
        {
            return Err("plan exceeds installed contract".into());
        }
    }
    // A stop can name only previously installed local assignments. Unknown
    // stop IDs are harmless acknowledgements, never names of arbitrary units.
    Ok(plan)
}
/// Unit names and command arguments are compiled into this adapter. There is
/// no shell or executable supplied by the controller. Never stop storage/CI.
pub trait GitService {
    fn ensure_running(&mut self) -> Result<(), String>;
    fn ensure_stopped(&mut self) -> Result<(), String>;
}
pub fn apply<S: GitService>(journal: &mut Journal, service: &mut S) -> Result<(), String> {
    let plan = journal.desired.as_ref().ok_or("no persisted plan")?;
    if plan.assignments.is_empty() {
        // Do not stop an independently configured Git service if this agent
        // has never owned it. On crash, a persisted desired start still owns it.
        if journal.owns_git {
            service.ensure_stopped()?;
        }
    } else {
        service.ensure_running()?;
    }
    journal.applied = plan.assignments.iter().map(|a| a.id).collect();
    journal.stopped = plan.stop.clone();
    Ok(())
}

pub mod v2;
