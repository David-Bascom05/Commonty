//! The simulator's promise: a seed is one run, so a failure can be had again.
use commonty_control_sim::computers::Orders;
use commonty_sim::run_seed;

#[test]
fn one_seed_is_one_run() {
    let model = Orders { steps: 160 };
    for seed in 0..8 {
        let (a, b) = (run_seed(&model, seed, true), run_seed(&model, seed, true));
        assert_eq!(a.story, b.story, "seed {seed}");
        assert!(a.ops > 0, "seed {seed} did nothing");
    }
}
