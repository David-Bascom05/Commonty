//! Who may trigger a run, where it runs and what protected material it gets
//! (docs/design/ci.md, Who may trigger). Pure, so the rules are proved on
//! this code (proofs/code/ci-lean).

use crate::{Material, Placement, Visibility};

/// The owner's secret mode: Git settings, overridable per repository.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum SecretMode {
    /// A job using a secret runs whole on the owner's hardware; the
    /// workflow's jobs without secrets run where they are placed (per job,
    /// David's decision 2026-12-08: docs/design/ci.md, Secrets).
    Broker,
    /// A job using a secret runs entirely on the owner's hardware.
    OwnerHardware,
    /// Secrets go wherever the job runs. Warned every time it is turned on.
    Unrestricted,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Request {
    pub visibility: Visibility,
    /// pull_request or pull_request_target (any event a pull request raised)
    pub pull_request: bool,
    /// the pull request's head is another repository
    pub fork: bool,
    /// whoever caused the event has Write on the repository
    pub writer: bool,
    /// the owner (or someone with Write) approved this revision to run
    pub approved: bool,
    pub uses_secrets: bool,
    /// a job naming an environment, or a deploy
    pub deployment: bool,
    pub mode: SecretMode,
    /// the repository setting keeping every run on the owner's devices
    pub own_devices_only: bool,
    /// the owner's month on other people's boxes is not used up
    pub allowance_left: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum RunsOn {
    AnyBox,
    OwnerHardware,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Secrets {
    None,
    Broker,
    OwnerHardware,
    Unrestricted,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum TriggerDecision {
    /// a pull request from someone without Write, not yet approved
    Wait,
    Run(RunsOn, Secrets),
}

/// Someone without Write raised it through a pull request: a stranger's
/// code. It waits for approval and never sees a secret.
pub fn outsider(r: Request) -> bool {
    r.pull_request && (r.fork || !r.writer)
}

/// Private code, deploys, a repository kept on its own devices, or an
/// account past its allowance: the owner's hardware.
pub fn home(r: Request) -> bool {
    r.visibility == Visibility::Private || r.deployment || r.own_devices_only || !r.allowance_left
}

/// Decided from three facts and the mode, so it is proved case by case.
pub fn decide_from(stranger: bool, approved: bool, home: bool, uses_secrets: bool, mode: SecretMode) -> TriggerDecision {
    if stranger && !approved {
        return TriggerDecision::Wait;
    }
    let place = if home { RunsOn::OwnerHardware } else { RunsOn::AnyBox };
    if !uses_secrets || stranger {
        return TriggerDecision::Run(place, Secrets::None);
    }
    match mode {
        SecretMode::Broker => TriggerDecision::Run(RunsOn::OwnerHardware, Secrets::Broker),
        SecretMode::OwnerHardware => TriggerDecision::Run(RunsOn::OwnerHardware, Secrets::OwnerHardware),
        SecretMode::Unrestricted => TriggerDecision::Run(place, Secrets::Unrestricted),
    }
}

/// An approval lets a stranger's revision run only when it approved exactly
/// that content: an approving review of the revision by someone with Write,
/// the revision's content (head, base and patch) the same as when it was
/// first seen, and no other content ever posted under its number. A stranger
/// who changes the code after the approval has an unapproved revision.
pub fn approval_holds(approved_review: bool, same_content: bool, never_replaced: bool) -> bool {
    approved_review && same_content && never_replaced
}

pub fn decide(r: Request) -> TriggerDecision {
    decide_from(outsider(r), r.approved, home(r), r.uses_secrets, r.mode)
}

/// The executor's placement check for a decision taken on `r`.
pub fn placement(r: Request, place: RunsOn, secrets: Secrets) -> Placement {
    Placement {
        visibility: r.visibility,
        owner_hardware: place == RunsOn::OwnerHardware,
        deployment: r.deployment,
        fork: outsider(r),
        material: match secrets {
            Secrets::None => Material::None,
            Secrets::Broker => Material::Broker,
            Secrets::OwnerHardware => Material::OwnerOnly,
            Secrets::Unrestricted => Material::Unrestricted,
        },
        explicit_unrestricted: r.mode == SecretMode::Unrestricted,
    }
}

/// Every run `decide` allows passes the executor's own check.
pub fn consistent(r: Request) -> bool {
    match decide(r) {
        TriggerDecision::Wait => true,
        TriggerDecision::Run(place, secrets) => crate::allowed(placement(r, place, secrets)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every() -> Vec<Request> {
        let mut all = Vec::new();
        for bits in 0u32..(1 << 9) {
            for mode in [SecretMode::Broker, SecretMode::OwnerHardware, SecretMode::Unrestricted] {
                let b = |i: u32| bits & (1 << i) != 0;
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
    fn every_decision_passes_the_executor() {
        for r in every() {
            assert!(consistent(r), "{r:?}");
        }
    }

    #[test]
    fn strangers_wait_and_never_get_secrets() {
        for r in every().into_iter().filter(|r| outsider(*r)) {
            match decide(r) {
                TriggerDecision::Wait => assert!(!r.approved),
                TriggerDecision::Run(_, s) => assert_eq!(s, Secrets::None),
            }
        }
    }

    #[test]
    fn own_hardware_when_private_deploying_kept_home_or_out_of_minutes() {
        for r in every() {
            if let TriggerDecision::Run(place, _) = decide(r) {
                if r.visibility == Visibility::Private
                    || r.deployment
                    || r.own_devices_only
                    || !r.allowance_left
                {
                    assert_eq!(place, RunsOn::OwnerHardware, "{r:?}");
                }
            }
        }
    }

    #[test]
    fn owner_hardware_mode_keeps_secret_jobs_home() {
        for r in every() {
            if let TriggerDecision::Run(place, Secrets::OwnerHardware) = decide(r) {
                assert_eq!(place, RunsOn::OwnerHardware);
            }
        }
    }
}
