use commonty_control_worker::{
    authority::{Challenge, ClientRequest},
    contracts::*,
    durable::{self, Store},
    engine::{Config, Engine},
    protocol::*,
    scheduler::{Event, EventKind, JobStatus, Lifecycle, Node, Service, PLACES_COPIES},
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
        // what the controller still places: a service on every box, and
        // jobs (replicated services are the boxes' own to place)
        mode: if id == 1 { Mode::PerBox } else { Mode::Job },
        resources: resources(100),
        architectures: vec!["x86_64".into()],
        capabilities: vec![],
        dependencies: vec![],
        data: DataClass::PublicVerified,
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
        requirements: vec![],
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
                bounds: None,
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
                name: format!("box{id}"),
                endpoint: Some(format!("https://box{id}.example.test")),
                origins: BTreeMap::new(),
                legacy_home: Default::default(),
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
                admission_backoff: 0, observed: Default::default(), report_minute: 0, reports: 0,
            },
        );
    }
    (
        e,
        Config {
            fleet: hash(55),
            controller: public(1),
            epoch: 1,
        },
    )
}
fn request(config: &Config, nonce: &str, op: &str, payload: String, now: u64) -> ClientRequest {
    request_by(3, config, nonce, op, payload, now)
}
fn request_by(k: u8, config: &Config, nonce: &str, op: &str, payload: String, now: u64) -> ClientRequest {
    let mut r = ClientRequest {
        subject: public(k),
        nonce: nonce.into(),
        expires: now + 30,
        operation: op.into(),
        payload,
        signature: String::new(),
    };
    r.signature = hex::encode(key(k).sign(&r.bytes(&config.fleet).unwrap()).to_bytes());
    r
}
// A names log in which key(3) is a device of the account "david": every
// member request in these tests is his.
fn acc() -> &'static (commonty_accounts_worker::service::State, u64, String) {
    static ACC: std::sync::OnceLock<(commonty_accounts_worker::service::State, u64, String)> = std::sync::OnceLock::new();
    ACC.get_or_init(|| {
        use commonty_accounts::{transport::Local, Speaker, Users};
        use commonty_accounts_core::log::{Action, Entry};
        use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
        let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
        let fleet = [55u8; 32];
        let admins = vec![admin.public_key().to_openssh().unwrap()];
        let local = Local::new(commonty_accounts_worker::service::Service::new(fleet, admins.clone()));
        *local.now.lock().unwrap() = 100;
        let u = Users::new(Box::new(local), fleet, admins);
        let st = u.state().unwrap();
        let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(Speaker::public(&key(200))), at: 0 });
        let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
        u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], serde_json::json!({})).unwrap();
        let david = u.sign_up(&key(200), "david", &key(201), &key(3), None).unwrap();
        // erin, another member (device key 204), whose game servers david chips in to
        u.invite(&david, &key(3), &Speaker::public(&key(202)), None, None).unwrap();
        u.sign_up(&key(202), "erin", &key(203), &key(204), None).unwrap();
        let st = u.state().unwrap();
        (st, u.records().len() as u64, hex::encode(david))
    })
}
fn accounts() -> Option<(&'static commonty_accounts_worker::service::State, u64)> {
    Some((&acc().0, acc().1))
}
fn challenge(e: &mut Engine, c: &Config, now: u64) -> String {
    let r = request(
        c,
        &hash((e.challenges.counter + 100) as u8),
        "challenge",
        "null".into(),
        now,
    );
    let reply = e.client(c, &r, accounts(), "home", now, &key(1)).unwrap();
    serde_json::from_str::<Challenge>(&reply.payload)
        .unwrap()
        .nonce
}
fn submit(e: &mut Engine, c: &Config, id: u8, now: u64) -> JobSubmission {
    let nonce = challenge(e, c, now);
    let s = JobSubmission {
        id: hash(id),
        service: 4,
        manifest: hash(20),
        architecture: None,
        capabilities: vec![],
        requirements: resources(100),
        effect: EffectClass::Pure,
        account: acc().2.clone(),
        minutes: 10,
        needs: vec![],
    };
    let r = request(c, &nonce, "submit", serde_json::to_string(&s).unwrap(), now);
    e.client(c, &r, accounts(), "home", now, &key(1)).unwrap();
    s
}
// a job two devices name the same (a schedule's) is admitted once: another
// device's submission of it, or the same with other keys, is told it is taken
#[test]
fn a_job_submitted_already_under_that_name_is_taken() {
    let (mut e, c) = setup();
    let s = submit(&mut e, &c, 7, 100);
    let mut try_again = |k: u8, manifest: u8| {
        let again = JobSubmission { manifest: hash(manifest), ..s.clone() };
        let nonce = challenge(&mut e, &c, 100);
        let r = request_by(k, &c, &nonce, "submit", serde_json::to_string(&again).unwrap(), 100);
        e.client(&c, &r, accounts(), "home", 100, &key(1)).map(|_| ()).unwrap_err()
    };
    let other_keys = try_again(3, 21);
    assert!(other_keys.contains("job-taken"), "{other_keys}");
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
    let permit = commonty_control_worker::engine::StartPermit {
        assignment: a.id,
        execute: operation != "start",
        input,
        scope: String::new(),
    };
    let r = request(
        c,
        &nonce,
        operation,
        serde_json::to_string(&permit).unwrap(),
        now,
    );
    serde_json::from_str(&e.client(c, &r, accounts(), "home", now, &key(1)).unwrap().payload).unwrap()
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
    // a quiet per-box service still runs on every box
    let git: std::collections::BTreeSet<_> = e.state.assignments.values()
        .filter(|a| a.service == 1 && a.desired).map(|a| a.box_id).collect();
    assert_eq!(git.len(), 3, "{git:?}");
}
#[test]
fn lost_attempt_requires_fresh_scope_and_charges_once() {
    let (mut e, c) = setup();
    let submission = submit(&mut e, &c, 31, 100);
    permit(&mut e, &c, &hash(31), "start", 100);
    let a = e.state.jobs[&hash(31)].assignment.unwrap();
    let box_id = e.state.assignments[&a].box_id;
    for n in e.state.nodes.values_mut() {
        if n.id != box_id {
            n.seen = 460;
        }
    }
    e.reconcile(460).unwrap();
    assert_eq!(e.state.jobs[&hash(31)].status, JobStatus::Queued);
    e.reconcile(461).unwrap();
    assert_eq!(e.state.jobs[&hash(31)].attempt, 1);
    // lost without a report: the controller's own window, started at 100,
    // lost at 460, six started minutes of the ten held (ci.md: charged
    // wall time; a job that never reports pays the time it was seen)
    assert_eq!(e.quota.buckets.values().next().unwrap().spent, 6);
    let nonce = challenge(&mut e, &c, 461);
    let r = request(
        &c,
        &nonce,
        "renew",
        serde_json::to_string(&submission).unwrap(),
        461,
    );
    e.client(&c, &r, accounts(), "home", 461, &key(1)).unwrap();
    assert_eq!(e.state.jobs[&hash(31)].attempt, 2);
    let new = e.state.jobs[&hash(31)].assignment.unwrap();
    assert_ne!(e.state.assignments[&new].box_id, box_id);
    let replay = e.client(&c, &r, accounts(), "home", 461, &key(1)).unwrap();
    assert_eq!(replay, e.client(&c, &r, accounts(), "home", 461, &key(1)).unwrap());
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
    let approval = commonty_control_worker::engine::Approval {
        result: result.clone(),
    };
    let r = request(
        &c,
        &nonce,
        "approve",
        serde_json::to_string(&approval).unwrap(),
        101,
    );
    e.client(&c, &r, accounts(), "home", 101, &key(1)).unwrap();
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
            observed: false,
        },
    );
    let s = submit(&mut e, &c, 34, 100); // Reserve using the exact production ledger after the ordinary job exists.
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
    let _ = s;
}

#[test]
fn a_box_taken_out_cannot_start_its_job() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 35, 100);
    let assignment = e.state.assignments[&e.state.jobs[&hash(35)].assignment.unwrap()]
        .job
        .clone()
        .unwrap();
    let nonce = challenge(&mut e, &c, 101);
    e.state
        .exclude(assignment.box_id, assignment.box_epoch, 2, Lifecycle::Revoked)
        .unwrap();
    let permit = commonty_control_worker::engine::StartPermit {
        assignment: assignment.id,
        execute: true,
        input: hash(99),
        scope: String::new(),
    };
    let req = request(&c, &nonce, "start", serde_json::to_string(&permit).unwrap(), 101);
    assert!(e.client(&c, &req, accounts(), "home", 101, &key(1)).is_err());
}

#[test]
fn lost_unknown_effect_is_held_even_with_an_available_box() {
    let (mut e, c) = setup();
    let nonce = challenge(&mut e, &c, 100);
    let submission = JobSubmission {
        id: hash(36),
        service: 4,
        manifest: hash(20),
        architecture: None,
        capabilities: vec![],
        requirements: resources(100),
        effect: EffectClass::Unknown,
        account: acc().2.clone(),
        minutes: 10,
        needs: vec![],
    };
    let req = request(
        &c,
        &nonce,
        "submit",
        serde_json::to_string(&submission).unwrap(),
        100,
    );
    e.client(&c, &req, accounts(), "home", 100, &key(1)).unwrap();
    let assignment = e.state.assignments[&e.state.jobs[&submission.id].assignment.unwrap()].clone();
    for node in e.state.nodes.values_mut() {
        if node.id != assignment.box_id {
            node.seen = 460;
        }
    }
    e.reconcile(460).unwrap();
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
    let submission = JobSubmission {
        id: hash(37),
        service: 4,
        manifest: hash(20),
        architecture: None,
        capabilities: vec![],
        requirements: resources(100),
        effect: EffectClass::Fenced,
        account: acc().2.clone(),
        minutes: 10,
        needs: vec![],
    };
    e.client(
        &c,
        &request(
            &c,
            &nonce,
            "submit",
            serde_json::to_string(&submission).unwrap(),
            100,
        ),
        accounts(),
        "home",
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
            node.seen = 460;
        }
    }
    e.reconcile(460).unwrap();
    assert_eq!(e.state.jobs[&submission.id].status, JobStatus::Queued);
    let nonce = challenge(&mut e, &c, 461);
    e.client(
        &c,
        &request(
            &c,
            &nonce,
            "renew",
            serde_json::to_string(&submission).unwrap(),
            461,
        ),
        accounts(),
        "home",
        461,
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
    grant.expires = 600;
    grant.signature = hex::encode(key(3).sign(&grant.bytes().unwrap()).to_bytes());
    assert!(
        e.receiver
            .commit(&e.state, &c.fleet, &grant, bytes, 461)
            .is_err()
    );
    assert_eq!(e.receiver.commits.len(), 1);
}

#[test]
fn prepare_does_not_bill_start_refresh_never_resets_and_the_charge_is_final() {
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
    // a second settlement changes nothing: the charge is final
    e.quota.settle(&hold, Some(0)).unwrap();
    assert_eq!(e.quota.holds[&hold].charged_minutes, Some(2));
    assert_eq!(e.quota.left(&acc().2, 163), commonty_control_worker::quota::MONTHLY_MINUTES - 2);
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
    e.client(&c, &r, accounts(), "home", 102, &key(1)).unwrap();
    let h = &e.quota.holds[&commonty_control_worker::quota::hold_id(&s.id, 1)];
    assert!(h.settled);
    assert_eq!(h.charged_minutes, Some(0));
}

#[test]
fn a_box_its_owner_retires_loses_its_job_at_once() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 41, 100);
    permit(&mut e, &c, &hash(41), "start", 100);
    let id = e.state.jobs[&hash(41)].assignment.unwrap();
    let box_id = e.state.assignments[&id].box_id;
    let box_key = e.state.nodes[&box_id].key.clone();
    e.fleet.boxes.insert(box_key.clone(), commonty_control_worker::fleet::Joined {
        owner_key: public(60),
        record_digest: hash(61),
        owner_tag: hash(62),
        sealed: vec![],
        sealed_for: vec![],
        lifecycle: commonty_control_worker::fleet::Lifecycle::Active,
        joined_at: 100,
        names_count: 1,
        left_at: 0,
        to_box: None,
    });
    // only the owner's key for that box retires it
    let order = commonty_control_worker::fleet::OwnerOrder { box_key: box_key.clone(), change: "retire".into() };
    assert!(e.fleet.owner(&order, &public(3)).is_err());
    e.fleet.owner(&order, &public(60)).unwrap();
    e.apply_registry(&box_key).unwrap();
    assert!(!e.state.assignments[&id].desired);
    assert_eq!(e.state.jobs[&hash(41)].status, JobStatus::Queued);
    // retired is for good
    let resume = commonty_control_worker::fleet::OwnerOrder { box_key, change: "resume".into() };
    assert!(e.fleet.owner(&resume, &public(60)).is_err());
    let mut store = Memory::default();
    durable::save(&mut store, &e).unwrap();
    let recovered = durable::load(&store).unwrap().unwrap();
    assert_eq!(recovered.fleet.boxes.len(), 1);
}
// What is asked about a job asks the check, for the job's own account, and
// needs the names log.
#[test]
fn what_is_asked_about_a_job_asks_the_check() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 45, 100);
    let id = e.state.jobs[&hash(45)].assignment.unwrap();
    let a = e.state.assignments[&id].clone();
    e.receiver.commits.insert(hash(46), commonty_control_worker::receiver::Commit { object: hash(48), bytes: vec![1], job: hash(45) });
    let me = key(3).verifying_key().to_bytes();
    // the account without the device
    let mut unlisted = acc().0.clone();
    for w in &mut unlisted.signin.accounts { w.ways.retain(|x| x.key != me); }
    // the device with another account
    let mut moved = unlisted.clone();
    let way = commonty_accounts_core::signin::Way { key: me, kind: commonty_accounts_core::signin::DEVICE };
    moved.signin.accounts.iter_mut().find(|w| hex::encode(w.account) != acc().2).unwrap().ways.push(way);
    let job = serde_json::to_string(&hash(45)).unwrap();
    for (op, payload) in [("inspect", job.clone()), ("job-placed", job.clone()), ("target", a.id.to_string()),
        ("inspect-effect", serde_json::to_string(&hash(46)).unwrap()), ("cancel", job)] {
        let ask = |e: &mut Engine, with: Option<&commonty_accounts_worker::service::State>| {
            let nonce = challenge(e, &c, 101);
            let r = request(&c, &nonce, op, payload.clone(), 101);
            e.client(&c, &r, with.map(|s| (s, acc().1)), "home", 101, &key(1)).map(|_| ())
        };
        // on a copy: a network holds only so many challenges
        let code = |r: Result<(), String>| commonty_control_worker::admin::refusal(&r.unwrap_err()).map(|(s, w)| (s, w.split(':').next().unwrap().to_string()));
        assert_eq!(code(ask(&mut e.clone(), None)), Some((503, "names-log-unavailable".into())), "{op}");
        for (st, what) in [(&unlisted, "unlisted"), (&moved, "another account's")] {
            assert_eq!(code(ask(&mut e.clone(), Some(st))), Some((403, "not-speaker".into())), "{op}: {what}");
        }
        assert_eq!(e.state.jobs[&hash(45)].status, JobStatus::Running, "{op}");
        ask(&mut e, Some(&acc().0)).unwrap_or_else(|x| panic!("{op}: {x}"));
    }
    assert_eq!(e.state.jobs[&hash(45)].status, JobStatus::Canceled);
}

// A running job goes on where it is.
#[test]
fn running_jobs_go_on() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 44, 100);
    permit(&mut e, &c, &hash(44), "start", 100);
    let (at, job) = (e.state.jobs[&hash(44)].assignment.unwrap(), e.state.jobs[&hash(44)].clone());
    let mut st = acc().0.clone();
    let me = key(3).verifying_key().to_bytes();
    let w = st.signin.accounts.iter_mut().find(|w| w.ways.iter().any(|x| x.key == me)).unwrap();
    let by = w.root;
    w.pending.push(commonty_accounts_core::signin::Pending { key: me, since: 100, wait: commonty_accounts_core::signin::WAIT, by, contestable: true, disputed: false });
    e.accounts_changed(&c.fleet, &st, acc().1, 101, u64::MAX, &key(1)).unwrap();
    e.reconcile(101).unwrap();
    assert_eq!(serde_json::to_value(&e.state.jobs[&hash(44)]).unwrap(), serde_json::to_value(&job).unwrap());
    assert!(e.state.assignments[&at].desired);
    // its device sees it, stops it, and begins none
    let ask = |e: &mut Engine, op: &str, payload: String| {
        let nonce = challenge(e, &c, 101);
        let r = request(&c, &nonce, op, payload, 101);
        e.client(&c, &r, Some((&st, acc().1)), "home", 101, &key(1)).map(|_| ())
    };
    let id = serde_json::to_string(&hash(44)).unwrap();
    for (op, payload) in [("inspect", id.clone()), ("job-placed", id.clone()), ("target", at.to_string())] {
        ask(&mut e, op, payload).unwrap_or_else(|x| panic!("{op}: {x}"));
    }
    for op in ["submit", "renew", "start", "prepare", "approve", "job-public"] {
        let no = ask(&mut e.clone(), op, id.clone()).unwrap_err();
        assert!(no.contains("being-removed"), "{op}: {no}");
    }
    ask(&mut e, "cancel", id).unwrap();
    assert_eq!(e.state.jobs[&hash(44)].status, JobStatus::Canceled);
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
        SignedRelease { message, signature, provenance: None }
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
fn a_release_signed_with_cis_key_is_adopted_only_with_build_provenance() {
    use commonty_control_worker::releases::{ReleaseState, SignedRelease};
    let person = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let ci = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[43; 32]));
    let people = vec![person.public_key().to_openssh().unwrap()];
    let mut policy: commonty_provenance::Policy = serde_json::from_value(serde_json::json!({
        "keys": [ci.public_key().to_openssh().unwrap()],
        "issuer": "https://token.actions.githubusercontent.com",
        "workflow": "https://github.com/a/b/.github/workflows/release.yml",
        "repository": "https://github.com/a/b", "ref": "refs/heads/main",
        "triggers": ["schedule"], "environment": "release",
        "trust": serde_json::from_str::<serde_json::Value>(commonty_provenance::testdata::SIGSTORE_TRUST).unwrap(),
    }))
    .unwrap();
    let contracts = serde_json::to_vec(&vec![contract(1)]).unwrap();
    let signed = |by: &ssh_key::PrivateKey, provenance: Option<String>| {
        let system = serde_json::json!({"system":"/nix/store/test-system","closure":hash(80),"service_contracts":digest(&contracts),"update_state_protocol":2,"release_signers":hash(70),"control_capabilities":[],"control_architecture":"x86_64"});
        let message = serde_json::to_string(&serde_json::json!({"counter":1,"rev":"a".repeat(40),"created":90,"boxes":{"one":system}})).unwrap();
        let signature = ssh_key::SshSig::sign(by, "commonty-release", ssh_key::HashAlg::Sha512, message.as_bytes())
            .unwrap()
            .to_pem(ssh_key::LineEnding::LF)
            .unwrap();
        SignedRelease { message, signature, provenance }
    };
    // a person's release, as before
    ReleaseState::default().admit_with(&people, Some(&policy), &signed(&person, None), "one", &contracts, 100).unwrap();
    // CI's key alone: no rule for it, no provenance, or someone else's
    let no_rule = ReleaseState::default().admit_with(&people, None, &signed(&ci, None), "one", &contracts, 100);
    assert!(no_rule.unwrap_err().contains("not signed by pinned"));
    let bare = ReleaseState::default().admit_with(&people, Some(&policy), &signed(&ci, None), "one", &contracts, 100);
    assert!(bare.unwrap_err().contains("no build provenance"));
    let other = signed(&ci, Some(commonty_provenance::testdata::GH_CLI_BUNDLE.into()));
    let wrong = ReleaseState::default().admit_with(&people, Some(&policy), &other, "one", &contracts, 100);
    assert!(wrong.unwrap_err().contains("build provenance does not hold"));
    // with no CI keys in the rule, CI's key is nobody's
    policy.keys.clear();
    assert!(ReleaseState::default().admit_with(&people, Some(&policy), &signed(&ci, None), "one", &contracts, 100).is_err());
}

#[test]
fn box_registration_needs_a_joined_box_and_a_signed_repository_release() {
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
    let signed = SignedRelease { message, signature, provenance: None };
    let deployment = Deployment {
        control: c.clone(),
        box_domain: Some("boxes.example.test".into()),
        release_keys: vec![signer.public_key().to_openssh().unwrap()],
        provenance: None,
        admin_keys: vec![],
        pins: vec![],
        resources: vec![],
        sites: BTreeMap::new(),
        tunnels: None, compute: Default::default(),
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
        endpoint: format!("https://box-{}.boxes.example.test", &public(11)[..20]),
        architecture: "x86_64".into(),
        capabilities: vec![],
        capacity: resources(1000),
        headroom: resources(100),
        release_descriptor: digest(signed.message.as_bytes()),
    };
    let challenge = e
        .challenges
        .issue(&public(11), &c.fleet, "net", 100, &key(1))
        .unwrap();
    let mut request = ClientRequest {
        subject: public(11),
        nonce: challenge.nonce,
        expires: 130,
        operation: "box-register".into(),
        payload: serde_json::to_string(&Registration { metadata: m, release: None }).unwrap(),
        signature: String::new(),
    };
    request.signature = hex::encode(key(11).sign(&request.bytes(&c.fleet).unwrap()).to_bytes());
    // a box that has not joined by its code is refused
    assert!(e.register(&deployment, &request, 100, &key(1)).is_err());
    e.fleet.boxes.insert(public(11), commonty_control_worker::fleet::Joined {
        owner_key: public(60),
        record_digest: hash(61),
        owner_tag: hash(62),
        sealed: vec![],
        sealed_for: vec![],
        lifecycle: commonty_control_worker::fleet::Lifecycle::Active,
        joined_at: 100,
        names_count: 1,
        left_at: 0,
        to_box: None,
    });
    let reply = e.register(&deployment, &request, 100, &key(1)).unwrap();
    // the canary (docs/design/addresses.md, Tests): the controller's saved
    // state holds no home, no network source and no address-derived value
    let saved = serde_json::to_string(&e).unwrap();
    // (`home` is written as an empty name for the controller before this one,
    // scheduler.rs, legacy_home: the name alone, never a home)
    let saved = saved.replace("\"home\":\"\"", "");
    for word in ["\"home\"", "\"source\"", "\"network\"", "observed", "198.51.100"] {
        assert!(!saved.contains(word), "{word} in the controller's state");
    }
    assert_eq!(e.state.nodes[&1].origins.len(), 2);
    assert_eq!(reply, e.register(&deployment, &request, 100, &key(1)).unwrap());
}

#[test]
fn public_minutes_are_a_monthly_count_per_account() {
    let mut ledger = commonty_control_worker::quota::Ledger::default();
    ledger.reserve("first/1", "ann", 600, 100).unwrap();
    ledger.start("first/1", 100).unwrap();
    ledger.settle("first/1", Some(1)).unwrap();
    ledger.reserve("second/1", "ann", 999, 200).unwrap();
    assert!(ledger.reserve("third/1", "ann", 1, 200).is_err());
    ledger.reserve("third/1", "bob", 1, 200).unwrap();
    // next month: settled holds go and the count starts again
    ledger.settle("second/1", None).unwrap();
    ledger.prune(35 * 86400, &Default::default());
    assert!(!ledger.holds.contains_key("first/1"));
    ledger.reserve("fourth/1", "ann", 1000, 35 * 86400).unwrap();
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
        account: acc().2.clone(),
        minutes: 10,
        needs: vec![],
    };
    let r = request(
        &c,
        &nonce,
        "submit",
        serde_json::to_string(&s).unwrap(),
        100,
    );
    e.client(&c, &r, accounts(), "home", 100, &key(1)).unwrap();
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
    let r = request(
        &c,
        &nonce,
        "submit",
        serde_json::to_string(&s).unwrap(),
        101,
    );
    e.client(&c, &r, accounts(), "home", 101, &key(1)).unwrap();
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

fn signed_release(
    signer: &ssh_key::PrivateKey,
    counter: u64,
    names: &[&str],
    contracts: &str,
) -> commonty_control_worker::releases::SignedRelease {
    let system = serde_json::json!({"system":"/nix/store/test-system","closure":hash(counter as u8 + 9),"service_contracts":digest(contracts.as_bytes()),"update_state_protocol":2,"release_signers":hash(70),"control_capabilities":[],"control_architecture":"x86_64"});
    let boxes: serde_json::Map<String, serde_json::Value> =
        names.iter().map(|n| (n.to_string(), system.clone())).collect();
    let message = serde_json::to_string(
        &serde_json::json!({"counter":counter,"created":90,"boxes":boxes}),
    )
    .unwrap();
    let signature = ssh_key::SshSig::sign(signer, "commonty-release", ssh_key::HashAlg::Sha512, message.as_bytes())
        .unwrap()
        .to_pem(ssh_key::LineEnding::LF)
        .unwrap();
    commonty_control_worker::releases::SignedRelease { message, signature, provenance: None }
}

#[test]
fn pinned_boxes_join_from_a_later_deploy_and_send_their_own_release() {
    use commonty_control_worker::deployment::{Deployment, InstalledRelease, Pin};
    let (_, c) = setup();
    let signer = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let contracts = serde_json::to_string(&vec![contract(1)]).unwrap();
    let pin = |id: u64, name: &str| Pin {
        node: Node {
            id,
            epoch: 1,
            key: public(id as u8 + 10),
            name: name.into(),
            endpoint: None,
            origins: BTreeMap::new(),
            legacy_home: Default::default(),
            architecture: "x86_64".into(),
            capabilities: vec![],
            capacity: resources(1000),
            headroom: resources(100),
            installed: BTreeMap::new(),
            release: String::new(),
            release_counter: 0,
            lifecycle: Lifecycle::Active,
            sequence: 0,
            seen: 0,
            admission_backoff: 0, observed: Default::default(), report_minute: 0, reports: 0,
        },
        origins: BTreeMap::from([(1, format!("https://git-{name}.example.test"))]),
        release_box: String::new(),
    };
    let mut deployment = Deployment {
        control: c.clone(),
        box_domain: None,
        release_keys: vec![signer.public_key().to_openssh().unwrap()],
        provenance: None,
        admin_keys: vec![],
        pins: vec![],
        resources: vec![],
        sites: BTreeMap::from([("git.example.test".into(), 1)]),
        tunnels: None, compute: Default::default(),
        installed: BTreeMap::new(),
    };
    // deployed first with no boxes, as the controller was
    let mut e = deployment.initialize(100).unwrap();
    assert!(e.state.nodes.is_empty());
    // an admin pins two boxes later, and one that does not read
    let mut bad = pin(3, "three");
    bad.node.key = "not a key".into();
    deployment.pins = vec![pin(1, "one"), pin(2, "two"), bad];
    assert!(deployment.pin(&mut e, 100).unwrap());
    assert_eq!(e.state.nodes.len(), 2);
    assert!(e.state.nodes[&1].installed.is_empty());
    // the same pins again change nothing
    assert!(!deployment.pin(&mut e, 101).unwrap());
    // a pin never moves an id to another key
    let mut moved = pin(1, "one");
    moved.node.key = public(40);
    moved.node.epoch = 2;
    deployment.pins = vec![moved];
    assert!(!deployment.pin(&mut e, 101).unwrap());
    assert_eq!(e.state.nodes[&1].key, public(11));
    // each box says which signed release it runs; one is on a newer one
    let send = |e: &mut Engine, id: u64, release: &commonty_control_worker::releases::SignedRelease, now: u64| {
        let nonce = e.challenges.issue(&public(id as u8 + 10), &c.fleet, "net", now, &key(1)).unwrap().nonce;
        let mut r = ClientRequest {
            subject: public(id as u8 + 10),
            nonce,
            expires: now + 30,
            operation: "box-release".into(),
            payload: serde_json::to_string(&InstalledRelease { signed: release.clone(), contracts: contracts.clone() }).unwrap(),
            signature: String::new(),
        };
        r.signature = hex::encode(key(id as u8 + 10).sign(&r.bytes(&c.fleet).unwrap()).to_bytes());
        e.box_release(&deployment, &r, now, &key(1))
    };
    let old = signed_release(&signer, 1, &["one", "two"], &contracts);
    let new = signed_release(&signer, 2, &["one", "two"], &contracts);
    send(&mut e, 1, &new, 102).unwrap();
    // the other box's older release is still its own current one
    send(&mut e, 2, &old, 102).unwrap();
    assert_eq!(e.state.nodes[&1].release_counter, 2);
    assert_eq!(e.state.nodes[&2].release_counter, 1);
    assert_eq!(e.state.nodes[&2].installed.len(), 1);
    // but never back below what it already ran
    assert!(send(&mut e, 1, &old, 103).is_err());
    // a release that does not name the box is refused
    assert!(send(&mut e, 2, &signed_release(&signer, 3, &["one"], &contracts), 103).is_err());
    // a stranger's key is not a box of this fleet
    let nonce = e.challenges.issue(&public(50), &c.fleet, "net", 104, &key(1)).unwrap().nonce;
    let mut r = ClientRequest {
        subject: public(50),
        nonce,
        expires: 130,
        operation: "box-release".into(),
        payload: serde_json::to_string(&InstalledRelease { signed: old.clone(), contracts: contracts.clone() }).unwrap(),
        signature: String::new(),
    };
    r.signature = hex::encode(key(50).sign(&r.bytes(&c.fleet).unwrap()).to_bytes());
    assert!(e.box_release(&deployment, &r, 104, &key(1)).is_err());
    // both boxes report: public git goes on them, once the names log is fresh
    e.state.authority_until = 10_000;
    for id in [1, 2] {
        e.state.nodes.get_mut(&id).unwrap().seen = 105;
    }
    e.reconcile(105).unwrap();
    let placed: Vec<_> = e
        .state
        .assignments
        .values()
        .filter(|a| a.service == GIT_SERVICE && a.desired)
        .map(|a| a.box_id)
        .collect();
    assert_eq!(placed.len(), 2, "{placed:?}");
    // the durable form keeps the names and the boxes' own releases
    let mut store = Memory::default();
    durable::save(&mut store, &e).unwrap();
    let back = durable::load(&store).unwrap().unwrap();
    assert_eq!(back.state.nodes[&2].name, "two");
}

fn pinned_fleet() -> (
    Engine,
    Config,
    commonty_control_worker::deployment::Deployment,
    ssh_key::PrivateKey,
) {
    use commonty_control_worker::deployment::{Deployment, Pin};
    let (_, c) = setup();
    let signer = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let pin = |id: u64, name: &str| Pin {
        node: Node {
            id,
            epoch: 1,
            key: public(id as u8 + 10),
            name: name.into(),
            endpoint: None,
            origins: BTreeMap::new(),
            legacy_home: Default::default(),
            architecture: "x86_64".into(),
            capabilities: vec![],
            capacity: resources(1000),
            headroom: resources(100),
            installed: BTreeMap::new(),
            release: String::new(),
            release_counter: 0,
            lifecycle: Lifecycle::Active,
            sequence: 0,
            seen: 0,
            admission_backoff: 0, observed: Default::default(), report_minute: 0, reports: 0,
        },
        origins: BTreeMap::new(),
        release_box: String::new(),
    };
    let deployment = Deployment {
        control: c.clone(),
        box_domain: None,
        release_keys: vec![signer.public_key().to_openssh().unwrap()],
        provenance: None,
        admin_keys: vec![],
        pins: vec![pin(1, "one"), pin(2, "two")],
        resources: vec![],
        sites: BTreeMap::new(),
        tunnels: None, compute: Default::default(),
        installed: BTreeMap::new(),
    };
    let e = deployment.initialize(100).unwrap();
    (e, c, deployment, signer)
}
fn send_release(
    e: &mut Engine,
    c: &Config,
    deployment: &commonty_control_worker::deployment::Deployment,
    id: u64,
    release: &commonty_control_worker::releases::SignedRelease,
    contracts: &str,
    now: u64,
) -> Result<commonty_control_worker::wire::Envelope, String> {
    let subject = public(id as u8 + 10);
    let nonce = e.challenges.issue(&subject, &c.fleet, "net", now, &key(1)).unwrap().nonce;
    let mut r = ClientRequest {
        subject,
        nonce,
        expires: now + 30,
        operation: "box-release".into(),
        payload: serde_json::to_string(&commonty_control_worker::deployment::InstalledRelease {
            signed: release.clone(),
            contracts: contracts.into(),
        })
        .unwrap(),
        signature: String::new(),
    };
    r.signature = hex::encode(key(id as u8 + 10).sign(&r.bytes(&c.fleet).unwrap()).to_bytes());
    e.box_release(deployment, &r, now, &key(1))
}

#[test]
fn a_box_on_an_older_release_never_moves_the_fleets_contract_back() {
    let (mut e, c, d, signer) = pinned_fleet();
    let old_contracts = serde_json::to_string(&vec![contract(1)]).unwrap();
    let mut newer = contract(1);
    newer.scaling.maximum = 5;
    let new_contracts = serde_json::to_string(&vec![newer]).unwrap();
    let new = signed_release(&signer, 2, &["one", "two"], &new_contracts);
    let old = signed_release(&signer, 1, &["one", "two"], &old_contracts);
    send_release(&mut e, &c, &d, 1, &new, &new_contracts, 101).unwrap();
    let current = e.state.services[&GIT_SERVICE].digest.clone();
    // box two still runs the older release: recorded as its own, nothing more
    send_release(&mut e, &c, &d, 2, &old, &old_contracts, 102).unwrap();
    assert_eq!(e.state.services[&GIT_SERVICE].digest, current);
    assert_eq!(e.state.services[&GIT_SERVICE].release_counter, 2);
    assert_eq!(e.state.services[&GIT_SERVICE].contract.scaling.maximum, 5);
    assert_ne!(e.state.nodes[&2].installed[&GIT_SERVICE], current);
    // so it gets no git until it takes the current release
    e.state.authority_until = 10_000;
    for id in [1, 2] {
        e.state.nodes.get_mut(&id).unwrap().seen = 103;
    }
    e.reconcile(103).unwrap();
    assert!(e.state.assignments.values().filter(|a| a.desired).all(|a| a.box_id == 1));
    send_release(&mut e, &c, &d, 2, &new, &new_contracts, 104).unwrap();
    assert_eq!(e.state.nodes[&2].installed[&GIT_SERVICE], current);
}

#[test]
fn a_box_taken_out_is_never_pinned_back_and_cannot_send_a_release() {
    let (mut e, c, mut d, signer) = pinned_fleet();
    let contracts = serde_json::to_string(&vec![contract(1)]).unwrap();
    let release = signed_release(&signer, 1, &["one", "two"], &contracts);
    send_release(&mut e, &c, &d, 2, &release, &contracts, 101).unwrap();
    // box two is revoked: no release is taken from it
    let revision = e.state.authority_revision + 1;
    e.state.exclude(2, 1, revision, Lifecycle::Revoked).unwrap();
    assert!(send_release(&mut e, &c, &d, 2, &release, &contracts, 102).is_err());
    // the same pin, and one at a higher epoch, never bring it back
    assert!(!d.pin(&mut e, 103).unwrap());
    d.pins[1].node.epoch = 2;
    assert!(!d.pin(&mut e, 104).unwrap());
    assert_ne!(e.state.nodes[&2].lifecycle, Lifecycle::Active);
    // not even once it has been forgotten, after a durable round trip
    e.tombstone();
    e.state.nodes.remove(&2);
    let mut store = Memory::default();
    durable::save(&mut store, &e).unwrap();
    let mut back = durable::load(&store).unwrap().unwrap();
    assert!(!d.pin(&mut back, 105).unwrap());
    assert!(!back.state.nodes.contains_key(&2));
    assert!(send_release(&mut back, &c, &d, 2, &release, &contracts, 106).is_err());
    // the other box is untouched
    send_release(&mut back, &c, &d, 1, &release, &contracts, 106).unwrap();
}

#[test]
fn a_box_whose_clock_is_a_little_behind_still_takes_the_controllers_reply() {
    let (mut e, c) = setup();
    let r = request(&c, &hash(150), "challenge", "null".into(), 1000);
    let reply = e.client(&c, &r, accounts(), "home", 1000, &key(1)).unwrap();
    // the box's clock runs from a few seconds behind to well ahead
    for box_now in [995, 999, 1000, 1001, 1080] {
        reply.verify(&public(1), &c.fleet, &r.subject, box_now).unwrap();
    }
    // a reply claiming to stand far longer than any reply does is refused
    let mut long = reply.clone();
    long.expires = 1000 + 600;
    assert!(long.verify(&public(1), &c.fleet, &r.subject, 1000).is_err());
}

#[test]
fn a_pinned_box_added_to_an_account_keeps_its_pinned_origins_and_others_get_one_label_names() {
    use commonty_control_worker::{
        deployment::InstalledRelease,
        enrollment::{box_host, Metadata, Registration},
    };
    // one label under the domain, from the key: the domain's certificate covers it
    assert_eq!(box_host(&public(11), "commonty.org").unwrap(), format!("box-{}.commonty.org", &public(11)[..20]));
    assert!(box_host("not a key", "commonty.org").is_err());
    assert!(box_host(&public(11), "x/y").is_err());
    let (mut e, c, mut d, signer) = pinned_fleet();
    d.pins[0].origins = BTreeMap::from([(1, "https://git-one.example.test".to_string())]);
    d.box_domain = Some("example.test".into());
    let mut fresh = d.initialize(100).unwrap();
    std::mem::swap(&mut e, &mut fresh);
    assert!(e.pinned.contains(&public(11)));
    let contracts = serde_json::to_string(&vec![contract(1)]).unwrap();
    let release = signed_release(&signer, 1, &["one", "two"], &contracts);
    // the owner adds the pinned box by its code: it is joined now
    e.fleet.boxes.insert(public(11), commonty_control_worker::fleet::Joined {
        owner_key: public(60),
        record_digest: hash(61),
        owner_tag: hash(62),
        sealed: vec![],
        sealed_for: vec![],
        lifecycle: commonty_control_worker::fleet::Lifecycle::Active,
        joined_at: 100,
        names_count: 1,
        left_at: 0,
        to_box: None,
    });
    let register = |e: &mut Engine, d: &commonty_control_worker::deployment::Deployment, endpoint: String, now: u64| {
        let m = Metadata {
            id: 1,
            key: public(11),
            epoch: 1,
            box_name: "one".into(),
            endpoint,
            architecture: "x86_64".into(),
            capabilities: vec![],
            capacity: resources(1000),
            headroom: resources(100),
            release_descriptor: digest(release.message.as_bytes()),
        };
        let nonce = e.challenges.issue(&public(11), &c.fleet, "net", now, &key(1)).unwrap().nonce;
        let mut r = ClientRequest {
            subject: public(11),
            nonce,
            expires: now + 30,
            operation: "box-register".into(),
            payload: serde_json::to_string(&Registration {
                metadata: m,
                release: Some(InstalledRelease { signed: release.clone(), contracts: contracts.clone() }),
            })
            .unwrap(),
            signature: String::new(),
        };
        r.signature = hex::encode(key(11).sign(&r.bytes(&c.fleet).unwrap()).to_bytes());
        e.register(d, &r, now, &key(1))
    };
    register(&mut e, &d, String::new(), 101).unwrap();
    assert_eq!(e.state.nodes[&1].origins[&1], "https://git-one.example.test");
    // a joined box that is not pinned must use its own one-label name
    d.pins.remove(0);
    e.pinned.clear();
    assert!(register(&mut e, &d, "https://elsewhere.example.test".into(), 102).is_err());
    let own = format!("https://{}", box_host(&public(11), "example.test").unwrap());
    register(&mut e, &d, own.clone(), 103).unwrap();
    assert_eq!(e.state.nodes[&1].origins[&1], own);
}

// The requirement model (control-plane.md, Requirement model): what a job or
// a service needs of a box, met only by boxes that have it, devices and the
// Windows slot reserved whole, entitlements an account's own.
fn submit_needs(e: &mut Engine, c: &Config, id: u8, needs: Vec<Requirement>, now: u64) -> Result<JobSubmission, String> {
    let nonce = challenge(e, c, now);
    let mut needs = needs;
    needs.sort();
    let s = JobSubmission {
        id: hash(id),
        service: 4,
        manifest: hash(20),
        architecture: None,
        capabilities: vec![],
        requirements: resources(100),
        effect: EffectClass::Pure,
        account: acc().2.clone(),
        minutes: 10,
        needs,
    };
    let r = request(c, &nonce, "submit", serde_json::to_string(&s).unwrap(), now);
    e.client(c, &r, accounts(), "home", now, &key(1))?;
    Ok(s)
}
fn job_box(e: &Engine, id: u8) -> Option<u64> {
    e.state.jobs[&hash(id)].assignment.map(|a| e.state.assignments[&a].box_id)
}
fn observe(e: &mut Engine, id: u64, o: Observed) {
    e.state.observe(id, o).unwrap();
}

#[test]
fn a_job_needing_kvm_or_a_gpu_goes_only_where_the_box_has_it_and_waits_saying_why() {
    let (mut e, c) = setup();
    submit_needs(&mut e, &c, 1, vec![Requirement::Capability("kvm".into())], 100).unwrap();
    assert_eq!(job_box(&e, 1), None);
    assert_eq!(e.state.jobs[&hash(1)].queued_reason, "needs kvm");
    observe(&mut e, 3, Observed { kvm: true, ..Default::default() });
    e.reconcile(100).unwrap();
    assert_eq!(job_box(&e, 1), Some(3));
    // the GPU vendor too
    submit_needs(&mut e, &c, 2, vec![Requirement::Capability("gpu:nvidia".into())], 100).unwrap();
    observe(&mut e, 2, Observed { gpus: vec!["amd".into()], ..Default::default() });
    e.reconcile(100).unwrap();
    assert_eq!(job_box(&e, 2), None);
    observe(&mut e, 1, Observed { gpus: vec!["nvidia".into()], ..Default::default() });
    e.reconcile(100).unwrap();
    assert_eq!(job_box(&e, 2), Some(1));
}

#[test]
fn observations_name_only_hardware_never_software_or_grants() {
    // a box cannot report its way into software its release does not carry
    let o = Observed { kvm: true, gpus: vec!["nvidia".into()], msdm: true, ..Default::default() };
    assert!(o.capabilities().iter().all(|c| c == "kvm" || c == "windows-licence" || c.starts_with("gpu")));
    assert!(Observed { gpus: vec!["ci-image:abc".into()], ..Default::default() }.validate().is_err());
    assert!(Observed { android: vec!["serial".into()], ..Default::default() }.validate().is_err());
    assert!(Observed { windows_edition: Some(Edition::Pro), ..Default::default() }.validate().is_err());
    // and a service contract may not ask for a secret or an entitlement
    let mut c = contract(1);
    c.requirements = vec![Requirement::Credential(hash(5))];
    assert!(c.validate().is_err());
    c.requirements = vec![Requirement::Capability("kvm".into())];
    c.validate().unwrap();
}

#[test]
fn one_phone_runs_one_job_and_comes_free_on_its_boxs_stop() {
    let (mut e, c) = setup();
    let phone = hash(77);
    observe(&mut e, 2, Observed { android: vec![phone.clone()], ..Default::default() });
    submit_needs(&mut e, &c, 1, vec![Requirement::Device(DeviceKind::AndroidPhone)], 100).unwrap();
    submit_needs(&mut e, &c, 2, vec![Requirement::Device(DeviceKind::AndroidPhone)], 100).unwrap();
    assert_eq!(job_box(&e, 1), Some(2));
    assert_eq!(job_box(&e, 2), None);
    assert_eq!(e.state.jobs[&hash(2)].queued_reason, "needs an attached phone that is free");
    let id = e.state.jobs[&hash(1)].assignment.unwrap();
    let device = device_resource(&e.state.nodes[&2].key, &phone);
    assert!(e.state.assignments[&id].resources.named.iter().any(|u| u.id == device));
    // canceled and stopped by its box: the phone is free for the next job
    e.state.cancel_job(&hash(1)).unwrap();
    e.state.stopped(2, 1, id).unwrap();
    e.reconcile(100).unwrap();
    assert_eq!(job_box(&e, 2), Some(2));
    // unplugged while held, it stays held; once free it goes
    observe(&mut e, 2, Observed::default());
    assert!(e.state.resources.contains_key(&device));
}

#[test]
fn windows_needs_the_accounts_licence_the_boxs_edition_and_its_one_slot() {
    let (mut e, c) = setup();
    // the member confirms a Pro licence
    let nonce = challenge(&mut e, &c, 100);
    let mut att = commonty_control_worker::entitlement::Attestation {
        account: acc().2.clone(), kind: "windows".into(), edition: Edition::Pro, at: 100, device: public(3), signature: String::new(),
    };
    att.signature = hex::encode(key(3).sign(&att.bytes(&c.fleet)).to_bytes());
    let a = serde_json::to_string(&att).unwrap();
    let r = request(&c, &nonce, "entitlement", a, 100);
    let reference: String = serde_json::from_str(&e.client(&c, &r, accounts(), "home", 100, &key(1)).unwrap().payload).unwrap();
    let win = vec![Requirement::Entitlement(reference.clone())];
    // a reference that is not the account's is refused at submission
    assert!(submit_needs(&mut e, &c, 9, vec![Requirement::Entitlement(hash(9))], 100).is_err());
    submit_needs(&mut e, &c, 1, win.clone(), 100).unwrap();
    assert_eq!(e.state.jobs[&hash(1)].queued_reason, "needs a box with its own Windows licence");
    // a licensed box whose edition is not known yet, then an Enterprise one
    observe(&mut e, 1, Observed { msdm: true, ..Default::default() });
    observe(&mut e, 2, Observed { msdm: true, windows_edition: Some(Edition::Enterprise), ..Default::default() });
    e.reconcile(100).unwrap();
    assert_eq!(job_box(&e, 1), None);
    // box 3: Pro, as the member's
    observe(&mut e, 3, Observed { msdm: true, windows_edition: Some(Edition::Pro), ..Default::default() });
    e.reconcile(100).unwrap();
    assert_eq!(job_box(&e, 1), Some(3));
    // a second Windows job waits for box 3's one slot
    submit_needs(&mut e, &c, 2, win, 100).unwrap();
    assert_eq!(job_box(&e, 2), None);
    assert_eq!(e.state.jobs[&hash(2)].queued_reason, "the box's one Windows slot is in use");
}

#[test]
fn a_service_with_a_requirement_is_placed_only_on_boxes_meeting_it() {
    let (mut e, _) = setup();
    e.state.assignments.clear();
    let s = e.state.services.get_mut(&1).unwrap();
    s.contract.requirements = vec![Requirement::Capability("kvm".into())];
    e.reconcile(100).unwrap();
    assert!(e.state.assignments.values().all(|a| a.service != 1));
    assert!(e.state.queued[&1].contains("needs kvm"), "{}", e.state.queued[&1]);
    observe(&mut e, 2, Observed { kvm: true, ..Default::default() });
    e.reconcile(100).unwrap();
    let on: Vec<u64> = e.state.assignments.values().filter(|a| a.service == 1 && a.desired).map(|a| a.box_id).collect();
    assert_eq!(on, vec![2]);
}


// A job cannot reach another member's phone (or a box's Windows slot) by
// naming its resource: observed resources come only from typed needs, and a
// named resource needs its grant.
#[test]
fn naming_another_members_phone_gets_no_placement() {
    let (mut e, c) = setup();
    let phone = hash(78);
    observe(&mut e, 2, Observed { android: vec![phone.clone()], ..Default::default() });
    let device = device_resource(&e.state.nodes[&2].key, &phone);
    let named = |grant: Option<String>| {
        let mut r = resources(100);
        r.named = vec![ResourceUse { id: device.clone(), units: 1, grant }];
        r
    };
    for (id, grant) in [(1u8, None), (2u8, Some(hash(66)))] {
        let nonce = challenge(&mut e, &c, 100);
        let s = JobSubmission {
            id: hash(id), service: 4, manifest: hash(20), architecture: None, capabilities: vec![],
            requirements: named(grant), effect: EffectClass::Pure, account: acc().2.clone(), minutes: 10, needs: vec![],
        };
        let r = request(&c, &nonce, "submit", serde_json::to_string(&s).unwrap(), 100);
        assert!(e.client(&c, &r, accounts(), "home", 100, &key(1)).is_err());
        assert!(!e.state.jobs.contains_key(&hash(id)));
    }
    // and a job already queued with a forged grant is never placed on it
    let s = JobSubmission {
        id: hash(3), service: 4, manifest: hash(20), architecture: None, capabilities: vec![],
        requirements: named(Some(hash(66))), effect: EffectClass::Pure, account: acc().2.clone(), minutes: 10, needs: vec![],
    };
    let scope = commonty_control_worker::scheduler::JobScope {
        submission: s.scope_digest().unwrap(), targets: e.state.nodes.values().map(|n| (n.id, n.epoch)).collect(),
        target_grants: Default::default(), expires: 1000, resource_targets: Default::default(), budget_minutes: 10,
        grants: vec![], effect: EffectClass::Pure, result_key: public(3), account: acc().2.clone(),
    };
    assert!(e.state.admit_job(s, scope, 100).is_err());
    assert!(e.state.assignments.values().all(|a| a.resources.named.iter().all(|u| u.id != device)));
}

// The mail fetchers: a replicated service, two copies on different homes,
// placed by the boxes since docs/design/addresses.md
fn with_mail(e: &mut Engine) {
    let mut c = contract(1);
    c.id = 3;
    c.adapter = Adapter::SealedMail;
    c.mode = Mode::Replicated;
    c.data = DataClass::Sealed;
    c.verifier = OutputVerifier::DurableMailReceipt;
    c.scaling = Scaling { minimum: 1, maximum: 4, demand_per_instance: 0, trusted_ingress: false };
    c.effect = EffectClass::Idempotent;
    c.required_features = vec![];
    c.validate().unwrap();
    e.state.services.insert(3, Service {
        contract: c, digest: hash(3), release: hash(9), release_counter: 1, desired: 2, demand: 0,
        window_start: 100, window_count: 0, low_since: None, paused: false, bounds: None,
    });
    for n in e.state.nodes.values_mut() {
        n.installed.insert(3, hash(3));
    }
}
fn mail_on(e: &Engine) -> Vec<u64> {
    e.state.assignments.values().filter(|a| a.service == 3 && a.desired).map(|a| a.box_id).collect()
}

// a service that runs more than once is placed by the boxes, across homes
// (docs/design/addresses.md, Copies across homes): once every box's release
// does that, the controller holds no assignment of it, lets go of what it
// placed before, and keeps nothing that says where its copies are
#[test]
fn replicated_services_are_placed_by_the_boxes_never_the_controller() {
    let (mut e, _) = setup();
    with_mail(&mut e);
    for n in e.state.nodes.values_mut() {
        n.capabilities = vec![PLACES_COPIES.into()];
    }
    e.reconcile(100).unwrap();
    assert!(mail_on(&e).is_empty());
    assert!(e.state.assignments.values().all(|a| !a.desired || a.service != 3));
    assert!(!e.state.queued.contains_key(&3));
    // one placed before (by an older controller) is let go
    let mut old = e.state.assignments.values().find(|a| a.desired).unwrap().clone();
    old.id = 999;
    old.service = 3;
    e.state.assignments.insert(999, old);
    assert_eq!(mail_on(&e).len(), 1);
    e.reconcile(101).unwrap();
    assert!(mail_on(&e).is_empty());
    let saved = serde_json::to_string(&e.state).unwrap();
    assert!(!saved.replace("\"home\":\"\"", "").contains("\"home\""), "a home in the controller's state");
}

// Mixed releases (docs/design/addresses.md, Mixed releases): boxes change release one at a
// time, in any order, forward and back, and the controller is updated before
// any of them. A box of 0.46 runs the mail fetcher only where a plan says,
// so at every step two of those (or the one there is) must be placed, a
// placement that stands must not move because another box changed, and
// nothing is placed on a box that places its own.
#[test]
fn no_order_of_updates_and_rollbacks_loses_a_placement() {
    // every order of six changes over three boxes, each a flip of one box
    for order in 0..3u32.pow(6) {
        let (mut e, _) = setup();
        with_mail(&mut e);
        e.reconcile(100).unwrap();
        assert_eq!(mail_on(&e).len(), 2);
        let mut left = order;
        for step in 0..6 {
            let id = u64::from(left % 3) + 1;
            left /= 3;
            let before = mail_on(&e);
            let node = e.state.nodes.get_mut(&id).unwrap();
            if node.places_copies() {
                node.capabilities.clear();
            } else {
                node.capabilities = vec![PLACES_COPIES.into()];
            }
            let now = 101 + step;
            e.reconcile(now).unwrap();
            // the stopped one says so, as its agent does
            let stopping: Vec<(u64, u64)> = e.state.assignments.values().filter(|a| a.service == 3 && !a.desired).map(|a| (a.box_id, a.id)).collect();
            for (b, a) in stopping {
                e.state.stopped(b, 1, a).unwrap();
            }
            e.reconcile(now).unwrap();
            let on = mail_on(&e);
            let old: Vec<u64> = e.state.nodes.values().filter(|n| !n.places_copies()).map(|n| n.id).collect();
            assert!(on.iter().all(|b| old.contains(b)), "order {order} step {step}: placed on a box that places its own");
            assert_eq!(on.len(), old.len().min(2), "order {order} step {step}: {on:?} of {old:?}");
            for b in before.iter().filter(|b| **b != id) {
                assert!(on.contains(b), "order {order} step {step}: box {b} lost its placement to box {id}'s change");
            }
            e.state.check_invariants().unwrap();
        }
    }
}

// boxes of 0.46: two fetchers, moved when a box is lost, one on a lone box
#[test]
fn mail_on_older_boxes_runs_twice_and_moves_when_a_box_is_lost() {
    let (mut e, _) = setup();
    with_mail(&mut e);
    e.reconcile(100).unwrap();
    let on = mail_on(&e);
    assert_eq!(on.len(), 2);
    let gone = on[0];
    for n in e.state.nodes.values_mut() {
        n.seen = if n.id == gone { 1 } else { 400 };
    }
    e.reconcile(400).unwrap();
    let on = mail_on(&e);
    assert!(on.len() == 2 && !on.contains(&gone), "{on:?}");
    let (mut e, _) = setup();
    with_mail(&mut e);
    e.state.nodes.retain(|id, _| *id == 1);
    e.state.assignments.clear();
    e.reconcile(100).unwrap();
    assert_eq!(mail_on(&e), vec![1]);
    assert!(e.state.queued.contains_key(&3), "one of two is said");
}

// What lets go of a placement is the box's own signed release and nothing
// else: a silent box, a box whose release is merely newer, and the other
// box's word all leave it. A signed release without the capability, a
// rollback, brings it back.
#[test]
fn a_placement_is_let_go_only_on_the_boxs_own_signed_word_and_comes_back() {
    let (mut e, c, d, signer) = pinned_fleet();
    let mut mail = contract(1);
    mail.id = 3;
    mail.adapter = Adapter::SealedMail;
    mail.mode = Mode::Replicated;
    mail.data = DataClass::Sealed;
    mail.verifier = OutputVerifier::DurableMailReceipt;
    mail.scaling = Scaling { minimum: 1, maximum: 4, demand_per_instance: 0, trusted_ingress: false };
    mail.effect = EffectClass::Idempotent;
    let contracts = serde_json::to_string(&vec![mail]).unwrap();
    let release = |counter: u64, own: bool| {
        let caps: Vec<&str> = if own { vec![PLACES_COPIES] } else { vec![] };
        let system = serde_json::json!({"system":"/nix/store/test-system","closure":hash(counter as u8),"service_contracts":digest(contracts.as_bytes()),"update_state_protocol":2,"release_signers":hash(70),"control_capabilities":caps,"control_architecture":"x86_64"});
        let message = serde_json::to_string(&serde_json::json!({"counter":counter,"created":90,"boxes":{"one":system,"two":system}})).unwrap();
        let signature = ssh_key::SshSig::sign(&signer, "commonty-release", ssh_key::HashAlg::Sha512, message.as_bytes()).unwrap().to_pem(ssh_key::LineEnding::LF).unwrap();
        commonty_control_worker::releases::SignedRelease { message, signature, provenance: None }
    };
    let seen = |e: &mut Engine, now: u64| {
        for n in e.state.nodes.values_mut() {
            n.seen = now;
        }
        e.state.authority_until = now + 1000;
    };
    // a box that changes release stops what the last one ran, says so in its
    // next report and is placed anew, as before
    let settle = |e: &mut Engine, now: u64| {
        let stopping: Vec<(u64, u64)> = e.state.assignments.values().filter(|a| !a.desired).map(|a| (a.box_id, a.id)).collect();
        for (b, a) in stopping {
            e.state.stopped(b, 1, a).unwrap();
        }
        seen(e, now);
        e.reconcile(now).unwrap();
        let mut on = mail_on(e);
        on.sort();
        on
    };
    seen(&mut e, 101);
    send_release(&mut e, &c, &d, 1, &release(1, false), &contracts, 101).unwrap();
    send_release(&mut e, &c, &d, 2, &release(1, false), &contracts, 101).unwrap();
    assert_eq!(mail_on(&e), vec![1, 2]);
    // a newer release that says nothing of it changes nothing
    send_release(&mut e, &c, &d, 2, &release(2, false), &contracts, 102).unwrap();
    assert_eq!(settle(&mut e, 102), vec![1, 2]);
    // box one takes the release that does: its own goes, box two's stays
    send_release(&mut e, &c, &d, 1, &release(3, true), &contracts, 103).unwrap();
    assert_eq!(settle(&mut e, 103), vec![2]);
    // rolled back (a release forward in number, back in what it runs)
    send_release(&mut e, &c, &d, 1, &release(4, false), &contracts, 104).unwrap();
    assert_eq!(settle(&mut e, 104), vec![1, 2], "the box that went back is placed again");
}

// There must be a way back when this controller turns out broken: the state it
// writes opens in the one before it. This writes one with boxes of both
// kinds, a placement on each of 0.46's, a job and a home older state had; the
// file beside opens.rs holds it to the byte, and the released controller is
// built with both and run on it (tests/default.nix, control-way-back). WAY_BACK=write writes it anew
#[test]
fn a_state_written_now_opens_in_the_controller_before() {
    let (mut e, c) = setup();
    with_mail(&mut e);
    e.state.nodes.get_mut(&3).unwrap().capabilities = vec![PLACES_COPIES.into()];
    e.reconcile(100).unwrap();
    assert_eq!(mail_on(&e).len(), 2);
    submit(&mut e, &c, 33, 100);
    // a game server on its way to another box, which the one before never heard of
    let place = |id: u64| commonty_control_worker::compute::Candidate {
        id,
        key: hex::encode([id as u8; 32]),
        name: format!("box{id}"),
        active: true,
        ours: true,
        genuine: false,
        capabilities: ["compute", "games-move", "compute-cpu:16000", "compute-memory:65536"].map(String::from).to_vec(),
        kvm: true,
        images: vec!["games".into()],
        jobs: Default::default(),
    };
    let ssh = vec!["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri".to_string()];
    let ask = serde_json::from_value(serde_json::json!({ "id": "0123456789abcdef", "name": "craft", "game": "minecraft", "cpuMillis": 1000, "memory": 2u64 << 30, "disk": 16u64 << 30, "where": "any", "sshKeys": ssh })).unwrap();
    e.compute.create_game(&[1; 32], "ann", &ask, &place(1), 100).unwrap();
    while let Some(seq) = e.compute.boxes["1"].waiting.first().map(|w| w.seq) {
        e.compute.outcomes(1, &[commonty_control_worker::compute::Done { seq, error: None, unknown: false }]).unwrap();
    }
    e.compute.move_game(&[1; 32], "ann", "0123456789abcdef", &ssh, &[place(1), place(2)], &Default::default(), 100).unwrap();
    let mut store = Memory::default();
    durable::save(&mut store, &e).unwrap();
    // a home that older state had is not carried on
    let node = store.records.values().find(|r| r.contains("\"home\":\"\"")).expect("no box has the field").clone();
    assert!(store.records.values().all(|r| !r.contains("\"home\"") || r.contains("\"home\":\"\"")));
    let with: Node = serde_json::from_str(&node.replace("\"home\":\"\"", "\"home\":\"house of ann\"")).unwrap();
    assert!(!serde_json::to_string(&with).unwrap().contains("house"));
    let now = serde_json::to_string_pretty(&serde_json::json!({ "root": store.root, "records": store.records })).unwrap() + "\n";
    if std::env::var("WAY_BACK").as_deref() == Ok("write") {
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/way-back/state.json"), &now).unwrap();
        return;
    }
    assert_eq!(include_str!("way-back/state.json"), now, "the state changed: WAY_BACK=write, and control-way-back must still pass");
}

// Where a public site is sent while both kinds run: to a box of 0.46 only
// where it is placed and says it runs, to any box that places its own (its
// front door forwards), and a joined box's tunnel follows its release
#[test]
fn a_public_site_is_sent_to_both_kinds_of_box() {
    use commonty_control_worker::enrollment::tunnel_port;
    let (mut e, _) = setup();
    e.state.services.get_mut(&1).unwrap().contract.mode = Mode::Replicated;
    for n in e.state.nodes.values_mut() {
        n.origins.insert(1, format!("https://box{}.example.test", n.id));
    }
    e.reconcile(100).unwrap();
    let placed: Vec<u64> = e.state.assignments.values().filter(|a| a.service == 1 && a.desired).map(|a| a.box_id).collect();
    assert_eq!(placed.len(), 2);
    let on = |e: &Engine| e.fronts(1).into_iter().map(|(b, a, _)| (b, a.is_some())).collect::<Vec<_>>();
    assert!(on(&e).is_empty(), "nothing runs yet");
    for a in e.state.assignments.values_mut().filter(|a| a.service == 1) {
        a.applied = true;
    }
    assert_eq!(on(&e), placed.iter().map(|b| (*b, true)).collect::<Vec<_>>());
    let newer = placed[0];
    assert_eq!(tunnel_port(&e, &e.state.nodes[&newer].key.clone()), 7490);
    e.state.nodes.get_mut(&newer).unwrap().capabilities = vec![PLACES_COPIES.into()];
    e.reconcile(101).unwrap();
    assert_eq!(tunnel_port(&e, &e.state.nodes[&newer].key.clone()), 7495);
    let now = on(&e);
    assert!(now.contains(&(newer, false)) && now.contains(&(placed[1], true)), "{now:?}");
    // a box taken out is no front door of either kind
    e.state.nodes.get_mut(&newer).unwrap().lifecycle = Lifecycle::Revoked;
    assert!(on(&e).iter().all(|(b, _)| *b != newer));
}

// ---- Checks required before relying on it (control-plane.md): hostile
// boxes, partitions, outages, replacement, storms and budgets ----

fn envelope(c: &Config, sender: u64, signer: u8, sequence: u64, now: u64, report: &commonty_control_worker::engine::Report) -> commonty_control_worker::wire::Envelope {
    commonty_control_worker::wire::Envelope {
        fleet: c.fleet.clone(),
        audience: "control-v2".into(),
        sender,
        epoch: 1,
        sequence,
        expires: now + 90,
        operation: "report-v2".into(),
        payload: serde_json::to_string(report).unwrap(),
        signature: String::new(),
    }
    .sign(&key(signer))
    .unwrap()
}
fn quiet() -> commonty_control_worker::engine::Report {
    commonty_control_worker::engine::Report::default()
}

#[test]
fn a_box_flooding_reports_is_refused_for_the_minute_and_no_other_is_slowed() {
    let (mut e, c) = setup();
    let t = 600;
    for n in 1..=commonty_control_worker::engine::REPORTS_PER_MINUTE {
        e.report(&c, &envelope(&c, 1, 11, n, t, &quiet()), t, &key(1)).unwrap();
    }
    let over = e.report(&c, &envelope(&c, 1, 11, 100, t, &quiet()), t, &key(1)).unwrap_err();
    assert!(over.starts_with("refused 429 report-budget"), "{over}");
    // box 2 is untouched, and box 1 is heard again the next minute
    e.report(&c, &envelope(&c, 2, 12, 1, t, &quiet()), t, &key(1)).unwrap();
    e.report(&c, &envelope(&c, 1, 11, 101, t + 60, &quiet()), t + 60, &key(1)).unwrap();
}

#[test]
fn reports_replayed_altered_or_sent_as_another_box_are_refused() {
    let (mut e, c) = setup();
    let first = envelope(&c, 1, 11, 5, 100, &quiet());
    let reply = e.report(&c, &first, 100, &key(1)).unwrap();
    // the same bytes again: the recorded reply, nothing new
    let generation = e.state.generation;
    assert_eq!(e.report(&c, &first, 100, &key(1)).unwrap(), reply);
    assert_eq!(e.state.generation, generation);
    // an older or equal sequence with other content: refused (command replay)
    let mut other = quiet();
    other.pressure = true;
    assert!(e.report(&c, &envelope(&c, 1, 11, 5, 100, &other), 100, &key(1)).is_err());
    assert!(e.report(&c, &envelope(&c, 1, 11, 4, 100, &other), 100, &key(1)).is_err());
    // altered after signing (response tampering on the way): refused
    let mut altered = envelope(&c, 1, 11, 6, 100, &quiet());
    altered.payload = serde_json::to_string(&other).unwrap();
    assert!(e.report(&c, &altered, 100, &key(1)).is_err());
    // box 1's key (copied credential) speaking as box 2: refused
    assert!(e.report(&c, &envelope(&c, 2, 11, 1, 100, &quiet()), 100, &key(1)).is_err());
    // another incarnation, or another fleet: refused
    let mut old = envelope(&c, 1, 11, 7, 100, &quiet());
    old.epoch = 0;
    let old = old.sign(&key(11)).unwrap();
    assert!(e.report(&c, &old, 100, &key(1)).is_err());
    let mut foreign = envelope(&c, 1, 11, 8, 100, &quiet());
    foreign.fleet = hash(56);
    let foreign = foreign.sign(&key(11)).unwrap();
    assert!(e.report(&c, &foreign, 100, &key(1)).is_err());
    // and no pressure from any of these was taken
    assert_eq!(e.state.nodes[&1].admission_backoff, 0);
}

#[test]
fn a_box_claiming_others_work_or_results_gains_nothing() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 1, 100);
    let id = e.state.jobs[&hash(1)].assignment.unwrap();
    let owner = e.state.assignments[&id].box_id;
    let liar = if owner == 1 { 2 } else { 1 };
    // claims to run another box's assignment (false health): refused
    let mut r = quiet();
    r.applied = vec![id];
    assert!(e.report(&c, &envelope(&c, liar, liar as u8 + 10, 1, 100, &r), 100, &key(1)).is_err());
    assert!(!e.state.assignments[&id].applied);
    // submits a result for it (false result): refused, nothing kept
    let job = e.state.assignments[&id].job.clone().unwrap();
    let mut r = quiet();
    r.candidates = vec![AttemptResult {
        job: job.job.clone(), assignment: id, attempt: job.attempt, generation: job.generation,
        result: hash(1), artifacts: hash(2), verification: vec![], effect_outcome: EffectOutcome::KnownSucceeded,
    }];
    assert!(e.report(&c, &envelope(&c, liar, liar as u8 + 10, 2, 100, &r), 100, &key(1)).is_err());
    assert!(e.state.jobs[&hash(1)].candidate.is_none());
    // claims capabilities its signed release does not name: observations
    // give only fixed hardware names, never software or a trusted label
    let mut r = quiet();
    r.observed = Some(Observed { gpus: vec!["trusted".into()], ..Default::default() });
    assert!(e.report(&c, &envelope(&c, liar, liar as u8 + 10, 3, 100, &r), 100, &key(1)).is_err());
}

#[test]
fn fleet_wide_silence_replaces_nothing_and_one_silent_box_is_replaced() {
    let (mut e, _) = setup();
    e.reconcile(100).unwrap();
    let before: Vec<u64> = e.state.assignments.values().filter(|a| a.desired && a.service == 1).map(|a| a.box_id).collect();
    assert_eq!(before.len(), 3);
    // every box silent (a controller outage, a partition from Cloudflare):
    // nothing is replaced, nothing is stopped
    e.reconcile(1000).unwrap();
    let during: Vec<u64> = e.state.assignments.values().filter(|a| a.desired && a.service == 1).map(|a| a.box_id).collect();
    assert_eq!(during, before);
    // they come back; then one alone goes silent past the window: its
    // instance stops, and the others run on
    for n in e.state.nodes.values_mut() {
        n.seen = 1200;
    }
    e.reconcile(1200).unwrap();
    let lost = before[0];
    for n in e.state.nodes.values_mut() {
        n.seen = if n.id == lost { 1200 } else { 1600 };
    }
    e.reconcile(1600).unwrap();
    let after: Vec<u64> = e.state.assignments.values().filter(|a| a.desired && a.service == 1).map(|a| a.box_id).collect();
    assert_eq!(after.len(), 2);
    assert!(!after.contains(&lost));
}

#[test]
fn a_box_back_after_its_work_was_replaced_is_told_to_stop_it() {
    let (mut e, c) = setup();
    e.reconcile(100).unwrap();
    let old = e.state.assignments.values().find(|a| a.desired && a.service == 1).unwrap().clone();
    for n in e.state.nodes.values_mut() {
        n.seen = if n.id == old.box_id { 1 } else { 400 };
    }
    e.reconcile(400).unwrap();
    assert!(!e.state.assignments[&old.id].desired);
    // it returns, still claiming the old instance (a stale plan it kept)
    let mut r = quiet();
    r.applied = vec![old.id];
    let reply = e.report(&c, &envelope(&c, old.box_id, old.box_id as u8 + 10, 1, 401, &r), 401, &key(1)).unwrap();
    let plan: commonty_control_worker::engine::BoxPlan = serde_json::from_str(&reply.payload).unwrap();
    assert!(plan.stops.contains(&old.id));
    // never more instances than wanted, whatever it claims
    e.reconcile(401).unwrap();
    assert_eq!(e.state.assignments.values().filter(|a| a.desired && a.service == 1).count(), 2);
}

#[test]
fn with_the_names_log_away_running_work_stays_and_nothing_new_is_placed() {
    let (mut e, c) = setup();
    submit(&mut e, &c, 1, 100);
    let running = e.state.jobs[&hash(1)].assignment.unwrap();
    // the authority window lapses (the users Worker unreachable)
    e.state.authority_until = 150;
    // a box that comes meanwhile is given nothing
    let mut fourth = e.state.nodes[&3].clone();
    fourth.id = 4;
    fourth.key = public(40);
    e.state.nodes.insert(4, fourth);
    e.reconcile(200).unwrap();
    assert!(e.state.assignments[&running].desired);
    assert_eq!(e.state.assignments.values().filter(|a| a.desired && a.service == 1).count(), 3);
}

#[test]
fn a_reconnect_storm_of_many_boxes_stays_inside_the_controllers_budget() {
    let (mut e, c) = setup();
    for id in 4..=200u64 {
        let mut n = e.state.nodes[&1].clone();
        n.id = id;
        n.key = public((id % 200) as u8 + 30);
        e.state.nodes.insert(id, n);
    }
    e.reconcile(100).unwrap();
    // every box reconnects at once with a full report
    let start = std::time::Instant::now();
    for id in 1..=200u64 {
        let signer = if id <= 3 { id as u8 + 10 } else { (id % 200) as u8 + 30 };
        if e.state.nodes[&id].key != public(signer) {
            continue;
        }
        e.report(&c, &envelope(&c, id, signer, 1, 100, &quiet()), 100, &key(1)).unwrap();
    }
    let each = start.elapsed() / 200;
    // a Durable Object request gets 30 s of CPU; a storm of 200 reports
    // must not come near it even in a debug build
    assert!(each < std::time::Duration::from_millis(150), "{each:?} a report");
    // an unchanged report afterwards is a heartbeat: it writes nothing
    let a = e.state.assignments.values().filter(|a| a.box_id == 1 && a.desired).map(|a| a.id).collect::<Vec<_>>();
    for id in &a {
        e.state.assignments.get_mut(id).unwrap().applied = true;
    }
    for ev in e.state.outbox.iter_mut() {
        ev.acknowledged = true;
    }
    let mut r = quiet();
    r.applied = a;
    assert!(e.heartbeat_only(1, &serde_json::to_string(&r).unwrap()));
}

// The hosting budget (docs/internal/control-plane.md, Budget): an alarm over
// an idle fleet whose boxes sit on live sockets writes the manifest and no
// box record; written rows do not grow with the fleet.
#[test]
fn an_idle_alarm_writes_no_box_record() {
    let (mut e, _) = setup();
    for id in 4..=100u64 {
        let mut n = e.state.nodes[&1].clone();
        n.id = id;
        n.key = public(id as u8 + 30);
        e.state.nodes.insert(id, n);
    }
    e.reconcile(100).unwrap();
    let mut store = Memory::default();
    durable::save(&mut store, &e).unwrap();
    let stored = durable::load(&store).unwrap().unwrap();
    // thirty seconds on: every socket's attachment says seen now
    let mut next = durable::load(&store).unwrap().unwrap();
    for n in next.state.nodes.values_mut() {
        n.seen = 130;
        n.sequence += 1;
    }
    next.reconcile(130).unwrap();
    let live = next.state.nodes.keys().copied().collect();
    next.persisted_form(Some(&stored), &live);
    let before: std::collections::BTreeSet<String> = store.records.keys().cloned().collect();
    durable::save(&mut store, &next).unwrap();
    let new: Vec<_> = store.records.keys().filter(|k| !before.contains(*k)).collect();
    assert!(new.len() <= 2, "{} new records for an idle alarm", new.len());
    // without it, every box would be a new record
    let mut wasteful = durable::load(&store).unwrap().unwrap();
    for n in wasteful.state.nodes.values_mut() {
        n.seen = 160;
    }
    let before: std::collections::BTreeSet<String> = store.records.keys().cloned().collect();
    durable::save(&mut store, &wasteful).unwrap();
    assert!(store.records.keys().filter(|k| !before.contains(*k)).count() >= 100);
}

// A box just booted may run a little ahead of the controller's clock: its
// request still stands; far ahead, or expired, it does not.
#[test]
fn a_request_from_a_box_slightly_ahead_still_stands() {
    let (_, c) = setup();
    let ahead = |by: u64| request(&c, &hash(160), "challenge", "null".into(), 1000 + by);
    assert!(ahead(0).verify(&c.fleet, 1000).is_ok());
    assert!(ahead(20).verify(&c.fleet, 1000).is_ok());
    assert!(ahead(90).verify(&c.fleet, 1000).is_err());
    assert!(ahead(0).verify(&c.fleet, 1031).is_err());
}

// one request of key(n) under a fresh challenge: the reply's payload
fn ask(e: &mut Engine, c: &Config, n: u8, op: &str, payload: String, now: u64) -> Result<String, String> {
    let sign = |nonce: &str, op: &str, payload: String| {
        let mut r = ClientRequest {
            subject: public(n),
            nonce: nonce.into(),
            expires: now + 30,
            operation: op.into(),
            payload,
            signature: String::new(),
        };
        r.signature = hex::encode(key(n).sign(&r.bytes(&c.fleet).unwrap()).to_bytes());
        r
    };
    let seed = hash((e.challenges.counter + 150) as u8);
    // each from its own network: challenges are capped per source
    let home = format!("net{}", e.challenges.counter);
    let ch = e.client(c, &sign(&seed, "challenge", "null".into()), accounts(), &home, now, &key(1))?;
    let nonce = serde_json::from_str::<Challenge>(&ch.payload).unwrap().nonce;
    e.client(c, &sign(&nonce, op, payload), accounts(), &home, now, &key(1)).map(|r| r.payload)
}

// docs/design/ci.md, Carrying a public job: the subject learns where its job
// was placed and the box's transport record; its notice goes only to that
// box, which takes it although no one claimed it; the box's report is kept
// for the subject
#[test]
fn a_public_job_reaches_the_box_it_was_placed_on_claimed_or_not() {
    use commonty_control_worker::jobs::{JobReport, NamedObject, ObjectRef, PublicNotice};
    let (mut e, c) = setup();
    // before submitting, nothing of it is known
    assert!(ask(&mut e, &c, 3, "job-placed", serde_json::to_string(&hash(50)).unwrap(), 100).is_err());
    submit(&mut e, &c, 50, 100);
    let a = e.state.assignments[&e.state.jobs[&hash(50)].assignment.unwrap()].clone();
    let placed_on = e.state.nodes[&a.box_id].key.clone();
    let n = e.state.nodes[&a.box_id].id as u8 + 10;
    let other = (1..=3u8).map(|i| i + 10).find(|i| *i != n).unwrap();
    // every box publishes its CI record, none of them claimed
    for b in [n, other] {
        assert_eq!(ask(&mut e, &c, b, "ci-transport", format!("{{\"box\":{b}}}"), 100).unwrap(), "\"kept\"");
    }
    // a key that is no box of the controller's publishes nothing
    assert!(ask(&mut e, &c, 77, "ci-transport", "{}".into(), 100).is_err());
    let placed: serde_json::Value = serde_json::from_str(&ask(&mut e, &c, 3, "job-placed", serde_json::to_string(&hash(50)).unwrap(), 100).unwrap()).unwrap();
    assert_eq!(placed["box_key"], placed_on.as_str());
    assert_eq!(placed["name"], format!("box{}", a.box_id).as_str());
    assert_eq!(placed["assignment"]["job"], hash(50).as_str());
    assert_eq!(placed["transport"], format!("{{\"box\":{n}}}").as_str());
    // nobody but the subject asks
    assert!(ask(&mut e, &c, 4, "job-placed", serde_json::to_string(&hash(50)).unwrap(), 100).is_err());
    let notice = |box_key: &str| PublicNotice {
        job: hash(50),
        box_key: box_key.into(),
        space: hash(60),
        delivery: ObjectRef { oid: hash(61), size: 300_000 },
        repo: "tool".into(),
        commit: "a".repeat(40),
        assignment: serde_json::json!({ "assignment": { "runner": box_key, "commit": "a".repeat(40), "repository": "david/tool" }, "event": "push" }).to_string(),
        source: None,
        sent: 0,
    };
    // only to the box it is placed on, and only by its subject
    assert!(ask(&mut e, &c, 3, "job-public", serde_json::to_string(&notice(&public(other))).unwrap(), 100).is_err());
    assert!(ask(&mut e, &c, 4, "job-public", serde_json::to_string(&notice(&placed_on)).unwrap(), 100).is_err());
    let mut bad = notice(&placed_on);
    bad.source = Some(commonty_control_worker::jobs::Source { space: hash(63), repo: "../fork".into() });
    assert!(ask(&mut e, &c, 3, "job-public", serde_json::to_string(&bad).unwrap(), 100).is_err());
    let mut bad = notice(&placed_on);
    bad.repo = "../x".into();
    assert!(ask(&mut e, &c, 3, "job-public", serde_json::to_string(&bad).unwrap(), 100).is_err());
    // its check assignment names this box, this commit and a repository of
    // the account's own name
    for stub in [
        serde_json::json!({ "assignment": { "runner": public(other), "commit": "a".repeat(40), "repository": "david/tool" }, "event": "push" }),
        serde_json::json!({ "assignment": { "runner": placed_on, "commit": "b".repeat(40), "repository": "david/tool" }, "event": "push" }),
        serde_json::json!({ "assignment": { "runner": placed_on, "commit": "a".repeat(40), "repository": "ravi/tool" }, "event": "push" }),
        serde_json::json!({ "assignment": { "runner": placed_on, "commit": "a".repeat(40), "repository": "david/other" }, "event": "push" }),
        serde_json::json!({ "assignment": { "runner": placed_on, "commit": "a".repeat(40), "repository": "david/tool" } }),
    ] {
        let mut bad = notice(&placed_on);
        bad.assignment = stub.to_string();
        assert!(ask(&mut e, &c, 3, "job-public", serde_json::to_string(&bad).unwrap(), 100).is_err(), "{stub}");
    }
    assert_eq!(ask(&mut e, &c, 3, "job-public", serde_json::to_string(&notice(&placed_on)).unwrap(), 100).unwrap(), "\"sent\"");
    // the placed box takes it, claimed or not; the other box has none; the
    // old form of job-take is for claimed boxes only
    let take = |e: &mut Engine, b: u8| -> serde_json::Value {
        serde_json::from_str(&ask(e, &c, b, "job-take", "\"public\"".into(), 101).unwrap()).unwrap()
    };
    let t = take(&mut e, n);
    assert_eq!(t["private"], serde_json::json!([]));
    let got: Vec<PublicNotice> = serde_json::from_value(t["public"].clone()).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].sent, 100);
    assert_eq!(take(&mut e, other)["public"], serde_json::json!([]));
    assert!(ask(&mut e, &c, n, "job-take", "null".into(), 101).is_err());
    assert!(ask(&mut e, &c, n, "job-take", "\"all\"".into(), 101).is_err());
    // the subject's device starts it (as the app does at placement)
    permit(&mut e, &c, &hash(50), "start", 100);
    // the other box cannot report on it; the placed one can, for the subject
    let report = JobReport {
        job: hash(50),
        state: "candidate".into(),
        outputs: vec![NamedObject { name: "result".into(), object: ObjectRef { oid: hash(62), size: 10 } }],
        at: 0,
        ran_seconds: None,
    };
    assert!(ask(&mut e, &c, other, "job-report", serde_json::to_string(&report).unwrap(), 102).is_err());
    assert_eq!(ask(&mut e, &c, n, "job-report", serde_json::to_string(&report).unwrap(), 102).unwrap(), "\"kept\"");
    // its final report ends the window it is charged: placed at 100 or
    // after, ended at 102, one started minute of its hold, the rest back
    let hold = e.quota.holds.values().find(|h| h.ended_at.is_some()).expect("the report ended the job's window").clone();
    assert_eq!(hold.ended_at, Some(102));
    assert_eq!(commonty_control_worker::quota::terminal_minutes(&hold, 100 + 3600).unwrap(), 1);
    // reported: no longer waiting; the subject reads the report
    assert_eq!(take(&mut e, n)["public"], serde_json::json!([]));
    let placed: serde_json::Value = serde_json::from_str(&ask(&mut e, &c, 3, "job-placed", serde_json::to_string(&hash(50)).unwrap(), 103).unwrap()).unwrap();
    assert_eq!(placed["report"]["state"], "candidate");
    assert_eq!(placed["report"]["at"], 102);
    // a notice sent again waits; then the job is placed again, on the other
    // box, as a new attempt: the first box's notice, its report and anything
    // more it says count for nothing
    assert_eq!(ask(&mut e, &c, 3, "job-public", serde_json::to_string(&notice(&placed_on)).unwrap(), 103).unwrap(), "\"sent\"");
    let other_id = e.state.nodes.values().find(|x| x.key == public(other)).unwrap().id;
    {
        let moved = e.state.assignments.get_mut(&a.id).unwrap();
        moved.box_id = other_id;
        moved.job.as_mut().unwrap().attempt = 2;
    }
    assert_eq!(take(&mut e, n)["public"], serde_json::json!([]));
    assert!(ask(&mut e, &c, n, "job-report", serde_json::to_string(&report).unwrap(), 104).is_err());
    let placed: serde_json::Value = serde_json::from_str(&ask(&mut e, &c, 3, "job-placed", serde_json::to_string(&hash(50)).unwrap(), 104).unwrap()).unwrap();
    assert_eq!(placed["box_key"], public(other).as_str());
    assert_eq!(placed["report"], serde_json::Value::Null);
    assert_eq!(ask(&mut e, &c, 3, "job-public", serde_json::to_string(&notice(&public(other))).unwrap(), 104).unwrap(), "\"sent\"");
    assert!(e.jobs.reports.is_empty());
    assert!(e.jobs.public.get(&placed_on).is_none_or(|m| m.waiting.is_empty()));
    assert_eq!(take(&mut e, other)["public"].as_array().unwrap().len(), 1);
    // the new box reports; a stale attempt's report is never handed back
    assert_eq!(ask(&mut e, &c, other, "job-report", serde_json::to_string(&report).unwrap(), 105).unwrap(), "\"kept\"");
    e.state.assignments.get_mut(&a.id).unwrap().job.as_mut().unwrap().attempt = 3;
    let placed: serde_json::Value = serde_json::from_str(&ask(&mut e, &c, 3, "job-placed", serde_json::to_string(&hash(50)).unwrap(), 106).unwrap()).unwrap();
    assert_eq!(placed["report"], serde_json::Value::Null);
    e.state.assignments.get_mut(&a.id).unwrap().job.as_mut().unwrap().attempt = 2;
    // a box out of placement takes nothing more
    e.state.nodes.get_mut(&a.box_id).unwrap().lifecycle = Lifecycle::Departing;
    assert!(ask(&mut e, &c, n, "job-take", "\"public\"".into(), 104).is_err());
    // what the controller keeps survives a save and a load
    let mut store = Memory::default();
    durable::save(&mut store, &e).unwrap();
    let back = durable::load(&store).unwrap().unwrap();
    assert_eq!(back.jobs.reports.len(), 1);
    assert_eq!(back.jobs.public.len(), e.jobs.public.len());
}

// The alarm comes back soon only with work in hand or a box going; a quiet
// fleet costs an alarm every ten to fifteen minutes (the budget).
#[test]
fn a_quiet_fleet_is_not_busy_and_work_or_a_going_box_is() {
    let (mut e, c) = setup();
    e.reconcile(100).unwrap();
    for a in e.state.assignments.values_mut() {
        a.applied = true;
    }
    for ev in e.state.outbox.iter_mut() {
        ev.acknowledged = true;
    }
    e.state.recovery_until = 0;
    assert!(!e.busy(110));
    // a box not heard for five minutes: soon, to see whether it is lost
    assert!(e.busy(400));
    // a job waiting
    let mut f = e.clone();
    submit(&mut f, &c, 70, 110);
    f.state.jobs.get_mut(&hash(70)).unwrap().status = JobStatus::Queued;
    assert!(f.busy(110));
}

// After a restart the stored last-seen times can be an hour old: the first
// box to report must not make the others look lost (each deploy moved git)
#[test]
fn a_restart_loses_no_box_that_reports_within_six_minutes() {
    let (mut e, _c) = setup();
    e.reconcile(100).unwrap();
    for a in e.state.assignments.values_mut() {
        a.applied = true;
    }
    e.state.recovery_until = 0;
    let ids: Vec<u64> = e.state.nodes.keys().copied().collect();
    assert!(ids.len() > 1);
    for n in e.state.nodes.values_mut() {
        n.seen = 100;
    }
    e.state.authority_until = u64::MAX;
    let desired = |e: &Engine| e.state.assignments.values().filter(|a| a.desired).count();
    let before = desired(&e);
    // one box reported at once, the rest are reconnecting
    let mut f = e.clone();
    f.state.nodes.get_mut(&ids[0]).unwrap().seen = 3_700;
    f.reconcile(3_700).unwrap();
    assert!(desired(&f) < before, "without the window the others look lost");
    e.restarted(3_700);
    e.state.nodes.get_mut(&ids[0]).unwrap().seen = 3_700;
    e.reconcile(3_700).unwrap();
    assert_eq!(desired(&e), before);
}

// An event only the box it is for can acknowledge keeps the alarm busy while
// that box is heard; a box away, gone, or an alert nobody acknowledges does
// not (live 2026-12-10: one box's stop kept the alarm at 30 s)
#[test]
fn an_event_for_a_box_away_does_not_keep_the_alarm_busy() {
    let (mut e, _c) = setup();
    e.reconcile(100).unwrap();
    for a in e.state.assignments.values_mut() {
        a.applied = true;
    }
    for ev in e.state.outbox.iter_mut() {
        ev.acknowledged = true;
    }
    e.state.recovery_until = 0;
    let id = *e.state.nodes.keys().next().unwrap();
    let a = e.state.assignments.values().find(|a| a.box_id == id && a.desired).unwrap().id;
    e.state.assignments.get_mut(&a).unwrap().desired = false;
    e.state.outbox.push(Event { id: 9_000, kind: EventKind::Stop { assignment: a, box_id: id, reason: "test".into() }, acknowledged: false });
    // heard a moment ago: soon, so it hears its stop
    assert_eq!(e.busy_reason(110), Some("an event unacknowledged"));
    // away for an hour, the others away too: nothing to come back for soon
    for n in e.state.nodes.values_mut() {
        n.seen = 100;
    }
    e.state.authority_until = u64::MAX;
    assert_eq!(e.busy_reason(3_700), None);
    // gone from the fleet, and an alert: both settled by the next reconcile
    e.state.outbox.push(Event { id: 9_001, kind: EventKind::Alert { box_id: id, cause: "test".into() }, acknowledged: false });
    e.state.outbox.push(Event { id: 9_002, kind: EventKind::Stop { assignment: 1 << 40, box_id: 1 << 40, reason: "test".into() }, acknowledged: false });
    e.reconcile(3_700).unwrap();
    assert!(e.state.outbox.iter().filter(|ev| ev.id == 9_001 || ev.id == 9_002).all(|ev| ev.acknowledged));
}

// A state that went back (an update lost between a read and its save) must
// not hand a box a reply sequence it already took: the box would refuse
// every later plan as stale. Replies stay above a thousand a second.
#[test]
fn a_state_gone_back_never_reissues_a_reply_sequence() {
    let (mut e, c) = setup();
    let before = e.clone();
    let first = e.report(&c, &envelope(&c, 1, 11, 1, 600, &quiet()), 600, &key(1)).unwrap();
    let mut back = before;
    let later = back.report(&c, &envelope(&c, 1, 11, 2, 601, &quiet()), 601, &key(1)).unwrap();
    assert!(later.sequence > first.sequence, "{} after {}", later.sequence, first.sequence);
}

// Cloudflare's count of rows written (developers.cloudflare.com, Durable
// Objects pricing): a row inserted or deleted is one, and each index entry it
// touches another; an INSERT OR IGNORE that finds its key writes none.
// `index` is 2 for the first `objects` table (a TEXT primary key on a rowid
// table keeps a separate index), 1 for `records` WITHOUT ROWID.
#[derive(Default)]
struct Rows {
    root: Option<String>,
    records: BTreeMap<String, String>,
    index: u64,
    written: u64,
}
impl Store for Rows {
    fn root(&self) -> Result<Option<String>, String> {
        Ok(self.root.clone())
    }
    fn read(&self, h: &str) -> Result<Option<String>, String> {
        Ok(self.records.get(h).cloned())
    }
    fn stage(&mut self, h: &str, v: &str) -> Result<(), String> {
        if self.records.insert(h.into(), v.into()).is_none() {
            self.written += self.index;
        }
        Ok(())
    }
    fn publish(&mut self, v: &str) -> Result<(), String> {
        self.written += 1;
        self.root = Some(v.into());
        Ok(())
    }
    fn remove(&mut self, h: &str) -> Result<(), String> {
        if self.records.remove(h).is_some() {
            self.written += self.index;
        }
        Ok(())
    }
}
impl Rows {
    // glue.rs gc: every record the manifest does not name
    fn collect(&mut self) {
        let m: durable::Manifest = serde_json::from_str(self.root.as_ref().unwrap()).unwrap();
        let named: std::collections::BTreeSet<String> = m.hashes().into_iter().map(String::from).collect();
        let gone: Vec<String> = self.records.keys().filter(|h| !named.contains(*h)).cloned().collect();
        for h in gone {
            self.remove(&h).unwrap();
        }
    }
}

// The controller as glue.rs runs it, at 100 members and 40 boxes: `legacy`
// is the code that ran out the free plan's rows on 2026-12-09 (every save
// staged every record into `objects`, the whole state persisted, collection
// hourly, every box asked to report on every alarm); otherwise as it is now.
struct Day {
    legacy: bool,
    e: Engine,
    c: Config,
    rows: Rows,
    stored: Option<(Engine, durable::Manifest)>,
    // each box's socket attachment: seen, sequence
    attached: BTreeMap<u64, (u64, u64)>,
    sequence: BTreeMap<u64, u64>,
    by: BTreeMap<&'static str, (u64, u64)>,
}
impl Day {
    fn signer(id: u64) -> u8 {
        if id <= 3 { id as u8 + 10 } else { id as u8 + 30 }
    }
    fn load(&mut self) {
        for (id, (seen, sequence)) in &self.attached {
            let n = self.e.state.nodes.get_mut(id).unwrap();
            n.seen = n.seen.max(*seen);
            n.sequence = n.sequence.max(*sequence);
        }
    }
    fn save(&mut self, what: &'static str, alarm: bool, closing: Option<u64>) {
        let before = self.rows.written;
        let live: std::collections::BTreeSet<u64> = self.attached.keys().copied().filter(|id| Some(*id) != closing).collect();
        if self.legacy {
            let mut p = self.e.clone();
            if let (true, Some((s, _))) = (alarm, self.stored.as_ref()) {
                for id in &live {
                    let (n, o) = (p.state.nodes.get_mut(id).unwrap(), &s.state.nodes[id]);
                    n.seen = o.seen;
                    n.sequence = o.sequence;
                }
            }
            durable::save(&mut self.rows, &p).unwrap();
            let m = serde_json::from_str(self.rows.root.as_ref().unwrap()).unwrap();
            self.e = p.clone();
            self.stored = Some((p, m));
        } else {
            let old = self.stored.as_ref().map(|(e, _)| serde_json::to_value(e).unwrap());
            self.stored = Some(durable::save_engine(&mut self.rows, &self.e, self.stored.as_ref(), &live).unwrap());
            if std::env::var("ROWS_DEBUG").is_ok() && self.rows.written > before {
                if let Some(old) = old {
                    let new = serde_json::to_value(&self.stored.as_ref().unwrap().0).unwrap();
                    fn diff(p: &str, a: &serde_json::Value, b: &serde_json::Value) {
                        match (a, b) {
                            (serde_json::Value::Object(x), serde_json::Value::Object(y)) => {
                                for k in x.keys().chain(y.keys()).collect::<std::collections::BTreeSet<_>>() {
                                    diff(&format!("{p}.{k}"), x.get(k).unwrap_or(&serde_json::Value::Null), y.get(k).unwrap_or(&serde_json::Value::Null));
                                }
                            }
                            _ if a != b => eprintln!("  {p}: {} -> {}", a.to_string().chars().take(80).collect::<String>(), b.to_string().chars().take(80).collect::<String>()),
                            _ => {}
                        }
                    }
                    eprintln!("{what}: {} rows", self.rows.written - before);
                    diff("", &old, &new);
                }
            }
        }
        self.count(what, self.rows.written - before);
    }
    fn count(&mut self, what: &'static str, rows: u64) {
        let c = self.by.entry(what).or_default();
        c.0 += 1;
        c.1 += rows;
    }
    fn report(&mut self, id: u64, t: u64) {
        let seq = {
            let s = self.sequence.entry(id).or_insert(1);
            *s += 1;
            *s
        };
        let r = commonty_control_worker::engine::Report {
            applied: self.e.state.assignments.values().filter(|a| a.box_id == id && a.desired && a.applied).map(|a| a.id).collect(),
            // a stop already taken, repeated until the plan drops it (live)
            stopped: vec![999],
            ..quiet()
        };
        let env = envelope(&self.c, id, Self::signer(id), seq, t, &r);
        self.load();
        if !self.legacy && self.e.heartbeat_only(id, &env.payload) {
            self.attached.insert(id, (t, seq));
            self.count("report", 0);
            return;
        }
        self.e.report(&self.c, &env, t, &key(1)).unwrap();
        self.save("report", false, None);
        self.attached.insert(id, (t, seq));
    }
    fn alarm(&mut self, t: u64) {
        self.load();
        self.e.reconcile(t).unwrap();
        self.save("alarm", true, None);
        let asked: Vec<u64> = self.attached.keys().copied().filter(|id| self.legacy || self.e.has_work_for(*id)).collect();
        for id in asked {
            self.report(id, t);
        }
    }
    fn client(&mut self, t: u64) {
        self.load();
        let nonce = challenge(&mut self.e, &self.c, t);
        self.save("client", false, None);
        let before = self.by["client"];
        let r = request(&self.c, &nonce, "allowance", serde_json::to_string(&acc().2).unwrap(), t);
        self.e.client(&self.c, &r, accounts(), "home", t, &key(1)).unwrap();
        self.save("client", false, None);
        // a round trip counts once
        let after = self.by.get_mut("client").unwrap();
        after.0 = before.0;
    }
    // a box asks for its things' placements on the private networks
    fn net(&mut self, id: u64, t: u64) {
        self.load();
        let k = Day::signer(id);
        let req = |op: &str, nonce: &str, payload: String, fleet: &str| {
            let mut r = commonty_control_worker::authority::ClientRequest {
                subject: public(k),
                nonce: nonce.into(),
                expires: t + 30,
                operation: op.into(),
                payload,
                signature: String::new(),
            };
            r.signature = hex::encode(key(k).sign(&r.bytes(fleet).unwrap()).to_bytes());
            r
        };
        let r = req("challenge", &hash((self.e.challenges.counter + 100) as u8), "null".into(), &self.c.fleet);
        let reply = self.e.client(&self.c, &r, None, "home", t, &key(1)).unwrap();
        let nonce = serde_json::from_str::<Challenge>(&reply.payload).unwrap().nonce;
        self.save("net", false, None);
        let before = self.by["net"];
        let r = req("net-placements", &nonce, serde_json::json!({ "carrier": hash(id as u8) }).to_string(), &self.c.fleet);
        let a = self.e.client(&self.c, &r, None, "home", t, &key(1)).unwrap();
        assert!(a.payload.contains("placement"), "{}", a.payload);
        self.save("net", false, None);
        let after = self.by.get_mut("net").unwrap();
        after.0 = before.0;
    }
    // a member makes a computer (a call that changes state), and its box
    // asks for the orders (nothing kept)
    fn computer(&mut self, n: u64, t: u64) {
        self.load();
        let nonce = challenge(&mut self.e, &self.c, t);
        self.save("computer", false, None);
        let before = self.by["computer"];
        let ask = serde_json::json!({ "id": format!("{n:016x}"), "name": format!("vm-{n}"), "os": "nixos", "cpuMillis": 250,
            "memory": 512u64 << 20, "rootBytes": 8u64 << 30, "homeBytes": 1u64 << 30, "where": "any", "user": "dana",
            "sshKeys": ["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri"] });
        let r = request(&self.c, &nonce, "computer-create", ask.to_string(), t);
        let made: serde_json::Value = serde_json::from_str(&self.e.client(&self.c, &r, accounts(), "home", t, &key(1)).unwrap().payload).unwrap();
        self.save("computer", false, None);
        let after = self.by.get_mut("computer").unwrap();
        after.0 = before.0;
        let id = self.e.state.nodes.values().find(|b| b.name == made["box"].as_str().unwrap()).unwrap().id;
        self.load();
        let k = Day::signer(id);
        let req = |op: &str, nonce: &str, payload: String, fleet: &str| {
            let mut r = commonty_control_worker::authority::ClientRequest {
                subject: public(k), nonce: nonce.into(), expires: t + 30, operation: op.into(), payload, signature: String::new(),
            };
            r.signature = hex::encode(key(k).sign(&r.bytes(fleet).unwrap()).to_bytes());
            r
        };
        let r = req("challenge", &hash((self.e.challenges.counter + 100) as u8), "null".into(), &self.c.fleet);
        let reply = self.e.client(&self.c, &r, None, "home", t, &key(1)).unwrap();
        let nonce = serde_json::from_str::<Challenge>(&reply.payload).unwrap().nonce;
        self.save("compute-ask", false, None);
        let before = self.by["compute-ask"];
        let r = req("compute-orders", &nonce, serde_json::json!({ "after": 0 }).to_string(), &self.c.fleet);
        let a = self.e.client(&self.c, &r, None, "home", t, &key(1)).unwrap();
        assert!(a.payload.contains("compute-v1"), "{}", a.payload);
        self.save("compute-ask", false, None);
        let after = self.by.get_mut("compute-ask").unwrap();
        after.0 = before.0;
        // it hands both on and says what came of them with its next ask
        let orders: Vec<commonty_control_worker::wire::Envelope> = serde_json::from_value(serde_json::from_str::<serde_json::Value>(&a.payload).unwrap()["orders"].clone()).unwrap();
        self.load();
        let r = req("challenge", &hash((self.e.challenges.counter + 100) as u8), "null".into(), &self.c.fleet);
        let reply = self.e.client(&self.c, &r, None, "home", t, &key(1)).unwrap();
        let nonce = serde_json::from_str::<Challenge>(&reply.payload).unwrap().nonce;
        self.save("compute-report", false, None);
        let before = self.by["compute-report"];
        let done: Vec<serde_json::Value> = orders.iter().map(|o| serde_json::json!({ "seq": o.sequence })).collect();
        let last = orders.last().unwrap().sequence;
        let r = req("compute-orders", &nonce, serde_json::json!({ "after": last, "done": done }).to_string(), &self.c.fleet);
        self.e.client(&self.c, &r, None, "home", t, &key(1)).unwrap();
        self.save("compute-report", false, None);
        let after = self.by.get_mut("compute-report").unwrap();
        after.0 = before.0;
    }
    // erin makes a game server (a call that changes state, as a computer's),
    // and david chips in to it with her signed invite list
    fn game(&mut self, n: u64, t: u64) {
        let erin = hex::encode(key(202).verifying_key().to_bytes());
        self.load();
        let r = request_by(204, &self.c, &hash((self.e.challenges.counter + 100) as u8), "challenge", "null".into(), t);
        let nonce = serde_json::from_str::<Challenge>(&self.e.client(&self.c, &r, accounts(), "home", t, &key(1)).unwrap().payload).unwrap().nonce;
        self.save("game", false, None);
        let before = self.by["game"];
        let ask = serde_json::json!({ "id": format!("{:016x}", n + 1_000_000), "name": format!("g-{n}"), "game": "terraria-vanilla", "cpuMillis": 250,
            "memory": 512u64 << 20, "disk": 9u64 << 30, "where": "any",
            "sshKeys": ["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri"] });
        let r = request_by(204, &self.c, &nonce, "game-create", ask.to_string(), t);
        self.e.client(&self.c, &r, accounts(), "home", t, &key(1)).unwrap();
        self.save("game", false, None);
        self.by.get_mut("game").unwrap().0 = before.0;
        self.load();
        let nonce = challenge(&mut self.e, &self.c, t);
        self.save("chip-in", false, None);
        let before = self.by["chip-in"];
        let thing = format!("game:{erin}:g-{n}");
        let body = serde_json::json!({ "thing": thing, "version": n, "managers": [], "invited": [acc().2] }).to_string();
        let mut m = b"commonty network invites v1\0".to_vec();
        m.extend_from_slice(body.as_bytes());
        let invites = serde_json::json!({ "body": body, "by": public(204), "sig": hex::encode(key(204).sign(&m).to_bytes()) });
        let chip = serde_json::json!({ "server": thing, "cpuMillis": 250, "memory": 512u64 << 20, "invites": invites });
        let r = request(&self.c, &nonce, "game-chip-in", chip.to_string(), t);
        self.e.client(&self.c, &r, accounts(), "home", t, &key(1)).unwrap();
        self.save("chip-in", false, None);
        self.by.get_mut("chip-in").unwrap().0 = before.0;
    }
}

#[test]
fn controller_rows_written_a_day() {
    use commonty_control_worker::cost::*;
    // the count itself: a record new, there already, gone; and the root
    let mut meter = Rows { index: 2, ..Default::default() };
    meter.stage("a", "x").unwrap();
    meter.stage("a", "x").unwrap();
    assert_eq!(meter.written, 2);
    meter.publish("r").unwrap();
    assert_eq!(meter.written, 3);
    meter.remove("a").unwrap();
    meter.remove("a").unwrap();
    assert_eq!(meter.written, 5);
    // the whole account's day, written by the controller alone
    let over = |hourly: u64| hourly * 24 > 100_000;
    let run = |legacy: bool| {
        let (mut e, c) = setup();
        for id in 4..=40u64 {
            let mut n = e.state.nodes[&1].clone();
            n.id = id;
            n.key = public(Day::signer(id));
            n.name = format!("box{id}");
            e.state.nodes.insert(id, n);
        }
        let start = 1_000;
        e.state.authority_until = start + 600;
        e.reconcile(start).unwrap();
        // things placed on the private networks, on every box
        for id in 1..=40u64 {
            for n in 0..5 {
                e.net.place(&hash(id as u8), &format!("vm{n}"), "computer", &public(Day::signer(id)), start).unwrap();
            }
        }
        // every box hosts computers, with the image ready
        for n in e.state.nodes.values_mut() {
            n.capabilities.extend(["compute".to_string(), "compute-cpu:1000000".into(), "compute-memory:1048576".into()]);
            n.capabilities.sort();
            n.observed.kvm = true;
            n.observed.compute_images = vec!["games".into(), "nixos".into()];
            e.pinned.insert(n.key.clone());
        }
        // room on others' boxes for an hour's computers, game servers and chip-ins
        e.compute_policy = commonty_control_worker::compute::Policy {
            always_on: commonty_control_worker::compute::Res { cpu_millis: 64_000, memory: 256 << 30 },
            games_elsewhere: 100,
            ..Default::default()
        };
        for a in e.state.assignments.values_mut() {
            a.applied = a.desired;
        }
        for ev in e.state.outbox.iter_mut() {
            ev.acknowledged = true;
        }
        let mut d = Day { legacy, e, c, rows: Rows { index: if legacy { 2 } else { 1 }, ..Default::default() }, stored: None, attached: BTreeMap::new(), sequence: BTreeMap::new(), by: BTreeMap::new() };
        d.save("start", false, None);
        for id in 1..=40u64 {
            d.report(id, start);
        }
        d.by.clear();
        let mut written = d.rows.written;
        // an hour, worst case: the alarm busy (every 30 s) all of it; each
        // box's own report every 120 s; the names log renewed every ten
        // minutes; job-takes (48 a box a day) and members' CI calls
        // (100 members, 12 a day) as client round trips; a box reconnecting
        let hour = 3600;
        let clients = (40 * 48 + 100 * 12) / 24;
        // the first hour settles what a new state changes once (placement,
        // the names log's count); the second is counted. The old code, there
        // to show that this count finds it, settles in ten minutes
        let settled = if legacy { 600 } else { hour };
        for s in 1..=settled + hour {
            if s == settled + 1 {
                d.rows.collect();
                d.by.clear();
                written = d.rows.written;
            }
            let t = start + s;
            if s % 30 == 0 {
                d.alarm(t);
            }
            for id in 1..=40u64 {
                if (s + id * 3) % 120 == 0 && !legacy {
                    d.report(id, t);
                }
            }
            if s % 600 == 0 {
                d.load();
                d.e.state.authority_until = t + 600;
                d.save("renewal", false, None);
            }
            if s % (hour / clients) == 0 {
                d.client(t);
            }
            // each box asks for its network placements twice a day: in an
            // hour, two of them (worst case, each on a hint)
            if s % (hour / 2) == 7 {
                d.net(s / (hour / 2) % 40 + 1, t);
            }
            // members' computers made (a call that changes state), six an hour
            if s > settled && s % 600 == 300 {
                d.computer(s / 600, t);
            }
            // game servers made and chipped in to, six an hour
            if s > settled && s % 600 == 100 {
                d.game(s / 600, t);
            }
            // members' CI jobs submitted (a call that changes state)
            if s > settled && s % 360 == 0 {
                d.load();
                submit(&mut d.e, &d.c, (s / 360) as u8 + 100, t);
                d.save("job", false, None);
            }
            if s % hour == hour / 2 {
                d.load();
                d.save("close", false, Some(7));
            }
            // the old code's hour is over the limit long before it ends, and
            // rows are only ever added
            if legacy && s > settled && over(d.rows.written - written) {
                break;
            }
        }
        // what the hourly collection removes is this hour's too
        let before = d.rows.written;
        d.rows.collect();
        d.count("collection", d.rows.written - before);
        (d.rows.written - written, d.by)
    };
    let (old, old_by) = run(true);
    let (new, by) = run(false);
    eprintln!("rows written an hour at 100 members, 40 boxes: legacy {old} {old_by:?}; now {new} {by:?}");
    // the old code alone took the whole account's day (2026-12-09)
    assert!(over(old), "legacy {old} an hour");
    for (what, most) in [("alarm", ROWS_PER_ALARM), ("report", ROWS_PER_REPORT), ("client", ROWS_PER_CLIENT), ("renewal", ROWS_PER_RENEWAL), ("close", ROWS_PER_CLOSE), ("job", ROWS_PER_JOB_CALL), ("net", ROWS_PER_NET_ASK), ("computer", ROWS_PER_COMPUTER_CALL), ("compute-ask", ROWS_PER_COMPUTE_ASK), ("compute-report", ROWS_PER_COMPUTE_REPORT), ("game", ROWS_PER_GAME_CREATE), ("chip-in", ROWS_PER_CHIP_IN)] {
        let (n, rows) = by.get(what).copied().unwrap_or_default();
        assert!(n > 0, "{what}: never ran");
        // the alarm's clock is written hourly: one alarm in an hour pays it
        let allowed = most * n + if what == "alarm" { 3 } else { 0 };
        assert!(rows <= allowed, "{what}: {rows} rows over {n}, cost.rs allows {most} each");
    }
    assert_eq!(by.get("collection").map(|c| c.1), Some(0), "records left for collection");
    // and the controller's day within its share of half the free plan
    assert!(new * 24 <= 10_000, "{new} rows an hour");
}

// The brake: in slow mode a plan says until when (the agent reports four
// times less often and takes jobs only on a hint), and no coarse clock is
// written; after it, plans say nothing and the clock is written hourly again.
#[test]
fn slow_mode_reaches_the_plan_and_writes_nothing_optional() {
    let (mut e, c) = setup();
    e.reconcile(100).unwrap();
    let mut store = Memory::default();
    let stored = durable::save_engine(&mut store, &e, None, &Default::default()).unwrap();
    e.slow_until = 100 + 86_400;
    let r = e.report(&c, &envelope(&c, 1, 11, 1, 200, &quiet()), 200, &key(1)).unwrap();
    let plan: commonty_control_worker::engine::BoxPlan = serde_json::from_str(&r.payload).unwrap();
    assert_eq!(plan.slow_until, 100 + 86_400);
    // two hours on: the clock is not written in slow mode
    e.reconcile(100 + 7200).unwrap();
    let mut slow = e.clone();
    slow.persisted_form(Some(&stored.0), &Default::default());
    assert_eq!(slow.state.last_clock, stored.0.state.last_clock);
    let mut normal = e.clone();
    normal.slow_until = 0;
    normal.persisted_form(Some(&stored.0), &Default::default());
    assert_eq!(normal.state.last_clock, 100 + 7200);
    let r = normal.report(&c, &envelope(&c, 1, 11, 2, 7300, &quiet()), 7300, &key(1)).unwrap();
    assert!(!r.payload.contains("slow_until"));
}

#[test]
fn a_box_on_battery_is_kept_apart_from_what_it_observed() {
    let (mut e, c) = setup();
    let says = |on_battery, battery_percent| {
        let mut r = quiet();
        r.observed = Some(Observed { kvm: true, on_battery, battery_percent, ..Default::default() });
        r
    };
    e.report(&c, &envelope(&c, 1, 11, 1, 100, &says(true, Some(40))), 100, &key(1)).unwrap();
    assert_eq!(e.on_battery.get(&1), Some(&Some(40)));
    // the controller before this one opens what is kept: no node names a
    // field it does not know
    assert!(!serde_json::to_string(&e.state).unwrap().contains("battery"));
    // a change is written, the same again is a heartbeat's
    let less = serde_json::to_string(&says(true, Some(35))).unwrap();
    assert!(!e.heartbeat_only(1, &less));
    e.report(&c, &envelope(&c, 1, 11, 2, 160, &says(false, None)), 160, &key(1)).unwrap();
    assert!(e.on_battery.is_empty());
    assert!(!serde_json::to_string(&e).unwrap().contains("battery"));
}

// the alarm's work in the same report forgets a box taken out, which the
// report then must not read
#[test]
fn a_departed_boxs_stop_acknowledgement_is_taken() {
    let (mut e, c) = setup();
    // a release on record, as every deployed controller has: the plan names it
    e.releases.history.insert(
        "release".into(),
        commonty_control_worker::releases::AdmittedContracts {
            signed: commonty_control_worker::releases::SignedRelease { message: "release".into(), signature: String::new(), provenance: None },
            capabilities: None,
            architecture: None,
            system: "/nix/store/test-system".into(),
            counter: 1,
            release: hash(9),
            trust: String::new(),
            digest: String::new(),
            contracts: vec![contract(1), contract(4)],
        },
    );
    submit(&mut e, &c, 36, 100);
    let a = e.state.assignments[&e.state.jobs[&hash(36)].assignment.unwrap()].clone();
    // every other thing on the box gone, so nothing but this job names it
    e.state.assignments.retain(|id, x| *id == a.id || x.box_id != a.box_id);
    e.state.exclude(a.box_id, 1, 2, Lifecycle::Revoked).unwrap();
    let k = a.box_id as u8 + 10;
    let report = commonty_control_worker::engine::Report { stopped: vec![a.id], ..Default::default() };
    let env = commonty_control_worker::wire::Envelope {
        fleet: c.fleet.clone(),
        audience: "control-v2".into(),
        sender: a.box_id,
        epoch: 1,
        sequence: 1,
        expires: 190,
        operation: "report-v2".into(),
        payload: serde_json::to_string(&report).unwrap(),
        signature: String::new(),
    }
    .sign(&key(k))
    .unwrap();
    e.report(&c, &env, 101, &key(1)).unwrap();
    assert!(!e.state.assignments.contains_key(&a.id));
}

// computers and CI jobs share the room a box gives computers: a job waits
// while computers hold it, the computers are left running, and the job is
// placed once one is stopped
#[test]
fn a_ci_job_waits_while_computers_hold_the_room() {
    let (e, c) = beside_computers(true);
    a_job_waits(e, c);
}

// a release that does not say the room is shared is placed on as before: the
// job runs beside the computers, and is counted against none of their room
#[test]
fn a_box_of_an_older_release_is_placed_on_as_before() {
    let (mut e, c) = beside_computers(false);
    submit(&mut e, &c, 60, 100);
    let on = job_box(&e, 60).expect("placed beside the computers, as before");
    assert_eq!(e.state.jobs_beside_computers(on), Default::default());
    assert!(e.state.jobs_on(on).memory > 0);
}

/// Two boxes, each with a computer that takes its whole room
fn beside_computers(shared: bool) -> (Engine, Config) {
    use commonty_control_worker::compute::{Ask, Candidate};
    let (mut e, c) = setup();
    let owner = [1u8; 32];
    for (id, node) in e.state.nodes.iter_mut() {
        node.capabilities = vec!["compute".into(), "compute-cpu:1000".into(), "compute-memory:2304".into()];
        if shared {
            node.capabilities.push("compute-shared".into());
        }
        let on = Candidate {
            id: *id,
            key: node.key.clone(),
            name: node.name.clone(),
            active: true,
            ours: true,
            genuine: true,
            capabilities: node.capabilities.clone(),
            kvm: true,
            images: vec!["nixos".into()],
            jobs: Default::default(),
        };
        let ask = Ask {
            id: format!("{id:016x}"),
            name: format!("dev{id}"),
            os: "nixos".into(),
            image: None,
            cpu_millis: 1000,
            memory: 2 << 30,
            root_bytes: 8 << 30,
            home_bytes: 1 << 30,
            place: "any".into(),
            user: "dana".into(),
            ssh_keys: vec![format!("ssh-ed25519 {}", "A".repeat(68))],
        };
        e.compute.create(&owner, "David", &ask, &on, 100).unwrap();
    }
    (e, c)
}

fn a_job_waits(mut e: Engine, c: Config) {
    let owner = [1u8; 32];
    submit(&mut e, &c, 60, 100);
    assert_eq!(job_box(&e, 60), None);
    assert!(e.compute.kept.values().all(|k| k.running), "none is stopped for a job");
    e.compute.change(&owner, &format!("{:016x}", 2), "stop", 101).unwrap();
    e.reconcile(101).unwrap();
    assert_eq!(job_box(&e, 60), Some(2));
    assert_eq!(e.state.jobs_beside_computers(2), e.state.jobs_on(2));
    assert!(e.state.jobs_on(2).memory > 0);
    assert_eq!(e.compute.kept.values().filter(|k| k.running).count(), 2, "only the one the member stopped");
}
