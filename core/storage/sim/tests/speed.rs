//! Speed is a requirement: this fails when it is missed. Only meaningful in
//! a release build (the storage workflow runs it so).
use commonty_sim::measure;
use commonty_storage_sim::{Config, Storage, OPS_PER_YEAR};

/// Simulated years of household traffic each second of a four-core runner
const YEARS_A_SECOND: f64 = 3.0;

#[test]
#[cfg_attr(debug_assertions, ignore = "release only: cargo test --release")]
fn years_of_traffic_in_seconds() {
    // every fault on, no renames: those runs fail early today
    let model = Storage { cfg: Config { renames: false, ..Default::default() }, ..Default::default() };
    let speed = measure(&model, 0..6000);
    let years = speed.ops as f64 / OPS_PER_YEAR as f64;
    let rate = speed.years_a_second(OPS_PER_YEAR);
    let calls = speed.coverage.get("calls").copied().unwrap_or(0);
    println!("{years:.1} years in {:.2} s on {} cores: {rate:.1} years/s, {:.0} operations/s, {:.0} storage calls/s", speed.secs, speed.cores, speed.ops_a_second(), calls as f64 / speed.secs);
    let floor = YEARS_A_SECOND * speed.cores.min(4) as f64 / 4.0;
    assert!(rate >= floor, "{rate:.1} years/s is under {floor}");
}
