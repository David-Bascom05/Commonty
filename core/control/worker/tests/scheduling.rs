use commonty_accounts_worker::fleet::{Authorization, Quota, Target, authorization_bytes};
use commonty_control_worker::{
    authority::{Challenge, ClientRequest},
    contracts::*,
    durable::{self, Store},
    engine::{Config, Engine},
    protocol::*,
    scheduler::{JobStatus, Lifecycle, Node, Service},
    wire::digest,
};
use ed25519_dalek::{Signer, SigningKey};
use std::collections::BTreeMap;
fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}
fn public(n: u8) -> String {
    hex::encode(key(n).verifying_key().to_bytes())
}
fn hash(n: u8) -> String {
    hex::encode([n; 32])
}
fn resources(cpu: u64) -> ResourceRequest {
    ResourceRequest {
        cpu_millis: cpu,
        memory_bytes: cpu * 1024,
        scratch_bytes: cpu * 1024,
        named: vec![],
    }
}
fn contract(id: u64) -> ServiceContract {
    ServiceContract {
        schema: 2,
        id,
        adapter: if id == 1 {
            Adapter::PublicGit
        } else {
            Adapter::Ci
        },
        mode: if id == 1 { Mode::Replicated } else { Mode::Job },
        resources: resources(100),
        architectures: vec!["x86_64".into()],
        capabilities: vec![],
        dependencies: vec![],
        data: if id == 1 {
            DataClass::PublicVerified
        } else {
            DataClass::OwnerHardware
        },
        verifier: if id == 1 {
            OutputVerifier::ContentDigest
        } else {
            OutputVerifier::CiManifest
        },
        scaling: Scaling {
            minimum: 1,
            maximum: 4,
            demand_per_instance: 100,
            trusted_ingress: true,
        },
        readiness: Readiness {
            path: "/ready".into(),
            digest: None,
            needs_data: false,
        },
        effect: EffectClass::Pure,
        safe_overlap: true,
        checkpoint_format: None,
        state_format: 1,
        compatible_state: vec![1],
        required_features: vec!["sandbox-no-network-v1".into()],
    }
}
fn setup() -> (Engine, Config) {
    let mut e = Engine::new(1, 100).unwrap();
    e.state.recovery_until = 100;
    e.state.authority_until = u64::MAX;
    for id in [1, 4] {
        let c = contract(id);
        c.validate().unwrap();
        e.state.services.insert(
            id,
            Service {
                contract: c,
                digest: hash(id as u8),
                release: hash(9),
                release_counter: 1,
                desired: 2,
                demand: 0,
                window_start: 100,
                window_count: 0,
                low_since: None,
                paused: false,
            },
        );
    }
    for id in 1..=3 {
        e.state.nodes.insert(
            id,
            Node {
                id,
                epoch: 1,
                key: public(id as u8 + 10),
                endpoint: Some(format!("https://box{id}.example.test")),
                origins: BTreeMap::new(),
                home: format!("home{id}"),
                architecture: "x86_64".into(),
                capabilities: vec![],
                capacity: resources(1000),
                headroom: resources(100),
                installed: BTreeMap::from([(1, hash(1)), (4, hash(4))]),
                release: hash(9),
                release_counter: 1,
                lifecycle: Lifecycle::Active,
                sequence: 0,
                seen: 100,
                admission_backoff: 0,
            },
        );
    }
    (
        e,
        Config {
            fleet: hash(55),
            authority: public(2),
            controller: public(1),
            epoch: 1,
        },
    )
}
fn request(config: &Config, nonce: &str, op: &str, payload: String, now: u64) -> ClientRequest {
    let mut r = ClientRequest {
        subject: public(3),
        nonce: nonce.into(),
        expires: now + 30,
        operation: op.into(),
        payload,
        signature: String::new(),
    };
    r.signature = hex::encode(key(3).sign(&r.bytes(&config.fleet).unwrap()).to_bytes());
    r
}
fn challenge(e: &mut Engine, c: &Config, now: u64) -> String {
    let r = request(
        c,
        &hash((e.challenges.counter + 100) as u8),
        "challenge",
        "null".into(),
        now,
    );
    let reply = e.client(c, &r, now, &key(1)).unwrap();
    serde_json::from_str::<Challenge>(&reply.payload)
        .unwrap()
        .nonce
}
fn proof(e: &Engine, c: &Config, nonce: &str, scope: &str, now: u64) -> Authorization {
    let mut targets: Vec<_> = e
        .state
        .nodes
        .values()
        .map(|n| Target {
            box_key: hex::decode(&n.key).unwrap().try_into().unwrap(),
            epoch: n.epoch,
            grant_digest: [7; 32],
        })
        .collect();
    targets.sort_by_key(|t| t.box_key);
    let mut p = Authorization {
        fleet: hex::decode(&c.fleet).unwrap().try_into().unwrap(),
        subject: key(3).verifying_key().to_bytes(),
        scope: hex::decode(scope).unwrap().try_into().unwrap(),
        targets,
        policy_revision: 1,
        issued_at: now,
        expires_at: now + 30,
        nonce: hex::decode(nonce).unwrap().try_into().unwrap(),
        quota: Some(Quota {
            bucket: hex::decode(digest(format!("{scope}{nonce}").as_bytes()))
                .unwrap()
                .try_into()
                .unwrap(),
            period: commonty_accounts_core::quota::month(now).unwrap(),
            limit_minutes: 1000,
            reserved_minutes: 10,
            owner_only: false,
        }),
        signature: String::new(),
    };
    p.signature = hex::encode(key(2).sign(&authorization_bytes(&p)).to_bytes());
    p
}
fn submit(e: &mut Engine, c: &Config, id: u8, now: u64) -> JobSubmission {
    let nonce = challenge(e, c, now);
    let mut s = JobSubmission {
        id: hash(id),
        service: 4,
        manifest: hash(20),
        architecture: None,
        capabilities: vec![],
        requirements: resources(100),
        effect: EffectClass::Pure,
        authorization: vec![],
    };
    let p = proof(e, c, &nonce, &s.scope_digest().unwrap(), now);
    s.authorization = serde_json::to_vec(&p).unwrap();
    let r = request(c, &nonce, "submit", serde_json::to_string(&s).unwrap(), now);
    e.client(c, &r, now, &key(1)).unwrap();
    s
}
fn permit(
    e: &mut Engine,
    c: &Config,
    id: &str,
    operation: &str,
    now: u64,
) -> commonty_control_worker::engine::StartPermit {
    let a = e.state.assignments[&e.state.jobs[id].assignment.unwrap()]
        .job
        .clone()
        .unwrap();
    let nonce = challenge(e, c, now);
    let input = hash(99);
    let authorization = proof(e, c, &nonce, &start_scope(&a, &input).unwrap(), now);
    let permit = commonty_control_worker::engine::StartPermit {
        assignment: a.id,
        execute: operation != "start",
        input,
        authorization,
    };
    let r = request(
        c,
        &nonce,
        operation,
        serde_json::to_string(&permit).unwrap(),
        now,
    );
    serde_json::from_str(&e.client(c, &r, now, &key(1)).unwrap().payload).unwrap()
}
#[test]
fn stable_placement_and_routine_scaling_never_interrupt_jobs() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 30, 100);
    let assignment = e.state.jobs[&hash(30)].assignment.unwrap();
    let before: Vec<_> = e
        .state
        .assignments
        .values()
        .filter(|a| a.service == 1)
        .map(|a| (a.id, a.box_id))
        .collect();
    e.reconcile(101).unwrap();
    assert_eq!(
        before,
        e.state
            .assignments
            .values()
            .filter(|a| a.service == 1)
            .map(|a| (a.id, a.box_id))
            .collect::<Vec<_>>()
    );
    e.state.demand(1, 0, 101).unwrap();
    e.state.demand(1, 0, 402).unwrap();
    for node in e.state.nodes.values_mut() {
        node.seen = 402;
    }
    e.reconcile(402).unwrap();
    assert!(e.state.assignments[&assignment].desired);
    assert_eq!(e.state.jobs[&hash(30)].status, JobStatus::Running);
}
#[test]
fn lost_attempt_requires_fresh_scope_and_charges_once() {
    let (mut e, c) = setup();
    let mut submission = submit(&mut e, &c, 31, 100);
    permit(&mut e, &c, &hash(31), "start", 100);
    let a = e.state.jobs[&hash(31)].assignment.unwrap();
    let box_id = e.state.assignments[&a].box_id;
    for n in e.state.nodes.values_mut() {
        if n.id != box_id {
            n.seen = 230;
        }
    }
    e.reconcile(230).unwrap();
    assert_eq!(e.state.jobs[&hash(31)].status, JobStatus::Queued);
    e.reconcile(231).unwrap();
    assert_eq!(e.state.jobs[&hash(31)].attempt, 1);
    assert_eq!(e.quota.buckets.values().next().unwrap().spent, 10);
    let nonce = challenge(&mut e, &c, 231);
    let p = proof(&e, &c, &nonce, &submission.scope_digest().unwrap(), 231);
    submission.authorization = serde_json::to_vec(&p).unwrap();
    let r = request(
        &c,
        &nonce,
        "renew",
        serde_json::to_string(&submission).unwrap(),
        231,
    );
    e.client(&c, &r, 231, &key(1)).unwrap();
    assert_eq!(e.state.jobs[&hash(31)].attempt, 2);
    let new = e.state.jobs[&hash(31)].assignment.unwrap();
    assert_ne!(e.state.assignments[&new].box_id, box_id);
    let replay = e.client(&c, &r, 231, &key(1)).unwrap();
    assert_eq!(replay, e.client(&c, &r, 231, &key(1)).unwrap());
    assert_eq!(e.state.jobs[&hash(31)].attempt, 2);
}
#[test]
fn result_is_candidate_until_subject_approves_exact_bytes() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 32, 100);
    permit(&mut e, &c, &hash(32), "start", 100);
    let a = e.state.assignments[&e.state.jobs[&hash(32)].assignment.unwrap()].clone();
    let mut result = AttemptResult {
        job: hash(32),
        assignment: a.id,
        attempt: 1,
        generation: a.generation,
        result: hash(40),
        artifacts: hash(41),
        verification: vec![],
        effect_outcome: EffectOutcome::NotStarted,
    };
    e.state
        .result_candidate(a.box_id, a.box_epoch, result.clone())
        .unwrap();
    assert_eq!(e.state.jobs[&hash(32)].status, JobStatus::Running);
    assert!(e.state.accept_result(result.clone()).is_err());
    result.verification = key(3)
        .sign(&result.verification_bytes().unwrap())
        .to_bytes()
        .to_vec();
    let nonce = challenge(&mut e, &c, 101);
    let p = proof(
        &e,
        &c,
        &nonce,
        &commonty_control_worker::authority::approval_scope(&result).unwrap(),
        101,
    );
    let approval = commonty_control_worker::engine::Approval {
        result: result.clone(),
        authorization: p,
    };
    let r = request(
        &c,
        &nonce,
        "approve",
        serde_json::to_string(&approval).unwrap(),
        101,
    );
    e.client(&c, &r, 101, &key(1)).unwrap();
    assert_eq!(e.state.jobs[&hash(32)].status, JobStatus::Accepted);
    assert_eq!(e.state.accept_result(result).unwrap(), hash(40));
}
#[derive(Clone, Default)]
struct Memory {
    root: Option<String>,
    records: BTreeMap<String, String>,
    remaining: Option<usize>,
}
impl Memory {
    fn write(&mut self) -> Result<(), String> {
        if let Some(n) = self.remaining.as_mut() {
            if *n == 0 {
                return Err("simulated crash".into());
            }
            *n -= 1;
        }
        Ok(())
    }
}
impl Store for Memory {
    fn root(&self) -> Result<Option<String>, String> {
        Ok(self.root.clone())
    }
    fn read(&self, h: &str) -> Result<Option<String>, String> {
        Ok(self.records.get(h).cloned())
    }
    fn stage(&mut self, h: &str, v: &str) -> Result<(), String> {
        self.write()?;
        self.records.insert(h.into(), v.into());
        Ok(())
    }
    fn publish(&mut self, v: &str) -> Result<(), String> {
        self.write()?;
        self.root = Some(v.into());
        Ok(())
    }
}
#[test]
fn every_partial_normalized_write_recovers_only_committed_decision() {
    let (mut e, c) = setup();
    let mut store = Memory::default();
    durable::save(&mut store, &e).unwrap();
    let old = digest(&serde_json::to_vec(&durable::load(&store).unwrap()).unwrap());
    submit(&mut e, &c, 33, 100);
    let mut successes = 0;
    for fail in 0..100 {
        let mut crash = store.clone();
        crash.remaining = Some(fail);
        let result = durable::save(&mut crash, &e);
        let recovered = durable::load(&crash).unwrap();
        if result.is_err() {
            assert_eq!(digest(&serde_json::to_vec(&recovered).unwrap()), old);
        } else {
            assert_eq!(
                recovered.unwrap().state.jobs[&hash(33)].status,
                JobStatus::Running
            );
            successes += 1;
        }
    }
    assert!(successes > 0);
}
#[test]
fn named_uncertainty_blocks_reuse_without_recipient_release() {
    let (mut e, c) = setup();
    let resource = hash(70);
    e.state.resources.insert(
        resource.clone(),
        NamedResource {
            id: resource.clone(),
            kind: ResourceKind::Entitlement,
            units: 1,
            box_id: None,
            receiver: Some("license-authority".into()),
        },
    );
    let mut s = submit(&mut e, &c, 34, 100); // Reserve using the exact production ledger after the ordinary job exists.
    let id = e.state.jobs[&s.id].assignment.unwrap();
    e.state
        .assignments
        .get_mut(&id)
        .unwrap()
        .resources
        .named
        .push(ResourceUse {
            id: resource.clone(),
            units: 1,
            grant: Some(hash(7)),
        });
    e.state
        .exclude(e.state.assignments[&id].box_id, 1, 2, Lifecycle::Revoked)
        .unwrap();
    e.state
        .stopped(e.state.assignments[&id].box_id, 1, id)
        .unwrap();
    assert_eq!(e.state.assignments[&id].resources.named.len(), 1);
    assert!(
        e.state
            .resource_released(id, &resource, "lying-box")
            .is_err()
    );
    e.state
        .resource_released(id, &resource, "license-authority")
        .unwrap();
    assert!(!e.state.assignments.contains_key(&id));
    s.authorization.clear(); // No ownership inference from shared entitlement identity.
}

#[test]
fn fresh_start_receipt_cannot_substitute_another_owned_target() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 35, 100);
    let assignment = e.state.assignments[&e.state.jobs[&hash(35)].assignment.unwrap()]
        .job
        .clone()
        .unwrap();
    let nonce = challenge(&mut e, &c, 101);
    let input = hash(99);
    let mut authorization = proof(
        &e,
        &c,
        &nonce,
        &start_scope(&assignment, &input).unwrap(),
        101,
    );
    let assigned_key = hex::decode(&e.state.nodes[&assignment.box_id].key).unwrap();
    authorization
        .targets
        .retain(|target| target.box_key.as_slice() != assigned_key.as_slice());
    authorization.signature =
        hex::encode(key(2).sign(&authorization_bytes(&authorization)).to_bytes());
    let permit = commonty_control_worker::engine::StartPermit {
        assignment: assignment.id,
        execute: true,
        input,
        authorization,
    };
    let req = request(
        &c,
        &nonce,
        "start",
        serde_json::to_string(&permit).unwrap(),
        101,
    );
    assert!(
        e.client(&c, &req, 101, &key(1))
            .unwrap_err()
            .contains("no longer eligible")
    );
    assert!(e.challenges.pending.contains_key(&nonce));
}
#[test]
fn lost_unknown_effect_is_held_even_with_an_available_box() {
    let (mut e, c) = setup();
    let nonce = challenge(&mut e, &c, 100);
    let mut submission = JobSubmission {
        id: hash(36),
        service: 4,
        manifest: hash(20),
        architecture: None,
        capabilities: vec![],
        requirements: resources(100),
        effect: EffectClass::Unknown,
        authorization: vec![],
    };
    submission.authorization = serde_json::to_vec(&proof(
        &e,
        &c,
        &nonce,
        &submission.scope_digest().unwrap(),
        100,
    ))
    .unwrap();
    let req = request(
        &c,
        &nonce,
        "submit",
        serde_json::to_string(&submission).unwrap(),
        100,
    );
    e.client(&c, &req, 100, &key(1)).unwrap();
    let assignment = e.state.assignments[&e.state.jobs[&submission.id].assignment.unwrap()].clone();
    for node in e.state.nodes.values_mut() {
        if node.id != assignment.box_id {
            node.seen = 230;
        }
    }
    e.reconcile(230).unwrap();
    assert_eq!(e.state.jobs[&submission.id].status, JobStatus::Held);
    assert_eq!(e.state.jobs[&submission.id].attempt, 1);
}
#[test]
fn departed_box_gets_stops_even_when_reporting_old_applied_work() {
    let (mut e, c) = setup();
    e.reconcile(100).unwrap();
    let assignment = e.state.assignments.values().next().unwrap().clone();
    e.state
        .exclude(
            assignment.box_id,
            assignment.box_epoch,
            1,
            Lifecycle::Departing,
        )
        .unwrap();
    let report = commonty_control_worker::engine::Report {
        applied: vec![assignment.id],
        ..Default::default()
    };
    let req = commonty_control_worker::wire::Envelope {
        fleet: c.fleet.clone(),
        audience: "control-v2".into(),
        sender: assignment.box_id,
        epoch: assignment.box_epoch,
        sequence: 1,
        expires: 190,
        operation: "report-v2".into(),
        payload: serde_json::to_string(&report).unwrap(),
        signature: String::new(),
    }
    .sign(&key(assignment.box_id as u8 + 10))
    .unwrap();
    let response = e.report(&c, &req, 101, &key(1)).unwrap();
    let plan: commonty_control_worker::engine::BoxPlan =
        serde_json::from_str(&response.payload).unwrap();
    assert!(plan.stops.contains(&assignment.id));
    assert!(plan.assignments.is_empty());
}
#[test]
fn fixed_recipient_fences_and_idempotency_hold_across_attempt_replacement() {
    let (mut e, c) = setup();
    e.state
        .services
        .get_mut(&4)
        .unwrap()
        .contract
        .required_features
        .push("artifact-receiver-v1".into());
    let nonce = challenge(&mut e, &c, 100);
    let mut submission = JobSubmission {
        id: hash(37),
        service: 4,
        manifest: hash(20),
        architecture: None,
        capabilities: vec![],
        requirements: resources(100),
        effect: EffectClass::Fenced,
        authorization: vec![],
    };
    submission.authorization = serde_json::to_vec(&proof(
        &e,
        &c,
        &nonce,
        &submission.scope_digest().unwrap(),
        100,
    ))
    .unwrap();
    e.client(
        &c,
        &request(
            &c,
            &nonce,
            "submit",
            serde_json::to_string(&submission).unwrap(),
            100,
        ),
        100,
        &key(1),
    )
    .unwrap();
    let assignment = e.state.assignments[&e.state.jobs[&submission.id].assignment.unwrap()]
        .job
        .clone()
        .unwrap();
    let bytes = b"verified output manifest".to_vec();
    let mut grant = commonty_control_worker::receiver::Grant {
        fleet: c.fleet.clone(),
        recipient: commonty_control_worker::receiver::RECIPIENT.into(),
        job: submission.id.clone(),
        assignment: assignment.id,
        attempt: 1,
        epoch: 1,
        generation: assignment.generation,
        operation: commonty_control_worker::receiver::operation_id(&submission.id),
        object: digest(&bytes),
        expires: 130,
        signature: String::new(),
    };
    grant.signature = hex::encode(key(3).sign(&grant.bytes().unwrap()).to_bytes());
    let object = e
        .receiver
        .commit(&e.state, &c.fleet, &grant, bytes.clone(), 101)
        .unwrap();
    assert_eq!(
        e.receiver
            .commit(&e.state, &c.fleet, &grant, bytes.clone(), 101)
            .unwrap(),
        object
    );
    let mut fabricated = grant.clone();
    fabricated.generation += 1;
    fabricated.signature = hex::encode(key(3).sign(&fabricated.bytes().unwrap()).to_bytes());
    assert!(
        e.receiver
            .commit(&e.state, &c.fleet, &fabricated, bytes.clone(), 101)
            .is_err()
    );
    for node in e.state.nodes.values_mut() {
        if node.id != assignment.box_id {
            node.seen = 230;
        }
    }
    e.reconcile(230).unwrap();
    assert_eq!(e.state.jobs[&submission.id].status, JobStatus::Queued);
    let nonce = challenge(&mut e, &c, 231);
    submission.authorization = serde_json::to_vec(&proof(
        &e,
        &c,
        &nonce,
        &submission.scope_digest().unwrap(),
        231,
    ))
    .unwrap();
    e.client(
        &c,
        &request(
            &c,
            &nonce,
            "renew",
            serde_json::to_string(&submission).unwrap(),
            231,
        ),
        231,
        &key(1),
    )
    .unwrap();
    let next = e.state.assignments[&e.state.jobs[&submission.id].assignment.unwrap()]
        .job
        .as_ref()
        .unwrap();
    assert!(e.receiver.fences[&submission.id].generation > grant.generation);
    assert_eq!(
        e.receiver.fences[&submission.id].generation,
        next.generation
    );
    grant.expires = 260;
    grant.signature = hex::encode(key(3).sign(&grant.bytes().unwrap()).to_bytes());
    assert!(
        e.receiver
            .commit(&e.state, &c.fleet, &grant, bytes, 231)
            .is_err()
    );
    assert_eq!(e.receiver.commits.len(), 1);
}

#[test]
fn prepare_does_not_bill_start_refresh_never_resets_and_refund_is_immutable() {
    let (mut e, c) = setup();
    let submission = submit(&mut e, &c, 39, 100);
    let hold = commonty_control_worker::quota::hold_id(&submission.id, 1);
    assert!(!permit(&mut e, &c, &submission.id, "prepare", 101).execute);
    assert!(!e.quota.holds[&hold].started);
    assert!(permit(&mut e, &c, &submission.id, "start", 102).execute);
    assert!(permit(&mut e, &c, &submission.id, "start", 120).execute);
    assert_eq!(e.quota.holds[&hold].started_at, Some(102));
    let charge =
        commonty_control_worker::quota::terminal_minutes(&e.quota.holds[&hold], 163).unwrap();
    assert_eq!(charge, 2);
    e.quota.settle(&hold, Some(charge)).unwrap();
    let a = e
        .quota
        .finalized(&c.fleet, &hold, &public(3), &key(1))
        .unwrap();
    e.quota.settle(&hold, Some(0)).unwrap();
    let b = e
        .quota
        .finalized(&c.fleet, &hold, &public(3), &key(1))
        .unwrap();
    assert_eq!(a.bytes().unwrap(), b.bytes().unwrap());
    assert_eq!(a.signature, b.signature);
    assert_eq!(a.charged_minutes, 2);
    let sig = ed25519_dalek::Signature::from_slice(&hex::decode(a.signature).unwrap()).unwrap();
    key(1)
        .verifying_key()
        .verify_strict(&b.bytes().unwrap(), &sig)
        .unwrap();
}
#[test]
fn cancelled_without_execution_refunds_all_reserved_minutes() {
    let (mut e, c) = setup();
    let s = submit(&mut e, &c, 40, 100);
    permit(&mut e, &c, &s.id, "prepare", 101);
    let nonce = challenge(&mut e, &c, 102);
    let r = request(
        &c,
        &nonce,
        "cancel",
        serde_json::to_string(&s.id).unwrap(),
        102,
    );
    e.client(&c, &r, 102, &key(1)).unwrap();
    let h = &e.quota.holds[&commonty_control_worker::quota::hold_id(&s.id, 1)];
    assert!(h.settled);
    assert_eq!(h.charged_minutes, Some(0));
}

fn lifecycle_snapshot(
    e: &mut Engine,
    c: &Config,
    now: u64,
) -> commonty_accounts_worker::authorization::LifecycleSnapshot {
    use commonty_accounts_worker::{
        admission::{Kind, Lifecycle},
        authorization::{LifecycleSnapshot, Subject},
    };
    let challenge = e
        .challenges
        .issue(&c.controller, &c.fleet, now, &key(1))
        .unwrap();
    let mut subjects: Vec<_> = e
        .state
        .nodes
        .values()
        .map(|n| Subject {
            key: hex::decode(&n.key).unwrap().try_into().unwrap(),
            kind: Kind::Box,
            lifecycle: Lifecycle::Active,
            revision: n.epoch,
            grant_digest: [7; 32],
        })
        .collect();
    for job in e.state.jobs.values() {
        let subject = hex::decode(&job.scope.result_key)
            .unwrap()
            .try_into()
            .unwrap();
        if !subjects.iter().any(|s| s.key == subject) {
            subjects.push(Subject {
                key: subject,
                kind: Kind::Job,
                lifecycle: Lifecycle::Active,
                revision: 1,
                grant_digest: [8; 32],
            });
        }
    }
    subjects.sort_by_key(|s| s.key);
    LifecycleSnapshot {
        fleet: hex::decode(&c.fleet).unwrap().try_into().unwrap(),
        revision: 2,
        names_count: 3,
        issued_at: now,
        expires_at: now + 30,
        nonce: hex::decode(&challenge.nonce).unwrap().try_into().unwrap(),
        subjects,
        signature: String::new(),
    }
}
#[test]
fn complete_lifecycle_revokes_offline_box_without_ack_and_cannot_replay() {
    use commonty_accounts_worker::{admission::Lifecycle, authorization::lifecycle_bytes};
    let (mut e, c) = setup();
    submit(&mut e, &c, 41, 100);
    permit(&mut e, &c, &hash(41), "start", 100);
    let id = e.state.jobs[&hash(41)].assignment.unwrap();
    let box_id = e.state.assignments[&id].box_id;
    let mut feed = lifecycle_snapshot(&mut e, &c, 101);
    let target = hex::decode(&e.state.nodes[&box_id].key).unwrap();
    let s = feed
        .subjects
        .iter_mut()
        .find(|s| s.key.as_slice() == target.as_slice())
        .unwrap();
    s.lifecycle = Lifecycle::Revoked;
    s.revision = 2;
    feed.signature = hex::encode(key(2).sign(&lifecycle_bytes(&feed)).to_bytes());
    let nonce = hex::encode(feed.nonce);
    e.lifecycle(&c, &feed, &nonce, 101).unwrap();
    assert!(!e.state.assignments[&id].desired);
    assert_eq!(e.state.jobs[&hash(41)].status, JobStatus::Queued);
    assert_eq!(
        e.quota.holds[&commonty_control_worker::quota::hold_id(&hash(41), 1)].charged_minutes,
        Some(10)
    );
    assert!(e.lifecycle(&c, &feed, &nonce, 101).is_err());
    let mut store = Memory::default();
    durable::save(&mut store, &e).unwrap();
    let recovered = durable::load(&store).unwrap().unwrap();
    assert_eq!(recovered.lifecycle.subjects.len(), feed.subjects.len());
}
#[test]
fn lifecycle_expiry_preserves_existing_work_but_blocks_fresh_placement() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 42, 100);
    let id = e.state.jobs[&hash(42)].assignment.unwrap();
    e.state.authority_until = 101;
    submit(&mut e, &c, 43, 102);
    assert_eq!(e.state.jobs[&hash(43)].status, JobStatus::Queued);
    assert!(e.state.assignments[&id].desired);
    assert_eq!(e.state.jobs[&hash(42)].status, JobStatus::Running);
}

#[test]
fn every_box_can_adopt_same_new_signed_release_and_old_descriptor_remains_available() {
    use commonty_control_worker::releases::{ReleaseState, SignedRelease};
    let signer = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let keys = vec![signer.public_key().to_openssh().unwrap()];
    let contracts = serde_json::to_vec(&vec![contract(1)]).unwrap();
    let release = |counter: u64, closure: u8| {
        let system = serde_json::json!({"system":"/nix/store/test-system","closure":hash(closure),"service_contracts":digest(&contracts),"update_state_protocol":2,"release_signers":hash(70),"control_capabilities":[],"control_architecture":"x86_64"});
        let message=serde_json::to_string(&serde_json::json!({"counter":counter,"created":90,"boxes":{"one":system,"two":system}})).unwrap();
        let signature = ssh_key::SshSig::sign(
            &signer,
            "commonty-release",
            ssh_key::HashAlg::Sha512,
            message.as_bytes(),
        )
        .unwrap()
        .to_pem(ssh_key::LineEnding::LF)
        .unwrap();
        SignedRelease { message, signature }
    };
    let old = release(1, 80);
    let new = release(2, 81);
    let mut state = ReleaseState::default();
    state.admit(&keys, &old, "one", &contracts, 100).unwrap();
    state.admit(&keys, &old, "two", &contracts, 100).unwrap();
    state.admit(&keys, &new, "one", &contracts, 100).unwrap();
    state.admit(&keys, &new, "two", &contracts, 100).unwrap();
    assert_eq!(state.history.len(), 4);
    assert!(state.history.values().any(|r| r.counter == 1));
    assert!(
        state
            .admit(&keys, &release(2, 82), "two", &contracts, 100)
            .is_err()
    );
}

#[test]
fn enrolled_box_registration_needs_exact_receipt_and_signed_repository_release() {
    use commonty_accounts_worker::authorization::{BoxRequest, box_request_bytes};
    use commonty_control_worker::{
        deployment::{Deployment, InstalledRelease},
        enrollment::{Metadata, Registration},
        releases::SignedRelease,
    };
    let (mut e, c) = setup();
    let signer = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let contracts = serde_json::to_string(&vec![contract(1), contract(4)]).unwrap();
    let message=serde_json::to_string(&serde_json::json!({"counter":1,"created":90,"boxes":{"one":{"system":"/nix/store/test-system","closure":hash(9),"service_contracts":digest(contracts.as_bytes()),"update_state_protocol":2,"release_signers":hash(70),"control_capabilities":[],"control_architecture":"x86_64"}}})).unwrap();
    let signature = ssh_key::SshSig::sign(
        &signer,
        "commonty-release",
        ssh_key::HashAlg::Sha512,
        message.as_bytes(),
    )
    .unwrap()
    .to_pem(ssh_key::LineEnding::LF)
    .unwrap();
    let signed = SignedRelease { message, signature };
    let deployment = Deployment {
        control: c.clone(),
        box_domain: Some("boxes.example.test".into()),
        release_keys: vec![signer.public_key().to_openssh().unwrap()],
        pins: vec![],
        resources: vec![],
        installed: BTreeMap::from([(
            "one".into(),
            InstalledRelease {
                signed: signed.clone(),
                contracts,
            },
        )]),
    };
    let m = Metadata {
        id: 1,
        key: public(11),
        epoch: 1,
        box_name: "one".into(),
        endpoint: format!(
            "https://{}.{}.boxes.example.test",
            &public(11)[..32],
            &public(11)[32..]
        ),
        architecture: "x86_64".into(),
        capabilities: vec![],
        capacity: resources(1000),
        headroom: resources(100),
        release_descriptor: digest(signed.message.as_bytes()),
    };
    let challenge = e
        .challenges
        .issue(&public(11), &c.fleet, 100, &key(1))
        .unwrap();
    let mut authority = BoxRequest {
        subject: key(11).verifying_key().to_bytes(),
        scope: hex::decode(m.scope().unwrap()).unwrap().try_into().unwrap(),
        names_count: 1,
        registry_revision: 1,
        nonce: hex::decode(&challenge.nonce).unwrap().try_into().unwrap(),
        issued_at: 100,
        expires_at: 130,
        signature: String::new(),
    };
    authority.signature = hex::encode(
        key(11)
            .sign(&box_request_bytes(
                &hex::decode(&c.fleet).unwrap().try_into().unwrap(),
                &authority,
            ))
            .to_bytes(),
    );
    let mut receipt = proof(&e, &c, &challenge.nonce, &m.scope().unwrap(), 100);
    receipt.subject = authority.subject;
    receipt.quota = None;
    receipt.targets.retain(|t| t.box_key == authority.subject);
    receipt.signature = hex::encode(key(2).sign(&authorization_bytes(&receipt)).to_bytes());
    let mut request = ClientRequest {
        subject: public(11),
        nonce: challenge.nonce,
        expires: 130,
        operation: "box-register".into(),
        payload: serde_json::to_string(&Registration {
            metadata: m,
            authority,
        })
        .unwrap(),
        signature: String::new(),
    };
    request.signature = hex::encode(key(11).sign(&request.bytes(&c.fleet).unwrap()).to_bytes());
    let mut forged = receipt.clone();
    forged.targets[0].epoch = 2;
    assert!(
        e.register(&deployment, &request, &forged, "observed", 100, &key(1))
            .is_err()
    );
    let reply = e
        .register(&deployment, &request, &receipt, "observed", 100, &key(1))
        .unwrap();
    assert_eq!(e.state.nodes[&1].home, "observed");
    assert_eq!(e.state.nodes[&1].origins.len(), 2);
    assert_eq!(
        reply,
        e.register(&deployment, &request, &receipt, "observed", 100, &key(1))
            .unwrap()
    );
}

#[test]
fn refunded_bucket_cannot_buy_another_attempt_even_after_period_gc() {
    let mut ledger = commonty_control_worker::quota::Ledger::default();
    let q = Quota {
        bucket: [8; 32],
        period: commonty_accounts_core::quota::month(100).unwrap(),
        limit_minutes: 10,
        reserved_minutes: 10,
        owner_only: false,
    };
    ledger.reserve("first/1", &q, 100).unwrap();
    ledger.start("first/1", 100).unwrap();
    ledger.settle("first/1", Some(1)).unwrap();
    assert!(ledger.reserve("second/1", &q, 200).is_err());
    ledger.prune(35 * 86400, &Default::default());
    assert!(ledger.holds.is_empty());
    assert!(ledger.reserve("second/1", &q, 35 * 86400).is_err());
}

#[test]
fn job_image_and_architecture_narrow_placement_without_becoming_exclusive_resources() {
    let (mut e, c) = setup();
    let image = format!("ci-image:{}", hash(99));
    e.state
        .nodes
        .get_mut(&2)
        .unwrap()
        .capabilities
        .push(image.clone());
    let nonce = challenge(&mut e, &c, 100);
    let mut s = JobSubmission {
        id: hash(47),
        service: CI_SERVICE,
        manifest: hash(20),
        architecture: Some("x86_64".into()),
        capabilities: vec![image],
        requirements: resources(100),
        effect: EffectClass::Pure,
        authorization: vec![],
    };
    s.authorization =
        serde_json::to_vec(&proof(&e, &c, &nonce, &s.scope_digest().unwrap(), 100)).unwrap();
    let r = request(
        &c,
        &nonce,
        "submit",
        serde_json::to_string(&s).unwrap(),
        100,
    );
    e.client(&c, &r, 100, &key(1)).unwrap();
    let a = e.state.assignments[&e.state.jobs[&s.id].assignment.unwrap()]
        .job
        .as_ref()
        .unwrap();
    assert_eq!(a.box_id, 2);
    assert_eq!(a.capabilities, s.capabilities);
    assert_eq!(a.architecture, s.architecture);
    assert!(a.requirements.named.is_empty());
    s.id = hash(48);
    s.architecture = Some("aarch64".into());
    let nonce = challenge(&mut e, &c, 101);
    s.authorization =
        serde_json::to_vec(&proof(&e, &c, &nonce, &s.scope_digest().unwrap(), 101)).unwrap();
    let r = request(
        &c,
        &nonce,
        "submit",
        serde_json::to_string(&s).unwrap(),
        101,
    );
    e.client(&c, &r, 101, &key(1)).unwrap();
    assert_eq!(e.state.jobs[&s.id].status, JobStatus::Queued);
}
#[test]
fn emergency_pressure_sheds_background_before_interrupting_ci() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 49, 100);
    let id = e.state.jobs[&hash(49)].assignment.unwrap();
    let node = e.state.assignments[&id].box_id;
    e.state.pressure(node, true, false, 101, 1).unwrap();
    assert!(e.state.assignments[&id].desired);
    assert!(
        !e.state
            .assignments
            .values()
            .any(|a| a.box_id == node && a.service == GIT_SERVICE && a.desired)
    );
    e.state.pressure(node, false, true, 102, 2).unwrap();
    assert!(e.state.assignments[&id].desired);
    e.state.pressure(node, true, true, 103, 3).unwrap();
    assert!(!e.state.assignments[&id].desired);
    assert_eq!(e.state.interruptions[&node], 1);
    assert!(e.state.outbox.iter().any(|event|matches!(&event.kind,commonty_control_worker::scheduler::EventKind::Alert{box_id,cause} if *box_id==node && cause.contains("lost progress 3"))));
}
