//! What years of traffic cost is held in counts, which are the same on any
//! machine; how fast they are simulated is printed and has no limit. Meant
//! for a release build (the storage workflow runs it so).
use commonty_sim::measure;
use commonty_storage_sim::{Config, Storage, OPS_PER_YEAR};

/// Per simulated year of a household, over these seeds. Above: the drive or
/// the simulator does more work for the same traffic. Well below: something
/// stopped happening. A change that is meant to move one records the new figure
const A_YEAR: [(&str, f64); 4] = [
    ("calls", 26_477.0),           // operations asked of the store
    ("commits", 8_070.0),          // batches of them sent
    ("syncs", 6_141.0),            // rounds with the boxes
    ("bytes", 2_948_000_000.0),    // saved
];

const MALLOC: &str = "glibc.malloc.top_pad=67108864:glibc.malloc.trim_threshold=134217728:glibc.malloc.tcache_count=1000:glibc.malloc.tcache_max=4096:glibc.malloc.mxfast=1024";

#[test]
#[cfg_attr(debug_assertions, ignore = "release only: cargo test --release")]
fn a_year_of_traffic_costs_what_it_did() {
    // glibc keeping what was freed, with large per-thread caches: a quarter
    // of the run otherwise goes to giving memory back and asking again.
    // It is read as a process starts, so this one starts itself again
    if std::env::var_os("GLIBC_TUNABLES").is_none() {
        let again = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args(["--exact", "a_year_of_traffic_costs_what_it_did", "--nocapture"])
            .env("GLIBC_TUNABLES", MALLOC)
            .status()
            .expect("this test starts again");
        assert!(again.success());
        return;
    }
    // every fault on, no renames: those runs fail early today
    let model = Storage { cfg: Config { renames: false, ..Default::default() }, ..Default::default() };
    let speed = measure(&model, 0..6000);
    let years = speed.ops as f64 / OPS_PER_YEAR as f64;
    let rate = speed.years_a_second(OPS_PER_YEAR);
    let counted = |what: &str| speed.coverage.get(what).copied().unwrap_or(0);
    println!("{years:.1} years in {:.2} s on {} cores: {rate:.1} years/s, {:.0} operations/s", speed.secs, speed.cores, speed.ops_a_second());
    let mut moved = Vec::new();
    for (what, was) in A_YEAR {
        let now = counted(what) as f64 / years;
        println!("{what} a year: {now:.0} (recorded {was:.0})");
        if now > was * 1.05 || now < was * 0.9 {
            moved.push(format!("{what}: {now:.0} a year, recorded {was:.0}"));
        }
    }
    assert!(moved.is_empty(), "the cost of a year moved: {}", moved.join("; "));
}
