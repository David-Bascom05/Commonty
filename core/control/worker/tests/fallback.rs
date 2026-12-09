// Public sites with the controller away (fallback.rs): only pinned boxes the
// deploy names, never one excluded, only ones seen Active in the last day,
// only for a public service, with its readiness contract.
use commonty_control_worker::{
    contracts::*,
    deployment::{Deployment, Pin},
    engine::{Config, Engine},
    fallback::{origins, Snapshot},
    protocol::{EffectClass, ResourceRequest},
    scheduler::{Lifecycle, Node, Service},
};
use std::collections::BTreeMap;

fn resources() -> ResourceRequest {
    ResourceRequest { cpu_millis: 100, memory_bytes: 1 << 20, scratch_bytes: 0, named: vec![] }
}
fn contract(id: u64, adapter: Adapter, mode: Mode, data: DataClass, verifier: OutputVerifier) -> ServiceContract {
    ServiceContract {
        schema: 2, id, adapter, mode, resources: resources(), architectures: vec!["x86_64".into()],
        capabilities: vec![], dependencies: vec![], data, verifier,
        scaling: Scaling { minimum: 1, maximum: 4, demand_per_instance: 100, trusted_ingress: false },
        readiness: Readiness { path: "/api/v1/health".into(), digest: Some("ab".repeat(32)), needs_data: true },
        effect: EffectClass::Idempotent, safe_overlap: true, checkpoint_format: None, state_format: 1,
        compatible_state: vec![], required_features: vec![], requirements: vec![],
    }
}
fn node(id: u64, seen: u64) -> Node {
    Node {
        id, epoch: 1, key: hex::encode([id as u8; 32]), name: format!("home{id}"), endpoint: None, origins: BTreeMap::new(),
        home: format!("home{id}"), architecture: "x86_64".into(), capabilities: vec![], capacity: resources(),
        headroom: ResourceRequest { cpu_millis: 1, memory_bytes: 1, scratch_bytes: 0, named: vec![] },
        installed: BTreeMap::new(), release: String::new(), release_counter: 0, lifecycle: Lifecycle::Active,
        sequence: 0, seen, admission_backoff: 0, observed: Default::default(), report_minute: 0, reports: 0,
    }
}
fn world(now: u64) -> (Engine, Deployment) {
    let mut e = Engine::new(1, now).unwrap();
    for (id, c) in [
        (1, contract(1, Adapter::PublicGit, Mode::Replicated, DataClass::PublicVerified, OutputVerifier::ContentDigest)),
        (3, contract(3, Adapter::SealedMail, Mode::Replicated, DataClass::Sealed, OutputVerifier::DurableMailReceipt)),
    ] {
        e.state.services.insert(id, Service {
            contract: c, digest: String::new(), release: String::new(), release_counter: 1, desired: 2, demand: 0,
            window_start: 0, window_count: 0, low_since: None, paused: false, bounds: None,
        });
    }
    let mut pins = Vec::new();
    for id in 1..=3u64 {
        let n = node(id, now - 60);
        e.state.nodes.insert(id, n.clone());
        pins.push(Pin {
            node: n,
            origins: BTreeMap::from([(1, format!("https://git-home{id}.example.org")), (3, format!("https://mail-home{id}.example.org"))]),
            release_box: String::new(),
        });
    }
    let deployment = Deployment {
        control: Config { fleet: "00".repeat(32), controller: "00".repeat(32), epoch: 1 },
        box_domain: None, release_keys: vec!["k".into()], admin_keys: vec![], pins, installed: BTreeMap::new(),
        resources: vec![], sites: BTreeMap::new(), tunnels: None,
    };
    (e, deployment)
}

#[test]
fn an_excluded_pin_is_never_used_and_others_carry_the_site() {
    let now = 1_800_000_000;
    let (mut e, d) = world(now);
    // home2 is taken out by an admin
    e.state.exclude(2, 1, 1, Lifecycle::Revoked).unwrap();
    e.tombstone();
    let snap = Snapshot::of(&e, now);
    let (list, readiness) = origins(&snap, &d, 1, now).unwrap();
    assert_eq!(list, vec!["https://git-home1.example.org", "https://git-home3.example.org"]);
    assert!(readiness.needs_data && readiness.digest.is_some(), "the real readiness contract");
    // still excluded after the node itself is forgotten (the tombstone)
    e.state.nodes.remove(&2);
    let snap = Snapshot::of(&e, now);
    assert!(!origins(&snap, &d, 1, now).unwrap().0.iter().any(|o| o.contains("home2")));
}

#[test]
fn a_service_that_is_not_public_gets_nothing() {
    let now = 1_800_000_000;
    let (e, d) = world(now);
    let snap = Snapshot::of(&e, now);
    assert!(origins(&snap, &d, 3, now).is_err(), "sealed mail is never a public route");
    assert!(origins(&snap, &d, 4, now).is_err(), "nor a service the controller does not know");
}

#[test]
fn only_pins_seen_active_in_the_last_day_and_with_good_origins() {
    let now = 1_800_000_000;
    let (mut e, mut d) = world(now);
    e.state.nodes.get_mut(&3).unwrap().seen = now - 2 * 86400;
    d.pins[0].origins.insert(1, "https://evil.example.org/@x".into());
    let snap = Snapshot::of(&e, now);
    assert_eq!(origins(&snap, &d, 1, now).unwrap().0, vec!["https://git-home2.example.org"]);
    // a day later with no fresh snapshot, nothing at all
    assert!(origins(&snap, &d, 1, now + 2 * 86400).is_err());
}

#[test]
fn the_snapshot_is_written_only_when_its_content_changed_at_most_once_a_minute() {
    let now = 1_800_000_000;
    let (mut e, _) = world(now);
    let a = Snapshot::of(&e, now);
    assert!(a.worth_writing(None));
    // boxes reporting move their times, not the content: nothing to write
    for n in e.state.nodes.values_mut() {
        n.seen = now + 3000;
    }
    assert!(!Snapshot::of(&e, now + 3000).worth_writing(Some(&a)));
    // unchanged for twelve hours: once again, to keep the pins' times fresh
    assert!(Snapshot::of(&e, now + 12 * 3600).worth_writing(Some(&a)));
    // a change: written, but never twice within a minute
    e.state.exclude(1, 1, 1, Lifecycle::Revoked).unwrap();
    assert!(!Snapshot::of(&e, now + 30).worth_writing(Some(&a)));
    assert!(Snapshot::of(&e, now + 60).worth_writing(Some(&a)));
}

// The budget (KV writes are 1,000 a day): a steady fleet, its boxes
// reporting every two minutes and the alarm every ten, writes nothing in an
// hour; also after the object restarts and reads back what KV holds.
#[test]
fn a_steady_fleet_writes_no_snapshot_in_an_hour() {
    let now = 1_800_000_000;
    let (mut e, _) = world(now);
    let mut kept = Snapshot::of(&e, now);
    let mut writes = 0;
    for step in 1..=(3600 / 120) {
        let t = now + step * 120;
        for n in e.state.nodes.values_mut() {
            n.seen = t;
        }
        if step % 5 == 0 {
            // a restart: the kept copy is what KV gave back
            kept = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
            let s = Snapshot::of(&e, t);
            if s.worth_writing(Some(&kept)) {
                writes += 1;
                kept = s;
            }
        }
    }
    assert_eq!(writes, 0);
}
