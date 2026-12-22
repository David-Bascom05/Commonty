//! Speed is a requirement: this fails when it is missed. Only meaningful in
//! a release build (the storage workflow runs it so).
use commonty_storage_sim::{run_many, Config, OPS_PER_YEAR};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Simulated years of household traffic each second of a four-core runner
const YEARS_A_SECOND: f64 = 3.0;

#[test]
#[cfg_attr(debug_assertions, ignore = "release only: cargo test --release")]
fn years_of_traffic_in_seconds() {
    // every fault on, no renames: those runs fail early today and would
    // count steps they never ran
    let cfg = Config { renames: false, ..Default::default() };
    let (ops, calls) = (AtomicU64::new(0), AtomicU64::new(0));
    let start = std::time::Instant::now();
    run_many(0..6000, &cfg, |_, o| {
        ops.fetch_add(o.coverage.user_ops, Relaxed);
        calls.fetch_add(o.coverage.calls, Relaxed);
    });
    let secs = start.elapsed().as_secs_f64();
    let (ops, calls) = (ops.load(Relaxed), calls.load(Relaxed));
    let years = ops as f64 / OPS_PER_YEAR as f64;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    println!("{years:.1} years in {secs:.2} s on {cores} cores: {:.1} years/s, {:.0} operations/s, {:.0} storage calls/s", years / secs, ops as f64 / secs, calls as f64 / secs);
    let floor = YEARS_A_SECOND * cores.min(4) as f64 / 4.0;
    assert!(years / secs >= floor, "{:.1} years/s is under {floor}", years / secs);
}
