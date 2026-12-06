use commonty_control_agent::{
    apply, save, verify_plan, Config as AgentConfig, GitService, Journal,
};
use commonty_control_worker::{
    service::{self, Assignment, BoxPin, Config, Contract, Plan, Report, State},
    wire::{digest, Envelope},
};
use ed25519_dalek::SigningKey;
fn key(id: u8) -> SigningKey {
    SigningKey::from_bytes(&[id; 32])
}
fn config() -> Config {
    Config {
        fleet: "aa".repeat(32),
        epoch: 1,
        boxes: (1..=3)
            .map(|id| BoxPin {
                id,
                key: hex::encode(key(id as u8).verifying_key().to_bytes()),
                epoch: 1,
                home: format!("home-{id}"),
                cpu: 2,
                memory: 2048,
                release: "bb".repeat(32),
            })
            .collect(),
        contracts: vec![Contract {
            id: 1,
            digest: "cc".repeat(32),
            adapter: "public-git-v1".into(),
            release: "bb".repeat(32),
            cpu: 1,
            memory: 512,
            replicas: 2,
            private: false,
        }],
    }
}
fn request(config: &Config, id: u64, sequence: u64, now: u64, stopped: Vec<u64>) -> Envelope {
    Envelope {
        fleet: config.fleet.clone(),
        audience: "controller".into(),
        sender: id,
        epoch: 1,
        sequence,
        expires: now + 90,
        operation: "report".into(),
        payload: serde_json::to_string(&Report {
            release: "bb".repeat(32),
            ready: true,
            stopped,
            applied: vec![],
        })
        .unwrap(),
        signature: String::new(),
    }
    .sign(&key(id as u8))
    .unwrap()
}
fn transact(
    config: &Config,
    state: &mut State,
    request: &Envelope,
    now: u64,
) -> Result<Envelope, String> {
    // The native harness has the same commit boundary as the SQLite adapter:
    // process on a restored private snapshot, commit all or discard all.
    let mut next: State = serde_json::from_slice(&serde_json::to_vec(state).unwrap()).unwrap();
    let reply = service::exchange(config, &mut next, request, now, &key(9))?;
    *state = serde_json::from_slice(&serde_json::to_vec(&next).unwrap()).unwrap();
    Ok(reply)
}
fn agent_config(config: &Config, id: u64) -> AgentConfig {
    AgentConfig {
        fleet: config.fleet.clone(),
        box_id: id,
        box_epoch: 1,
        controller_epoch: 1,
        controller_key: hex::encode(key(9).verifying_key().to_bytes()),
        endpoint: "https://controller.invalid/exchange".into(),
        release: "bb".repeat(32),
        contracts: config.contracts.clone(),
    }
}
#[test]
fn one_box_degrades_then_spreads_and_stays_stable() {
    let c = config();
    let mut s = State::new(&c, 0).unwrap();
    transact(&c, &mut s, &request(&c, 1, 1, 0, vec![]), 0).unwrap();
    assert_eq!(s.assignments.len(), 1);
    transact(&c, &mut s, &request(&c, 2, 1, 1, vec![]), 1).unwrap();
    let ids: Vec<_> = s.assignments.iter().map(|a| a.id).collect();
    transact(&c, &mut s, &request(&c, 3, 1, 2, vec![]), 2).unwrap();
    assert_eq!(ids, s.assignments.iter().map(|a| a.id).collect::<Vec<_>>());
    assert_eq!(
        s.assignments.iter().map(|a| a.box_id).collect::<Vec<_>>(),
        vec![1, 2]
    );
}
#[test]
fn individual_loss_falls_back_and_holds_old_reservation_until_stop() {
    let c = config();
    let mut s = State::new(&c, 0).unwrap();
    for id in 1..=3 {
        transact(&c, &mut s, &request(&c, id, 1, 0, vec![]), 0).unwrap();
    }
    let old = s.assignments[0].id;
    transact(&c, &mut s, &request(&c, 2, 2, 90, vec![]), 90).unwrap();
    transact(&c, &mut s, &request(&c, 3, 2, 121, vec![]), 121).unwrap();
    assert_eq!(
        s.assignments
            .iter()
            .filter(|a| a.desired)
            .map(|a| a.box_id)
            .collect::<Vec<_>>(),
        vec![2, 3]
    );
    assert!(s.assignments.iter().any(|a| a.id == old && !a.desired));
    // Another box cannot release the failed box's reservation.
    transact(&c, &mut s, &request(&c, 2, 3, 122, vec![old]), 122).unwrap();
    assert!(s.assignments.iter().any(|a| a.id == old));
    let response = transact(&c, &mut s, &request(&c, 1, 2, 123, vec![]), 123).unwrap();
    assert!(serde_json::from_str::<Plan>(&response.payload)
        .unwrap()
        .stop
        .contains(&old));
    transact(&c, &mut s, &request(&c, 1, 3, 124, vec![old]), 124).unwrap();
    assert!(!s.assignments.iter().any(|a| a.id == old));
}
#[test]
fn restart_partition_and_clock_regression_do_not_mass_replace() {
    let c = config();
    let mut s = State::new(&c, 0).unwrap();
    for id in 1..=3 {
        transact(&c, &mut s, &request(&c, id, 1, 0, vec![]), 0).unwrap();
    }
    let original = s.assignments.clone();
    service::reconcile(&c, &mut s, 1000).unwrap();
    assert_eq!(s.assignments, original);
    transact(&c, &mut s, &request(&c, 3, 2, 1001, vec![]), 1001).unwrap();
    assert_eq!(s.assignments, original);
    service::reconcile(&c, &mut s, 10).unwrap();
    assert_eq!(s.assignments, original);
}
#[test]
fn exact_retry_replays_outbox_conflicting_retry_cannot_reserve() {
    let c = config();
    let mut s = State::new(&c, 0).unwrap();
    let req = request(&c, 1, 1, 0, vec![]);
    let reply = transact(&c, &mut s, &req, 0).unwrap();
    let bytes = serde_json::to_vec(&s).unwrap();
    assert_eq!(transact(&c, &mut s, &req, 1).unwrap(), reply);
    assert_eq!(serde_json::to_vec(&s).unwrap(), bytes);
    let conflict = request(&c, 1, 1, 1, vec![]);
    assert!(transact(&c, &mut s, &conflict, 1).is_err());
    assert_eq!(serde_json::to_vec(&s).unwrap(), bytes);
}
#[test]
fn private_and_insufficient_capacity_queue_without_any_assignment() {
    for private in [false, true] {
        let mut c = config();
        c.contracts[0].private = private;
        if !private {
            c.contracts[0].memory = 9999;
        }
        let mut s = State::new(&c, 0).unwrap();
        let r = transact(&c, &mut s, &request(&c, 1, 1, 0, vec![]), 0).unwrap();
        assert!(s.assignments.is_empty());
        assert_eq!(
            serde_json::from_str::<Plan>(&r.payload).unwrap().queued,
            vec![1]
        );
    }
}
#[test]
fn unauthenticated_reports_cannot_create_state_and_plan_scope_is_bound() {
    let c = config();
    let mut s = State::new(&c, 0).unwrap();
    let before = serde_json::to_vec(&s).unwrap();
    let mut forged = request(&c, 1, 1, 0, vec![]);
    forged.sender = 2;
    assert!(transact(&c, &mut s, &forged, 0).is_err());
    assert_eq!(serde_json::to_vec(&s).unwrap(), before);
    let response = transact(&c, &mut s, &request(&c, 1, 1, 0, vec![]), 0).unwrap();
    let j = Journal {
        sequence: 1,
        ..Journal::default()
    };
    assert!(verify_plan(&agent_config(&c, 1), &j, &response, 0).is_ok());
    assert!(verify_plan(&agent_config(&c, 2), &j, &response, 0).is_err());
    assert!(verify_plan(&agent_config(&c, 1), &j, &response, 121).is_err());
}
#[test]
fn malicious_controller_cannot_run_uninstalled_or_private_code() {
    let c = config();
    let mut s = State::new(&c, 0).unwrap();
    let mut response = transact(&c, &mut s, &request(&c, 1, 1, 0, vec![]), 0).unwrap();
    let mut p: Plan = serde_json::from_str(&response.payload).unwrap();
    p.assignments[0].contract = "dd".repeat(32);
    response.payload = serde_json::to_string(&p).unwrap();
    response = response.sign(&key(9)).unwrap();
    assert!(verify_plan(
        &agent_config(&c, 1),
        &Journal {
            sequence: 1,
            ..Journal::default()
        },
        &response,
        0
    )
    .is_err());
    let mut c2 = agent_config(&c, 1);
    c2.contracts[0].private = true;
    assert!(verify_plan(
        &c2,
        &Journal {
            sequence: 1,
            ..Journal::default()
        },
        &response,
        0
    )
    .is_err());
}
#[derive(Default)]
struct Git {
    running: bool,
    fail: bool,
}
impl GitService for Git {
    fn ensure_running(&mut self) -> Result<(), String> {
        if self.fail {
            return Err("crash".into());
        }
        self.running = true;
        Ok(())
    }
    fn ensure_stopped(&mut self) -> Result<(), String> {
        self.running = false;
        Ok(())
    }
}
#[test]
fn durable_agent_replays_interrupted_apply_and_keeps_running_without_controller() {
    let c = config();
    let mut s = State::new(&c, 0).unwrap();
    let r = transact(&c, &mut s, &request(&c, 1, 1, 0, vec![]), 0).unwrap();
    let mut j = Journal {
        sequence: 1,
        ..Journal::default()
    };
    let p = verify_plan(&agent_config(&c, 1), &j, &r, 0).unwrap();
    j.high_water = p.generation;
    j.plan_digest = digest(r.payload.as_bytes());
    j.desired = Some(p);
    j.owns_git = true;
    let path = std::env::temp_dir().join(format!(
        "commonty-control-{}-journal.json",
        std::process::id()
    ));
    save(&path, &j).unwrap();
    assert!(apply(
        &mut j,
        &mut Git {
            fail: true,
            ..Git::default()
        }
    )
    .is_err());
    let mut restored: Journal = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let mut git = Git::default();
    apply(&mut restored, &mut git).unwrap();
    assert!(git.running);
    for _ in 0..10 {
        apply(&mut restored, &mut git).unwrap();
    }
    assert!(git.running);
    assert_eq!(restored.applied.len(), 1);
    let mut older = r.clone();
    let mut oldplan: Plan = serde_json::from_str(&r.payload).unwrap();
    oldplan.generation = 0;
    older.payload = serde_json::to_string(&oldplan).unwrap();
    older = older.sign(&key(9)).unwrap();
    assert!(verify_plan(&agent_config(&c, 1), &restored, &older, 0).is_err());
    std::fs::remove_file(path).unwrap();
}
#[test]
fn failed_commit_does_not_emit_or_reserve_a_second_plan() {
    let c = config();
    let durable = State::new(&c, 0).unwrap();
    let request = request(&c, 1, 1, 0, vec![]);
    let mut uncommitted = durable.clone();
    let first = service::exchange(&c, &mut uncommitted, &request, 0, &key(9)).unwrap();
    // Simulated crash before the single SQLite write: forget uncommitted state.
    let mut restored = durable;
    let retry = transact(&c, &mut restored, &request, 0).unwrap();
    assert_eq!(first, retry);
    assert_eq!(restored.assignments.len(), 1);
}
#[test]
fn capacity_and_identifier_exhaustion_fail_closed() {
    let c = config();
    let mut s = State::new(&c, 0).unwrap();
    s.generation = u64::MAX;
    assert!(transact(&c, &mut s, &request(&c, 1, 1, 0, vec![]), 0).is_err());
    assert!(s.assignments.is_empty());
    let _: Option<Assignment> = None;
}
