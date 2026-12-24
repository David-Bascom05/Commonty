//! CI jobs from submit to accepted result, under lost reports, restarts,
//! reboots, a box taken out and a controller dying mid-save (`jobs.rs`).
//! SIM_RUNS=20000 hunts further; SIM_SEED=<n> runs one.
use commonty_control_sim::jobs::Jobs;
use commonty_sim::{gate_seeds, run_many, shrink, story, Coverage};
use std::sync::Mutex;

#[test]
fn no_attempt_runs_twice_and_every_job_ends() {
    let model = Jobs { steps: 160 };
    let found = Mutex::new(Vec::new());
    let covered = Mutex::new(Coverage::new());
    let hunt: Option<u64> = std::env::var("SIM_RUNS").ok().and_then(|n| n.parse().ok());
    let [fixed, fresh] = gate_seeds(hunt.unwrap_or(200));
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
    for what in ["job submitted", "job started", "job finished", "result accepted", "job renewed", "job lost by a reboot", "box taken out", "died saving", "controller restarted", "report lost", "reply lost", "report replayed", "ended held"] {
        assert!(covered.get(what).copied().unwrap_or(0) > 20, "{what}: {:?}", covered.get(what));
    }
}
