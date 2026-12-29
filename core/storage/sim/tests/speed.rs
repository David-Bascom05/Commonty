//! How fast the simulator runs. .github/storage/speed.py runs this on main
//! and here in turns, and fails where here is slower: a number of its own
//! would fail by the machine.
use commonty_sim::measure;
use commonty_storage_sim::{Config, Storage, OPS_PER_YEAR};

#[test]
#[ignore = "run by .github/storage/speed.py"]
fn years_of_traffic_in_seconds() {
    // every fault on, no renames
    let model = Storage { cfg: Config { renames: false, ..Default::default() }, ..Default::default() };
    let speed = measure(&model, 0..2000);
    let years = speed.ops as f64 / OPS_PER_YEAR as f64;
    let calls = speed.coverage.get("calls").copied().unwrap_or(0);
    println!("{years:.1} years in {:.2} s on {} cores: {:.1} years/s, {:.0} operations/s, {:.0} storage calls/s", speed.secs, speed.cores, speed.years_a_second(OPS_PER_YEAR), speed.ops_a_second(), calls as f64 / speed.secs);
    assert!(speed.ops > 0);
}
