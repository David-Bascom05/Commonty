// Compiled into the controller BEFORE this one (tests/default.nix,
// control-way-back) and run there: a state this version wrote (state.json,
// kept true by a_state_written_now_opens_in_the_controller_before in
// core/control/worker/tests/scheduling.rs) opens, and that controller carries
// on with it. Only what both versions have is used here.
use commonty_control_worker::durable::{self, Store};
use commonty_control_worker::engine::Engine;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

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
    // a box on battery, which the controller before may not know of
    let mut root: serde_json::Value = serde_json::from_str(rows.root.as_ref().unwrap()).unwrap();
    let mut engine: serde_json::Value = serde_json::from_str(&rows.records[root["metadata"].as_str().unwrap()]).unwrap();
    engine["on_battery"] = serde_json::json!({ "1": 40 });
    let engine = engine.to_string();
    let name = hex::encode(Sha256::digest(engine.as_bytes()));
    root["metadata"] = name.clone().into();
    rows.stage(&name, &engine).unwrap();
    rows.publish(&root.to_string()).unwrap();
    let mut e = durable::load(&rows).expect("the state does not open").expect("no state");
    e.state.check_invariants().unwrap();
    // three boxes: the third places its own copies, the two others do not
    // and have a mail fetcher each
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
    assert_eq!(e.state.queued.get(&MAIL), None, "nothing is missing");
    // a box is lost: the other's fetcher stays the one it is, never a second
    // beside it, and none is put on the third, which runs its own
    let (gone, stays) = (before[0].0, before[1]);
    let later = now + 400;
    alive(&mut e, later);
    e.state.nodes.get_mut(&gone).unwrap().seen = 1;
    e.reconcile(later).unwrap();
    assert_eq!(placed(&e), vec![stays]);
    assert_eq!(e.state.queued.get(&MAIL), None, "the third runs its own, so nothing is missing");
    // the job that ran runs on, and it saves and opens its own state again
    assert!(!e.state.jobs.is_empty());
    durable::save(&mut rows, &e).unwrap();
    let again = durable::load(&rows).unwrap().unwrap();
    assert_eq!(placed(&again), placed(&e));
}
