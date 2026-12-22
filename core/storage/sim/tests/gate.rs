//! The storage gate's short run: fixed seeds and fresh ones (printed). What
//! is asserted is what holds today; docs/design/storage-sim.md says what is
//! left out until the drive's stage is fixed. A failing fresh seed is a real
//! bug: replay it with SIM_SEED, never run it again for a pass.
use commonty_storage_sim::real::Real;
use commonty_storage_sim::world::run_on;
use commonty_storage_sim::{run, run_many, run_seed, script, shrink, Config, Faults, Kind};
use std::sync::Mutex;

// fixed seeds, then fresh ones from the clock
fn seeds(n: u64) -> [std::ops::Range<u64>; 2] {
    if let Some(s) = std::env::var("SIM_SEED").ok().and_then(|s| s.parse::<u64>().ok()) {
        return [s..s + 1, 0..0];
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs());
    let fresh = now << 20;
    println!("fresh seeds {fresh}..{}", fresh + n);
    [0..n, fresh..fresh + n]
}

fn never(cfg: Config, n: u64, bad: impl Fn(Kind) -> bool + Sync) {
    for range in seeds(n) {
        let found = Mutex::new(None);
        run_many(range, &cfg, |seed, o| {
            if o.failure.as_ref().is_some_and(|f| bad(f.kind)) {
                let mut found = found.lock().unwrap_or_else(|e| e.into_inner());
                *found = Some(found.map_or(seed, |s: u64| s.min(seed)));
            }
        });
        let found = *found.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(seed) = found {
            let (s, o) = shrink::shrink(&script::generate(seed, &cfg), &cfg).expect("it failed once");
            panic!("SIM_SEED={seed}\n{}", shrink::story(&s, &o));
        }
    }
}

#[test]
fn a_seed_is_one_exact_run() {
    let cfg = Config::default();
    for seed in 0..200 {
        let s = script::generate(seed, &cfg);
        assert_eq!(s, script::generate(seed, &cfg));
        let (a, b) = (run(&s, &cfg, true), run(&s, &cfg, true));
        assert_eq!((a.story, a.files, a.failure, a.coverage), (b.story, b.files, b.failure, b.coverage), "seed {seed}");
    }
}

#[test]
fn saves_and_deletions_keep_everything_without_faults() {
    let cfg = Config { devices: 1, space: false, renames: false, faults: Faults::NONE, ..Default::default() };
    never(cfg, 400, |_| true);
}

#[test]
fn devices_agree_and_thinning_changes_nothing_listed_under_every_fault() {
    never(Config::default(), 600, |k| matches!(k, Kind::Disagree | Kind::Retention));
}

#[test]
fn one_device_loses_nothing_outright_under_every_fault_without_renames() {
    never(Config { devices: 1, space: false, renames: false, ..Default::default() }, 400, |k| k == Kind::Lost);
}

#[test]
fn the_real_client_does_as_the_index_does() {
    let cfg = Config { devices: 1, ..Default::default() };
    for range in seeds(10) {
        for seed in range {
            let s = script::generate(seed, &cfg);
            let fast = run(&s, &cfg, false);
            let real = run_on(&s, &cfg, |_| Box::new(Real::new()), false);
            assert_eq!(fast.failure.map(|f| f.kind), real.failure.map(|f| f.kind), "SIM_SEED={seed}");
            assert_eq!(fast.files.len(), real.files.len(), "SIM_SEED={seed}");
        }
    }
}

#[test]
fn rare_combinations_really_happen() {
    let cfg = Config::default();
    let mut c = commonty_storage_sim::Coverage::default();
    for seed in 0..600 {
        c.add(&run_seed(seed, &cfg).coverage);
    }
    for (what, n) in [
        ("folder renames", c.folder_renames),
        ("moves between a space and own files", c.cross_root),
        ("saves through a temporary file", c.editor_saves),
        ("conflicts", c.conflicts),
        ("lost answers", c.lost_answers),
        ("crashes in a commit", c.crashes_mid_commit),
        ("saves taken in after a crash", c.saves_taken_after_crash),
        ("changes arriving while others wait", c.midway_syncs),
        ("boxes wiped", c.box_wipes),
        ("versions thinned away", c.forgotten),
        ("exact checks of a folder", c.exact_checks),
    ] {
        assert!(n >= 50, "{what}: only {n} in 600 runs: {c:?}");
    }
}
