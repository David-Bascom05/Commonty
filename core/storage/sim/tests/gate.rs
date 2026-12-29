//! The storage gate's short run: fixed seeds and fresh ones (printed), every
//! kind of failure under every fault. A failing fresh seed is a real bug: replay it with SIM_SEED, never run it again for a pass.
use commonty_sim::{gate_seeds, measure, run_many, run_seed, shrink, story, Model};
use commonty_storage_sim::{Config, Faults, Kind, Storage};
use std::sync::Mutex;

fn of(cfg: Config) -> Storage {
    Storage { cfg, ..Default::default() }
}

fn never(cfg: Config, n: u64, bad: impl Fn(Kind) -> bool + Sync) {
    let model = of(cfg);
    for range in gate_seeds(n) {
        let found = Mutex::new(None);
        run_many(&model, range, |seed, o| {
            if o.kind().is_some_and(&bad) {
                let mut found = found.lock().unwrap_or_else(|e| e.into_inner());
                *found = Some(found.map_or(seed, |s: u64| s.min(seed)));
            }
        });
        let found = *found.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(seed) = found {
            let (steps, o) = shrink(&model, seed).expect("it failed once");
            panic!("SIM_SEED={seed}\n{}", story(seed, &steps, &o));
        }
    }
}

#[test]
fn a_seed_is_one_exact_run() {
    let model = of(Config::default());
    for seed in 0..200 {
        assert_eq!(model.script(seed), model.script(seed));
        assert_eq!(run_seed(&model, seed, true), run_seed(&model, seed, true), "seed {seed}");
    }
}

#[test]
fn nothing_is_lost_without_faults() {
    let cfg = Config { devices: 1, faults: Faults::NONE, ..Default::default() };
    never(cfg, 400, |_| true);
}

#[test]
fn nothing_is_lost_replaced_misplaced_or_stuck_under_every_fault() {
    never(Config::default(), 600, |_| true);
}

#[test]
fn own_files_keep_everything_under_every_fault() {
    never(Config { space: false, ..Default::default() }, 600, |_| true);
}

#[test]
fn the_real_client_does_as_the_index_does() {
    let fast = of(Config { devices: 1, ..Default::default() });
    let real = Storage { real: true, ..fast };
    // how it ended and which files, whatever the conflict copies are called
    let end = |m: &Storage, seed| {
        let o = run_seed(m, seed, true);
        let files = o.story.iter().find_map(|l| l.strip_prefix("at the end: ")).map(|l| l.split(", ").count());
        (o.kind(), files)
    };
    for range in gate_seeds(10) {
        for seed in range {
            assert_eq!(end(&fast, seed), end(&real, seed), "SIM_SEED={seed}");
        }
    }
}

#[test]
fn rare_combinations_really_happen() {
    let seen = measure(&of(Config::default()), 0..600).coverage;
    for what in [
        "folder_renames",
        "cross_root",
        "editor_saves",
        "conflict_copies",
        "lost_answers",
        "crashes_mid_commit",
        "saves_taken_after_crash",
        "midway_syncs",
        "box_wipes",
        "forgotten",
        "same_bytes_again",
        "exact_checks",
    ] {
        let n = seen.get(what).copied().unwrap_or(0);
        assert!(n >= 50, "{what}: only {n} in 600 runs: {seen:?}");
    }
    let again = seen.get("changes_sent_and_made_after_a_quit").copied().unwrap_or(0);
    assert!(again >= 10, "only {again} in 600 runs: {seen:?}");
}
