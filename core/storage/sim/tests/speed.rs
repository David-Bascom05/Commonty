//! Speed is a requirement: this fails when it is missed. Only meaningful in
//! a release build (the storage workflow runs it so).
use commonty_sim::measure;
use commonty_storage_sim::{Config, Storage, OPS_PER_YEAR};

/// Simulated years of household traffic each second of a four-core runner
const YEARS_A_SECOND: f64 = 8.0;

const MALLOC: &str = "glibc.malloc.top_pad=67108864:glibc.malloc.trim_threshold=134217728:glibc.malloc.tcache_count=1000:glibc.malloc.tcache_max=4096:glibc.malloc.mxfast=1024";

#[test]
#[cfg_attr(debug_assertions, ignore = "release only: cargo test --release")]
fn years_of_traffic_in_seconds() {
    // glibc keeping what was freed, with large per-thread caches: a quarter
    // of the run otherwise goes to giving memory back and asking again.
    // It is read as a process starts, so this one starts itself again
    if std::env::var_os("GLIBC_TUNABLES").is_none() {
        let again = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args(["--exact", "years_of_traffic_in_seconds", "--nocapture"])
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
    let calls = speed.coverage.get("calls").copied().unwrap_or(0);
    println!("{years:.1} years in {:.2} s on {} cores: {rate:.1} years/s, {:.0} operations/s, {:.0} storage calls/s", speed.secs, speed.cores, speed.ops_a_second(), calls as f64 / speed.secs);
    let floor = YEARS_A_SECOND * speed.cores.min(4) as f64 / 4.0;
    assert!(rate >= floor, "{rate:.1} years/s is under {floor}");
}
