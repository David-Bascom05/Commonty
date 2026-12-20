// Admins' orders to the controller, checked against a real names log: only a
// current admin's device, fresh, for this exact action, each order once; a
// member, a demoted admin, a removed device, a replay or a names log that is
// not there are all refused (admin.rs).
use commonty_accounts::transport::Local;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action as LogAction, Entry};
use commonty_accounts_worker::fleet::{admin_bytes, AdminCommand};
use commonty_accounts_worker::service::{Service as Worker, State};
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_control_worker::{
    admin::{scope, Action, Order},
    contracts::*,
    engine::{Config, Engine},
    protocol::ResourceRequest,
    scheduler::{Lifecycle, Node, Service},
};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::collections::BTreeMap;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}
fn hexkey(i: u8) -> String {
    hex::encode(Speaker::public(&key(i)))
}
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}
fn admin_ssh() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

// david (devices 2) is the first member and an admin; ravi (device 4) a member
struct World {
    u: Users,
    fleet: [u8; 32],
    david: [u8; 32],
    ravi: [u8; 32],
}
fn world() -> World {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin_ssh().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = now();
    let u = Users::new(Box::new(local), fleet, admins);
    let st = u.state().unwrap();
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: LogAction::Invite(Speaker::public(&key(1))), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin_ssh(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let david = u.sign_up(&key(1), "david", &key(5), &key(2), None).unwrap();
    u.invite(&david, &key(2), &Speaker::public(&key(3)), None, None).unwrap();
    let ravi = u.sign_up(&key(3), "ravi", &key(6), &key(4), None).unwrap();
    World { u, fleet, david, ravi }
}
fn state(w: &World) -> (State, u64) {
    (w.u.state().unwrap(), w.u.records().len() as u64)
}

fn resources(cpu: u64) -> ResourceRequest {
    ResourceRequest { cpu_millis: cpu, memory_bytes: cpu * 1024, scratch_bytes: 0, named: vec![] }
}
fn git() -> ServiceContract {
    ServiceContract {
        schema: 2,
        id: 1,
        adapter: Adapter::PublicGit,
        mode: Mode::Replicated,
        resources: resources(100),
        architectures: vec!["x86_64".into()],
        capabilities: vec![],
        dependencies: vec![],
        data: DataClass::PublicVerified,
        verifier: OutputVerifier::ContentDigest,
        scaling: Scaling { minimum: 1, maximum: 4, demand_per_instance: 100, trusted_ingress: true },
        readiness: Readiness { path: "/ready".into(), digest: None, needs_data: false },
        effect: EffectClass::Pure,
        safe_overlap: true,
        checkpoint_format: None,
        state_format: 1,
        compatible_state: vec![1],
        required_features: vec![],
        requirements: vec![],
    }
}
use commonty_control_worker::protocol::EffectClass;

// three boxes, public Git installed on each (placed by the boxes)
fn engine(t: u64) -> Engine {
    let mut e = Engine::new(1, t).unwrap();
    e.state.recovery_until = t;
    e.state.authority_until = u64::MAX;
    e.releases.high_water = 3;
    e.state.services.insert(1, Service {
        contract: git(), digest: hex::encode([1; 32]), release: hex::encode([9; 32]), release_counter: 3,
        desired: 2, demand: 0, window_start: t, window_count: 0, low_since: None, paused: false, bounds: None,
    });
    for id in 1..=3u64 {
        e.state.nodes.insert(id, Node {
            id, epoch: 1, key: hexkey(100 + id as u8), name: format!("box{id}"), endpoint: None,
            origins: BTreeMap::new(), legacy_home: Default::default(), architecture: "x86_64".into(),
            capabilities: vec![], capacity: resources(1000), headroom: resources(100),
            installed: BTreeMap::from([(1, hex::encode([1; 32]))]), release: hex::encode([9; 32]),
            release_counter: 3, lifecycle: Lifecycle::Active, sequence: 0, seen: t, admission_backoff: 0, observed: Default::default(), report_minute: 0, reports: 0,
        });
    }
    e.reconcile(t).unwrap();
    e
}
fn placed(e: &Engine) -> usize {
    e.state.assignments.values().filter(|a| a.desired && a.service == 1).count()
}

fn order(w: &World, device: &SigningKey, account: [u8; 32], action: Action, sequence: u64, count: u64) -> Order {
    let at = now();
    let mut command = AdminCommand {
        fleet: w.fleet,
        account,
        by: Speaker::public(device),
        names_count: count,
        sequence,
        issued_at: at,
        expires_at: at + 20,
        scope: commonty_control_worker::authority::key(&scope(&hex::encode(w.fleet), &action).unwrap()).unwrap(),
        signature: String::new(),
    };
    command.signature = hex::encode(Speaker::sign(device, &admin_bytes(&command)));
    Order { command, action }
}

// through the client path, as the Worker takes it: a challenge, then the order
fn ask(e: &mut Engine, w: &World, device: &SigningKey, payload: String, accounts: Option<(&State, u64)>) -> Result<String, String> {
    let signer = key(250);
    let config = Config { fleet: hex::encode(w.fleet), controller: hex::encode(Speaker::public(&signer)), epoch: 1 };
    let subject = hex::encode(Speaker::public(device));
    static N: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // a source per ask: challenges are capped at eight a source
    let home = format!("home-{n}");
    let mut req = commonty_control_worker::authority::ClientRequest {
        subject: subject.clone(),
        nonce: hex::encode([n; 32]),
        expires: now() + 30, operation: "challenge".into(), payload: "null".into(), signature: String::new(),
    };
    req.signature = hex::encode(Speaker::sign(device, &req.bytes(&config.fleet).unwrap()));
    let reply = e.client(&config, &req, accounts, &home, now(), &signer)?;
    let challenge: commonty_control_worker::authority::Challenge = serde_json::from_str(&reply.payload).unwrap();
    let mut req = commonty_control_worker::authority::ClientRequest {
        subject, nonce: challenge.nonce, expires: now() + 30, operation: "admin".into(), payload, signature: String::new(),
    };
    req.signature = hex::encode(Speaker::sign(device, &req.bytes(&config.fleet).unwrap()));
    Ok(e.client(&config, &req, accounts, &home, now(), &signer)?.payload)
}
fn send(e: &mut Engine, w: &World, device: &SigningKey, o: &Order) -> Result<String, String> {
    let (st, count) = state(w);
    ask(e, w, device, serde_json::to_string(o).unwrap(), Some((&st, count)))
}

// the controller places what runs on every box (public Git and the mail
// fetchers are placed by the boxes themselves, docs/design/addresses.md):
// public Git as a per-box service here, to show a pause and a resume
fn per_box(e: &mut Engine, t: u64) {
    e.state.services.get_mut(&1).unwrap().contract.mode = Mode::PerBox;
    e.reconcile(t).unwrap();
}

#[test]
fn a_current_admin_pauses_and_resumes_a_rollout_and_placement_follows() {
    let w = world();
    let mut e = engine(now());
    // replicated, the controller places none of it
    assert_eq!(placed(&e), 0);
    per_box(&mut e, now());
    assert_eq!(placed(&e), 3);
    let (_, count) = state(&w);
    send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::PauseRollout { counter: 3 }, 1, count)).unwrap();
    assert!(e.state.services[&1].paused);
    // a paused release places nothing new: a box that comes is given none
    let mut fourth = e.state.nodes[&3].clone();
    fourth.id = 4;
    fourth.key = hexkey(104);
    e.state.nodes.insert(4, fourth);
    let later = now() + 60;
    for n in e.state.nodes.values_mut() {
        n.seen = later;
    }
    e.reconcile(later).unwrap();
    assert_eq!(placed(&e), 3);
    // resumed, the new box gets its instance
    let (_, count) = state(&w);
    send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::ResumeRollout { counter: 3 }, 2, count)).unwrap();
    assert!(!e.state.services[&1].paused);
    e.reconcile(later).unwrap();
    assert_eq!(placed(&e), 4);
    // the log reads the two orders back
    let log: serde_json::Value = serde_json::from_str(&send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::Log, 3, count)).unwrap()).unwrap();
    assert_eq!(log.as_array().unwrap().len(), 2);
}

#[test]
fn a_member_a_stranger_a_replay_or_another_action_are_refused() {
    let w = world();
    let mut e = engine(now());
    let (_, count) = state(&w);
    let pause = |_: u64| Action::PauseRollout { counter: 3 };
    // ravi is a member, not an admin, signing for himself or naming david
    assert!(send(&mut e, &w, &key(4), &order(&w, &key(4), w.ravi, pause(1), 1, count)).is_err());
    assert!(send(&mut e, &w, &key(4), &order(&w, &key(4), w.david, pause(1), 1, count)).is_err());
    // a key that speaks for nobody
    assert!(send(&mut e, &w, &key(77), &order(&w, &key(77), w.david, pause(1), 1, count)).is_err());
    let ok = order(&w, &key(2), w.david, pause(1), 5, count);
    send(&mut e, &w, &key(2), &ok).unwrap();
    // the same order again, or an older one, is refused
    assert!(send(&mut e, &w, &key(2), &ok).is_err());
    assert!(send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::ResumeRollout { counter: 3 }, 4, count)).is_err());
    // an order signed for one action does not carry another
    let mut swapped = order(&w, &key(2), w.david, Action::ResumeRollout { counter: 3 }, 6, count);
    swapped.action = Action::Withdraw { counter: 3 };
    assert!(send(&mut e, &w, &key(2), &swapped).is_err());
    // an order naming more of the log than the controller has read
    assert!(send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::ResumeRollout { counter: 3 }, 7, count + 5)).is_err());
    // nothing of these changed the pause
    assert!(e.releases.paused.contains(&3));
}

#[test]
fn without_the_names_log_nothing_is_done() {
    let w = world();
    let mut e = engine(now());
    let (_, count) = state(&w);
    let o = order(&w, &key(2), w.david, Action::PauseRollout { counter: 3 }, 1, count);
    assert!(ask(&mut e, &w, &key(2), serde_json::to_string(&o).unwrap(), None).is_err());
    assert!(e.releases.paused.is_empty());
}

#[test]
fn a_demoted_admin_or_a_removed_device_loses_the_power_at_once() {
    let w = world();
    let mut e = engine(now());
    // ravi made an admin can order; made a member again he cannot
    assert!(w.u.make_admin(&w.david, &key(2), &w.ravi).unwrap());
    let (_, count) = state(&w);
    send(&mut e, &w, &key(4), &order(&w, &key(4), w.ravi, Action::PauseRollout { counter: 3 }, 1, count)).unwrap();
    w.u.make_member(&w.david, &key(2), &w.ravi).unwrap();
    let (_, count) = state(&w);
    assert!(send(&mut e, &w, &key(4), &order(&w, &key(4), w.ravi, Action::ResumeRollout { counter: 3 }, 2, count)).is_err());
    // a device of david's that is removed stops speaking for him
    w.u.add_way(&w.david, &key(2), &key(9), commonty_accounts_core::signin::DEVICE, None).unwrap();
    let (_, count) = state(&w);
    send(&mut e, &w, &key(9), &order(&w, &key(9), w.david, Action::ResumeRollout { counter: 3 }, 3, count)).unwrap();
    w.u.remove_way(&w.david, &key(2), &Speaker::public(&key(9))).unwrap();
    let (_, count) = state(&w);
    assert!(send(&mut e, &w, &key(9), &order(&w, &key(9), w.david, Action::PauseRollout { counter: 3 }, 4, count)).is_err());
}

#[test]
fn withdraw_exclude_and_scale_take_effect_and_stay_inside_the_contract() {
    let w = world();
    let mut e = engine(now());
    let (_, count) = state(&w);
    // bounds for a replicated service: inside the contract's 1..4, 0 or 9
    // refused (the boxes place it; the bounds are the admin's word kept)
    assert!(send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::Scale { service: 1, minimum: 0, maximum: 1 }, 1, count)).is_err());
    assert!(send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::Scale { service: 1, minimum: 1, maximum: 9 }, 2, count)).is_err());
    send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::Scale { service: 1, minimum: 1, maximum: 1 }, 3, count)).unwrap();
    assert_eq!(e.state.services[&1].bounds(), (1, 1));
    assert_eq!(placed(&e), 0, "the controller places no replicated service");
    // a box taken out loses what the controller placed on it
    per_box(&mut e, now());
    let on: Vec<u64> = e.state.assignments.values().filter(|a| a.desired).map(|a| a.box_id).collect();
    send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::Exclude { box_key: hexkey(100 + on[0] as u8) }, 4, count)).unwrap();
    assert_eq!(e.state.nodes[&on[0]].lifecycle, Lifecycle::Revoked);
    assert!(e.state.assignments.values().filter(|a| a.desired).all(|a| a.box_id != on[0]));
    assert_eq!(placed(&e), 2);
    assert!(e.was_excluded(on[0], &hexkey(100 + on[0] as u8)));
    // a withdrawn release: its boxes get nothing, and it is never admitted again
    send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::Withdraw { counter: 3 }, 5, count)).unwrap();
    assert_eq!(placed(&e), 0);
    assert!(e.releases.withdrawn.contains(&3));
    // a release never seen cannot be paused or withdrawn
    assert!(send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::Withdraw { counter: 99 }, 6, count)).is_err());
}

#[test]
fn a_new_contract_narrower_than_an_admins_bounds_wins() {
    let w = world();
    let mut e = engine(now());
    let (_, count) = state(&w);
    send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::Scale { service: 1, minimum: 3, maximum: 4 }, 1, count)).unwrap();
    assert_eq!(e.state.services[&1].bounds(), (3, 4));
    // a release narrows the contract to 1..2: the admin's 3..4 no longer applies
    let s = e.state.services.get_mut(&1).unwrap();
    s.contract.scaling.maximum = 2;
    assert_eq!(s.bounds(), (1, 2));
    e.state.demand(1, 0, now()).unwrap();
    assert!(e.state.services[&1].desired <= 2);
    // or changes its mode: bounds are for replicated services only
    let s = e.state.services.get_mut(&1).unwrap();
    s.contract.scaling.maximum = 4;
    s.contract.mode = Mode::PerBox;
    assert_eq!(s.bounds(), (1, 4));
}

// each refusal says why, as a status and a short code the app shows
fn code(r: Result<String, String>) -> (u16, String) {
    let e = r.unwrap_err();
    let (status, rest) = commonty_control_worker::admin::refusal(&e).unwrap_or_else(|| panic!("not a refusal: {e}"));
    (status, rest.split(':').next().unwrap().to_string())
}
#[test]
fn refusals_carry_a_status_and_a_reason() {
    let w = world();
    let mut e = engine(now());
    let (st, count) = state(&w);
    let pause = Action::PauseRollout { counter: 3 };
    assert_eq!(code(send(&mut e, &w, &key(4), &order(&w, &key(4), w.ravi, pause.clone(), 1, count))), (403, "not-admin".into()));
    assert_eq!(code(send(&mut e, &w, &key(77), &order(&w, &key(77), w.david, pause.clone(), 1, count))), (403, "not-speaker".into()));
    assert_eq!(code(send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, pause.clone(), 1, count + 5))), (409, "names-log-ahead".into()));
    let mut swapped = order(&w, &key(2), w.david, pause.clone(), 1, count);
    swapped.action = Action::Withdraw { counter: 3 };
    assert_eq!(code(send(&mut e, &w, &key(2), &swapped)), (400, "wrong-action".into()));
    send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, pause.clone(), 2, count)).unwrap();
    assert_eq!(code(send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, pause.clone(), 2, count))), (409, "stale-sequence".into()));
    let mut old = order(&w, &key(2), w.david, pause.clone(), 3, count);
    old.command.issued_at -= 100;
    old.command.expires_at -= 100;
    old.command.signature = hex::encode(Speaker::sign(&key(2), &admin_bytes(&old.command)));
    assert_eq!(code(send(&mut e, &w, &key(2), &old)), (409, "expired".into()));
    assert_eq!(code(send(&mut e, &w, &key(2), &order(&w, &key(2), w.david, Action::Withdraw { counter: 99 }, 4, count))), (404, "no-such-release".into()));
    assert_eq!(code(send(&mut e, &w, &key(4), &order(&w, &key(2), w.david, pause.clone(), 5, count))), (403, "not-signer".into()));
    let o = order(&w, &key(2), w.david, pause, 6, count);
    assert_eq!(code(ask(&mut e, &w, &key(2), serde_json::to_string(&o).unwrap(), None)), (503, "names-log-unavailable".into()));
    assert_eq!(code(ask(&mut e, &w, &key(2), "{}".into(), Some((&st, count)))), (400, "bad-order".into()));
}

// A member's Windows licence is a signed attestation of one of their devices,
// checked against the names log, kept as signed; forged, from a removed
// device, or with the names log away it does not count.
fn attest(w: &World, device: &SigningKey, account: [u8; 32], edition: commonty_control_worker::protocol::Edition) -> commonty_control_worker::entitlement::Attestation {
    let mut a = commonty_control_worker::entitlement::Attestation {
        account: hex::encode(account), kind: "windows".into(), edition, at: now(),
        device: hex::encode(Speaker::public(device)), signature: String::new(),
    };
    a.signature = hex::encode(Speaker::sign(device, &a.bytes(&hex::encode(w.fleet))));
    a
}
fn ask_op(e: &mut Engine, w: &World, device: &SigningKey, op: &str, payload: String, accounts: Option<(&State, u64)>) -> Result<String, String> {
    let signer = key(250);
    let config = Config { fleet: hex::encode(w.fleet), controller: hex::encode(Speaker::public(&signer)), epoch: 1 };
    let subject = hex::encode(Speaker::public(device));
    static N: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(100);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let home = format!("home-e{n}");
    let mut req = commonty_control_worker::authority::ClientRequest {
        subject: subject.clone(), nonce: hex::encode([n; 32]), expires: now() + 30, operation: "challenge".into(), payload: "null".into(), signature: String::new(),
    };
    req.signature = hex::encode(Speaker::sign(device, &req.bytes(&config.fleet).unwrap()));
    let reply = e.client(&config, &req, accounts, &home, now(), &signer)?;
    let challenge: commonty_control_worker::authority::Challenge = serde_json::from_str(&reply.payload).unwrap();
    let mut req = commonty_control_worker::authority::ClientRequest {
        subject, nonce: challenge.nonce, expires: now() + 30, operation: op.into(), payload, signature: String::new(),
    };
    req.signature = hex::encode(Speaker::sign(device, &req.bytes(&config.fleet).unwrap()));
    Ok(e.client(&config, &req, accounts, &home, now(), &signer)?.payload)
}

#[test]
fn an_entitlement_is_a_signed_attestation_and_stops_counting_when_its_device_goes() {
    use commonty_control_worker::protocol::Edition;
    let w = world();
    let mut e = engine(now());
    let give = |e: &mut Engine, by: &SigningKey, a: &commonty_control_worker::entitlement::Attestation| {
        let (st, count) = state(&w);
        ask_op(e, &w, by, "entitlement", serde_json::to_string(a).unwrap(), Some((&st, count)))
    };
    // forged: signed by a key that is not ravi's, or altered after signing
    assert!(give(&mut e, &key(4), &attest(&w, &key(77), w.ravi, Edition::Pro)).is_err());
    let mut altered = attest(&w, &key(4), w.ravi, Edition::Home);
    altered.edition = Edition::Enterprise;
    assert!(give(&mut e, &key(4), &altered).is_err());
    // david's device attesting for ravi's account
    assert!(give(&mut e, &key(2), &attest(&w, &key(2), w.ravi, Edition::Pro)).is_err());
    // the names log away: refused
    let a = attest(&w, &key(4), w.ravi, Edition::Pro);
    assert!(ask_op(&mut e, &w, &key(4), "entitlement", serde_json::to_string(&a).unwrap(), None).is_err());
    assert!(e.state.entitlements.is_empty());
    // a device ravi adds attests; the attestation is kept as signed
    w.u.add_way(&w.ravi, &key(4), &key(13), commonty_accounts_core::signin::DEVICE, None).unwrap();
    let a = attest(&w, &key(13), w.ravi, Edition::Pro);
    let reference: String = serde_json::from_str(&give(&mut e, &key(13), &a).unwrap()).unwrap();
    assert_eq!(e.state.entitlements[&reference], a);
    // that device removed: at the next names-log read the attestation goes
    w.u.remove_way(&w.ravi, &key(4), &Speaker::public(&key(13))).unwrap();
    let (st, count) = state(&w);
    e.accounts_changed(&hex::encode(w.fleet), &st, count, now(), now() + 600, &key(250)).unwrap();
    assert!(!e.state.entitlements.contains_key(&reference));
    // given again from a current device, then taken back by the member
    let reference: String = serde_json::from_str(&give(&mut e, &key(4), &attest(&w, &key(4), w.ravi, Edition::Pro)).unwrap()).unwrap();
    let (st, count) = state(&w);
    let revoke = json!({ "account": hex::encode(w.ravi), "kind": "windows" }).to_string();
    assert!(ask_op(&mut e, &w, &key(2), "entitlement-revoke", revoke.clone(), Some((&st, count))).is_err());
    ask_op(&mut e, &w, &key(4), "entitlement-revoke", revoke, Some((&st, count))).unwrap();
    assert!(!e.state.entitlements.contains_key(&reference));
}
