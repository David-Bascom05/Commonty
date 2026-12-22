//! Random runs of the real client on a disk that fills up and a program that
//! stops (src/durable.rs). The named test for each bug they found is in
//! core/storage/store/tests/disk_full.rs.
use commonty_sim::{gate_seeds, run_many, shrink, story};
use commonty_storage_sim::durable::{Durable, Kind};
use std::collections::BTreeMap;
use std::sync::Mutex;

fn runs(model: Durable, but: &[Kind]) -> BTreeMap<&'static str, u64> {
    let failed = Mutex::new(Vec::new());
    let counted = Mutex::new(BTreeMap::new());
    for seeds in gate_seeds(60) {
        run_many(&model, seeds, |seed, outcome| {
            for (name, n) in &outcome.coverage {
                *counted.lock().unwrap().entry(*name).or_insert(0) += n;
            }
            if outcome.kind().is_some_and(|k| !but.contains(&k)) {
                failed.lock().unwrap().push(seed);
            }
        });
    }
    let failed = failed.into_inner().unwrap();
    if let Some(&seed) = failed.first() {
        let (steps, outcome) = shrink(&model, seed).expect("failed once, fails again");
        panic!("{} of the runs failed; {}", failed.len(), story(seed, &steps, &outcome));
    }
    counted.into_inner().unwrap()
}

#[test]
fn stops_at_any_write_step_and_torn_log_tails_lose_nothing() {
    let counted = runs(Durable { full: false, ..Durable::default() }, &[]);
    for what in ["stops", "torn_tails", "restarts"] {
        assert!(counted.get(what).is_some_and(|n| *n > 0), "{what} never happened: {counted:?}");
    }
}

#[test]
fn full_disks_at_any_write_step_lose_nothing() {
    let counted = runs(Durable::default(), &[]);
    assert!(counted.get("full_disks").is_some_and(|n| *n > 0), "{counted:?}");
}
