//! commonty-control-core promises: pure control-plane rules that fail closed.
//! Reservations are all or none and never wrap, counters never wrap, retries
//! and interrupts need real authority, fences never move back, and every
//! admission gate is the AND of its facts.

use commonty_control_core::*;

#[test]
fn a_reservation_is_all_or_none_and_never_wraps() {
    let free = Resources { cpu_millis: 2000, memory_bytes: 4, scratch_bytes: 8 };
    let need = Resources { cpu_millis: 2000, memory_bytes: 4, scratch_bytes: 9 };
    assert_eq!(reserve_resources(free, need), None);
    assert_eq!(
        reserve_resources(free, Resources { scratch_bytes: 8, ..need }),
        Some(Resources { cpu_millis: 0, memory_bytes: 0, scratch_bytes: 0 })
    );
    assert_eq!(reserve_units(3, 4), None);
    assert_eq!(reserve(Capacity { cpu: 1, memory: u64::MAX }, Capacity { cpu: 2, memory: 0 }), None);
}

#[test]
fn issuing_needs_permission_capacity_and_a_next_generation() {
    let free = Capacity { cpu: 4, memory: 4 };
    let need = Capacity { cpu: 1, memory: 1 };
    assert_eq!(issue(free, need, 7, true), Some(Issued { remaining: Capacity { cpu: 3, memory: 3 }, generation: 8 }));
    assert_eq!(issue(free, need, 7, false), None);
    assert_eq!(issue(free, need, u64::MAX, true), None);
    assert_eq!(issue(free, Capacity { cpu: 5, memory: 1 }, 7, true), None);
    assert_eq!(successor(u64::MAX), None);
}

#[test]
fn only_pure_work_or_a_receivers_receipt_allows_a_retry() {
    assert!(retry_allowed(Effect::Pure, false));
    assert!(retry_allowed(Effect::ReceiverIdempotent, true));
    assert!(!retry_allowed(Effect::ReceiverIdempotent, false));
    assert!(!retry_allowed(Effect::Unknown, true));
}

#[test]
fn a_result_is_first_accepted_once_and_only_current_and_verified() {
    assert!(first_acceptance(false, true, true));
    assert!(!first_acceptance(true, true, true));
    assert!(!first_acceptance(false, false, true));
    assert!(!first_acceptance(false, true, false));
    // acceptance is sticky
    assert!(accept_result(true, false, false));
}

#[test]
fn a_box_is_lost_only_after_six_silent_minutes_and_never_in_an_incident_or_on_clock_regression() {
    assert!(!lost(1000, 1359, 0, false));
    assert!(lost(1000, 1360, 0, false));
    assert!(!lost(1000, 5000, 0, true));
    assert!(!lost(1000, 5000, 6000, false));
    assert!(!lost(5000, 1000, 0, false));
}

#[test]
fn private_work_needs_an_owner_grant_and_a_plan_needs_its_epoch() {
    assert!(eligible(true, true, true, true, false, false));
    assert!(!eligible(true, true, true, true, true, false));
    assert!(eligible(true, true, true, true, true, true));
    assert!(plan_allowed(3, 3, 5, 5, true));
    assert!(!plan_allowed(3, 4, 5, 9, true));
    assert!(!plan_allowed(3, 3, 5, 4, true));
    assert!(!plan_allowed(3, 3, 5, 9, false));
}

#[test]
fn a_fence_never_moves_back_and_must_match_exactly() {
    assert!(advance_fence(2, 5, 2, 5));
    assert!(advance_fence(2, 5, 3, 0));
    assert!(!advance_fence(2, 5, 2, 4));
    assert!(!advance_fence(2, 5, 1, 9));
    assert!(fence_matches(2, 5, 2, 5));
    assert!(!fence_matches(2, 5, 2, 6));
}

#[test]
fn finite_jobs_are_interrupted_only_when_cancelled_excluded_or_in_a_true_emergency() {
    assert!(!may_interrupt_job(false, false, true, false));
    assert!(!may_interrupt_job(false, false, false, true));
    assert!(may_interrupt_job(false, false, true, true));
    assert!(may_interrupt_job(true, false, false, false));
}

#[test]
fn replicas_stay_within_bounds_and_minutes_never_overflow() {
    assert_eq!(desired_replicas(1, 4, 250, 100), 3);
    assert_eq!(desired_replicas(1, 4, u64::MAX, 1), 4);
    assert_eq!(desired_replicas(2, 1, 1000, 1), 2);
    assert_eq!(desired_replicas(2, 8, 1000, 0), 2);
    assert_eq!(reserve_minutes(1, u64::MAX, 1, u64::MAX), None);
    assert_eq!(reserve_minutes(10, 0, 90, 100), Some(90));
    assert_eq!(wall_minutes(10, 5, 10), None);
}

#[test]
fn admission_gates_fail_if_any_fact_is_missing() {
    assert!(admin_admits(true, true, true, true, true, 4, 5));
    assert!(!admin_admits(true, true, true, true, true, 5, 5));
    assert!(!admin_admits(false, true, true, true, true, 4, 5));
    assert!(owner_admits(true, true, true, true, true, true));
    assert!(!owner_admits(false, true, true, true, true, true));
    assert!(!grant_live(10, 10, false, true, true));
    assert!(!pair_claim_allowed(true, true, false, true));
    assert!(!pin_claim_allowed(true, true, true, true, false));
    assert!(!ticket_offer_allowed(true, true, true, false, true));
    assert!(!ticket_complete_allowed(true, true, false, true, true, true));
    assert!(use_allowed(false, true, true, true));
    assert!(!use_allowed(false, true, false, true));
}
