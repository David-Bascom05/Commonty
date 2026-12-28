use commonty_storage_core::gc::{bundle_fate, deletable, live_set, BundleFate};
use commonty_storage_core::history::{thin, Policy, DAY, DEFAULT_THIN, MONTH};
use commonty_storage_core::order::{contains_hash, Hash};
use commonty_storage_core::waiting::{first_look, goes, look, over, Watch, KEPT, STEP};
use commonty_storage_core::spot::{checks_needed, pass_chance, pass_chance_distinct, ONE};
use proptest::prelude::*;

fn hashes(raw: &[u8]) -> Vec<Hash> {
    let mut v: Vec<Hash> = raw.iter().map(|&b| [b; 32]).collect();
    v.sort();
    v.dedup();
    v
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    // property 5: cleanup never removes what is still used, uploads in flight included
    #[test]
    fn gc_keeps_everything_used(stored in prop::collection::vec(0u8..40, 0..40), refs in prop::collection::vec(0u8..40, 0..20), pins in prop::collection::vec(0u8..40, 0..10)) {
        let (stored, refs, pins) = (hashes(&stored), hashes(&refs), hashes(&pins));
        let gone = deletable(&stored, &refs, &pins);
        for g in &gone {
            prop_assert!(contains_hash(&stored, g));
            prop_assert!(!contains_hash(&refs, g));
            prop_assert!(!contains_hash(&pins, g));
        }
        // and it does clean up: anything unused goes
        for s in &stored {
            if !contains_hash(&refs, s) && !contains_hash(&pins, s) {
                prop_assert!(gone.contains(s));
            }
        }
        let live = live_set(&refs, &pins);
        let bundle = hashes(&stored.iter().map(|h| h[0]).take(5).collect::<Vec<_>>());
        let sizes = vec![100u64; bundle.len()];
        if bundle_fate(&bundle, &sizes, &live) == BundleFate::Delete {
            for c in &bundle {
                prop_assert!(!contains_hash(&live, c));
            }
        }
    }

    // a deletion is let go after 30 true days at the soonest, with a clock that
    // is wrong by any number of years and set right on the way
    #[test]
    fn no_clock_shortens_the_thirty_days(gaps in prop::collection::vec(0u64..(9 * DAY), 1..60), wrong in 0u64..(60 * 365 * DAY), behind in any::<bool>(), right_at in 0usize..60) {
        let start = 60 * 365 * DAY;
        let reads = |i: usize, t: u64| if i >= right_at { t } else if behind { t - wrong } else { t + wrong };
        let mut now = start;
        let mut w = first_look(reads(0, now));
        for (i, g) in gaps.iter().enumerate() {
            now += g;
            let n = look(&w, reads(i + 1, now));
            prop_assert!(n.waited >= w.waited && n.waited - w.waited <= STEP);
            w = n;
            prop_assert!(!over(&w) || now - start >= KEPT, "after {} days", (now - start) / DAY);
        }
    }

    // the deletion's own date has its say too, one still to come included
    #[test]
    fn it_goes_only_when_both_clocks_say_so(waited in 0u64..(80 * DAY), deleted in any::<u64>(), now in any::<u64>()) {
        let w = Watch { waited, last: now };
        let passed = now as u128 >= deleted as u128 + KEPT as u128;
        prop_assert_eq!(goes(&w, deleted, now), over(&w) && passed);
    }

    // and it does go: 33 days of looks no further apart than a step
    #[test]
    fn thirty_three_days_of_looks_are_enough(gaps in prop::collection::vec(1u64..=STEP, 1..200)) {
        let mut w = first_look(0);
        for g in &gaps {
            w = look(&w, w.last + g);
        }
        prop_assert_eq!(over(&w), gaps.iter().sum::<u64>() >= KEPT + STEP);
    }

    // property 6: thinning never removes the newest version or anything in the window
    #[test]
    fn thinning_keeps_newest_and_window(times in prop::collection::vec(0u64..(800 * DAY), 0..60), now_off in 0u64..(800 * DAY), forced in prop::collection::vec(any::<bool>(), 0..60), days in 0u64..60) {
        let now = now_off + 400 * DAY;
        for policy in [Policy::Forever, DEFAULT_THIN, Policy::KeepFor { secs: days * DAY }] {
            let keep = thin(&times, &forced, now, &policy);
            prop_assert_eq!(keep.len(), times.len());
            if let Some(max) = times.iter().max() {
                prop_assert!(times.iter().zip(&keep).any(|(t, k)| t == max && *k));
            }
            let window = match policy { Policy::Thin { all_for, .. } => all_for, Policy::KeepFor { secs } => secs, Policy::Forever => u64::MAX };
            for (i, t) in times.iter().enumerate() {
                if now.saturating_sub(*t) < window || forced.get(i) == Some(&true) {
                    prop_assert!(keep[i]);
                }
            }
            if policy == DEFAULT_THIN {
                // one a day for a year, then one a month: never more, never less
                for tier in [(30 * DAY, 365 * DAY, DAY), (365 * DAY, u64::MAX, MONTH)] {
                    let mut buckets: Vec<u64> = times.iter().filter(|&&t| { let a = now.saturating_sub(t); a >= tier.0 && a < tier.1 }).map(|t| t / tier.2).collect();
                    buckets.sort();
                    buckets.dedup();
                    for b in buckets {
                        let kept = times.iter().enumerate().filter(|(i, &t)| { let a = now.saturating_sub(t); a >= tier.0 && a < tier.1 && t / tier.2 == b && keep[*i] && forced.get(*i) != Some(&true) }).count();
                        let forced_here = times.iter().enumerate().any(|(i, &t)| { let a = now.saturating_sub(t); a >= tier.0 && a < tier.1 && t / tier.2 == b && forced.get(i) == Some(&true) });
                        prop_assert!(kept <= 1);
                        prop_assert!(kept == 1 || forced_here || times.iter().enumerate().any(|(i, &t)| t / tier.2 == b && keep[i]));
                    }
                }
            }
        }
    }

    // property 12's arithmetic: the bound is never below the true chance
    #[test]
    fn spot_check_bounds_are_upper(held in 0u64..50, extra in 1u64..50, checks in 0u64..30) {
        let total = held + extra;
        let bound = pass_chance(held, total, checks) as f64 / ONE as f64;
        let exact = (held as f64 / total as f64).powi(checks as i32);
        prop_assert!(bound + 1e-12 >= exact);
        let (num, den) = pass_chance_distinct(held, total, checks.min(total)).unwrap();
        prop_assert!((num as f64 / den as f64) <= exact + 1e-12);
    }
}

#[test]
fn checks_needed_for_one_in_a_hundred() {
    // a box missing one of 100 pieces passes 459 checks with chance just over 1%
    let n = checks_needed(100, ONE / 100, 100_000).unwrap();
    assert!((459..=462).contains(&n), "{n}");
    assert!(pass_chance(99, 100, n) <= ONE / 100);
    assert_eq!(checks_needed(1, ONE / 100, 10), Some(1));
}
