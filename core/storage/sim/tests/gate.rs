//! The storage gate's short run: fixed seeds and fresh ones (printed). What
//! is asserted is what holds today; docs/design/storage-sim.md says what is
//! left out until the drive's stage is fixed. A failing fresh seed is a real
//! bug: replay it with SIM_SEED, never run it again for a pass.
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
fn a_seed_is_one_exact_run_on_the_real_client() {
    let model = Storage { real: true, together: true, ..of(Config { steps: 120, ..Default::default() }) };
    // the first once ended one way or the other by the client's random ids
    for seed in [3494].into_iter().chain(0..100) {
        let first = run_seed(&model, seed, true);
        for _ in 0..3 {
            assert_eq!(first, run_seed(&model, seed, true), "SIM_SEED={seed}");
        }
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
    // neither side thins history: the real client here never does
    let fast = Storage { keep_all: true, together: true, ..of(Config { devices: 1, ..Default::default() }) };
    let real = Storage { real: true, ..fast };
    // how it ended and which files, whatever the conflict copies are called
    let end = |m: &Storage, seed| {
        let o = run_seed(m, seed, true);
        let files = o.story.iter().find_map(|l| l.strip_prefix("at the end: ")).map(|l| l.split(", ").count());
        (o.kind(), files)
    };
    // seeds on which the two once ended differently
    const PARTED: [u64; 10] = [407, 805, 1001, 1062, 1639, 2625, 4466, 4724, 5166, 5312];
    for range in gate_seeds(1000).into_iter().chain(PARTED.map(|seed| seed..seed + 1)) {
        for seed in range {
            assert_eq!(end(&fast, seed), end(&real, seed), "SIM_SEED={seed}");
        }
    }
    // and a few with every byte of each file, chunked and cut into pieces
    let whole = Storage { whole: true, ..real };
    for seed in 0..10 {
        assert_eq!(end(&fast, seed), end(&whole, seed), "SIM_SEED={seed}");
    }
}

#[test]
fn several_real_clients_do_as_their_indexes_do() {
    // one account on three boxes against indexes merged as they would be.
    // Boxes are never harmed: the mirror wipes them, the real ones are not
    let faults = Faults { boxes: false, ..Faults::ALL };
    let cfg = Config { devices: 3, steps: 60, faults, ..Default::default() };
    let fast = Storage { keep_all: true, together: true, ..of(cfg) };
    let real = Storage { real: true, ..fast };
    let end = |m: &Storage, seed| {
        let o = run_seed(m, seed, true);
        let files = o.story.iter().find_map(|l| l.strip_prefix("at the end: ")).map(|l| l.split(", ").count());
        (o.kind(), files)
    };
    // seeds on which the two once ended differently
    const PARTED: [u64; 6] = [29, 57, 206, 288, 538, 1312];
    for range in gate_seeds(100).into_iter().chain(PARTED.map(|seed| seed..seed + 1)) {
        for seed in range {
            assert_eq!(end(&fast, seed), end(&real, seed), "SIM_SEED={seed}");
        }
    }
}

#[test]
fn a_wiped_or_rotted_box_changes_nothing_on_the_real_client() {
    // under every fault, the client thinning its own history. A walk ends with
    // a device that joins then, and reads every file from the boxes
    let real = Storage { real: true, together: true, on_time: true, ..of(Config { steps: 120, ..Default::default() }) };
    let sham = Storage { sham: true, ..real };
    let end = |m: &Storage, seed| {
        let o = run_seed(m, seed, true);
        (o.kind(), o.story.iter().find(|l| l.starts_with("at the end: ")).cloned())
    };
    for range in gate_seeds(150) {
        for seed in range {
            assert_eq!(end(&real, seed), end(&sham, seed), "SIM_SEED={seed}");
            assert_reads(&real, seed);
        }
    }
    let seen = measure(&real, 0..150).coverage;
    for what in ["box_wipes", "box_rots", "repairs"] {
        let n = seen.get(what).copied().unwrap_or(0);
        assert!(n >= 20, "{what}: only {n} in 150 runs: {seen:?}");
    }
}

// a device that joins at a walk's end reads from the boxes what the first
// lists, whatever else went wrong in the walk
fn assert_reads(m: &Storage, seed: u64) {
    let o = run_seed(m, seed, true);
    let wrong = o.failure.as_ref().filter(|f| f.1.detail.contains("a new device reads"));
    assert!(wrong.is_none(), "SIM_SEED={seed}\n{}", story(seed, &[] as &[commonty_storage_sim::Step], &o));
}

#[test]
fn a_new_device_reads_everything_after_late_writes() {
    let real = Storage { real: true, together: true, ..of(Config { steps: 120, ..Default::default() }) };
    for range in gate_seeds(200) {
        for seed in range {
            assert_reads(&real, seed);
        }
    }
    let seen = measure(&real, 0..200).coverage;
    let landed = seen.get("landed_late").copied().unwrap_or(0);
    assert!(landed >= 100, "only {landed} writes landed late in 200 runs: {seen:?}");
}

/// Writes held on the way may be what names a device's files too, landing
/// over newer ones
#[test]
#[ignore = "by hand: cargo test --release -p commonty-storage-sim --test gate late -- --ignored"]
fn a_new_device_reads_the_newest_with_late_lists_too() {
    let real = Storage { real: true, together: true, late_lists: true, ..of(Config::default()) };
    for seed in [200, 330, 337, 360].into_iter().chain(0..2000) {
        assert_reads(&real, seed);
    }
}

// Trash and restore, and folders of hundreds of files
#[test]
fn trash_restores_what_it_offers_and_holds_what_was_deleted() {
    let cfg = Config { devices: 1, space: false, renames: false, faults: Faults::NONE, ..Default::default() };
    let seen = measure(&of(cfg), 0..400).coverage;
    assert!(seen.get("restores").copied().unwrap_or(0) >= 100 && seen.get("trash_checks").copied().unwrap_or(0) >= 100, "{seen:?}");
    // putting a mass deletion back has a standing bug (found.rs): until it
    // is fixed only the other kinds are asserted with bulk folders
    never(Config { bulk: 400, steps: 80, ..cfg }, 60, |k| !matches!(k, Kind::Differs | Kind::Unseen | Kind::Trash));
    let seen = measure(&of(Config { bulk: 400, steps: 80, ..cfg }), 0..100).coverage;
    assert!(seen.get("mass_deletions").copied().unwrap_or(0) >= 20 && seen.get("put_backs").copied().unwrap_or(0) >= 5, "{seen:?}");
}

// rungs taken away and given back: what the drive is refused it keeps, and
// nothing else changes. Moves out of or into the space have standing bugs
// (found.rs), so no renames
#[test]
fn losing_and_regaining_a_space_loses_nothing() {
    let cfg = Config { devices: 1, renames: false, share: true, faults: Faults::NONE, ..Default::default() };
    never(cfg, 400, |_| true);
    let seen = measure(&of(cfg), 0..400).coverage;
    assert!(seen.get("refused_by_rung").copied().unwrap_or(0) >= 100, "{seen:?}");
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
        "exact_checks",
        "restores",
    ] {
        let n = seen.get(what).copied().unwrap_or(0);
        assert!(n >= 50, "{what}: only {n} in 600 runs: {seen:?}");
    }
}
