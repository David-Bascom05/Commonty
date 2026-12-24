//! commonty-control-worker promises to boxes, agents and the CI client: an
//! envelope verifies only for its signer, fleet, audience and window; job
//! messages are bounded and checked before they are kept; minutes are reserved
//! before work and never overspent; a thing's placement count only goes up;
//! nobody is hinted or served past the pace.

use commonty_control_worker::jobs::{BoxMail, JobNotice, JobReport, NamedObject, ObjectRef, MOST_OBJECT, MOST_WAITING};
use commonty_control_worker::network::Places;
use commonty_control_worker::pace::{Pace, CEILING};
use commonty_control_worker::protocol::{reference, AttemptResult, EffectOutcome, ResourceRequest, ResourceUse};
use commonty_control_worker::quota::{Ledger, MONTHLY_MINUTES};
use commonty_control_worker::wire::{Envelope, CLOCK_SKEW};
use ed25519_dalek::SigningKey;

fn h(n: u8) -> String {
    hex::encode([n; 32])
}

fn envelope(expires: u64) -> Envelope {
    Envelope {
        fleet: h(6),
        audience: "controller".into(),
        sender: 1,
        epoch: 1,
        sequence: 7,
        expires,
        operation: "report".into(),
        payload: "{}".into(),
        signature: String::new(),
    }
}

fn object(n: u8) -> ObjectRef {
    ObjectRef { oid: h(n), size: 10 }
}

#[test]
fn an_envelope_verifies_only_for_its_signer_fleet_and_audience() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let public = hex::encode(key.verifying_key().as_bytes());
    let other = hex::encode(SigningKey::from_bytes(&[2; 32]).verifying_key().as_bytes());
    let e = envelope(1100).sign(&key).unwrap();
    assert!(e.verify(&public, &h(6), "controller", 1000).is_ok());
    assert!(e.verify(&other, &h(6), "controller", 1000).is_err());
    assert!(e.verify(&public, &h(7), "controller", 1000).is_err());
    assert!(e.verify(&public, &h(6), "box", 1000).is_err());
    for change in [|e: &mut Envelope| e.sequence += 1, |e: &mut Envelope| e.payload.push(' '), |e: &mut Envelope| e.operation = "other".into()] {
        let mut t = e.clone();
        change(&mut t);
        assert!(t.verify(&public, &h(6), "controller", 1000).is_err());
    }
}

#[test]
fn an_envelope_stands_only_inside_its_short_window() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let public = hex::encode(key.verifying_key().as_bytes());
    let e = envelope(1000 + 120 + CLOCK_SKEW).sign(&key).unwrap();
    assert!(e.verify(&public, &h(6), "controller", 1000).is_ok());
    assert!(e.verify(&public, &h(6), "controller", 999).is_err());
    assert!(e.verify(&public, &h(6), "controller", 1000 + 121 + CLOCK_SKEW).is_err());
    let mut big = envelope(1100);
    big.payload = "x".repeat(40_000);
    assert!(big.sign(&key).is_err());
    let mut garbage = envelope(1100).sign(&key).unwrap();
    garbage.signature = "zz".into();
    assert!(garbage.verify(&public, &h(6), "controller", 1000).is_err());
}

#[test]
fn references_are_exactly_64_lowercase_hex() {
    assert!(reference(&h(0xab)));
    assert!(!reference(&h(0xab).to_uppercase()));
    assert!(!reference(&h(1)[..63]));
    assert!(!reference(&format!("{}g", &h(1)[..63])));
}

#[test]
fn a_resource_request_needs_cpu_memory_and_unique_named_references() {
    let use_ = |id: String| ResourceUse { id, units: 1, grant: None };
    let ok = ResourceRequest { cpu_millis: 1000, memory_bytes: 1, scratch_bytes: 0, named: vec![use_(h(1)), use_(h(2))] };
    assert!(ok.validate().is_ok());
    assert!(ResourceRequest { cpu_millis: 0, ..ok.clone() }.validate().is_err());
    assert!(ResourceRequest { named: vec![use_(h(1)), use_(h(1))], ..ok.clone() }.validate().is_err());
    assert!(ResourceRequest { named: vec![use_("gpu0".into())], ..ok.clone() }.validate().is_err());
    assert!(ResourceRequest { named: vec![ResourceUse { id: h(1), units: 0, grant: None }], ..ok }.validate().is_err());
}

#[test]
fn a_result_approval_signs_everything_but_its_own_signature() {
    let mut r = AttemptResult {
        job: h(1),
        assignment: 1,
        attempt: 1,
        generation: 1,
        result: h(2),
        artifacts: h(3),
        verification: vec![],
        effect_outcome: EffectOutcome::Unknown,
    };
    assert!(r.validate().is_ok());
    let before = r.verification_bytes().unwrap();
    r.verification = vec![9; 64];
    assert_eq!(r.verification_bytes().unwrap(), before);
    r.result = h(4);
    assert_ne!(r.verification_bytes().unwrap(), before);
    assert!(AttemptResult { attempt: 0, ..r.clone() }.validate().is_err());
    assert!(AttemptResult { verification: vec![0; 16 * 1024 + 1], ..r }.validate().is_err());
}

#[test]
fn a_box_keeps_a_bounded_queue_of_checked_notices_and_reports() {
    let mut mail = BoxMail::default();
    let notice = |n: u8| JobNotice { assignment: String::new(), job: h(n), box_key: h(9), space: h(8), delivery: object(1), source: object(2), sent: 0 };
    for n in 0..MOST_WAITING as u8 {
        mail.send(notice(n), 100).unwrap();
    }
    // the same job again replaces its notice; a new one past the cap is refused
    mail.send(notice(0), 101).unwrap();
    assert!(mail.send(notice(200), 101).is_err());
    assert!(mail.send(JobNotice { delivery: ObjectRef { oid: h(1), size: MOST_OBJECT + 1 }, ..notice(201) }, 101).is_err());
    // a report takes the job off the queue; a malformed report is refused
    let report = JobReport { job: h(0), state: "running".into(), outputs: vec![], at: 0, ran_seconds: None };
    mail.report(report.clone(), 102).unwrap();
    assert_eq!(mail.waiting.len(), MOST_WAITING - 1);
    assert!(mail.report(JobReport { state: "done".into(), ..report.clone() }, 102).is_err());
    let bad_name = NamedObject { name: "a\nb".into(), object: object(3) };
    assert!(mail.report(JobReport { outputs: vec![bad_name], ..report }, 102).is_err());
    // a notice waits a day at most
    mail.expire(100 + 86_400);
    assert!(mail.waiting.is_empty());
}

#[test]
fn minutes_are_reserved_before_work_and_never_overspent() {
    let mut l = Ledger::default();
    let now = 1_800_000_000;
    let a = h(1);
    l.reserve("j/1", &a, 600, now).unwrap();
    assert_eq!(l.left(&a, now), MONTHLY_MINUTES - 600);
    assert!(l.reserve("j/2", &a, MONTHLY_MINUTES - 599, now).is_err());
    // the same hold again is the same reservation, not a second one
    l.reserve("j/1", &a, 600, now).unwrap();
    assert_eq!(l.left(&a, now), MONTHLY_MINUTES - 600);
    l.start("j/1", now).unwrap();
    assert!(l.settle("j/1", Some(601)).is_err());
    // a started attempt with no accepted result pays the whole hold
    l.settle("j/1", None).unwrap();
    assert_eq!(l.left(&a, now), MONTHLY_MINUTES - 600);
    assert!(l.start("j/1", now).is_err());
    // an attempt never started pays nothing
    l.reserve("j/3", &a, 100, now).unwrap();
    l.settle("j/3", Some(50)).unwrap();
    assert_eq!(l.left(&a, now), MONTHLY_MINUTES - 600);
}

#[test]
fn a_things_placement_count_only_goes_up() {
    let mut p = Places::default();
    let (owner, box_a, box_b) = (h(1), h(2), h(3));
    let first = p.place(&owner, "blog", "site", &box_a, 1000).unwrap();
    assert_eq!(p.place(&owner, "blog", "site", &box_a, 1000).unwrap(), first);
    let moved = p.place(&owner, "blog", "site", &box_b, 900).unwrap();
    assert!(moved > first);
    p.remove(&owner, "blog", 900);
    let back = p.place(&owner, "blog", "site", &box_a, 800).unwrap();
    assert!(back > moved + 1);
    assert!(p.place(&owner, "Blog", "site", &box_a, 1000).is_err());
    assert!(p.place(&owner, "blog", "spaceship", &box_a, 1000).is_err());
    assert!(p.place("david", "blog", "site", &box_a, 1000).is_err());
}

#[test]
fn an_asker_past_the_ceiling_waits_out_the_minute_and_a_box_is_hinted_once_a_minute_without_losing_hints() {
    let mut pace = Pace::default();
    for _ in 0..CEILING {
        pace.ask("box", 120).unwrap();
    }
    assert_eq!(pace.ask("box", 130), Err(50));
    assert!(pace.ask("box", 180).is_ok());

    let mut pace = Pace::default();
    assert_eq!(pace.hint("b", "net-v2", 60), vec!["net-v2"]);
    assert!(pace.hint("b", "compute-v1", 61).is_empty());
    assert!(pace.due(119).is_empty());
    assert_eq!(pace.due(120), vec![("b".to_string(), vec!["compute-v1"])]);
}

/// The computers as v0.46's controller saved them (a create that failed, one
/// stopped and one deleted while their box was away): this controller reads
/// them, loses none, and what was stopped or deleted still reaches the box
#[test]
fn computers_saved_by_the_last_release_are_read_and_their_orders_kept() {
    use commonty_control_worker::compute::Computers;
    let old = include_str!("fixtures/computers-v0.46.json");
    let mut c: Computers = serde_json::from_str(old).unwrap();
    assert_eq!(c.kept.len(), 3);
    let waits: Vec<u64> = c.boxes["4"].waiting.iter().map(|w| w.seq).collect();
    // ten days on: a delete and a stop never run out, read from old state too
    c.forget(1002 + 10 * 86_400);
    assert_eq!(c.boxes["4"].waiting.iter().map(|w| w.seq).collect::<Vec<_>>(), waits);
    let key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
    assert_eq!(c.answer(4, 0, &"06".repeat(32), 1, 1002 + 10 * 86_400, &key).unwrap().len(), 2);
    // and saved again with nothing new in it: the last release can still read
    // it, should this one be rolled back
    assert_eq!(serde_json::to_value(&c).unwrap(), serde_json::from_str::<serde_json::Value>(old).unwrap());
}
