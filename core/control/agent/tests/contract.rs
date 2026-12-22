//! commonty-control-agent promises: compute orders count as done only on the
//! service's word or its status, never on silence; feed names and kept owner
//! spaces are well formed and bound to their owner; files it reads from
//! other services are taken only when well formed.

use commonty_control_agent::compute::{hand_on, judged, Judged};
use commonty_control_agent::feed::{ci_name, keep_owner_space, node_key, notice_name, owner_space, owner_state, placement_records};
use commonty_control_agent::observe::{behind, image_builds};
use commonty_control_agent::private::claimed;
use commonty_control_agent::save_value;
use commonty_control_worker::network::{Answer, Signed};
use commonty_control_worker::wire::Envelope;
use serde_json::json;

fn h(n: u8) -> String {
    hex::encode([n; 32])
}

#[test]
fn an_order_is_held_only_when_the_status_shows_it_and_unknown_verbs_never_count() {
    let status = json!({"computers": [{"id": "a1", "running": true, "trashed": null}]});
    let o = |v: serde_json::Value| v.to_string();
    assert_eq!(judged(&o(json!({"do": "start", "id": "a1"})), &status), Judged::Held);
    assert_eq!(judged(&o(json!({"do": "stop", "id": "a1"})), &status), Judged::NotHeld);
    assert_eq!(judged(&o(json!({"do": "purge", "id": "zz"})), &status), Judged::Held);
    assert_eq!(judged(&o(json!({"do": "start", "id": "zz"})), &status), Judged::NotHeld);
    assert_eq!(judged(&o(json!({"do": "create", "settings": {"id": "a1"}})), &status), Judged::Held);
    for unknown in [o(json!({"do": "resize", "id": "a1"})), o(json!({"do": "start"})), "not json".into()] {
        assert!(matches!(judged(&unknown, &status), Judged::Unknown(_)));
    }
    assert!(matches!(judged(&o(json!({"do": "start", "id": "a1"})), &json!({})), Judged::Unknown(_)));
}

#[test]
fn an_order_the_service_never_answered_is_told_as_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let order = Envelope {
        fleet: h(6),
        audience: "box".into(),
        sender: 0,
        epoch: 1,
        sequence: 42,
        expires: 0,
        operation: "compute".into(),
        payload: json!({"do": "start", "id": "a1"}).to_string(),
        signature: String::new(),
    };
    let done = hand_on(&dir.path().join("absent.sock"), &order);
    assert_eq!(done.seq, 42);
    assert!(done.unknown);
    assert!(done.error.is_some());
}

#[test]
fn feed_names_are_well_formed_or_not_made() {
    assert_eq!(ci_name(&h(1), "job-1", "running").unwrap(), format!("o/{}/ci/job-1/running", h(1)));
    assert_eq!(notice_name(&h(1), "box-active", 7).unwrap(), format!("o/{}/notice/box-active-7", h(1)));
    assert!(ci_name(&h(0xab).to_uppercase(), "j", "s").is_none());
    assert!(ci_name(&h(1), "../x", "s").is_none());
    assert!(ci_name(&h(1), "j", "").is_none());
    assert!(notice_name("short", "w", 1).is_none());
    assert_eq!(owner_state(true, true), "box-active");
    assert_eq!(owner_state(true, false), "box-paused");
    assert_eq!(owner_state(false, true), "box-left");
}

#[test]
fn a_kept_owner_space_is_read_back_only_under_the_same_owner() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("space.json");
    assert!(keep_owner_space(&file, "ann", "not-hex").is_err());
    keep_owner_space(&file, "ann", &h(5)).unwrap();
    assert_eq!(owner_space(&file, Some("ann")), Some(h(5)));
    assert_eq!(owner_space(&file, Some("bob")), None);
    assert_eq!(owner_space(&file, None), None);
    std::fs::write(&file, b"{broken").unwrap();
    assert_eq!(owner_space(&file, Some("ann")), None);
}

#[test]
fn only_a_claimed_box_not_seen_leaving_takes_private_jobs() {
    assert!(claimed(true, false));
    assert!(!claimed(true, true));
    assert!(!claimed(false, false));
}

#[test]
fn files_from_other_services_are_taken_only_when_well_formed() {
    let dir = tempfile::tempdir().unwrap();
    let node = dir.path().join("node");
    std::fs::write(&node, format!("{}\n", h(3))).unwrap();
    assert_eq!(node_key(&node), Some(h(3)));
    std::fs::write(&node, "nonsense").unwrap();
    assert_eq!(node_key(&node), None);
    assert_eq!(node_key(&dir.path().join("absent")), None);

    let list = dir.path().join("behind.json");
    std::fs::write(&list, json!(["0123456789abcdef", "0123456789abcdef", "SHOUTING00000000", "short", "../../etc/passwd"]).to_string()).unwrap();
    assert_eq!(behind(&list), vec!["0123456789abcdef"]);
    std::fs::write(&list, vec![b' '; 5000]).unwrap();
    assert!(behind(&list).is_empty());

    let builds = dir.path().join("builds");
    std::fs::create_dir(&builds).unwrap();
    std::fs::write(builds.join("junk.json"), b"{\"not\": \"a build\"}").unwrap();
    std::fs::write(builds.join("big.json"), vec![b' '; 5000]).unwrap();
    assert!(image_builds(&builds).is_empty());
    assert!(image_builds(&dir.path().join("absent")).is_empty());
}

#[test]
fn signed_placements_go_to_the_feed_as_placement_records_unchanged() {
    let answer = Answer { placements: vec![Signed { placement: "{\"seq\":1}".into(), signature: "ab".into() }] };
    let recs = placement_records(&answer);
    assert_eq!(recs.len(), 1);
    let v: serde_json::Value = serde_json::from_slice(&recs[0]).unwrap();
    assert_eq!(v, json!({"k": "placement", "placement": "{\"seq\":1}", "signature": "ab"}));
}

#[test]
fn a_saved_journal_is_replaced_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.json");
    save_value(&path, &json!({"epoch": 1, "pad": "x".repeat(100)})).unwrap();
    save_value(&path, &json!({"epoch": 2})).unwrap();
    let back: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(back, json!({"epoch": 2}));
    assert!(!path.with_extension("new").exists());
}
