// Compiled into the controller BEFORE this one (tests/default.nix,
// control-way-back) and run there: a state this version wrote (state.json,
// kept true by a_state_written_now_opens_in_the_controller_before in
// scheduling.rs beside) opens, and that controller carries
// on with it. Only what both versions have is used here.
use commonty_control_worker::durable::{self, Store};
use commonty_control_worker::engine::Engine;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default)]
struct Rows {
    root: Option<String>,
    records: BTreeMap<String, String>,
}

impl Store for Rows {
    fn root(&self) -> Result<Option<String>, String> {
        Ok(self.root.clone())
    }
    fn read(&self, h: &str) -> Result<Option<String>, String> {
        Ok(self.records.get(h).cloned())
    }
    fn stage(&mut self, h: &str, v: &str) -> Result<(), String> {
        self.records.insert(h.into(), v.into());
        Ok(())
    }
    fn publish(&mut self, v: &str) -> Result<(), String> {
        self.root = Some(v.into());
        Ok(())
    }
}

const MAIL: u64 = 3;

fn placed(e: &Engine) -> Vec<(u64, u64)> {
    let mut on: Vec<_> = e.state.assignments.values().filter(|a| a.service == MAIL && a.desired).map(|a| (a.box_id, a.id)).collect();
    on.sort();
    on
}

#[test]
fn the_controller_before_opens_this_versions_state_and_carries_on() {
    let v: serde_json::Value = serde_json::from_str(include_str!("state.json")).unwrap();
    let mut rows = Rows {
        root: v["root"].as_str().map(str::to_string),
        records: serde_json::from_value(v["records"].clone()).unwrap(),
    };
    let mut e = durable::load(&rows).expect("the state does not open").expect("no state");
    e.state.check_invariants().unwrap();
    // three boxes: one that places its own copies and two of 0.46, each of
    // which has a mail fetcher
    assert_eq!(e.state.nodes.len(), 3);
    let before = placed(&e);
    assert_eq!(before.len(), 2);
    let now = e.state.last_clock + 10;
    let alive = |e: &mut Engine, now: u64| {
        for n in e.state.nodes.values_mut() {
            n.seen = now;
        }
        e.state.authority_until = now + 1000;
    };
    alive(&mut e, now);
    e.reconcile(now).unwrap();
    assert_eq!(placed(&e), before, "what stands does not move");
    // it says it knows of one home only, and never claims two
    assert_eq!(e.state.queued[&MAIL], "reduced redundancy: every instance in one home");
    // a box is lost: its fetcher goes to the third, never a second one to a
    // box that has one
    let gone = before[0].0;
    let later = now + 400;
    alive(&mut e, later);
    e.state.nodes.get_mut(&gone).unwrap().seen = 1;
    e.reconcile(later).unwrap();
    let on: Vec<u64> = placed(&e).iter().map(|p| p.0).collect();
    assert_eq!(on.len(), 2);
    assert_eq!(on.iter().collect::<BTreeSet<_>>().len(), 2, "two copies on one box: {on:?}");
    assert!(!on.contains(&gone));
    // the job that ran runs on, and it saves and opens its own state again
    assert!(!e.state.jobs.is_empty());
    durable::save(&mut rows, &e).unwrap();
    let again = durable::load(&rows).unwrap().unwrap();
    assert_eq!(placed(&again), placed(&e));
}
