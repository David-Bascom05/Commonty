//! The promises of the typed state and the rule (docs/design/uptime.md)

use commonty_status::*;
use serde_json::{json, Value};

#[test]
fn the_pages_types_are_these() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/web/status/types.js");
    if std::env::var_os("WRITE_STATUS_TYPES").is_some() {
        std::fs::write(&path, js()).unwrap();
    }
    let kept = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(kept == js(), "types.js is stale: WRITE_STATUS_TYPES=1 cargo test -p commonty-status");
}

fn seen(service: Service, errors: Value) -> Verdict {
    Seen { service, errors: serde_json::from_value(errors).unwrap() }.verdict().unwrap()
}
fn up() -> Verdict {
    seen(Service::Website, json!([]))
}
fn down() -> Verdict {
    seen(Service::Website, json!([{ "kind": "unreachable" }]))
}
fn state(votes: &[Verdict]) -> Option<State> {
    decide(votes).map(|v| v.state)
}

#[test]
fn more_than_half_of_those_that_could_check_decide() {
    assert_eq!(state(&[down(), up(), up()]), Some(State::Working), "one liar of three");
    assert_eq!(state(&[down(), down(), up()]), Some(State::Down));
    assert_eq!(state(&[down(), up()]), Some(State::Working), "of two, both");
    assert_eq!(state(&[down(), down()]), Some(State::Down));
    assert_eq!(state(&[down()]), Some(State::Down), "the only one that can check");
    assert_eq!(state(&[]), None, "nobody checked is not working");
}

#[test]
fn an_error_no_service_names_is_refused() {
    let other = Seen { service: Service::Mail, errors: vec![json!({ "kind": "own", "of": "storage-full" })] };
    assert!(other.verdict().is_err(), "another service's error");
    assert!(Seen { service: Service::Mail, errors: vec![json!({ "kind": "new" })] }.verdict().is_err());
    let full = seen(Service::Files, json!([{ "kind": "own", "of": "storage-full" }]));
    assert_eq!((full.state, full.ops.into_iter().collect::<Vec<_>>()), (State::Down, vec!["upload".to_string()]));
}

#[test]
fn only_a_change_is_written() {
    let at = |open: Option<&Period>, v: Option<&Verdict>, t| record(Service::Website, open, v, t);
    assert_eq!(at(None, Some(&up()), 1), (false, None));
    let (close, begun) = at(None, Some(&down()), 2);
    let begun = begun.unwrap();
    assert!(!close && begun.state == Some(State::Down) && begun.from == 2);
    assert_eq!(at(Some(&begun), Some(&down()), 3), (false, None));
    assert_eq!(at(Some(&begun), Some(&up()), 4), (true, None));
    let (close, unchecked) = at(Some(&begun), None, 5);
    assert!(close && unchecked.unwrap().state.is_none());
}

#[test]
fn every_error_has_a_meaning_and_words() {
    fn every<K: Kinds>() {
        let all = K::OWN.iter().map(|o| Error::Own(*o)).chain([Error::Unknown, Error::Unreachable]);
        for error in all {
            assert!(!error.meaning::<K>().1.is_empty(), "{:?} affects nothing", K::SERVICE);
        }
        assert!(K::OPS.iter().all(|op| !K::noun(*op).0.is_empty()));
    }
    for s in Service::ALL {
        with_service!(*s, K => every::<K>());
    }
}

#[test]
fn a_stretch_nobody_checked_is_filled_by_what_boxes_tell_later() {
    let gap = Period { service: Service::Website, state: None, ops: Default::default(), from: 100, to: Some(200), late: false };
    let told = |b, at, errors: Value| (b, at, Seen { service: Service::Website, errors: serde_json::from_value(errors).unwrap() });
    let down = json!([{ "kind": "unreachable" }]);
    let of = |all: &[(u64, u64, Seen)]| fill(&gap, all).into_iter().map(|p| (p.state, p.from, p.to, p.late)).collect::<Vec<_>>();
    assert_eq!(of(&[]), [(None, 100, Some(200), false)]);
    // nothing before the first sight; then down by the one box; then two boxes
    // of which only one says so: working, which is no stretch at all
    assert_eq!(of(&[told(1, 120, down.clone()), told(2, 150, json!([]))]), [(None, 100, Some(120), false), (Some(State::Down), 120, Some(150), true)]);
    assert_eq!(of(&[told(1, 90, down.clone()), told(1, 160, json!([]))]), [(Some(State::Down), 100, Some(160), true)]);
    assert_eq!(of(&[told(1, 300, down)]), [(None, 100, Some(200), false)], "after the stretch");
}
