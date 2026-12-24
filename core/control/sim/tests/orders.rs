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
    for what in ["order begun", "told as done", "told as failed", "order taken already", "order waits for its computer", "restore", "order replayed", "agreed", "box rebooted", "box away over a day", "a box counted differently"] {
        assert!(covered.get(what).copied().unwrap_or(0) > 20, "{what}: {:?}", covered.get(what));
    }
}

/// Until 2026-12-23 a stop waited a day for its box (compute.rs, `WAIT`) and
/// was then dropped without a word: the box came back, started what it was
/// running, and its member was shown it stopped.
#[test]
fn a_stop_for_a_box_away_over_a_day_is_not_forgotten() {
    let agent = Step::Agent { b: 0 };
    let done = Step::Finish { b: 0, which: 0, fails: false };
    let mut steps = vec![Step::Member { what: 0, computer: 0, size: 0 }];
    // create, then start, taken and done
    steps.extend([agent.clone(), agent.clone(), done.clone(), agent.clone(), agent.clone(), done.clone(), agent.clone()]);
    steps.push(Step::Member { what: 2, computer: 0, size: 0 });
    steps.extend([Step::Wait { seconds: 86_401 }, Step::Reboot { b: 0 }]);
    let outcome = run_script(&Orders { steps: steps.len() }, 0, &steps, true);
    assert!(outcome.failure.is_none(), "{}", story(0, &steps, &outcome));
}

/// An agent that restarts and hands an order over again two minutes late (or
/// a box whose clock jumped) was told "expired" of an order the service had
/// taken: the controller read that as never made.
#[test]
fn an_order_taken_and_offered_again_late_is_not_told_as_never_done() {
    let agent = Step::Agent { b: 0 };
    let create = Step::Member { what: 0, computer: 1, size: 0 };
    let steps = vec![create, agent.clone(), agent.clone(), Step::AgentRestart { b: 0 }, agent.clone(), Step::Wait { seconds: 126 }, agent.clone(), Step::Member { what: 8, computer: 1, size: 0 }, agent, Step::Member { what: 5, computer: 1, size: 0 }];
    let outcome = run_script(&Orders { steps: steps.len() }, 0, &steps, true);
    assert!(outcome.failure.is_none(), "{}", story(0, &steps, &outcome));
}

/// A box that was away while its computer was stopped comes back and starts
/// nothing by its saved state: only the controller's word starts one.
#[test]
fn a_box_that_comes_back_starts_nothing_the_member_stopped() {
    let agent = Step::Agent { b: 0 };
    let finish = Step::Finish { b: 0, which: 0, fails: false };
    let create = Step::Member { what: 0, computer: 1, size: 0 };
    let made = [create, agent.clone(), agent.clone(), finish.clone(), agent.clone(), agent.clone(), finish.clone()];
    let stop = Step::Member { what: 2, computer: 1, size: 0 };
    let mut steps = made.to_vec();
    steps.extend([Step::Away { b: 0 }, stop, Step::Reboot { b: 0 }, finish]);
    for b in [0, 1] {
        let mut on = steps.clone();
        on.iter_mut().for_each(|s| match s {
            Step::Agent { b: x } | Step::Finish { b: x, .. } | Step::Away { b: x } | Step::Reboot { b: x } => *x = b,
            _ => {}
        });
        let outcome = run_script(&Orders { steps: on.len() }, 0, &on, true);
        assert!(outcome.failure.is_none(), "{}", story(0, &on, &outcome));
    }
}
