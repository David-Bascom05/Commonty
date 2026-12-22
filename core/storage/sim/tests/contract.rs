//! The unit's promises.
use commonty_storage_sim::{run_seed, Config, Faults};

#[test]
fn a_seed_runs_to_the_same_end_every_time() {
    assert_eq!(run_seed(11, &Config::default()), run_seed(11, &Config::default()));
}

#[test]
fn a_run_without_faults_drops_no_answer_and_wipes_no_box() {
    let o = run_seed(3, &Config { faults: Faults::NONE, ..Default::default() });
    assert_eq!(["lost_answers", "crashes_mid_commit", "box_wipes"].map(|k| o.counted(k)), [0, 0, 0]);
}
