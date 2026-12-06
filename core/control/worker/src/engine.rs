//! Production protocol transitions shared by the Worker and native crash tests.
//! The adapter persists this whole transaction before returning its signed reply.
use crate::{
    authority::{self, Challenges, ClientRequest},
    protocol::{AttemptResult, JobSubmission},
    quota::{self, Ledger},
    releases::ReleaseState,
    scheduler::{Assignment, JobStatus, State},
    wire::{Envelope, digest},
};
use commonty_accounts_worker::fleet::Authorization;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub fleet: String,
    pub authority: String,
    pub controller: String,
    pub epoch: u64,
}
impl Config {
    pub fn validate(&self, signer: &SigningKey) -> Result<(), String> {
        authority::key(&self.fleet)?;
        authority::key(&self.authority)?;
        if self.epoch == 0 || self.controller != hex::encode(signer.verifying_key().to_bytes()) {
            return Err("controller config/key mismatch".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Replay {
    pub request: String,
    pub reply: Envelope,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Engine {
    pub probe_cursor: u64,
    pub lifecycle: crate::lifecycle::View,
    pub accounts_count: u64,
    pub accounts_head: [u8; 32],
    pub state: State,
    pub quota: Ledger,
    pub challenges: Challenges,
    pub releases: ReleaseState,
    pub receiver: crate::receiver::Registry,
    pub resources: crate::resources::Catalog,
    pub replay: BTreeMap<String, Replay>,
    pub replies: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartPermit {
    pub assignment: u64,
    pub execute: bool,
    pub input: String,
    pub authorization: Authorization,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectCommit {
    pub grant: crate::receiver::Grant,
    pub bytes: Vec<u8>,
    pub authorization: Authorization,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub result: AttemptResult,
    pub authorization: Authorization,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailedAttempt {
    pub assignment: u64,
    pub generation: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    #[serde(default)]
    pub failed: Vec<FailedAttempt>,
    pub applied: Vec<u64>,
    pub stopped: Vec<u64>,
    pub candidates: Vec<AttemptResult>,
    pub acknowledged_events: Vec<u64>,
    pub pressure: bool,
    #[serde(default)]
    pub emergency: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoxPlan {
    pub release_descriptor: String,
    pub report_sequence: u64,
    pub epoch: u64,
    pub assignments: Vec<Assignment>,
    pub stops: Vec<u64>,
    pub events: Vec<u64>,
}
impl Engine {
    pub fn new(epoch: u64, now: u64) -> Result<Self, String> {
        Ok(Self {
            probe_cursor: 0,
            lifecycle: crate::lifecycle::View::default(),
            accounts_count: 0,
            accounts_head: [0; 32],
            state: State::new(epoch, now)?,
            quota: Ledger::default(),
            challenges: Challenges::default(),
            releases: ReleaseState::default(),
            receiver: crate::receiver::Registry::default(),
            resources: crate::resources::Catalog::default(),
            replay: BTreeMap::new(),
            replies: 0,
        })
    }
    pub fn transaction<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut next = self.clone();
        let answer = f(&mut next)?;
        next.state.check_invariants()?;
        *self = next;
        Ok(answer)
    }
    pub(crate) fn reply(
        &mut self,
        config: &Config,
        audience: String,
        nonce: String,
        payload: String,
        now: u64,
        signer: &SigningKey,
    ) -> Result<Envelope, String> {
        self.replies = self
            .replies
            .checked_add(1)
            .ok_or("reply sequence exhausted")?;
        Envelope {
            fleet: config.fleet.clone(),
            audience,
            sender: 0,
            epoch: self.state.epoch,
            sequence: self.replies,
            expires: now.saturating_add(120),
            operation: nonce,
            payload,
            signature: String::new(),
        }
        .sign(signer)
    }
    pub(crate) fn record(
        &mut self,
        key: String,
        request: String,
        reply: Envelope,
        now: u64,
    ) -> Result<Envelope, String> {
        self.replay.retain(|_, r| r.reply.expires >= now);
        if self.replay.len() >= 8192 {
            return Err("replay journal capacity".into());
        }
        self.replay.insert(
            key,
            Replay {
                request,
                reply: reply.clone(),
            },
        );
        Ok(reply)
    }
    pub fn client(
        &mut self,
        config: &Config,
        req: &ClientRequest,
        now: u64,
        signer: &SigningKey,
    ) -> Result<Envelope, String> {
        config.validate(signer)?;
        req.verify(&config.fleet, now)?;
        let fingerprint = digest(&req.bytes(&config.fleet)?);
        let journal = format!("client/{}/{}", req.subject, req.nonce);
        if let Some(old) = self.replay.get(&journal) {
            return if old.request == fingerprint {
                Ok(old.reply.clone())
            } else {
                Err("nonce reused with another request".into())
            };
        }
        self.transaction(|engine| {
            if engine.state.epoch != config.epoch {
                return Err("explicit recovery epoch migration required".into());
            }
            let payload = if matches!(req.operation.as_str(),"challenge"|"box-challenge") {
                if !crate::protocol::reference(&req.nonce) {
                    return Err("challenge request nonce required".into());
                }
                let challenge=engine.challenges.issue(&req.subject,&config.fleet,now,signer)?;
                if req.operation=="box-challenge" {serde_json::to_string(&serde_json::json!({"challenge":challenge,"names_count":engine.lifecycle.names_count,"registry_revision":engine.state.authority_revision})).map_err(|e|e.to_string())?}
                else {serde_json::to_string(&challenge).map_err(|e|e.to_string())?}
            } else {
                engine.challenges.consume(&req.subject, &req.nonce, now)?;
                match req.operation.as_str() {
                    "submit" | "renew" => {
                        let submission: JobSubmission =
                            serde_json::from_str(&req.payload).map_err(|_| "job encoding")?;
                        submission.validate()?;
                        let proof = authority::submission_proof(&submission)?;
                        let mut scope = authority::scope(
                            &engine.state,
                            &proof,
                            &config.authority,
                            &config.fleet,
                            &req.subject,
                            &req.nonce,
                            &submission.scope_digest()?,
                            now,
                        )?;
                        scope.effect = submission.effect;
                        let contract = &engine
                            .state
                            .services
                            .get(&submission.service)
                            .ok_or("service unavailable")?
                            .digest;
                        scope.resource_targets = engine
                            .state
                            .nodes
                            .values()
                            .filter(|node| {
                                engine
                                    .resources
                                    .permits(&submission, contract, node, now)
                                    .is_ok()
                            })
                            .map(|node| node.id)
                            .collect();
                        let quota = proof
                            .quota
                            .as_ref()
                            .ok_or("job has no scoped quota grant")?;
                        let existing = engine.state.jobs.get(&submission.id);
                        let attempt = if let Some(old) = existing {
                            if old.scope.result_key != req.subject
                                || old.submission.scope_digest()? != submission.scope_digest()?
                                || old.status != JobStatus::Queued
                            {
                                return Err("job is not an authorized queued retry".into());
                            }
                            old.attempt.checked_add(1).ok_or("attempt exhausted")?
                        } else {
                            1
                        };
                        engine
                            .quota
                            .reserve(&quota::hold_id(&submission.id, attempt), quota,now)?;
                        if existing.is_some() {
                            engine
                                .state
                                .jobs
                                .get_mut(&submission.id)
                                .ok_or("job missing")?
                                .scope = scope;
                        } else {
                            engine.state.admit_job(submission, scope, now)?;
                        }
                        engine.state.authority_revision =
                            engine.state.authority_revision.max(proof.policy_revision);
                        engine.reconcile(now)?;
                        "\"queued\"".into()
                    }
                    "start" | "prepare" => {
                        let mut permit: StartPermit = serde_json::from_str(&req.payload)
                            .map_err(|_| "start permit encoding")?;
                        let assignment = engine
                            .state
                            .assignments
                            .get(&permit.assignment)
                            .ok_or("unknown start assignment")?;
                        let job = assignment.job.as_ref().ok_or("not a job assignment")?;
                        if !assignment.desired || job.subject != req.subject {
                            return Err("start assignment is no longer authorized".into());
                        }
                        let current_scope = authority::scope(
                            &engine.state,
                            &permit.authorization,
                            &config.authority,
                            &config.fleet,
                            &req.subject,
                            &req.nonce,
                            &crate::protocol::start_scope(job, &permit.input)?,
                            now,
                        )?;
                        engine.resources.permits_assignment(
                            job,
                            &engine.state.nodes[&assignment.box_id],
                            now,
                        )?;
                        if !current_scope.permits(job) {
                            return Err(
                                "assigned box or resource grant is no longer eligible".into()
                            );
                        }
                        permit.execute=req.operation=="start";
                        if permit.execute {
                            if engine.quota.start(&quota::hold_id(&job.job,job.attempt),now)? != job.budget_minutes {return Err("execution budget differs from quota hold".into())}
                        }
                        engine.state.authority_revision = engine
                            .state
                            .authority_revision
                            .max(permit.authorization.policy_revision);
                        serde_json::to_string(&permit).map_err(|e| e.to_string())?
                    }
                    "commit" => {
                        let commit: EffectCommit = serde_json::from_str(&req.payload)
                            .map_err(|_| "effect commit encoding")?;
                        let assignment = engine
                            .state
                            .assignments
                            .get(&commit.grant.assignment)
                            .and_then(|a| a.job.as_ref())
                            .ok_or("effect assignment absent")?;
                        if assignment.subject != req.subject {
                            return Err("not this effect subject".into());
                        }
                        let current_scope = authority::scope(
                            &engine.state,
                            &commit.authorization,
                            &config.authority,
                            &config.fleet,
                            &req.subject,
                            &req.nonce,
                            &digest(&commit.grant.bytes()?),
                            now,
                        )?;
                        if !current_scope.permits(assignment) {
                            return Err("effect target or grant no longer eligible".into());
                        }
                        engine.resources.permits_assignment(
                            assignment,
                            &engine.state.nodes[&assignment.box_id],
                            now,
                        )?;
                        let result = engine.receiver.commit(
                            &engine.state,
                            &config.fleet,
                            &commit.grant,
                            commit.bytes,
                            now,
                        )?;
                        engine.state.authority_revision = engine
                            .state
                            .authority_revision
                            .max(commit.authorization.policy_revision);
                        serde_json::to_string(&result).map_err(|e| e.to_string())?
                    }
                    "inspect-effect" => {
                        let operation: String =
                            serde_json::from_str(&req.payload).map_err(|_| "effect id encoding")?;
                        let commit = engine
                            .receiver
                            .commits
                            .get(&operation)
                            .ok_or("unknown committed effect")?;
                        if engine
                            .state
                            .jobs
                            .get(&commit.job)
                            .is_none_or(|j| j.scope.result_key != req.subject)
                        {
                            return Err("not this effect subject".into());
                        }
                        serde_json::to_string(commit).map_err(|e| e.to_string())?
                    }
                    "approve" => {
                        let approval: Approval =
                            serde_json::from_str(&req.payload).map_err(|_| "approval encoding")?;
                        let job = engine
                            .state
                            .jobs
                            .get(&approval.result.job)
                            .ok_or("unknown job")?;
                        if job.scope.result_key != req.subject {
                            return Err("not this job's verifier".into());
                        }
                        let current_scope = authority::scope(
                            &engine.state,
                            &approval.authorization,
                            &config.authority,
                            &config.fleet,
                            &req.subject,
                            &req.nonce,
                            &authority::approval_scope(&approval.result)?,
                            now,
                        )?;
                        let assigned = engine
                            .state
                            .assignments
                            .get(&approval.result.assignment)
                            .and_then(|a| a.job.as_ref())
                            .ok_or("approval assignment absent")?;
                        if !current_scope.permits(assigned) {
                            return Err("result target or grant no longer eligible".into());
                        }
                        let hold_id=quota::hold_id(&approval.result.job,approval.result.attempt);
                        let hold=engine.quota.holds.get(&hold_id).ok_or("result quota hold absent")?;
                        let minutes=if approval.result.effect_outcome==crate::protocol::EffectOutcome::Unknown {hold.minutes}else{quota::terminal_minutes(hold,now)?};
                        let result = engine.state.accept_result(approval.result)?;
                        engine.quota.settle(&hold_id,Some(minutes))?;
                        engine.state.authority_revision = engine
                            .state
                            .authority_revision
                            .max(approval.authorization.policy_revision);
                        engine.settle_retired()?;
                        serde_json::to_string(&result).map_err(|e| e.to_string())?
                    }
                    "resource-release" => {
                        let released:crate::resources::Released=serde_json::from_str(&req.payload).map_err(|_|"resource release encoding")?;
                        let a=engine.state.assignments.get(&released.assignment).ok_or("release assignment absent")?;
                        if released.controller_epoch!=engine.state.epoch||released.generation!=a.generation{return Err("resource receipt belongs to an obsolete controller/assignment".into())}
                        engine.state.resource_released(released.assignment,&released.resource,&req.subject)?;
                        engine.reconcile(now)?;
                        "\"released\"".into()
                    }
                    "target" => {
                        let id:u64=serde_json::from_str(&req.payload).map_err(|_|"assignment ID encoding")?;
                        let a=engine.state.assignments.get(&id).ok_or("assignment absent")?;
                        let job=a.job.as_ref().ok_or("not a job assignment")?;
                        if job.subject!=req.subject{return Err("not this job subject".into())}
                        let node=engine.state.nodes.get(&a.box_id).ok_or("target absent")?;
                        serde_json::to_string(&serde_json::json!({"assignment":job,"box_key":node.key,"endpoint":node.endpoint})).map_err(|e|e.to_string())?
                    }
                    "quota-refund" => {
                        let id:String=serde_json::from_str(&req.payload).map_err(|_|"hold ID encoding")?;
                        let (job_id,_)=id.split_once('/').ok_or("hold ID")?;
                        if engine.state.jobs.get(job_id).is_none_or(|j|j.scope.result_key!=req.subject){return Err("not this quota subject".into())}
                        serde_json::to_string(&engine.quota.finalized(&config.fleet,&id,&req.subject,signer)?).map_err(|e|e.to_string())?
                    }
                    "inspect" | "cancel" => {
                        let id: String =
                            serde_json::from_str(&req.payload).map_err(|_| "job id encoding")?;
                        let job = engine.state.jobs.get(&id).ok_or("unknown job")?;
                        if job.scope.result_key != req.subject {
                            return Err("not this job's subject".into());
                        }
                        // A banned uploader may still read/download their data.
                        if req.operation == "cancel" {
                            let queued = job.status == JobStatus::Queued;
                            let attempt = job.attempt.checked_add(1).ok_or("attempt exhausted")?;
                            engine.state.cancel_job(&id)?;
                            if queued {
                                let hold = quota::hold_id(&id, attempt);
                                if engine.quota.holds.contains_key(&hold) {
                                    engine.quota.settle(&hold, None)?;
                                }
                            }
                            engine.settle_retired()?;
                        }
                        serde_json::to_string(&engine.state.jobs[&id]).map_err(|e| e.to_string())?
                    }
                    _ => return Err("unsupported client operation".into()),
                }
            };
            let reply = engine.reply(
                config,
                req.subject.clone(),
                "client-v2".into(),
                payload,
                now,
                signer,
            )?;
            engine.record(journal, fingerprint, reply, now)
        })
    }
    fn settle_retired(&mut self) -> Result<(), String> {
        // These destinations are the durable state itself: route reads and
        // verified result inspection observe the same published manifest.
        for event in &mut self.state.outbox {
            if matches!(
                event.kind,
                crate::scheduler::EventKind::Route { .. }
                    | crate::scheduler::EventKind::Result { .. }
            ) {
                event.acknowledged = true;
            }
        }
        for job in self
            .state
            .jobs
            .values_mut()
            .filter(|j| j.status == JobStatus::Held)
        {
            let receipt = self.receiver.fences.contains_key(&job.submission.id);
            let effect = match job.scope.effect {
                crate::protocol::EffectClass::Fenced => {
                    commonty_control_core::Effect::ReceiverFenced
                }
                crate::protocol::EffectClass::Idempotent => {
                    commonty_control_core::Effect::ReceiverIdempotent
                }
                _ => commonty_control_core::Effect::Unknown,
            };
            if commonty_control_core::retry_allowed(effect, receipt) {
                job.status = JobStatus::Queued;
                job.queued_reason = "recipient fenced; awaiting fresh attempt authority".into();
            }
        }
        for assignment in self.state.assignments.values().filter(|a| !a.desired) {
            if let Some(job) = &assignment.job {
                self.quota
                    .settle(&quota::hold_id(&job.job, job.attempt), None)?;
            }
        }
        Ok(())
    }
    pub fn reconcile(&mut self, now: u64) -> Result<(), String> {
        self.transaction(|engine| {
            engine
                .state
                .withdrawals
                .extend(engine.releases.withdrawn.iter().copied());
            for service in engine.state.services.values_mut() {
                service.paused = engine.releases.paused.contains(&service.release_counter);
            }
            let referenced = engine
                .state
                .assignments
                .values()
                .filter_map(|a| a.job.as_ref())
                .map(|j| quota::hold_id(&j.job, j.attempt))
                .collect();
            engine.quota.prune(now, &referenced);
            let pending: Vec<_> = engine
                .state
                .jobs
                .iter()
                .filter(|(_, j)| j.status == JobStatus::Queued)
                .map(|(id, j)| (id.clone(), j.submission.clone()))
                .collect();
            for (id, submission) in pending {
                let contract = &engine
                    .state
                    .services
                    .get(&submission.service)
                    .ok_or("queued service absent")?
                    .digest;
                let targets = engine
                    .state
                    .nodes
                    .values()
                    .filter(|node| {
                        engine
                            .resources
                            .permits(&submission, contract, node, now)
                            .is_ok()
                    })
                    .map(|node| node.id)
                    .collect();
                engine
                    .state
                    .jobs
                    .get_mut(&id)
                    .ok_or("queued job absent")?
                    .scope
                    .resource_targets = targets;
            }
            let generation = engine.state.generation;
            engine.state.reconcile(now)?;
            let replacements: Vec<_> = engine
                .state
                .assignments
                .values()
                .filter(|a| a.generation > generation)
                .filter_map(|a| a.job.as_ref())
                .filter(|j| {
                    matches!(
                        j.effect,
                        crate::protocol::EffectClass::Fenced
                            | crate::protocol::EffectClass::Idempotent
                    )
                })
                .map(|j| (j.job.clone(), j.generation))
                .collect();
            for (job, generation) in replacements {
                engine
                    .receiver
                    .install_fence(&job, engine.state.epoch, generation)?;
            }
            engine.settle_retired()
        })
    }
    pub fn report(
        &mut self,
        config: &Config,
        req: &Envelope,
        now: u64,
        signer: &SigningKey,
    ) -> Result<Envelope, String> {
        config.validate(signer)?;
        let node = self
            .state
            .nodes
            .get(&req.sender)
            .ok_or("unknown box identity")?;
        req.verify(&node.key, &config.fleet, "control-v2", now)?;
        if req.operation != "report-v2" || req.epoch != node.epoch || req.sequence == 0 {
            return Err("wrong report scope".into());
        }
        let fingerprint = digest(&req.bytes()?);
        let journal = format!("box/{}", req.sender);
        if let Some(old) = self.replay.get(&journal) {
            if old.request == fingerprint {
                return Ok(old.reply.clone());
            }
        }
        if req.sequence <= node.sequence {
            return Err("replayed box report".into());
        }
        let report: Report = serde_json::from_str(&req.payload).map_err(|_| "invalid report")?;
        if report.failed.len() > 32
            || report.applied.len() > 64
            || report.stopped.len() > 64
            || report.candidates.len() > 32
            || report.acknowledged_events.len() > 64
        {
            return Err("report bounds".into());
        }
        self.transaction(|engine| {
            let node = engine.state.nodes.get_mut(&req.sender).ok_or("box missing")?;
            node.sequence = req.sequence; node.seen = now;
            let unknown_applied: Vec<_> = report.applied.iter().copied().filter(|id|!engine.state.assignments.contains_key(id)).collect();
            for id in report.applied {
                let Some(a) = engine.state.assignments.get_mut(&id) else { continue };
                if a.box_id != req.sender || a.box_epoch != req.epoch { return Err("wrong applied assignment".into()); }
                if a.desired { a.applied = true; }
            }
            for failed in report.failed {
                let Some(a) = engine.state.assignments.get(&failed.assignment) else { continue };
                if a.box_id != req.sender || a.box_epoch != req.epoch || a.generation != failed.generation || a.job.is_none() { return Err("failed attempt outside box scope".into()); }
                engine.state.retire(failed.assignment,"executor lost execution; outcome unknown")?;
            }
            for id in report.stopped { engine.state.stopped(req.sender, req.epoch, id)?; }
            for result in report.candidates { if engine.state.assignments.get(&result.assignment).is_some_and(|a|a.desired) { engine.state.result_candidate(req.sender, req.epoch, result)?; } }
            for id in report.acknowledged_events {
                let Some(event) = engine.state.outbox.iter_mut().find(|e| e.id == id) else { continue };
                match event.kind {
                    crate::scheduler::EventKind::Assign { box_id, .. } | crate::scheduler::EventKind::Stop { box_id, .. } if box_id == req.sender => event.acknowledged = true,
                    _ => return Err("event belongs to another recipient".into()),
                }
            }
            if report.pressure||report.emergency {
                let background_pending=engine.state.assignments.values().any(|a|a.box_id==req.sender&&a.service==crate::protocol::GIT_SERVICE&&(a.desired||a.applied));
                let lost=engine.state.assignments.values().filter(|a|a.box_id==req.sender&&a.desired).filter_map(|a|a.job.as_ref()).filter_map(|j|engine.quota.holds.get(&crate::quota::hold_id(&j.job,j.attempt)).and_then(|h|h.started_at)).map(|t|now.saturating_sub(t)).max().unwrap_or(0);
                engine.state.pressure(req.sender,report.emergency,!background_pending,now,lost)?;
            }
            engine.reconcile(now)?;
            let descriptor = engine.releases.history.values().find(|r|r.release == engine.state.nodes[&req.sender].release)
                .map(|r|digest(r.signed.message.as_bytes())).unwrap_or_default();
            let plan = BoxPlan { release_descriptor: descriptor, report_sequence: req.sequence, epoch: engine.state.epoch,
                assignments: engine.state.assignments.values().filter(|a| a.box_id == req.sender && a.desired).cloned().collect(),
                stops: engine.state.assignments.values().filter(|a| a.box_id == req.sender && !a.desired).map(|a| a.id).chain(unknown_applied).take(64).collect(),
                events: engine.state.outbox.iter().filter(|e| !e.acknowledged && matches!(e.kind, crate::scheduler::EventKind::Assign { box_id, .. } | crate::scheduler::EventKind::Stop { box_id, .. } if box_id == req.sender)).map(|e| e.id).take(64).collect() };
            let reply = engine.reply(config, format!("box/{}", req.sender), "plan-v2".into(), serde_json::to_string(&plan).map_err(|e| e.to_string())?, now, signer)?;
            engine.record(journal, fingerprint, reply, now)
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceAdmin {
    pub command: commonty_accounts_worker::fleet::AdminCommand,
    pub action: crate::resources::Action,
}
impl Engine {
    pub fn resource_admin(
        &mut self,
        config: &Config,
        req: &ClientRequest,
        accounts: &commonty_accounts_worker::service::State,
        checkpoint: &commonty_accounts_worker::fleet::Checkpoint,
        now: u64,
        signer: &SigningKey,
    ) -> Result<Envelope, String> {
        req.verify(&config.fleet, now)?;
        if req.operation != "resource-admin" || checkpoint.count < self.accounts_count {
            return Err("invalid admin operation or checkpoint rollback".into());
        }
        let admin: ResourceAdmin =
            serde_json::from_str(&req.payload).map_err(|_| "resource admin encoding")?;
        if req.subject != hex::encode(admin.command.by) {
            return Err("admin command/client signer mismatch".into());
        }
        self.transaction(|engine| {
            engine.challenges.consume(&req.subject, &req.nonce, now)?;
            engine.resources.apply_admin(
                accounts,
                checkpoint.count,
                &admin.command,
                &config.fleet,
                admin.action.clone(),
                now,
            )?;
            engine.state.resources = engine.resources.resources.clone();
            if let crate::resources::Action::Revoke { grant } = &admin.action {
                let affected: Vec<_> = engine
                    .state
                    .assignments
                    .values()
                    .filter(|a| {
                        a.desired
                            && a.resources
                                .named
                                .iter()
                                .any(|r| r.grant.as_ref() == Some(grant))
                    })
                    .map(|a| a.id)
                    .collect();
                for id in affected {
                    engine
                        .state
                        .retire(id, "resource grant explicitly revoked")?;
                }
            }
            engine.accounts_count = checkpoint.count;
            engine.accounts_head = checkpoint.head;
            engine.reconcile(now)?;
            let reply = engine.reply(
                config,
                req.subject.clone(),
                "client-v2".into(),
                "\"applied\"".into(),
                now,
                signer,
            )?;
            engine.record(
                format!("client/{}/{}", req.subject, req.nonce),
                digest(&req.bytes(&config.fleet)?),
                reply,
                now,
            )
        })
    }
}

impl Engine {
    pub fn heartbeat_only(&self, box_id: u64, payload: &str) -> bool {
        let Ok(report) = serde_json::from_str::<Report>(payload) else {
            return false;
        };
        if report.pressure
            || report.emergency
            || !report.failed.is_empty()
            || !report.stopped.is_empty()
            || !report.candidates.is_empty()
            || !report.acknowledged_events.is_empty()
            || report.applied.len() > 64
        {
            return false;
        }
        let current: std::collections::BTreeSet<_> = self
            .state
            .assignments
            .values()
            .filter(|a| a.box_id == box_id && a.desired && a.applied)
            .map(|a| a.id)
            .collect();
        let reported: std::collections::BTreeSet<_> = report.applied.iter().copied().collect();
        reported.len()==report.applied.len() && reported==current
            && !self.state.assignments.values().any(|a|a.box_id==box_id&&(!a.applied||!a.desired))
            && !self.state.outbox.iter().any(|e|!e.acknowledged&&matches!(e.kind,crate::scheduler::EventKind::Assign{box_id:id,..}|crate::scheduler::EventKind::Stop{box_id:id,..} if id==box_id))
    }
}
