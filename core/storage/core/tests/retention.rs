use commonty_storage_core::retention::*;

#[test]
fn established_policy_never_falls_back_and_refuses_unverified_admission() {
    for verified in [false, true] {
        assert!(advance_policy(true, verified));
        assert_eq!(admit(true, verified), verified);
        assert!(admit(false, verified));
    }
    assert!(!advance_policy(false, false));
    assert!(advance_policy(false, true));
}

#[test]
fn every_reclamation_condition_is_required_and_the_boundary_is_exact() {
    for live in [false, true] {
        for pinned in [false, true] {
            for retired in [false, true] {
                for evidence in [false, true] {
                    assert_eq!(reclaim(live, pinned, retired, evidence, 100, 100 + MINIMUM_SECONDS),
                        !live && !pinned && retired && evidence);
                    assert!(!reclaim(live, pinned, retired, evidence, 100, 99 + MINIMUM_SECONDS));
                }
            }
        }
    }
}

#[test]
fn time_boundaries_and_overflow_never_shorten_retention() {
    assert!(!elapsed(u64::MAX, 0));
    assert!(!elapsed(u64::MAX, u64::MAX));
    assert!(!elapsed(u64::MAX - MINIMUM_SECONDS + 1, u64::MAX));
    assert!(elapsed(u64::MAX - MINIMUM_SECONDS, u64::MAX));
    assert!(!elapsed(100, 99));
}
