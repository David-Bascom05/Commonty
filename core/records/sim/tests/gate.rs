//! Thousands of whole random histories against the reference model. A failure
//! prints its seed and the shortest script found; `SIM_SEED` replays one.
use commonty_records_sim::{generate, run, shrink::shrink, Config};
use std::sync::atomic::{AtomicU64, Ordering};

fn seeds(cfg: Config, n: u64) {
    let only = std::env::var("SIM_SEED").ok().and_then(|s| s.parse::<u64>().ok());
    let (from, to) = only.map_or((0, n), |s| (s, s + 1));
    let next = AtomicU64::new(from);
    let failed = std::sync::Mutex::new(None);
    let totals: [AtomicU64; 8] = Default::default();
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= to || failed.lock().unwrap().is_some() {
                    break;
                }
                let o = run(&generate(seed, &cfg), &cfg);
                if o.failure.is_some() {
                    *failed.lock().unwrap() = Some(seed);
                }
                let c = o.coverage;
                for (t, v) in totals.iter().zip([c.writes, c.settled, c.forgot, c.removals, c.rejoins, c.replayed, c.crashes, c.gathered]) {
                    t.fetch_add(v, Ordering::Relaxed);
                }
            });
        }
    });
    if let Some(seed) = failed.into_inner().unwrap() {
        let short = shrink(&generate(seed, &cfg), &cfg);
        panic!("seed {seed}: {}\n{:#?}", run(&short, &cfg).failure.unwrap_or_default(), short.steps);
    }
    let t: Vec<u64> = totals.iter().map(|t| t.load(Ordering::Relaxed)).collect();
    println!("writes {} settled {} forgot {} removals {} rejoins {} replayed {} crashes {} gathered {}", t[0], t[1], t[2], t[3], t[4], t[5], t[6], t[7]);
    // a run that stops reaching these tests nothing
    if only.is_none() {
        assert!(t[0] > 0 && t[1] > 0 && t[7] > 0, "no writes, no checkpoint settled or nothing joined");
    }
}

#[test]
fn without_faults_or_removals() {
    seeds(Config { faults: false, removals: false, ..Config::default() }, 500);
}

#[test]
fn with_faults() {
    seeds(Config { removals: false, ..Config::default() }, 500);
}

#[test]
fn with_removals_and_faults() {
    seeds(Config::default(), 1000);
}

/// Disks that fail and go on, and deleted records put back
#[test]
fn with_failing_disks_and_restores() {
    seeds(Config { errors: true, restores: true, ..Config::default() }, 300);
}

/// One member that keeps to no rule. The lies already found are left out:
/// each has a test of its own (rules.rs)
#[test]
fn with_a_hostile_member() {
    seeds(Config { hostile: true, known: true, errors: true, ..Config::default() }, 200);
}
