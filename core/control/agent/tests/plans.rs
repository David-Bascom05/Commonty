// A hostile network or controller impostor against the box agent: only a
// plan signed by the pinned controller key, for this box, answering this
// box's own pending report, newer than the last, is taken (v2::receive).
use commonty_control_agent::v2::{self, Config};
use commonty_control_worker::{
    contracts::*,
    engine::BoxPlan,
    protocol::{EffectClass, ResourceRequest},
    wire::Envelope,
};
use ed25519_dalek::SigningKey;

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}
fn public(n: u8) -> String {
    hex::encode(key(n).verifying_key().to_bytes())
}
fn resources() -> ResourceRequest {
    ResourceRequest { cpu_millis: 100, memory_bytes: 1 << 20, scratch_bytes: 0, named: vec![] }
}
fn config() -> Config {
    Config {
        schema: 2,
        fleet: hex::encode([55u8; 32]),
        box_id: 7,
        box_epoch: 1,
        controller_epoch: 1,
        controller_key: public(1),
        endpoint: "https://control.invalid".into(),
        box_name: "box".into(),
        release_keys: vec![],
        provenance: None,
        contracts: vec![ServiceContract {
            schema: 2,
            id: 1,
            adapter: Adapter::PublicGit,
            mode: Mode::Replicated,
            resources: resources(),
            architectures: vec!["x86_64".into(), "aarch64".into()],
            capabilities: vec![],
            dependencies: vec![],
            data: DataClass::PublicVerified,
            verifier: OutputVerifier::ContentDigest,
            scaling: Scaling { minimum: 1, maximum: 4, demand_per_instance: 100, trusted_ingress: true },
            readiness: Readiness { path: "/ready".into(), digest: None, needs_data: false },
            effect: EffectClass::Idempotent,
            safe_overlap: true,
            checkpoint_format: None,
            state_format: 1,
            compatible_state: vec![],
            required_features: vec![],
            requirements: vec![],
        }],
        capabilities: vec![],
        architecture: std::env::consts::ARCH.into(),
        service_origin: String::new(),
        service_domain: String::new(),
        storage_dir: Default::default(),
        copies_file: Default::default(),
        capacity: ResourceRequest { cpu_millis: 4000, memory_bytes: 8 << 30, scratch_bytes: 0, named: vec![] },
        headroom: resources(),
    }
}
fn plan_reply(c: &Config, by: u8, audience: &str, sequence: u64, report: u64, now: u64) -> Envelope {
    let plan = BoxPlan { release_descriptor: String::new(), report_sequence: report, epoch: 1, assignments: vec![], stops: vec![], events: vec![], slow_until: 0 };
    Envelope {
        fleet: c.fleet.clone(),
        audience: audience.into(),
        sender: 0,
        epoch: 1,
        sequence,
        expires: now + 90,
        operation: "plan-v2".into(),
        payload: serde_json::to_string(&plan).unwrap(),
        signature: String::new(),
    }
    .sign(&key(by))
    .unwrap()
}

#[test]
fn only_a_fresh_plan_from_the_pinned_controller_for_this_box_is_taken() {
    let c = config();
    let mut j = c.initialize().unwrap();
    let now = 1_000;
    let pending = v2::report(&c, &mut j, now, &key(9)).unwrap();
    let me = format!("box/{}", c.box_id);
    // an impostor's plan, a plan for another box, one answering another report
    assert!(v2::receive(&c, &mut j, &plan_reply(&c, 2, &me, 10, pending.sequence, now), now).is_err());
    assert!(v2::receive(&c, &mut j, &plan_reply(&c, 1, "box/8", 10, pending.sequence, now), now).is_err());
    assert!(v2::receive(&c, &mut j, &plan_reply(&c, 1, &me, 10, pending.sequence + 1, now), now).is_err());
    // tampered on the way
    let mut tampered = plan_reply(&c, 1, &me, 10, pending.sequence, now);
    tampered.payload = tampered.payload.replace("\"stops\":[]", "\"stops\":[1]");
    assert!(v2::receive(&c, &mut j, &tampered, now).is_err());
    // the real one is taken; the same again changes nothing and is no error
    // (a report sent twice before its reply came is answered twice by the
    // controller's replay journal); an older one is refused
    let good = plan_reply(&c, 1, &me, 10, pending.sequence, now);
    v2::receive(&c, &mut j, &good, now).unwrap();
    let next = v2::report(&c, &mut j, now, &key(9)).unwrap();
    let before = serde_json::to_string(&j).unwrap();
    v2::receive(&c, &mut j, &good, now).unwrap();
    assert_eq!(serde_json::to_string(&j).unwrap(), before, "a repeated reply changed the journal");
    let mut forged = plan_reply(&c, 2, &me, 10, pending.sequence, now);
    forged.payload = forged.payload.replace("\"stops\":[]", "\"stops\":[1]");
    v2::receive(&c, &mut j, &forged, now).unwrap();
    assert_eq!(serde_json::to_string(&j).unwrap(), before, "a reply at the taken sequence is never applied");
    assert!(v2::receive(&c, &mut j, &plan_reply(&c, 1, &me, 9, next.sequence, now), now).is_err());
    // an expired one is not either
    assert!(v2::receive(&c, &mut j, &plan_reply(&c, 1, &me, 11, next.sequence, now - 200), now).is_err());
    v2::receive(&c, &mut j, &plan_reply(&c, 1, &me, 11, next.sequence, now), now).unwrap();
}

// A box booted into a new release takes its new configuration before it
// reaches the controller, so plans are not refused as for changed pins while
// the registration refresh cannot run yet; pins that move are still refused.
#[test]
fn a_new_releases_configuration_is_taken_at_start_and_moved_pins_are_not() {
    let c = config();
    let mut j = c.initialize().unwrap();
    let mut next = c.clone();
    next.capacity.cpu_millis = 8000;
    let now = 1_000;
    v2::migrate_if_changed(&next, &mut j).unwrap();
    let pending = v2::report(&next, &mut j, now, &key(9)).unwrap();
    let me = format!("box/{}", next.box_id);
    v2::receive(&next, &mut j, &plan_reply(&next, 1, &me, 10, pending.sequence, now), now).unwrap();
    // unchanged: nothing to do
    v2::migrate_if_changed(&next, &mut j).unwrap();
    // a release moving the controller's key is not taken this way
    let mut moved = next.clone();
    moved.controller_key = public(2);
    assert!(v2::migrate_if_changed(&moved, &mut j).is_err());
}

// Replicated services are placed by the boxes (docs/design/addresses.md,
// Copies across homes): storage's decision starts and stops them, a stale or
// unreadable decision changes nothing, and a plan never starts them
#[test]
fn the_boxes_decision_runs_replicated_services_and_a_plan_does_not() {
    let mut c = config();
    c.copies_file = "/var/lib/storage-key/fleet-copies.json".into();
    let now = 10_000;
    let run = serde_json::json!({ "run": ["git"], "at": now - 5 }).to_string();
    assert_eq!(v2::copies_wanted(&c.contracts, run.as_bytes(), now), Some(vec![(Adapter::PublicGit, true)]));
    let none = serde_json::json!({ "run": [], "at": now }).to_string();
    assert_eq!(v2::copies_wanted(&c.contracts, none.as_bytes(), now), Some(vec![(Adapter::PublicGit, false)]));
    let stale = serde_json::json!({ "run": ["git"], "at": now - 601 }).to_string();
    assert_eq!(v2::copies_wanted(&c.contracts, stale.as_bytes(), now), None);
    let ahead = serde_json::json!({ "run": ["git"], "at": now + 400 }).to_string();
    assert_eq!(v2::copies_wanted(&c.contracts, ahead.as_bytes(), now), None);
    assert_eq!(v2::copies_wanted(&c.contracts, b"not json", now), None);

    struct Seen(Vec<(Adapter, bool)>);
    impl v2::Driver for Seen {
        fn service(&mut self, adapter: Adapter, running: bool) -> Result<(), String> {
            self.0.push((adapter, running));
            Ok(())
        }
        fn job(&mut self, _: &commonty_control_worker::protocol::JobAssignment, _: &str) -> Result<v2::Observation, String> {
            Err("no jobs here".into())
        }
    }
    let mut j = c.initialize().unwrap();
    let a: commonty_control_worker::scheduler::Assignment = serde_json::from_value(serde_json::json!({
        "id": 5, "service": 1, "box_id": 7, "box_epoch": 1, "generation": 1, "contract": "x", "release": "r",
        "resources": resources(), "desired": true, "applied": false, "ready": false, "reservation": "Allocated", "job": null
    }))
    .unwrap();
    j.desired = Some(BoxPlan { release_descriptor: String::new(), report_sequence: 1, epoch: 1, assignments: vec![a], stops: vec![5], events: vec![], slow_until: 0 });
    let mut d = Seen(Vec::new());
    v2::apply(&c, &mut j, &mut d).unwrap();
    assert!(d.0.is_empty(), "a plan started or stopped a replicated service: {:?}", d.0);
}

// The placement let go of stays in the journal for an agent of 0.46, should
// the box boot back into it on its own: that agent takes no plan then, and
// starts what its last plan placed (tests/control/control-vm.py runs the
// released one on such a journal). This agent neither runs it nor says it
// runs, and says it stopped.
#[test]
fn a_placement_let_go_is_kept_for_an_older_agent_and_run_by_none_of_ours() {
    let mut c = config();
    c.copies_file = "/var/lib/storage-key/fleet-copies.json".into();
    let me = format!("box/{}", c.box_id);
    let now = 1_000;
    let mut j = c.initialize().unwrap();
    let a: commonty_control_worker::scheduler::Assignment = serde_json::from_value(serde_json::json!({
        "id": 5, "service": 1, "box_id": 7, "box_epoch": 1, "generation": 1, "contract": "x", "release": "r",
        "resources": resources(), "desired": true, "applied": false, "ready": false, "reservation": "Allocated", "job": null
    }))
    .unwrap();
    // as an agent of 0.46 left it: placed, and running
    j.applied.insert(5, a.clone());
    j.desired = Some(BoxPlan { release_descriptor: String::new(), report_sequence: 1, epoch: 1, assignments: vec![a], stops: vec![], events: vec![], slow_until: 0 });
    struct Nothing;
    impl v2::Driver for Nothing {
        fn service(&mut self, adapter: Adapter, running: bool) -> Result<(), String> {
            panic!("a plan set {adapter:?} {running}");
        }
        fn job(&mut self, _: &commonty_control_worker::protocol::JobAssignment, _: &str) -> Result<v2::Observation, String> {
            Err("no jobs here".into())
        }
    }
    // twice: the plan that stops it, and the ones after it that do not name it
    for (sequence, stops) in [(10, vec![5]), (11, vec![]), (12, vec![])] {
        let pending = v2::report(&c, &mut j, now, &key(9)).unwrap();
        let mut reply = plan_reply(&c, 1, &me, sequence, pending.sequence, now);
        let mut plan: BoxPlan = serde_json::from_str(&reply.payload).unwrap();
        plan.stops = stops.clone();
        reply.payload = serde_json::to_string(&plan).unwrap();
        let reply = reply.sign(&key(1)).unwrap();
        v2::receive(&c, &mut j, &reply, now).unwrap();
        v2::apply(&c, &mut j, &mut Nothing).unwrap();
        let kept = &j.desired.as_ref().unwrap().assignments;
        assert_eq!(kept.iter().map(|a| (a.id, a.desired)).collect::<Vec<_>>(), vec![(5, false)]);
        assert!(j.desired.as_ref().unwrap().stops.is_empty(), "an older agent would stop it at every turn");
        assert!(!j.applied.contains_key(&5));
        assert_eq!(j.stopped, stops);
    }
    // the journal as written names no setting an agent of 0.46 refuses
    let saved = serde_json::to_value(&j).unwrap();
    assert!(saved["installed"].is_object());
    for word in ["copies_file", "provenance"] {
        assert!(saved["installed"].get(word).is_none(), "{word}");
    }
    // and read back, this agent takes it as its own
    let mut back: v2::Journal = serde_json::from_value(saved).unwrap();
    v2::migrate_if_changed(&c, &mut back).unwrap();
    assert_eq!(back.config_digest, j.config_digest);
}

// a box without storage's decision is placed by plans, as before
#[test]
fn without_storage_a_plan_still_runs_replicated_services() {
    let c = config();
    assert!(c.copies_file.is_empty() && !c.by_boxes(&c.contracts[0]));
}

// one service that does not start, and another after it
#[test]
fn one_service_that_fails_does_not_keep_the_others_from_starting() {
    let mut c = config();
    let mut j = c.initialize().unwrap();
    let mut second = c.contracts[0].clone();
    second.id = 3;
    second.adapter = Adapter::SealedMail;
    c.contracts.push(second);
    let a = |id: u64, service: u64| -> commonty_control_worker::scheduler::Assignment { serde_json::from_value(serde_json::json!({
        "id": id, "service": service, "box_id": 7, "box_epoch": 1, "generation": 1, "contract": "x", "release": "r",
        "resources": resources(), "desired": true, "applied": false, "ready": false, "reservation": "Allocated", "job": null
    })).unwrap() };
    j.desired = Some(BoxPlan { release_descriptor: String::new(), report_sequence: 1, epoch: 1, assignments: vec![a(5, 1), a(6, 3)], stops: vec![], events: vec![], slow_until: 0 });
    struct GitFails(Vec<Adapter>);
    impl v2::Driver for GitFails {
        fn service(&mut self, adapter: Adapter, _: bool) -> Result<(), String> {
            if adapter == Adapter::PublicGit { return Err("installed service transition failed".into()); }
            self.0.push(adapter);
            Ok(())
        }
        fn job(&mut self, _: &commonty_control_worker::protocol::JobAssignment, _: &str) -> Result<v2::Observation, String> { Err("none".into()) }
    }
    let mut d = GitFails(vec![]);
    let r = v2::apply(&c, &mut j, &mut d);
    assert_eq!(d.0, [Adapter::SealedMail], "mail never started: {r:?}");
}
