//! The unit's promises.
use commonty_storage_sim::{run_seed, Config, Faults};

#[test]
fn a_seed_runs_to_the_same_end_every_time() {
    let cfg = Config::default();
    let (a, b) = (run_seed(11, &cfg), run_seed(11, &cfg));
    assert_eq!((a.files, a.failure, a.coverage), (b.files, b.failure, b.coverage));
}

#[test]
fn a_run_without_faults_drops_no_answer_and_wipes_no_box() {
    let c = run_seed(3, &Config { faults: Faults::NONE, ..Default::default() }).coverage;
    assert_eq!((c.lost_answers, c.crashes_mid_commit, c.box_wipes), (0, 0, 0));
}
