//! Update rules: never install a release at or below the kept one or below the
//! latest authorization, never retry a failed or withdrawn one, never lower the
//! authorization, roll back only on every condition, and never wrap the counter.

use commonty_updates_core::{authorize, next_counter, plan, rollback_allowed, Decision};

const SMALL: [Option<u64>; 5] = [None, Some(0), Some(3), Some(7), Some(u64::MAX)];

#[test]
fn a_release_at_or_below_the_kept_one_is_old() {
    for kept in 0..10u64 {
        for candidate in 0..=kept {
            for (failed, withdrawn) in [(false, false), (true, false), (false, true)] {
                assert!(matches!(
                    plan(Some(kept), None, candidate, failed, withdrawn),
                    Decision::Old
                ));
            }
        }
    }
}

#[test]
fn a_release_below_the_latest_authorization_is_old() {
    for authorized in 1..10u64 {
        for candidate in 0..authorized {
            assert!(matches!(
                plan(None, Some(authorized), candidate, false, false),
                Decision::Old
            ));
        }
    }
}

#[test]
fn the_highest_authorization_may_be_retried_until_it_is_kept() {
    assert!(matches!(plan(Some(4), Some(9), 9, false, false), Decision::Try));
    assert!(matches!(plan(None, Some(9), 9, false, false), Decision::Try));
    assert!(matches!(plan(Some(9), Some(9), 9, false, false), Decision::Old));
}

#[test]
fn a_first_install_with_no_history_is_tried() {
    for candidate in [0, 1, u64::MAX] {
        assert!(matches!(plan(None, None, candidate, false, false), Decision::Try));
    }
}

#[test]
fn a_failed_or_withdrawn_new_release_is_never_tried() {
    for kept in SMALL {
        for authorized in SMALL {
            for candidate in [0, 5, 8, u64::MAX] {
                for (failed, withdrawn) in [(true, false), (false, true), (true, true)] {
                    assert!(!matches!(
                        plan(kept, authorized, candidate, failed, withdrawn),
                        Decision::Try
                    ));
                }
            }
        }
    }
}

#[test]
fn authorization_never_goes_down() {
    for old in SMALL {
        for candidate in [0, 1, 5, 9, u64::MAX] {
            let next = authorize(old, candidate);
            assert!(next >= candidate);
            if let Some(old) = old {
                assert!(next >= old);
            }
            assert_eq!(next, old.map_or(candidate, |o| o.max(candidate)));
        }
    }
}

#[test]
fn rollback_needs_every_condition() {
    assert!(rollback_allowed(4, 8, 9, true, true, true));
    for mask in 0..7u8 {
        let urgent = mask & 1 != 0;
        let compatible = mask & 2 != 0;
        let same_signers = mask & 4 != 0;
        assert!(!rollback_allowed(4, 8, 9, urgent, compatible, same_signers));
    }
}

#[test]
fn rollback_targets_below_the_withdrawn_release_which_is_below_the_order() {
    assert!(!rollback_allowed(8, 8, 9, true, true, true));
    assert!(!rollback_allowed(9, 8, 9, true, true, true));
    assert!(!rollback_allowed(4, 9, 9, true, true, true));
    assert!(!rollback_allowed(4, 10, 9, true, true, true));
    assert!(!rollback_allowed(0, 0, 0, true, true, true));
}

#[test]
fn the_release_counter_counts_up_and_never_wraps() {
    assert_eq!(next_counter(0), Some(1));
    assert_eq!(next_counter(41), Some(42));
    assert_eq!(next_counter(u64::MAX - 1), Some(u64::MAX));
    assert_eq!(next_counter(u64::MAX), None);
}
