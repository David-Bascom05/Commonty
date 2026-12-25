//! Random runs of the real client against boxes that rot, lose pieces and
//! are wiped (src/boxes.rs).
use commonty_sim::{gate_seeds, run_many, shrink, story};
use commonty_storage_sim::boxes::Boxes;
use std::collections::BTreeMap;
use std::sync::Mutex;

#[test]
fn one_harmed_box_at_a_time_loses_nothing() {
    let model = Boxes::default();
    let failed = Mutex::new(None::<u64>);
    let counted = Mutex::new(BTreeMap::new());
    for seeds in gate_seeds(15) {
        run_many(&model, seeds, |seed, outcome| {
            for (name, n) in &outcome.coverage {
                *counted.lock().unwrap().entry(*name).or_insert(0) += n;
            }
            if outcome.kind().is_some() {
                failed.lock().unwrap().get_or_insert(seed);
            }
        });
    }
    if let Some(seed) = failed.into_inner().unwrap() {
        let (steps, outcome) = shrink(&model, seed).expect("failed once, fails again");
        panic!("{}", story(seed, &steps, &outcome));
    }
    let counted = counted.into_inner().unwrap();
    for what in ["harmed_pieces", "wiped", "left", "stale", "repairs"] {
        assert!(counted.get(what).is_some_and(|n| *n > 0), "{what} never happened: {counted:?}");
    }
}
