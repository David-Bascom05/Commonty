//! Fresh and longer histories than the gate's, for a night:
//! `SIM_SEEDS=1000000 cargo test --release -p commonty-records-sim --test nightly -- --ignored`
use commonty_records_sim::{generate, run, shrink::shrink, Config};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

#[test]
#[ignore = "long: run by night"]
fn many_long_histories() {
    let (from, n) = (env("SIM_FROM", 1 << 32), env("SIM_SEEDS", 20_000));
    let next = AtomicU64::new(from);
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= from + n || stop.load(Ordering::Relaxed) {
                    break;
                }
                // sizes vary with the seed: few devices find other things than many
                // a hostile member's take ten times as long: short ones only
                let cfg = Config { steps: 50 + (seed % 13) as usize * 100, records: 1 + seed % 9, devices: 2 + seed % 7, errors: seed % 2 == 1, restores: seed % 3 == 1, hostile: seed % 5 == 1 && seed % 13 < 4, known: true, ..Config::default() };
                if run(&generate(seed, &cfg), &cfg).failure.is_some() && !stop.swap(true, Ordering::Relaxed) {
                    let short = shrink(&generate(seed, &cfg), &cfg);
                    println!("seed {seed} ({cfg:?}): {}\n{:#?}", run(&short, &cfg).failure.unwrap_or_default(), short.steps);
                }
            });
        }
    });
    assert!(!stop.load(Ordering::Relaxed), "a history failed (above)");
}
