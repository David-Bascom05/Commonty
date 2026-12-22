//! commonty-ci-core promises: pure CI rules that fail closed. Private code and
//! deploys stay on owner hardware, strangers wait and never see secrets, a lost
//! attempt is never restarted or accepted, quota never overflows, pins move only
//! visibly, and tokens and checks count only when every fact holds.

use commonty_ci_core::checks::{check_counts, CheckFacts};
use commonty_ci_core::oidc::{may_mint, Facts};
use commonty_ci_core::pins::pin_step;
use commonty_ci_core::trigger::{
    approval_holds, consistent, decide, Request, RunsOn, SecretMode, Secrets, TriggerDecision,
};
use commonty_ci_core::*;

const MODES: [SecretMode; 3] = [SecretMode::Broker, SecretMode::OwnerHardware, SecretMode::Unrestricted];

fn requests() -> Vec<Request> {
    let mut all = Vec::new();
    for bits in 0u32..(1 << 9) {
        let b = |i: u32| bits & (1 << i) != 0;
        for mode in MODES {
            all.push(Request {
                visibility: if b(0) { Visibility::Private } else { Visibility::Public },
                pull_request: b(1),
                fork: b(2),
                writer: b(3),
                approved: b(4),
                uses_secrets: b(5),
                deployment: b(6),
                mode,
                own_devices_only: b(7),
                allowance_left: b(8),
            });
        }
    }
    all
}

#[test]
fn private_or_deploy_jobs_never_run_off_owner_hardware() {
    for visibility in [Visibility::Private, Visibility::Public] {
        for deployment in [false, true] {
            let p = Placement {
                visibility,
                owner_hardware: false,
                deployment,
                fork: false,
                material: Material::None,
                explicit_unrestricted: false,
            };
            assert_eq!(allowed(p), visibility == Visibility::Public && !deployment);
        }
    }
}

#[test]
fn every_trigger_decision_passes_the_executor_placement_check() {
    for r in requests() {
        assert!(consistent(r));
    }
}

#[test]
fn an_unapproved_fork_pull_request_waits_and_an_approved_one_gets_no_secrets() {
    let mut r = Request {
        visibility: Visibility::Public,
        pull_request: true,
        fork: true,
        writer: false,
        approved: false,
        uses_secrets: true,
        deployment: false,
        mode: SecretMode::Unrestricted,
        own_devices_only: false,
        allowance_left: true,
    };
    assert!(decide(r) == TriggerDecision::Wait);
    r.approved = true;
    assert!(decide(r) == TriggerDecision::Run(RunsOn::AnyBox, Secrets::None));
}

#[test]
fn a_secret_job_in_broker_mode_runs_on_owner_hardware() {
    let r = Request {
        visibility: Visibility::Public,
        pull_request: false,
        fork: false,
        writer: true,
        approved: false,
        uses_secrets: true,
        deployment: false,
        mode: SecretMode::Broker,
        own_devices_only: false,
        allowance_left: true,
    };
    assert!(decide(r) == TriggerDecision::Run(RunsOn::OwnerHardware, Secrets::Broker));
}

#[test]
fn an_approval_holds_only_for_the_exact_content_approved() {
    assert!(approval_holds(true, true, true));
    assert!(!approval_holds(true, false, true));
    assert!(!approval_holds(true, true, false));
    assert!(!approval_holds(false, true, true));
}

#[test]
fn a_lost_attempt_is_never_restarted_or_accepted() {
    assert!(transition(Phase::Running, Event::Lost) == Some(Phase::Unknown));
    for e in [Event::Start, Event::Output, Event::Lost, Event::Verify, Event::Cancel] {
        assert!(transition(Phase::Unknown, e).is_none());
        assert!(transition(Phase::Accepted, e).is_none());
    }
    // only a prepared attempt can be cancelled; a running one may have acted
    assert!(transition(Phase::Running, Event::Cancel).is_none());
}

#[test]
fn quota_reservation_fails_closed_at_the_limit_and_on_overflow() {
    assert_eq!(reserve_minutes(10, 20, 70, 100), Some(90));
    assert_eq!(reserve_minutes(10, 20, 71, 100), None);
    assert_eq!(reserve_minutes(101, 0, 0, 100), None);
    assert_eq!(reserve_minutes(1, u64::MAX, u64::MAX, u64::MAX), None);
}

#[test]
fn a_result_is_accepted_once_only_for_the_exact_attempt_and_only_when_verified() {
    let a = Attempt { job: [7; 32], assignment: 1, attempt: 1, generation: 1, box_epoch: 1 };
    let mut stale = a;
    stale.box_epoch = 0;
    assert!(accept(a, a, false, true));
    assert!(!accept(a, a, true, true));
    assert!(!accept(a, a, false, false));
    assert!(!accept(a, stale, false, true));
}

#[test]
fn only_a_trusted_default_branch_job_writes_the_protected_cache() {
    assert!(publish_protected_cache(false, true, true));
    assert!(!publish_protected_cache(true, true, true));
    assert!(!publish_protected_cache(false, false, true));
    assert!(!publish_protected_cache(false, true, false));
}

#[test]
fn a_pin_is_never_dropped_and_moves_only_by_naming_the_commit_it_replaces() {
    let (a, b) = ([1u8; 20], [2u8; 20]);
    assert!(pin_step(None, Some(a), None));
    assert!(!pin_step(Some(a), None, Some(a)));
    assert!(!pin_step(Some(a), Some(b), None));
    assert!(pin_step(Some(a), Some(b), Some(a)));
}

#[test]
fn a_token_is_minted_only_when_every_fact_holds() {
    let all = Facts {
        grant_verified: true,
        begun: true,
        record_matches: true,
        unexpired: true,
        ended: false,
        placed: true,
        scheduler_knows: true,
        scheduler_ended: false,
        audience_declared: true,
        under_limit: true,
    };
    assert!(may_mint(all));
    assert!(!may_mint(Facts { ended: true, ..all }));
    assert!(!may_mint(Facts { scheduler_knows: false, ..all }));
    assert!(may_mint(Facts { placed: false, scheduler_knows: false, ..all }));
}

#[test]
fn a_check_counts_only_when_trusted_matching_passed_and_off_the_authors_machine_if_asked() {
    let check = CheckFacts {
        signed_by_assigned_runner: true,
        assignment_trusted: true,
        matches_assignment: true,
        passed: true,
        authors_machine: true,
        elsewhere_required: false,
    };
    assert!(check_counts(check));
    assert!(!check_counts(CheckFacts { elsewhere_required: true, ..check }));
    assert!(!check_counts(CheckFacts { assignment_trusted: false, ..check }));
}
