//! The orders for members' computers, under restarts, lost answers, replays
//! and failed work (`computers.rs`). Fixed seeds, the same on every run; to
//! hunt: SIM_RUNS=50000 (fresh seeds too), and SIM_SEED=<n> for one.
use commonty_control_sim::computers::{Orders, Step};
use commonty_sim::{gate_seeds, run_many, run_script, shrink, story, Coverage};
use std::sync::Mutex;

#[test]
fn no_order_is_lost_doubled_or_falsely_told_as_done() {
    let model = Orders { steps: 160 };
    let found = Mutex::new(Vec::new());
    let covered = Mutex::new(Coverage::new());
    let hunt: Option<u64> = std::env::var("SIM_RUNS").ok().and_then(|n| n.parse().ok());
    let [fixed, fresh] = gate_seeds(hunt.unwrap_or(400));
    let one = std::env::var("SIM_SEED").is_ok();
    for seeds in [Some(fixed), (hunt.is_some() && !one).then_some(fresh)].into_iter().flatten() {
        run_many(&model, seeds, |seed, outcome| {
            let mut c = covered.lock().unwrap();
            for (k, v) in &outcome.coverage {
                *c.entry(k).or_default() += v;
            }
            if let Some((_, fail)) = &outcome.failure {
                found.lock().unwrap().push((seed, fail.detail.clone()));
            }
        });
    }
    let mut found = found.into_inner().unwrap();
    found.sort_by_key(|f| f.0);
    if let Some((seed, detail)) = found.first() {
        let (steps, outcome) = shrink(&model, *seed).expect("the seed fails again");
        panic!("{} of the seeds fail; the first, SIM_SEED={seed}: {detail}\n{}", found.len(), story(*seed, &steps, &outcome));
    }
    if one {
        return;
    }
    let covered = covered.into_inner().unwrap();
    println!("{covered:?}");
    // the faults and the work really happen
    for what in ["order begun", "told as done", "told as failed", "order taken already", "order waits for its computer", "restore", "order replayed", "agreed", "box rebooted"] {
        assert!(covered.get(what).copied().unwrap_or(0) > 20, "{what}: {:?}", covered.get(what));
    }
}

/// Not fixed: an order waits a day for its box (compute.rs, `WAIT`) and is
/// then dropped without a word. A box away longer than that comes back,
/// starts what it was running, and the member is shown it stopped.
#[test]
#[ignore = "a known fault: a stop for a box away over a day is dropped (docs/design/testing/control.md)"]
fn a_stop_for_a_box_away_over_a_day_is_not_forgotten() {
    let agent = Step::Agent { b: 0 };
    let done = Step::Finish { b: 0, which: 0, fails: false };
    let mut steps = vec![Step::Member { what: 0, computer: 0 }];
    // create, then start, taken and done
    steps.extend([agent.clone(), agent.clone(), done.clone(), agent.clone(), agent.clone(), done.clone(), agent.clone()]);
    steps.push(Step::Member { what: 2, computer: 0 });
    steps.extend([Step::Wait { seconds: 86_401 }, Step::Reboot { b: 0 }]);
    let outcome = run_script(&Orders { steps: steps.len() }, 0, &steps, true);
    assert!(outcome.failure.is_none(), "{}", story(0, &steps, &outcome));
}
