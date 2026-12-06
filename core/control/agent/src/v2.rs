//! Cooperative v2 adapter. Signed installed contracts choose fixed adapters;
//! authorization of private inputs and effects remains at their recipients.
use commonty_control_worker::{
    contracts::{Adapter, ServiceContract},
    engine::{BoxPlan, FailedAttempt, Report},
    protocol::{AttemptResult, JobAssignment, ResourceRequest},
    scheduler::Assignment,
    wire::{Envelope, digest},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub schema: u32,
    pub fleet: String,
    pub box_id: u64,
    pub box_epoch: u64,
    pub controller_epoch: u64,
    pub controller_key: String,
    pub authority_key: String,
    pub pair_endpoint: Option<String>,
    pub endpoint: String,
    pub box_name: String,
    pub release_keys: Vec<String>,
    pub contracts: Vec<ServiceContract>,
    pub capacity: ResourceRequest,
    pub headroom: ResourceRequest,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Journal {
    pub releases: commonty_control_worker::releases::ReleaseState,
    pub schema: u32,
    pub config_digest: String,
    pub sequence: u64,
    pub reply_sequence: u64,
    pub pending: Option<Envelope>,
    pub desired: Option<BoxPlan>,
    pub applied: BTreeMap<u64, Assignment>,
    pub stopped: Vec<u64>,
    pub failed: Vec<FailedAttempt>,
    pub candidates: Vec<AttemptResult>,
    pub events: Vec<u64>,
}
impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != 2
            || self.box_id == 0
            || self.box_epoch == 0
            || self.controller_epoch == 0
            || !self.endpoint.starts_with("https://")
            || self.endpoint.ends_with('/')
        {
            return Err("invalid installed v2 configuration".into());
        }
        commonty_control_worker::authority::key(&self.controller_key)?;
        commonty_control_worker::authority::key(&self.fleet)?;
        commonty_control_worker::contracts::validate_graph(&self.contracts)?;
        self.capacity.validate()?;
        Ok(())
    }
    pub fn initialize(&self) -> Result<Journal, String> {
        self.validate()?;
        Ok(Journal {
            schema: 2,
            config_digest: digest(&serde_json::to_vec(self).map_err(|e| e.to_string())?),
            ..Journal::default()
        })
    }
}
pub fn save(path: &Path, journal: &Journal) -> Result<(), String> {
    crate::save_value(path, journal)
}
fn scalar(r: &ResourceRequest) -> commonty_control_core::Resources {
    commonty_control_core::Resources {
        cpu_millis: r.cpu_millis,
        memory_bytes: r.memory_bytes,
        scratch_bytes: r.scratch_bytes,
    }
}
pub fn verify(
    config: &Config,
    journal: &Journal,
    reply: &Envelope,
    now: u64,
) -> Result<BoxPlan, String> {
    config.validate()?;
    reply.verify(
        &config.controller_key,
        &config.fleet,
        &format!("box/{}", config.box_id),
        now,
    )?;
    if reply.sender != 0
        || reply.operation != "plan-v2"
        || reply.epoch != config.controller_epoch
        || reply.sequence <= journal.reply_sequence
        || journal.schema != 2
        || journal.config_digest != digest(&serde_json::to_vec(config).map_err(|e| e.to_string())?)
    {
        return Err("stale plan or changed installed pins".into());
    }
    let plan: BoxPlan = serde_json::from_str(&reply.payload).map_err(|e| e.to_string())?;
    if journal
        .pending
        .as_ref()
        .is_none_or(|p| p.sequence != plan.report_sequence)
        || plan.epoch != config.controller_epoch
        || plan.assignments.len() > 64
        || plan.stops.len() > 64
        || plan.events.len() > 64
    {
        return Err("plan bounds or epoch".into());
    }
    let mut free = commonty_control_core::reserve_resources(
        scalar(&config.capacity),
        scalar(&config.headroom),
    )
    .ok_or("invalid installed headroom")?;
    for (i, a) in plan.assignments.iter().enumerate() {
        let contract = config
            .contracts
            .iter()
            .find(|c| c.id == a.service)
            .ok_or("uninstalled adapter")?;
        if a.box_id != config.box_id
            || a.box_epoch != config.box_epoch
            || !a.desired
            || a.id == 0
            || journal
                .releases
                .admitted
                .get(&config.box_name)
                .is_none_or(|r| {
                    r.release != a.release
                        || digest(r.signed.message.as_bytes()) != plan.release_descriptor
                })
            || a.contract != digest(&serde_json::to_vec(contract).map_err(|e| e.to_string())?)
            || plan.assignments[..i]
                .iter()
                .any(|old| old.id == a.id || (a.job.is_none() && old.service == a.service))
            || plan.stops.contains(&a.id)
        {
            return Err("assignment differs from installed release/identity".into());
        }
        free = commonty_control_core::reserve_resources(free, scalar(&a.resources))
            .ok_or("local admission capacity")?;
        match (&a.job, contract.adapter) {
            (Some(job), Adapter::Ci) => {
                if job.id != a.id
                    || job.generation != a.generation
                    || job.box_id != a.box_id
                    || job.box_epoch != a.box_epoch
                    || job.contract != a.contract
                    || job.release != a.release
                    || job.requirements != a.resources
                    || job.budget_minutes == 0
                    || job.budget_minutes > 10080
                    || !commonty_control_worker::protocol::reference(&job.subject)
                {
                    return Err("job scope does not match assignment".into());
                }
                if journal
                    .applied
                    .values()
                    .any(|old| old.id == a.id && old.job.as_ref() != Some(job))
                {
                    return Err("attempt mutated after admission".into());
                }
            }
            (None, Adapter::PublicGit | Adapter::Storage | Adapter::SealedMail) => {}
            _ => return Err("adapter/job mismatch".into()),
        }
    }
    Ok(plan)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionState {
    AwaitingInput,
    Prepared,
    Running,
    Candidate,
    Unknown,
    Accepted,
    Cancelled,
}
#[derive(Clone, Debug)]
pub struct Observation {
    pub state: ExecutionState,
    pub candidate: Option<AttemptResult>,
}
pub trait Driver {
    fn service(&mut self, adapter: Adapter, running: bool) -> Result<(), String>;
    fn job(&mut self, assignment: &JobAssignment, action: &str) -> Result<Observation, String>;
}
/// Desired journal must be durable before calling this. Partial applies remain
/// retryable; the CI executor's exact-attempt journal prevents duplicate start.
pub fn apply(
    config: &Config,
    journal: &mut Journal,
    driver: &mut impl Driver,
) -> Result<(), String> {
    let Some(plan) = journal.desired.clone() else {
        return Ok(());
    };
    for id in &plan.stops {
        if let Some(old) = journal.applied.get(id) {
            let contract = config
                .contracts
                .iter()
                .find(|c| c.id == old.service)
                .ok_or("installed adapter disappeared")?;
            if let Some(job) = &old.job {
                driver.job(job, "cancel")?;
            } else {
                driver.service(contract.adapter, false)?;
            }
            journal.applied.remove(id);
        }
        if !journal.stopped.contains(id) {
            journal.stopped.push(*id);
        }
    }
    for assignment in &plan.assignments {
        let contract = config
            .contracts
            .iter()
            .find(|c| c.id == assignment.service)
            .ok_or("installed adapter disappeared")?;
        if let Some(job) = &assignment.job {
            let observed = driver.job(job, "ensure")?;
            if matches!(
                observed.state,
                ExecutionState::Unknown | ExecutionState::Cancelled
            ) && !journal.failed.iter().any(|f| f.assignment == job.id)
            {
                journal.failed.push(FailedAttempt {
                    assignment: job.id,
                    generation: job.generation,
                });
            }
            if let Some(candidate) = observed.candidate {
                if candidate.job != job.job
                    || candidate.assignment != job.id
                    || candidate.attempt != job.attempt
                    || candidate.generation != job.generation
                {
                    return Err("executor result identity mismatch".into());
                }
                if !journal
                    .candidates
                    .iter()
                    .any(|c| c.assignment == candidate.assignment)
                {
                    journal.candidates.push(candidate);
                }
            }
        } else {
            driver.service(contract.adapter, true)?;
        }
        journal.applied.insert(assignment.id, assignment.clone());
    }
    journal.events = plan.events;
    Ok(())
}
pub fn report(
    config: &Config,
    journal: &mut Journal,
    now: u64,
    key: &ed25519_dalek::SigningKey,
) -> Result<Envelope, String> {
    if let Some(pending) = &journal.pending {
        if pending.expires > now {
            return Ok(pending.clone());
        }
    }
    journal.sequence = journal
        .sequence
        .checked_add(1)
        .ok_or("report sequence exhausted")?;
    let payload = Report {
        failed: journal.failed.clone(),
        applied: journal.applied.keys().copied().collect(),
        stopped: journal.stopped.clone(),
        candidates: journal.candidates.clone(),
        acknowledged_events: journal.events.clone(),
        pressure: false,
    };
    let req = Envelope {
        fleet: config.fleet.clone(),
        audience: "control-v2".into(),
        sender: config.box_id,
        epoch: config.box_epoch,
        sequence: journal.sequence,
        expires: now.saturating_add(90),
        operation: "report-v2".into(),
        payload: serde_json::to_string(&payload).map_err(|e| e.to_string())?,
        signature: String::new(),
    }
    .sign(key)?;
    journal.pending = Some(req.clone());
    Ok(req)
}
pub fn receive(
    config: &Config,
    journal: &mut Journal,
    reply: &Envelope,
    now: u64,
) -> Result<(), String> {
    let plan = verify(config, journal, reply, now)?;
    journal.reply_sequence = reply.sequence;
    journal.desired = Some(plan);
    journal.pending = None;
    journal.stopped.clear();
    journal.failed.clear();
    journal.candidates.clear();
    journal.events.clear();
    Ok(())
}
