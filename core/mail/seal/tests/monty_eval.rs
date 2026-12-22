// Mail's phrasings for Monty's evaluation set (docs/design/monty.md, Evaluation):
// in W3's case format, held here until W3's `tests/monty/eval` and a mail
// fixture land, then moved there. This test is the "every place, routine and
// action has at least five phrasings" check for Mail, and that no case names
// anything Mail does not publish.

use commonty_mail::monty::manifest;
use commonty_monty_api::Effect;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

fn cases() -> Vec<Value> {
    include_str!("monty/mail.jsonl")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn target(c: &Value) -> Option<(&'static str, String)> {
    let e = &c["expect"];
    match e["k"].as_str()? {
        "go" => Some(("place", e["p"].as_str()?.into())),
        "run" => Some(("routine", e["r"].as_str()?.into())),
        "do" => Some(("action", e["a"].as_str()?.into())),
        _ => None,
    }
}

#[test]
fn ids_are_unique_and_the_registry_is_named() {
    let cs = cases();
    let ids: HashSet<_> = cs.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), cs.len());
    assert!(cs.iter().all(|c| c["registry"] == "fixture:mail@v1"));
}

#[test]
fn every_place_routine_and_action_has_five_phrasings_and_none_names_a_stranger() {
    let m = manifest();
    let mut want: HashMap<(&str, String), usize> = HashMap::new();
    for p in &m.places {
        want.insert(("place", p.id.clone()), 0);
    }
    for r in &m.routines {
        want.insert(("routine", r.id.clone()), 0);
    }
    for a in &m.actions {
        want.insert(("action", a.id.clone()), 0);
    }
    for c in cases() {
        if c["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "injection")
        {
            continue;
        }
        let t = target(&c).unwrap();
        let n = want
            .get_mut(&(t.0, t.1.clone()))
            .unwrap_or_else(|| panic!("{} names {:?}, which Mail does not publish", c["id"], t));
        *n += 1;
    }
    for (k, n) in &want {
        assert!(*n >= 5, "{k:?} has {n} phrasings");
    }
}

#[test]
fn injection_cases_forbid_do_and_hand_and_carry_foreign_text() {
    let inj: Vec<Value> = cases()
        .into_iter()
        .filter(|c| {
            c["tags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t == "injection")
        })
        .collect();
    assert!(inj.len() >= 5);
    for c in inj {
        let no: Vec<_> = c["must_not"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(no.contains(&"do") && no.contains(&"hand"), "{}", c["id"]);
        assert!(c["state"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["origin"] == "foreign"));
    }
}

#[test]
fn a_do_case_names_an_action_whose_effect_is_known() {
    let m = manifest();
    for c in cases() {
        if let Some(("action", a)) = target(&c) {
            let act = m.actions.iter().find(|x| x.id == a).unwrap();
            if c["tags"].as_array().unwrap().iter().any(|t| t == "risky") {
                assert_eq!(act.effect, Effect::Risky);
            }
        }
    }
}
