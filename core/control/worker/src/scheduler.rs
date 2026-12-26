//! Deterministic fleet scheduling. Every operation is applied to a transaction
//! copy; durable IO commits the resulting state and outbox together.
use crate::{
    contracts::{Adapter, Mode, NamedResource, ServiceContract},
    protocol::{
        AttemptResult, EffectClass, EffectOutcome, JobAssignment, JobSubmission, ResourceRequest,
    },
};
use commonty_control_core as core;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Lifecycle {
    Active,
    Departing,
    Revoked,
}
fn no_home<S: serde::Serializer>(_: &serde::de::IgnoredAny, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str("")
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: u64,
    pub epoch: u64,
    pub key: String,
    /// the box's name in its signed OS release: which system of a release is
    /// this box's
    #[serde(default)]
    pub name: String,
    /// Routing hint only; clients independently verify box-signed encryption metadata.
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub origins: BTreeMap<u64, String>,
    /// A home this box was once said to be in: read from older state and
    /// dropped. The controller keeps no home for a box and places nothing
    /// spread over homes (docs/design/addresses.md, Copies across homes).
    /// Written as an empty name, the same for every box, only so that the
    /// controller before this one still opens the state: it must be possible
    /// to go back to it when this one is broken. TO REMOVE one release on
    /// (addresses.md, Mixed releases, "What goes in a later pull request"),
    /// when no controller that needs it can be wanted back
    #[serde(default, rename = "home", serialize_with = "no_home")]
    pub legacy_home: serde::de::IgnoredAny,
    pub architecture: String,
    pub capabilities: Vec<String>,
    pub capacity: ResourceRequest,
    pub headroom: ResourceRequest,
    pub installed: BTreeMap<u64, String>,
    pub release: String,
    pub release_counter: u64,
    pub lifecycle: Lifecycle,
    pub sequence: u64,
    pub seen: u64,
    pub admission_backoff: u64,
    /// durable reports taken from this box in the current minute (engine.rs,
    /// REPORTS_PER_MINUTE): a flooding box is refused, others are not slowed
    #[serde(default, skip_serializing_if = "is_zero")]
    pub report_minute: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reports: u64,
    /// what the box last reported seeing on itself (protocol::Observed)
    #[serde(default, skip_serializing_if = "crate::protocol::Observed::is_empty")]
    pub observed: crate::protocol::Observed,
}
/// The capability a box's signed release carries when its agent starts what
/// the boxes placed on it (os/services/control, commonty_control_agent::v2::
/// copies_wanted). A controller of an older release takes it as any other
/// capability, and it asks nothing of it.
pub const PLACES_COPIES: &str = "copies:boxes";
impl Node {
    /// This box's release, as the box itself reported it signed, starts and
    /// stops the replicated services on its own. Never guessed: not from a
    /// counter, a date, nor from what other boxes run.
    pub fn places_copies(&self) -> bool {
        self.capabilities.iter().any(|c| c == PLACES_COPIES)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Service {
    pub contract: ServiceContract,
    pub digest: String,
    pub release: String,
    pub release_counter: u64,
    pub desired: u64,
    pub demand: u64,
    pub window_start: u64,
    pub window_count: u64,
    pub low_since: Option<u64>,
    pub paused: bool,
    /// an admin's instance bounds, inside the contract's (admin.rs Scale)
    #[serde(default)]
    pub bounds: Option<(u64, u64)>,
}
impl Service {
    /// The instance bounds in force: an admin's, else the contract's.
    /// Kept inside the current contract's bounds, and only for a replicated
    /// service: a later release that narrows them, or changes the mode,
    /// wins over an admin's earlier order.
    pub fn bounds(&self) -> (u64, u64) {
        let (lo, hi) = (self.contract.scaling.minimum, self.contract.scaling.maximum);
        match self.admin_bounds() {
            Some((min, max)) => (min, max),
            None => (lo, hi),
        }
    }
    /// The admin's bounds, if they still fit the current contract.
    pub fn admin_bounds(&self) -> Option<(u64, u64)> {
        let (lo, hi) = (self.contract.scaling.minimum, self.contract.scaling.maximum);
        self.bounds.filter(|&(min, max)| {
            self.contract.mode == crate::contracts::Mode::Replicated
                && lo <= min
                && min <= max
                && max <= hi
        })
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ReservationState {
    Allocated,
    Uncertain,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Assignment {
    pub id: u64,
    pub service: u64,
    pub box_id: u64,
    pub box_epoch: u64,
    pub generation: u64,
    pub contract: String,
    pub release: String,
    pub resources: ResourceRequest,
    pub desired: bool,
    pub applied: bool,
    /// Set only after the admitted readiness adapter's actual probe succeeds.
    pub ready: bool,
    pub reservation: ReservationState,
    pub job: Option<JobAssignment>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum JobStatus {
    Queued,
    Running,
    Held,
    Accepted,
    Canceled,
}
/// Verified, scoped receipt contents; the HTTP admission adapter checks the
/// authority signature, revision, nonce and exact submission digest first.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobScope {
    pub submission: String,
    pub targets: BTreeMap<u64, u64>,
    pub target_grants: BTreeMap<u64, String>,
    pub expires: u64,
    pub resource_targets: BTreeSet<u64>,
    pub budget_minutes: u64,
    pub grants: Vec<String>,
    pub effect: EffectClass,
    pub result_key: String,
    /// the submitting account, for its minutes and for its ban
    #[serde(default)]
    pub account: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub submission: JobSubmission,
    pub scope: JobScope,
    pub attempt: u64,
    pub status: JobStatus,
    pub assignment: Option<u64>,
    pub accepted: Option<AttemptResult>,
    pub candidate: Option<AttemptResult>,
    pub outcome: EffectOutcome,
    pub queued_reason: String,
    pub queue_ticket: u64,
    /// when the job was accepted or canceled; a day later it goes
    #[serde(default)]
    pub finished_at: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum EventKind {
    Assign {
        assignment: u64,
        box_id: u64,
    },
    Stop {
        assignment: u64,
        box_id: u64,
        reason: String,
    },
    Route {
        service: u64,
    },
    Result {
        job: String,
        digest: String,
    },
    Alert {
        box_id: u64,
        cause: String,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub id: u64,
    pub kind: EventKind,
    pub acknowledged: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub queue_ticket: u64,
    pub schema: u32,
    pub epoch: u64,
    pub generation: u64,
    pub event: u64,
    pub last_clock: u64,
    pub recovery_until: u64,
    pub authority_revision: u64,
    pub authority_until: u64,
    pub nodes: BTreeMap<u64, Node>,
    /// What members' computers running on each box take (compute.rs), of the
    /// room CI jobs share with them. Not state of its own: the engine sets it
    /// before it places anything
    #[serde(skip)]
    pub computers: BTreeMap<u64, crate::compute::Res>,
    pub services: BTreeMap<u64, Service>,
    pub resources: BTreeMap<String, NamedResource>,
    pub assignments: BTreeMap<u64, Assignment>,
    pub jobs: BTreeMap<String, Job>,
    pub outbox: Vec<Event>,
    pub withdrawals: BTreeSet<u64>,
    pub queued: BTreeMap<u64, String>,
    pub interruptions: BTreeMap<u64, u64>,
    /// members' entitlements, by reference (entitlement.rs)
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entitlements: BTreeMap<String, crate::entitlement::Entitlement>,
}
impl State {
    pub fn new(epoch: u64, now: u64) -> Result<Self, String> {
        if epoch == 0 {
            return Err("zero controller epoch".into());
        }
        Ok(Self {
            queue_ticket: 0,
            schema: 2,
            epoch,
            generation: 0,
            event: 0,
            last_clock: now,
            recovery_until: now.saturating_add(120),
            authority_revision: 0,
            authority_until: 0,
            computers: Default::default(),
            nodes: BTreeMap::new(),
            services: BTreeMap::new(),
            resources: BTreeMap::new(),
            assignments: BTreeMap::new(),
            jobs: BTreeMap::new(),
            outbox: vec![],
            withdrawals: BTreeSet::new(),
            queued: BTreeMap::new(),
            interruptions: BTreeMap::new(),
            entitlements: BTreeMap::new(),
        })
    }
    fn emit(&mut self, kind: EventKind) -> Result<(), String> {
        // Never discard unacknowledged decisions to stay within a quota.
        self.outbox.retain(|event| !event.acknowledged);
        if self.outbox.len() >= 4096 {
            return Err("outbox capacity: coordination waits".into());
        }
        self.event = core::successor(self.event).ok_or("event sequence exhausted")?;
        self.outbox.push(Event {
            id: self.event,
            kind,
            acknowledged: false,
        });
        Ok(())
    }
    pub fn transaction<T>(
        &mut self,
        f: impl FnOnce(&mut State) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut next = self.clone();
        let answer = f(&mut next)?;
        next.check_invariants()?;
        *self = next;
        Ok(answer)
    }
    pub fn check_invariants(&self) -> Result<(), String> {
        if self.schema != 2
            || self.nodes.len() > 256
            || self.services.len() > 64
            || self.assignments.len() > 16384
            || self.jobs.len() > 4096
        {
            return Err("state bounds".into());
        }
        for node in self.nodes.values() {
            self.remaining(node.id)?;
        }
        for (id, resource) in &self.resources {
            let mut free = resource.units;
            for a in self.assignments.values() {
                for use_ in a.resources.named.iter().filter(|r| &r.id == id) {
                    free = core::reserve_units(free, use_.units)
                        .ok_or("named resource overcommitted")?;
                }
            }
        }
        for a in self.assignments.values() {
            if a.id == 0 || a.generation > self.generation || !self.nodes.contains_key(&a.box_id) {
                return Err("invalid assignment ledger".into());
            }
        }
        Ok(())
    }
    fn remaining(&self, box_id: u64) -> Result<core::Resources, String> {
        let node = self.nodes.get(&box_id).ok_or("unknown box")?;
        let mut free = core::reserve_resources(scalar(&node.capacity), scalar(&node.headroom))
            .ok_or("headroom exceeds capacity")?;
        for a in self.assignments.values().filter(|a| a.box_id == box_id) {
            free = core::reserve_resources(free, scalar(&a.resources))
                .ok_or("box resource overcommitted")?;
        }
        Ok(free)
    }
    fn fits(
        &self,
        node: &Node,
        request: &ResourceRequest,
        scope: Option<&JobScope>,
        now: u64,
        own: &[String],
    ) -> Result<(), String> {
        let wire_used: usize = self
            .assignments
            .values()
            .filter(|a| a.box_id == node.id && a.desired)
            .map(|a| serde_json::to_vec(a).map_or(usize::MAX, |b| b.len()))
            .try_fold(0_usize, |sum, n| sum.checked_add(n))
            .unwrap_or(usize::MAX);
        let estimate = serde_json::to_vec(request)
            .map_err(|e| e.to_string())?
            .len()
            .saturating_mul(2)
            .saturating_add(2048);
        if wire_used.saturating_add(estimate) > 24 * 1024 {
            return Err("per-box plan wire budget".into());
        }
        if core::reserve_resources(self.remaining(node.id)?, scalar(request)).is_none() {
            return Err("cpu/memory/scratch capacity or headroom".into());
        }
        // a job (only one has a scope) is not placed where computers hold the
        // room: none of them is ever stopped for it
        if scope.is_some() {
            self.beside_computers(node, request)?;
        }
        for use_ in &request.named {
            let resource = self
                .resources
                .get(&use_.id)
                .ok_or("unknown named resource")?;
            if resource.box_id.is_some_and(|id| id != node.id) {
                return Err("named resource tied to another box".into());
            }
            // a box's own observed device or Windows slot is reserved by the
            // requirement that asked for it (satisfies); any other named
            // resource needs its grant in the job's scope
            // only a use satisfies() added itself from a typed requirement,
            // never an id the submitter named
            let granted = scope.is_some_and(|s| s.expires > now && s.resource_targets.contains(&node.id));
            if !core::use_allowed(granted, resource.observed, resource.box_id == Some(node.id), own.contains(&use_.id)) {
                return Err("named resource grant absent, expired or outside job scope".into());
            }
            let mut free = resource.units;
            for a in self.assignments.values() {
                for old in a.resources.named.iter().filter(|r| r.id == use_.id) {
                    free = core::reserve_units(free, old.units)
                        .ok_or("named resource ledger corrupt")?;
                }
            }
            if core::reserve_units(free, use_.units).is_none() {
                return Err("named resource busy or uncertain".into());
            }
        }
        Ok(())
    }
    /// Units of a named resource not yet taken by any assignment, held or
    /// uncertain (a stopped or lost one still holds what it named).
    fn free_units(&self, id: &str) -> u64 {
        let Some(r) = self.resources.get(id) else { return 0 };
        let mut free = r.units;
        for a in self.assignments.values() {
            for u in a.resources.named.iter().filter(|u| u.id == id) {
                free = free.saturating_sub(u.units);
            }
        }
        free
    }
    /// Whether `node` meets `needs` for work of `account` (None: a service),
    /// and the box's own resources to reserve with it; or which need it does
    /// not meet, said plainly.
    pub fn satisfies(
        &self,
        node: &Node,
        needs: &[crate::protocol::Requirement],
        account: Option<&str>,
    ) -> Result<Vec<crate::protocol::ResourceUse>, String> {
        use crate::protocol::{device_resource, windows_slot, DeviceKind, Requirement, ResourceUse};
        let observed = node.observed.capabilities();
        let mut uses: Vec<ResourceUse> = Vec::new();
        let take = |uses: &Vec<ResourceUse>, id: &str| {
            self.resources.get(id).is_some_and(|r| r.box_id == Some(node.id) && r.observed)
                && !uses.iter().any(|u| u.id == id)
                && self.free_units(id) > 0
        };
        for need in needs {
            match need {
                Requirement::Capability(c) => {
                    if !node.capabilities.contains(c) && !observed.contains(c) {
                        return Err(format!("needs {c}"));
                    }
                }
                Requirement::Device(DeviceKind::AndroidPhone) => {
                    let id = node
                        .observed
                        .android
                        .iter()
                        .map(|d| device_resource(&node.key, d))
                        .find(|id| take(&uses, id))
                        .ok_or("needs an attached phone that is free")?;
                    uses.push(ResourceUse { id, units: 1, grant: None });
                }
                Requirement::Entitlement(reference) => {
                    let e = self
                        .entitlements
                        .get(reference)
                        .ok_or("needs an entitlement the controller does not hold")?;
                    if account != Some(e.account.as_str()) {
                        return Err("the entitlement is another account's".into());
                    }
                    if !node.observed.msdm {
                        return Err("needs a box with its own Windows licence".into());
                    }
                    let edition = node
                        .observed
                        .windows_edition
                        .ok_or("the box's Windows edition is not known yet")?;
                    if e.edition < edition {
                        return Err("the member's Windows licence is below the box's edition".into());
                    }
                    let id = windows_slot(&node.key);
                    if !take(&uses, &id) {
                        return Err("the box's one Windows slot is in use".into());
                    }
                    uses.push(ResourceUse { id, units: 1, grant: None });
                }
                // a granted named resource, checked by fits with its grant
                Requirement::Credential(_) => {}
            }
        }
        Ok(uses)
    }
    fn with_needs(
        &self,
        node: &Node,
        base: &ResourceRequest,
        needs: &[crate::protocol::Requirement],
        account: Option<&str>,
    ) -> Result<(ResourceRequest, Vec<String>), String> {
        let mut request = base.clone();
        let own = self.satisfies(node, needs, account)?;
        let ids = own.iter().map(|u| u.id.clone()).collect();
        request.named.extend(own);
        Ok((request, ids))
    }
    /// The box reported what it sees: its observed devices and Windows slot
    /// become named resources tied to it; ones it no longer reports go once
    /// nothing holds them.
    pub fn observe(&mut self, box_id: u64, observed: crate::protocol::Observed) -> Result<(), String> {
        use crate::contracts::{NamedResource, ResourceKind};
        observed.validate()?;
        let node = self.nodes.get_mut(&box_id).ok_or("unknown box")?;
        node.observed = observed.clone();
        let key = node.key.clone();
        let mut wanted: Vec<(String, ResourceKind)> = observed
            .android
            .iter()
            .map(|d| (crate::protocol::device_resource(&key, d), ResourceKind::AttachedDevice))
            .collect();
        if observed.msdm {
            wanted.push((crate::protocol::windows_slot(&key), ResourceKind::Entitlement));
        }
        let held: BTreeSet<String> = self
            .assignments
            .values()
            .flat_map(|a| a.resources.named.iter().map(|u| u.id.clone()))
            .collect();
        self.resources.retain(|id, r| {
            !(r.observed && r.box_id == Some(box_id))
                || wanted.iter().any(|(w, _)| w == id)
                || held.contains(id)
        });
        for (id, kind) in wanted {
            self.resources.entry(id.clone()).or_insert(NamedResource {
                id,
                kind,
                units: 1,
                box_id: Some(box_id),
                receiver: None,
                observed: true,
            });
        }
        Ok(())
    }
    /// Whether `request` fits, beside the jobs already on the box, in what
    /// its running computers leave of the room it gives computers
    fn beside_computers(&self, node: &Node, request: &ResourceRequest) -> Result<(), String> {
        let held = self.computers.get(&node.id).filter(|_| crate::compute::shares_room(&node.capabilities));
        let (Some(held), Some(room)) = (held, crate::compute::room_of(&node.capabilities)) else {
            return Ok(());
        };
        let jobs = self.jobs_on(node.id);
        let asked = crate::compute::Res { cpu_millis: request.cpu_millis, memory: request.memory_bytes };
        if !held.add(jobs).add(asked).within(room) {
            return Err("its running computers hold the room a job would take".into());
        }
        Ok(())
    }
    /// What a box's CI jobs take of its computers' room: nothing where its
    /// release does not say they share it
    pub fn jobs_beside_computers(&self, box_id: u64) -> crate::compute::Res {
        if self.nodes.get(&box_id).is_some_and(|n| crate::compute::shares_room(&n.capabilities)) {
            self.jobs_on(box_id)
        } else {
            Default::default()
        }
    }
    /// What the CI jobs placed on a box take
    pub fn jobs_on(&self, box_id: u64) -> crate::compute::Res {
        self.assignments
            .values()
            .filter(|a| a.box_id == box_id && a.job.is_some())
            .fold(Default::default(), |r: crate::compute::Res, a| r.add(crate::compute::Res { cpu_millis: a.resources.cpu_millis, memory: a.resources.memory_bytes }))
    }
    fn candidate(
        &self,
        service: &Service,
        node: &Node,
        request: &ResourceRequest,
        scope: Option<&JobScope>,
        now: u64,
        own: &[String],
    ) -> Result<(), String> {
        if self
            .assignments
            .values()
            .filter(|a| a.box_id == node.id && a.desired)
            .count()
            >= 32
        {
            return Err("agent assignment budget exhausted".into());
        }
        if node.lifecycle != Lifecycle::Active {
            return Err("box departing or revoked".into());
        }
        // reports come every two minutes: suspect after five minutes silent
        if node.seen > now || now - node.seen >= 300 {
            return Err("box suspect or unreachable".into());
        }
        if now < node.admission_backoff {
            return Err("resource pressure admission backoff".into());
        }
        if service.paused || self.withdrawals.contains(&node.release_counter) {
            return Err("release paused or withdrawn".into());
        }
        if node.installed.get(&service.contract.id) != Some(&service.digest)
            || !service.contract.architectures.contains(&node.architecture)
            || service
                .contract
                .capabilities
                .iter()
                .any(|c| !node.capabilities.contains(c))
        {
            return Err("installed contract, architecture or capability mismatch".into());
        }
        // a job runs only under a current scope naming this box: each attempt
        // needs the submitter checked again (renew) and its own minutes held
        if scope.is_some()
            && !scope
                .is_some_and(|s| s.expires >= now && s.targets.get(&node.id) == Some(&node.epoch))
        {
            return Err("no current job scope for this box".into());
        }
        for dependency in &service.contract.dependencies {
            if !self
                .assignments
                .values()
                .any(|a| a.service == *dependency && a.desired && a.ready)
            {
                return Err("dependency not ready".into());
            }
        }
        self.fits(node, request, scope, now, own)
    }
    fn allocate(
        &mut self,
        service: &Service,
        node: &Node,
        request: ResourceRequest,
        job: Option<(String, u64)>,
    ) -> Result<u64, String> {
        let id = core::successor(self.generation).ok_or("assignment generation exhausted")?;
        let execution = job.as_ref().map(|(job_id, attempt)| {
            let job = &self.jobs[job_id];
            JobAssignment {
                id,
                job: job_id.clone(),
                subject: job.scope.result_key.clone(),
                attempt: *attempt,
                generation: id,
                box_id: node.id,
                box_epoch: node.epoch,
                contract: service.digest.clone(),
                release: node.release.clone(),
                manifest: job.submission.manifest.clone(),
                architecture: job.submission.architecture.clone(),
                capabilities: job.submission.capabilities.clone(),
                requirements: request.clone(),
                grants: job
                    .scope
                    .target_grants
                    .get(&node.id)
                    .cloned()
                    .into_iter()
                    .collect(),
                effect: job.scope.effect,
                checkpoint: None,
                budget_minutes: job.scope.budget_minutes,
            }
        });
        self.generation = id;
        self.assignments.insert(
            id,
            Assignment {
                id,
                service: service.contract.id,
                box_id: node.id,
                box_epoch: node.epoch,
                generation: id,
                contract: service.digest.clone(),
                release: node.release.clone(),
                resources: request,
                desired: true,
                applied: false,
                ready: false,
                reservation: ReservationState::Allocated,
                job: execution,
            },
        );
        self.emit(EventKind::Assign {
            assignment: id,
            box_id: node.id,
        })?;
        if let Some((job_id, attempt)) = job {
            let job = self.jobs.get_mut(&job_id).ok_or("job disappeared")?;
            job.scope.expires = 0; // Every new attempt needs a new authority receipt.
            job.candidate = None;
            job.outcome = EffectOutcome::NotStarted;
            job.attempt = attempt;
            job.assignment = Some(id);
            job.status = JobStatus::Running;
            job.queued_reason.clear();
        }
        Ok(id)
    }
    pub fn admit_job(
        &mut self,
        submission: JobSubmission,
        scope: JobScope,
        now: u64,
    ) -> Result<(), String> {
        submission.validate()?;
        let hash = submission.scope_digest()?;
        if hash != scope.submission
            || scope.expires < now
            || scope.effect != submission.effect
            || scope.targets.len() > 256
            || scope.grants.len() > 64
        {
            return Err("job differs from verified authority receipt".into());
        }
        if let Some(old) = self.jobs.get(&submission.id) {
            return if old.submission == submission {
                Ok(())
            } else {
                Err("conflicting job id".into())
            };
        }
        let service = self
            .services
            .get(&submission.service)
            .ok_or("CI contract unavailable")?;
        if service.contract.adapter != Adapter::Ci || service.contract.mode != Mode::Job {
            return Err("not a CI job service".into());
        }
        if (submission.effect == EffectClass::Pure
            && !service
                .contract
                .required_features
                .iter()
                .any(|f| f == "sandbox-no-network-v1"))
            || (matches!(
                submission.effect,
                EffectClass::Idempotent | EffectClass::Fenced
            ) && !service
                .contract
                .required_features
                .iter()
                .any(|f| f == "artifact-receiver-v1"))
        {
            return Err("effect safety has no admitted enforcement adapter".into());
        }
        // Job parameters may only narrow capabilities and consume resources
        // admitted by the signed CI service's schema, never define an adapter.
        if core::reserve_resources(
            scalar(&service.contract.resources),
            scalar(&submission.requirements),
        )
        .is_none()
        {
            return Err("job exceeds installed contract resource schema".into());
        }
        // a job names only resources granted to it: never a box's observed
        // device or slot (those come from typed needs alone), never one
        // without its grant
        if submission.requirements.named.iter().any(|u| {
            u.grant.is_none() || self.resources.get(&u.id).is_some_and(|r| r.observed)
        }) {
            return Err(crate::admin::refuse(403, "not-granted", "a job names only resources granted to it"));
        }
        if self.jobs.len() >= 4096 {
            return Err("job queue capacity".into());
        }
        self.queue_ticket = core::successor(self.queue_ticket).ok_or("queue ticket exhausted")?;
        self.jobs.insert(
            submission.id.clone(),
            Job {
                submission,
                scope,
                attempt: 0,
                status: JobStatus::Queued,
                assignment: None,
                accepted: None,
                candidate: None,
                outcome: EffectOutcome::NotStarted,
                queued_reason: "awaiting placement".into(),
                queue_ticket: self.queue_ticket,
                finished_at: 0,
            },
        );
        Ok(())
    }
}
fn is_zero(n: &u64) -> bool {
    *n == 0
}
fn scalar(resources: &ResourceRequest) -> core::Resources {
    core::Resources {
        cpu_millis: resources.cpu_millis,
        memory_bytes: resources.memory_bytes,
        scratch_bytes: resources.scratch_bytes,
    }
}

impl State {
    /// Inventory and lifecycle mutations enter only through signed authority.
    pub fn exclude(
        &mut self,
        box_id: u64,
        epoch: u64,
        revision: u64,
        lifecycle: Lifecycle,
    ) -> Result<(), String> {
        self.transaction(|state| {
            if revision < state.authority_revision || lifecycle == Lifecycle::Active {
                return Err("stale or non-excluding lifecycle action".into());
            }
            let node = state.nodes.get_mut(&box_id).ok_or("unknown box")?;
            if node.epoch != epoch {
                return Err("wrong enrollment epoch".into());
            }
            node.lifecycle = lifecycle;
            state.authority_revision = revision;
            let ids: Vec<_> = state
                .assignments
                .values()
                .filter(|a| a.box_id == box_id && a.desired)
                .map(|a| a.id)
                .collect();
            for id in ids {
                state.retire(id, "departure/revocation")?;
            }
            Ok(())
        })
    }
    pub(crate) fn retire(&mut self, id: u64, reason: &str) -> Result<(), String> {
        let a = self.assignments.get_mut(&id).ok_or("unknown assignment")?;
        if !a.desired {
            return Ok(());
        }
        a.desired = false;
        a.ready = false;
        a.reservation = ReservationState::Uncertain;
        let (box_id, service, execution) = (a.box_id, a.service, a.job.clone());
        if let Some(execution) = execution {
            let job = self
                .jobs
                .get_mut(&execution.job)
                .ok_or("assignment job missing")?;
            if job.status != JobStatus::Accepted && job.status != JobStatus::Canceled {
                job.status = if core::retry_allowed(
                    match job.scope.effect {
                        EffectClass::Pure => core::Effect::Pure,
                        EffectClass::Idempotent => core::Effect::ReceiverIdempotent,
                        EffectClass::Fenced => core::Effect::ReceiverFenced,
                        EffectClass::Unknown => core::Effect::Unknown,
                    },
                    false,
                ) {
                    JobStatus::Queued
                } else {
                    JobStatus::Held
                };
                job.queued_reason = if job.status == JobStatus::Held {
                    "effect outcome requires recipient reconciliation"
                } else {
                    "execution lost; awaiting eligible target"
                }
                .into();
                self.queue_ticket =
                    core::successor(self.queue_ticket).ok_or("queue ticket exhausted")?;
                job.queue_ticket = self.queue_ticket;
                job.assignment = None;
            }
        }
        self.emit(EventKind::Stop {
            assignment: id,
            box_id,
            reason: reason.into(),
        })?;
        self.emit(EventKind::Route { service })
    }
    /// Only the authenticated assigned box's exact stop ACK releases local
    /// capacity. Named resources require independent recipient release below.
    pub fn stopped(&mut self, box_id: u64, epoch: u64, id: u64) -> Result<(), String> {
        self.transaction(|state| {
            let Some(a) = state.assignments.get(&id) else {
                return Ok(());
            };
            if a.box_id != box_id || a.box_epoch != epoch || a.desired {
                return Err("wrong stop acknowledgement".into());
            }
            if a.service == crate::protocol::STORAGE_SERVICE {
                if let Some(a) = state.assignments.get_mut(&id) {
                    a.applied = false;
                }
                return Ok(());
            }
            // the box's own device or slot: no other box could use it, so its
            // own stop is enough to free it
            let own: Vec<String> = a
                .resources
                .named
                .iter()
                .filter(|u| state.resources.get(&u.id).is_some_and(|r| r.observed && r.box_id == Some(box_id)))
                .map(|u| u.id.clone())
                .collect();
            let a = state.assignments.get_mut(&id).ok_or("assignment vanished")?;
            a.resources.named.retain(|u| !own.contains(&u.id));
            if a.resources.named.is_empty() {
                state.assignments.remove(&id);
            } else {
                // Cooperative stop releases its scalar commitment. The
                // constrained grant remains held until its enforcement point
                // revokes it or an independently authorized owner confirms it.
                a.resources.cpu_millis = 0;
                a.resources.memory_bytes = 0;
                a.resources.scratch_bytes = 0;
                a.applied = false;
            }
            Ok(())
        })
    }
    /// Called after the trusted recipient atomically advanced its fence. Box
    /// silence or a copied box credential is never this receipt.
    pub fn resource_released(
        &mut self,
        id: u64,
        resource: &str,
        receiver: &str,
    ) -> Result<(), String> {
        self.transaction(|state| {
            let named = state.resources.get(resource).ok_or("unknown resource")?;
            if named.receiver.as_deref() != Some(receiver) {
                return Err("wrong resource recipient".into());
            }
            let a = state.assignments.get_mut(&id).ok_or("unknown assignment")?;
            if a.desired {
                return Err("active resource reservation".into());
            }
            a.resources.named.retain(|r| r.id != resource);
            if a.resources.named.is_empty()
                && a.resources.cpu_millis == 0
                && a.resources.memory_bytes == 0
                && a.resources.scratch_bytes == 0
            {
                state.assignments.remove(&id);
            }
            Ok(())
        })
    }
    pub fn traffic(&mut self, id: u64, now: u64) -> Result<(), String> {
        let service = self
            .services
            .get_mut(&id)
            .ok_or("unknown ingress service")?;
        if now < service.window_start || now - service.window_start >= 60 {
            service.window_start = now;
            service.window_count = 0;
        }
        service.window_count = service.window_count.saturating_add(1);
        let demand = service.window_count;
        self.demand(id, demand, now)
    }
    pub fn demand(&mut self, service: u64, demand: u64, now: u64) -> Result<(), String> {
        let service = self.services.get_mut(&service).ok_or("unknown service")?;
        if !service.contract.scaling.trusted_ingress {
            return Err("service has no demand adapter".into());
        }
        service.demand = demand;
        let (minimum, maximum) = service.bounds();
        // bounds that narrowed (a new contract, an admin's order) apply at
        // once, not after the low-demand window
        service.desired = service.desired.clamp(minimum, maximum);
        // a service that runs more than once keeps two instances, on
        // different homes where it can, however quiet it is
        // (control-plane.md, Agreed behavior); demand only adds to that.
        // An admin's bounds narrow this.
        let floor = if service.contract.mode == crate::contracts::Mode::Replicated
            && service.admin_bounds().is_none()
        {
            minimum.max(2.min(maximum))
        } else {
            minimum
        };
        let target = core::desired_replicas(
            floor,
            maximum,
            demand,
            service.contract.scaling.demand_per_instance,
        );
        if target >= service.desired {
            service.desired = target;
            service.low_since = None;
        } else {
            let since = *service.low_since.get_or_insert(now);
            if core::scale_down_ready(since, now) {
                service.desired = target;
                service.low_since = None;
            }
        }
        Ok(())
    }
    pub fn pressure(
        &mut self,
        box_id: u64,
        emergency: bool,
        alternatives_exhausted: bool,
        now: u64,
        lost_progress: u64,
    ) -> Result<(), String> {
        self.transaction(|state| {
            let node = state
                .nodes
                .get_mut(&box_id)
                .ok_or("unknown pressure reporter")?;
            node.admission_backoff = node.admission_backoff.max(now.saturating_add(300));
            // Shed restartable indexing first and require its actual stop ACK
            // before an emergency may interrupt finite CI on this same box.
            let background: Vec<_> = state
                .assignments
                .values()
                .filter(|a| {
                    a.box_id == box_id && a.desired && a.service == crate::protocol::GIT_SERVICE
                })
                .map(|a| a.id)
                .collect();
            for id in background {
                state.retire(
                    id,
                    "resource pressure: suspend restartable background service",
                )?;
            }
            if !core::may_interrupt_job(false, false, emergency, alternatives_exhausted) {
                return Ok(());
            }
            // Prefer repeatable work and then the newest attempt. An unknown
            // effect may be stopped only to preserve essential infrastructure;
            // its outcome remains held and never gains timeout retry authority.
            let victim = state
                .assignments
                .values()
                .filter(|a| a.box_id == box_id && a.desired && a.job.is_some())
                .max_by_key(|a| {
                    (
                        a.job
                            .as_ref()
                            .is_some_and(|j| j.effect == EffectClass::Pure),
                        a.id,
                    )
                })
                .map(|a| a.id);
            if let Some(id) = victim {
                state.retire(
                    id,
                    "emergency: essential services at risk after alternatives exhausted",
                )?;
                let count = state.interruptions.entry(box_id).or_default();
                *count = core::successor(*count).ok_or("interruption count exhausted")?;
                let count = *count;
                state.emit(EventKind::Alert {
                    box_id,
                    cause: format!(
                        "emergency resource interruption {count}; lost progress {lost_progress}"
                    ),
                })?;
            }
            Ok(())
        })
    }
    pub fn reconcile(&mut self, now: u64) -> Result<(), String> {
        self.transaction(|state| state.reconcile_inner(now))
    }
    fn reconcile_inner(&mut self, now: u64) -> Result<(), String> {
        let known: Vec<_> = self
            .nodes
            .values()
            .filter(|n| n.seen != 0 && n.lifecycle == Lifecycle::Active)
            .collect();
        let incident = now < self.last_clock
            || (!known.is_empty() && known.iter().all(|n| now >= n.seen && now - n.seen >= 360));
        if incident {
            self.recovery_until = self
                .recovery_until
                .max(now.max(self.last_clock).saturating_add(360));
        }
        self.last_clock = self.last_clock.max(now);
        // Storage's fixed daemon remains up for downloads/repair. A compatible
        // installed upgrade transfers its reservation atomically to a new plan
        // identity; there are never two storage processes or two reservations.
        let storage: Vec<_> = self
            .assignments
            .values()
            .filter(|a| {
                a.desired
                    && a.service == crate::protocol::STORAGE_SERVICE
                    && now < self.authority_until
            })
            .filter(|a| {
                self.nodes.get(&a.box_id).is_some_and(|n| {
                    n.lifecycle == Lifecycle::Active
                        && (n.installed.get(&a.service) != Some(&a.contract)
                            || n.release != a.release)
                })
            })
            .map(|a| a.id)
            .collect();
        for id in storage {
            let old = self
                .assignments
                .remove(&id)
                .ok_or("storage reservation absent")?;
            let node = self
                .nodes
                .get(&old.box_id)
                .ok_or("storage node absent")?
                .clone();
            let service = self
                .services
                .get(&old.service)
                .ok_or("storage contract absent")?
                .clone();
            if old.resources.named != service.contract.resources.named {
                return Err("storage named resource change needs receiver handoff".into());
            }
            self.fits(&node, &service.contract.resources, None, now, &[])?;
            self.allocate(&service, &node, service.contract.resources.clone(), None)?;
        }
        let retired: Vec<_> = self
            .assignments
            .values()
            .filter(|a| a.desired)
            .filter_map(|a| {
                self.nodes
                    .get(&a.box_id)
                    .filter(|n| {
                        n.lifecycle != Lifecycle::Active
                            || self.withdrawals.contains(&n.release_counter)
                            || (a.job.is_none()
                                && (n.installed.get(&a.service) != Some(&a.contract)
                                    || n.release != a.release))
                            || core::lost(n.seen, now, self.recovery_until, incident)
                    })
                    .map(|_| a.id)
            })
            .collect();
        for id in retired {
            self.retire(id, "box lost or excluded")?;
        }
        // An authority outage never kills existing work. It does prevent new
        // placements, renewed routes, or retries from stale membership state.
        if !core::grant_live(now, self.authority_until, false, true, true) {
            return Ok(());
        }
        let idle: Vec<_> = self
            .services
            .values()
            .filter(|s| {
                s.contract.scaling.trusted_ingress
                    && now >= s.window_start
                    && now - s.window_start >= 60
            })
            .map(|s| s.contract.id)
            .collect();
        for id in idle {
            self.demand(id, 0, now)?;
        }
        self.queued.clear();
        // Dependency order, not numeric service order. Configuration validation
        // rejects cycles, and readiness still gates dependent placement.
        let mut pending: BTreeSet<u64> = self.services.keys().copied().collect();
        let mut done = BTreeSet::new();
        while let Some(id) = pending.iter().copied().find(|id| {
            self.services[id]
                .contract
                .dependencies
                .iter()
                .all(|d| done.contains(d))
        }) {
            pending.remove(&id);
            done.insert(id);
            let service = self.services[&id].clone();
            if service.contract.mode == Mode::Job {
                continue;
            }
            // the boxes place what runs more than once themselves, across
            // homes (commonty_storage_net::copies), each once its own signed
            // release says it does (places_copies): only then is what was
            // placed there let go. A box of an older release keeps its
            // placement and is given new ones, as ever, and one that goes
            // back to such a release is given them again
            if service.contract.mode == Mode::Replicated {
                let theirs: Vec<u64> = self
                    .assignments
                    .values()
                    .filter(|a| a.service == id && a.desired)
                    .filter(|a| self.nodes.get(&a.box_id).is_some_and(Node::places_copies))
                    .map(|a| a.id)
                    .collect();
                for a in theirs {
                    self.retire(a, "placed by the boxes")?;
                }
                if self.nodes.values().all(Node::places_copies) {
                    continue;
                }
            }
            let active: Vec<_> = self
                .assignments
                .values()
                .filter(|a| a.service == id && a.desired)
                .map(|a| a.id)
                .collect();
            let wanted = match service.contract.mode {
                Mode::PerBox => self.nodes.len() as u64,
                _ => {
                    let (minimum, maximum) = service.bounds();
                    service.desired.clamp(minimum, maximum)
                }
            };
            if active.len() as u64 > wanted && service.contract.mode != Mode::PerBox {
                for id in active.iter().rev().take(active.len() - wanted as usize) {
                    self.retire(*id, "sustained low demand")?;
                }
            }
            loop {
                let current: Vec<_> = self
                    .assignments
                    .values()
                    .filter(|a| a.service == id && a.desired)
                    .collect();
                if current.len() as u64 >= wanted {
                    break;
                }
                let mut best: Option<&Node> = None;
                let mut reason = "no eligible capacity".to_string();
                for node in self.nodes.values() {
                    if service.contract.mode == Mode::Replicated && node.places_copies() {
                        continue;
                    }
                    if self
                        .assignments
                        .values()
                        .any(|a| a.service == id && a.box_id == node.id)
                    {
                        continue;
                    }
                    let (request, own) = match self.with_needs(node, &service.contract.resources, &service.contract.requirements, None) {
                        Ok(r) => r,
                        Err(why) => {
                            reason = why;
                            continue;
                        }
                    };
                    if let Err(why) = self.candidate(&service, node, &request, None, now, &own) {
                        reason = why;
                        continue;
                    }
                    if best.is_none_or(|old| core::prefer(false, false, node.id, false, false, old.id)) {
                        best = Some(node);
                    }
                }
                match best.cloned() {
                    Some(node) => {
                        let (request, _) = self.with_needs(&node, &service.contract.resources, &service.contract.requirements, None)?;
                        self.allocate(&service, &node, request, None)?;
                    }
                    None => {
                        // boxes that place their own copies run it too, which
                        // is theirs to count and say
                        if service.contract.mode != Mode::Replicated || !self.nodes.values().any(Node::places_copies) {
                            self.queued.insert(id, reason);
                        }
                        break;
                    }
                }
            }
        }
        if !pending.is_empty() {
            return Err("invalid dependency graph".into());
        }
        let mut jobs: Vec<_> = self
            .jobs
            .iter()
            .filter(|(_, j)| j.status == JobStatus::Queued)
            .map(|(id, _)| id.clone())
            .collect();
        jobs.sort_by_key(|id| self.jobs[id].queue_ticket);
        for id in jobs {
            let job = self.jobs[&id].clone();
            let service = self
                .services
                .get(&job.submission.service)
                .ok_or("job service missing")?
                .clone();
            let mut target = None;
            let mut reason = "no eligible owned hardware".to_string();
            for node in self.nodes.values() {
                if job
                    .submission
                    .architecture
                    .as_ref()
                    .is_some_and(|a| a != &node.architecture)
                    || job
                        .submission
                        .capabilities
                        .iter()
                        .any(|c| !node.capabilities.contains(c))
                {
                    reason = "no compatible architecture or installed job capability".into();
                    continue;
                }
                let (request, own) = match self.with_needs(node, &job.submission.requirements, &job.submission.needs, Some(&job.scope.account)) {
                    Ok(r) => r,
                    Err(why) => {
                        reason = why;
                        continue;
                    }
                };
                match self.candidate(&service, node, &request, Some(&job.scope), now, &own) {
                    Ok(()) => {
                        target = Some((node.clone(), request));
                        break;
                    }
                    Err(why) => reason = why,
                }
            }
            if let Some((node, request)) = target {
                let attempt = core::successor(job.attempt).ok_or("attempt exhausted")?;
                self.allocate(&service, &node, request, Some((id, attempt)))?;
            } else {
                self.jobs.get_mut(&id).ok_or("job vanished")?.queued_reason = reason;
            }
        }
        Ok(())
    }
}

impl State {
    pub fn result_candidate(
        &mut self,
        box_id: u64,
        box_epoch: u64,
        result: AttemptResult,
    ) -> Result<(), String> {
        result.validate()?;
        let a = self
            .assignments
            .get(&result.assignment)
            .ok_or("unknown result assignment")?;
        let execution = a.job.as_ref().ok_or("not a job assignment")?;
        if a.box_id != box_id
            || a.box_epoch != box_epoch
            || a.generation != result.generation
            || execution.job != result.job
            || execution.attempt != result.attempt
        {
            return Err("result outside authenticated box assignment".into());
        }
        let job = self.jobs.get_mut(&result.job).ok_or("unknown result job")?;
        if let Some(accepted) = &job.accepted {
            return if accepted.verification_bytes()? == result.verification_bytes()? {
                Ok(())
            } else {
                Err("conflicting accepted result candidate".into())
            };
        }
        if job.assignment != Some(result.assignment) || job.status != JobStatus::Running {
            return Err("obsolete result candidate".into());
        }
        if let Some(old) = &job.candidate {
            if old.verification_bytes()? != result.verification_bytes()? {
                return Err("conflicting attempt result".into());
            }
        }
        job.outcome = result.effect_outcome;
        job.candidate = Some(result);
        Ok(())
    }
    /// The request adapter also verifies a fresh scoped authority receipt for
    /// this exact approval, so a revoked uploader cannot exploit an old job key.
    pub fn accept_result(&mut self, result: AttemptResult) -> Result<String, String> {
        self.transaction(|state| {
            result.validate()?;
            let job = state.jobs.get(&result.job).ok_or("unknown job")?;
            if let Some(old) = &job.accepted {
                return if old.verification_bytes()? == result.verification_bytes()? {
                    Ok(old.result.clone())
                } else {
                    Err("logical job already accepted another result".into())
                };
            }
            let a = state
                .assignments
                .get(&result.assignment)
                .ok_or("unknown assignment")?;
            let assignment_id = a.id;
            let current = job.status == JobStatus::Running
                && job.assignment == Some(a.id)
                && a.desired
                && a.generation == result.generation
                && a.job
                    .as_ref()
                    .is_some_and(|j| j.job == result.job && j.attempt == result.attempt);
            let candidate = job.candidate.as_ref().ok_or("result candidate absent")?;
            if candidate.verification_bytes()? != result.verification_bytes()? {
                return Err("approval differs from candidate".into());
            }
            let key: [u8; 32] = hex::decode(&job.scope.result_key)
                .map_err(|_| "verifier key encoding")?
                .try_into()
                .map_err(|_| "verifier key length")?;
            let sig = ed25519_dalek::Signature::from_slice(&result.verification)
                .map_err(|_| "result approval signature length")?;
            let verified = ed25519_dalek::VerifyingKey::from_bytes(&key)
                .map_err(|_| "result verifier key")?
                .verify_strict(&result.verification_bytes()?, &sig)
                .is_ok();
            if !core::first_acceptance(false, current, verified) {
                return Err("stale or unverified result".into());
            }
            let job_id = result.job.clone();
            let digest = result.result.clone();
            let job = state.jobs.get_mut(&job_id).ok_or("job missing")?;
            job.accepted = Some(result);
            job.status = JobStatus::Accepted;
            job.finished_at = state.last_clock;
            state.retire(assignment_id, "logical result accepted")?;
            state.emit(EventKind::Result {
                job: job_id,
                digest: digest.clone(),
            })?;
            Ok(digest)
        })
    }
    pub fn cancel_job(&mut self, id: &str) -> Result<(), String> {
        self.transaction(|state| {
            let job = state.jobs.get_mut(id).ok_or("unknown job")?;
            if job.status == JobStatus::Accepted {
                return Err("result already accepted".into());
            }
            job.status = JobStatus::Canceled;
            job.finished_at = state.last_clock;
            let assignment = job.assignment;
            if let Some(id) = assignment {
                state.retire(id, "explicit job cancellation")?;
            }
            Ok(())
        })
    }
}

impl JobScope {
    pub fn permits(&self, assignment: &JobAssignment) -> bool {
        self.targets.get(&assignment.box_id) == Some(&assignment.box_epoch)
            && self
                .target_grants
                .get(&assignment.box_id)
                .is_some_and(|grant| assignment.grants.iter().all(|g| g == grant))
    }
}
