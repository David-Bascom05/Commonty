//! Cooperative v2 adapter. Signed installed contracts choose fixed adapters;
//! authorization of private inputs and effects remains at their recipients.
use commonty_control_worker::{
    contracts::{Adapter, ServiceContract},
    engine::{BoxPlan, FailedAttempt, Late, Report},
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
    pub endpoint: String,
    pub box_name: String,
    /// people's release keys (fleet.json releaseKeys without CI's)
    pub release_keys: Vec<String>,
    /// fleet.json's releaseProvenance: what a release CI's key signed needs
    #[serde(default)]
    pub provenance: Option<commonty_provenance::Policy>,
    pub contracts: Vec<ServiceContract>,
    pub capabilities: Vec<String>,
    pub architecture: String,
    /// this box's own tunnel origin for the services it runs
    /// (https://<key half>.<key half>.<fleet box domain>)
    #[serde(default)]
    pub service_origin: String,
    /// the fleet's domain: a joined box serves at box-<20 hex>.<this>
    #[serde(default)]
    pub service_domain: String,
    /// the box's store (storage's data directory), where the owner's app puts
    /// private jobs and this agent their results; empty: no private jobs
    #[serde(default)]
    pub storage_dir: String,
    /// where storage writes the fleet services the boxes placed on this box
    /// (commonty_storage_net::copies, DECISIONS); empty: none run here
    #[serde(default)]
    pub copies_file: String,
    pub capacity: ResourceRequest,
    pub headroom: ResourceRequest,
}
/// The installed configuration as the journal keeps it, without the fields
/// 0.46 does not know: that agent refuses a journal with one, and a box that
/// boots back into it would start nothing. Nothing reads them from here (the
/// running configuration has them, and config_digest covers them).
fn read_by_0_46<S: serde::Serializer>(installed: &Option<Config>, to: S) -> Result<S::Ok, S::Error> {
    let mut v = serde_json::to_value(installed).map_err(serde::ser::Error::custom)?;
    if let Some(config) = v.as_object_mut() {
        config.remove("copies_file");
        config.remove("provenance");
    }
    v.serialize(to)
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Journal {
    #[serde(serialize_with = "read_by_0_46")]
    pub installed: Option<Config>,
    pub registered: Option<String>,
    /// the owner key and version this box first saw when it joined: a
    /// different key is taken only after the box has been seen not joined
    #[serde(default)]
    pub owner: Option<(String, u64)>,
    #[serde(default)]
    pub left: bool,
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
    /// The boxes place this service themselves, and storage's decision
    /// (copies_file) starts it here, never a plan. Without storage a box is
    /// placed by the controller as before, and its release does not say
    /// otherwise (scheduler.rs, PLACES_COPIES)
    pub fn by_boxes(&self, contract: &ServiceContract) -> bool {
        contract.mode == commonty_control_worker::contracts::Mode::Replicated && !self.copies_file.is_empty()
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != 2
            || self.box_id == 0
            || self.box_epoch == 0
            || self.controller_epoch == 0
            || self.architecture != std::env::consts::ARCH
            || !self.endpoint.starts_with("https://")
            || self.endpoint.ends_with('/')
        {
            return Err("invalid installed v2 configuration".into());
        }
        commonty_control_worker::authority::key(&self.controller_key)?;
        commonty_control_worker::authority::key(&self.fleet)?;
        commonty_control_worker::contracts::validate_graph(&self.contracts)?;
        self.capacity.validate()?;
        if !commonty_control_worker::protocol::capabilities_valid(&self.capabilities) {
            return Err("invalid installed capability catalog".into());
        }
        Ok(())
    }
    pub fn initialize(&self) -> Result<Journal, String> {
        self.validate()?;
        Ok(Journal {
            schema: 2,
            installed: Some(self.clone()),
            config_digest: digest(&serde_json::to_vec(self).map_err(|e| e.to_string())?),
            ..Journal::default()
        })
    }
}
/// Called at the agent's start with the running system's own configuration
/// (from its closure, which the updater verified). Preserve replay floors and all exact-attempt work; never invent a
/// fresh journal merely because an installed config digest changed.
pub fn migrate(config: &Config, journal: &mut Journal) -> Result<(), String> {
    let old = journal
        .installed
        .as_ref()
        .ok_or("original installed pins absent")?;
    if old.fleet != config.fleet
        || old.box_id != config.box_id
        || old.box_epoch != config.box_epoch
        || old.controller_key != config.controller_key
        || old.controller_epoch != config.controller_epoch
        || old.release_keys != config.release_keys
    {
        return Err(
            "authority/epoch rotation requires its authenticated recovery transition".into(),
        );
    }
    for assignment in journal.applied.values() {
        let before = old
            .contracts
            .iter()
            .find(|c| c.id == assignment.service)
            .ok_or("old service contract absent")?;
        let after = config
            .contracts
            .iter()
            .find(|c| c.id == assignment.service)
            .ok_or("release removes active service; drain first")?;
        if before.adapter != after.adapter
            || (!after.compatible_state.contains(&before.state_format)
                && after.state_format != before.state_format)
        {
            return Err("release is incompatible with active service state; drain first".into());
        }
    }
    journal.installed = Some(config.clone());
    journal.config_digest = digest(&serde_json::to_vec(config).map_err(|e| e.to_string())?);
    journal.pending = None;
    journal.registered = None;
    Ok(())
}
/// migrate, when the installed configuration differs from the journal's
pub fn migrate_if_changed(config: &Config, journal: &mut Journal) -> Result<(), String> {
    let next = digest(&serde_json::to_vec(config).map_err(|e| e.to_string())?);
    if journal.config_digest == next {
        return Ok(());
    }
    migrate(config, journal)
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
        let continuing_job = a.job.as_ref().is_some_and(|job| {
            journal.applied.get(&a.id).is_some_and(|old| {
                old.job.as_ref() == Some(job)
                    && old.resources == a.resources
                    && old.contract == a.contract
                    && old.release == a.release
                    && old.box_id == a.box_id
                    && old.box_epoch == a.box_epoch
                    && old.generation == a.generation
            })
        });
        if a.box_id != config.box_id
            || a.box_epoch != config.box_epoch
            || !a.desired
            || a.id == 0
            || journal
                .releases
                .admitted
                .get(&config.box_name)
                .is_none_or(|r| {
                    (!continuing_job && r.release != a.release)
                        || digest(r.signed.message.as_bytes()) != plan.release_descriptor
                })
            || (!continuing_job
                && a.contract != digest(&serde_json::to_vec(contract).map_err(|e| e.to_string())?))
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
                    || job
                        .architecture
                        .as_ref()
                        .is_some_and(|a| a != std::env::consts::ARCH)
                    || job
                        .capabilities
                        .iter()
                        .any(|c| !config.capabilities.contains(c))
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
            (None, Adapter::PublicGit | Adapter::Storage | Adapter::SealedMail | Adapter::Status) => {}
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
    // one that fails keeps none of the others from its turn: it is tried
    // again at the next, and the first such error is said
    let mut failed = None;
    for id in &plan.stops {
        failed = failed.or(stop(config, journal, driver, *id).err());
    }
    for assignment in &plan.assignments {
        failed = failed.or(run(config, journal, driver, assignment).err());
    }
    journal.events = plan.events;
    // a controller that refuses plans for a while must not make the reports
    // grow past what it takes (64 of each): the oldest go
    for list in [&mut journal.stopped, &mut journal.events] {
        let extra = list.len().saturating_sub(64);
        list.drain(..extra);
    }
    let extra = journal.failed.len().saturating_sub(64);
    journal.failed.drain(..extra);
    let extra = journal.candidates.len().saturating_sub(64);
    journal.candidates.drain(..extra);
    failed.map_or(Ok(()), Err)
}

fn stop(config: &Config, journal: &mut Journal, driver: &mut impl Driver, id: u64) -> Result<(), String> {
    if let Some(old) = journal.applied.get(&id) {
        let contract = config
            .contracts
            .iter()
            .find(|c| c.id == old.service)
            .ok_or("installed adapter disappeared")?;
        if let Some(job) = &old.job {
            driver.job(job, "cancel")?;
        } else if config.by_boxes(contract) {
            // placed by the boxes (copies_wanted), never by a plan
        } else {
            driver.service(contract.adapter, false)?;
        }
        journal.applied.remove(&id);
    }
    if !journal.stopped.contains(&id) {
        journal.stopped.push(id);
    }
    Ok(())
}

fn run(
    config: &Config,
    journal: &mut Journal,
    driver: &mut impl Driver,
    assignment: &commonty_control_worker::scheduler::Assignment,
) -> Result<(), String> {
    // kept for an older release alone (remembered, below)
    if !assignment.desired {
        return Ok(());
    }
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
    } else if !config.by_boxes(contract) {
        driver.service(contract.adapter, true)?;
    }
    journal.applied.insert(assignment.id, assignment.clone());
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
    let (pressure, emergency) = local_pressure(&config.headroom);
    let payload = Report {
        failed: journal.failed.clone(),
        applied: journal.applied.keys().copied().collect(),
        stopped: journal.stopped.clone(),
        candidates: journal.candidates.clone(),
        acknowledged_events: journal.events.clone(),
        seen: seen(Path::new(SEEN)), unwell: unwell(Path::new(CHECKS)),
        late: late(Path::new(LATE)),
        pressure,
        emergency,
        observed: Some(crate::observe::observe(
            Path::new("/"),
            &hex::encode(key.verifying_key().to_bytes()),
        )),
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
    // the reply already taken, again (a report sent twice before its reply
    // came: the controller answers the second from its replay journal):
    // nothing new in it, and no reason to drop the connection
    if journal.reply_sequence > 0 && reply.sequence == journal.reply_sequence && reply.sender == 0 {
        return Ok(());
    }
    let mut plan = verify(config, journal, reply, now)?;
    let (kept, stopped) = remembered(config, journal, &plan);
    plan.stops.retain(|id| !stopped.contains(id));
    plan.assignments.extend(kept);
    for id in &stopped {
        journal.applied.remove(id);
    }
    journal.reply_sequence = reply.sequence;
    journal.desired = Some(plan);
    journal.pending = None;
    journal.stopped.clear();
    journal.stopped.extend(stopped);
    journal.failed.clear();
    journal.candidates.clear();
    journal.events.clear();
    Ok(())
}

/// A box that boots back into 0.46 on its own takes no plan until it is
/// updated again (the newest release it took is not the one it runs), and
/// that agent starts Git and mail only from the last plan in this journal.
/// So the last placement the controller made of each stays here once it is
/// let go, `desired: false`: this agent runs none of them, an older one
/// starts each as it did before. Returns those, and which of them the plan
/// stops (reported stopped at once: nothing here ran by them).
fn remembered(config: &Config, journal: &Journal, plan: &BoxPlan) -> (Vec<commonty_control_worker::scheduler::Assignment>, Vec<u64>) {
    let replicated = |service: u64| config.contracts.iter().any(|c| c.id == service && config.by_boxes(c));
    let kept: Vec<_> = journal
        .desired
        .iter()
        .flat_map(|old| &old.assignments)
        .filter(|a| a.job.is_none() && replicated(a.service) && !plan.assignments.iter().any(|b| b.id == a.id || b.service == a.service))
        .map(|a| commonty_control_worker::scheduler::Assignment { desired: false, ..a.clone() })
        .collect();
    let stopped = plan.stops.iter().copied().filter(|id| kept.iter().any(|a| a.id == *id)).collect();
    (kept, stopped)
}

/// A cooperative observation only: the controller cannot use it as ownership,
/// release or demand authority. Kernel full-stall pressure plus critically low
/// available memory signals that reclaim is already failing to keep up.
/// what the status instance on this box last saw (os/services/control/status.sh)
/// which of the box's own checks fail, while its report script says so
pub fn unwell(path: &Path) -> Vec<String> {
    let checks = seen(path).unwrap_or_default();
    checks.iter().filter(|c| c["ok"] == serde_json::json!(false)).filter_map(|c| c["name"].as_str().map(String::from)).collect()
}

/// where os/base/alerts/report.sh says which checks pass
pub const CHECKS: &str = "/run/commonty-checks.json";

/// what was seen while the controller could not be reached, not yet taken
pub fn late(path: &Path) -> Vec<Late> {
    let held = commonty_storage::kept::read(path).ok().flatten();
    held.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// One more sight of the services at `at`, kept when it differs from the last;
/// the oldest goes when the list is full
pub fn keep_late(path: &Path, at: u64, seen: Option<Vec<serde_json::Value>>) -> Result<(), String> {
    let Some(seen) = seen else { return Ok(()) };
    let mut kept = late(path);
    if kept.last().is_some_and(|l| l.seen == seen) {
        return Ok(());
    }
    if kept.len() >= commonty_control_worker::status::LATE_MOST {
        kept.remove(0);
    }
    kept.push(Late { at, seen });
    commonty_storage::kept::write(path, &serde_json::to_vec(&kept).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

pub const LATE: &str = "/run/commonty-status-late.json";

pub const SEEN: &str = "/run/commonty-status/seen.json";
/// Its file, while the instance still writes it: none when it cannot check,
/// when it is stopped, or when this box is no instance
pub fn seen(path: &Path) -> Option<Vec<serde_json::Value>> {
    let age = std::fs::metadata(path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    (age.as_secs() <= 15 * 60).then(|| serde_json::from_slice(&commonty_storage::kept::read(path).ok()??).ok())?
}
fn local_pressure(headroom: &ResourceRequest) -> (bool, bool) {
    let Ok(memory) = std::fs::read_to_string("/proc/meminfo") else {
        return (false, false);
    };
    let available = memory
        .lines()
        .find_map(|line| {
            line.strip_prefix("MemAvailable:")
                .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
        })
        .unwrap_or(u64::MAX)
        .saturating_mul(1024);
    let threshold = headroom.memory_bytes.max(64 * 1024 * 1024);
    let full = std::fs::read_to_string("/proc/pressure/memory")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|line| line.starts_with("full "))
                .and_then(|line| {
                    line.split_whitespace()
                        .find_map(|p| p.strip_prefix("avg10=")?.parse::<f64>().ok())
                })
        })
        .unwrap_or(0.0);
    (
        available < threshold,
        available < threshold / 4 && full >= 10.0,
    )
}

/// The fleet services the boxes placed here (docs/design/addresses.md,
/// Copies across homes): storage works out where each runs from the reach
/// book and writes what this box runs; each installed replicated service is
/// started or stopped by it. None while the file is missing, unreadable or
/// more than ten minutes old: what runs is left as it is.
pub fn copies_wanted(contracts: &[ServiceContract], text: &[u8], now: u64) -> Option<Vec<(Adapter, bool)>> {
    let v: serde_json::Value = serde_json::from_slice(text).ok()?;
    let at = v["at"].as_u64()?;
    if now.saturating_sub(at) > 600 || at > now.saturating_add(300) {
        return None;
    }
    let run: Vec<&str> = v["run"].as_array()?.iter().filter_map(|x| x.as_str()).collect();
    Some(
        contracts
            .iter()
            .filter(|c| c.mode == commonty_control_worker::contracts::Mode::Replicated)
            .filter_map(|c| {
                let name = match c.adapter {
                    Adapter::PublicGit => "git",
                    Adapter::SealedMail => "mail",
                    _ => return None,
                };
                Some((c.adapter, run.contains(&name)))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_was_seen_alone_is_kept_when_it_changes_and_never_without_end() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("late.json");
        let seen = |n: u64| Some(vec![serde_json::json!({ "service": "mail", "n": n })]);
        super::keep_late(&file, 1, None).unwrap();
        super::keep_late(&file, 2, seen(0)).unwrap();
        super::keep_late(&file, 3, seen(0)).unwrap();
        assert_eq!(super::late(&file).iter().map(|l| l.at).collect::<Vec<_>>(), [2]);
        for n in 1..40 {
            super::keep_late(&file, 3 + n, seen(n)).unwrap();
        }
        let kept = super::late(&file);
        assert_eq!((kept.len(), kept[23].at), (24, 42), "the newest stay");
    }

    #[test]
    fn a_box_passes_on_only_what_its_instance_still_writes() {
        let dir = std::env::temp_dir().join(format!("commonty-seen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("seen.json");
        assert_eq!(super::seen(&file), None, "no instance here");
        std::fs::write(&file, r#"[{"service":"mail","errors":[]}]"#).unwrap();
        assert_eq!(super::seen(&file).map(|s| s.len()), Some(1));
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600)).unwrap();
        assert_eq!(super::seen(&file), None, "an instance that stopped writing");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
