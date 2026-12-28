//! Pure CI authority, retry and result policy. Crypto and durable IO are checked
//! by the adapters; these rules never interpret a runner's claims as authority.

pub mod checks;
pub mod oidc;
pub mod pins;
pub mod trigger;
pub mod warrant;

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Visibility {
    Public,
    Private,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Material {
    None,
    Broker,
    OwnerOnly,
    Unrestricted,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Placement {
    pub visibility: Visibility,
    pub owner_hardware: bool,
    pub deployment: bool,
    pub fork: bool,
    pub material: Material,
    pub explicit_unrestricted: bool,
}

/// owner_hardware is derived from a verified current owner-to-box grant, never
/// from the node report. Fork jobs cannot receive even brokered authority.
pub fn allowed(p: Placement) -> bool {
    if (p.visibility == Visibility::Private || p.deployment) && !p.owner_hardware {
        return false;
    }
    if p.fork && p.material != Material::None {
        return false;
    }
    match p.material {
        Material::None => true,
        // the broker is per job: a job given a secret runs whole on the
        // owner's hardware (docs/design/ci.md, Secrets)
        Material::Broker | Material::OwnerOnly => p.owner_hardware,
        Material::Unrestricted => p.explicit_unrestricted,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Phase {
    Prepared,
    Running,
    Candidate,
    Unknown,
    Accepted,
    Cancelled,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Event {
    Start,
    Output,
    Lost,
    Verify,
    Cancel,
}

/// Start must be durably written BEFORE spawning the VM. Recovery never starts
/// a Running attempt again: the process may already have produced an effect.
pub fn transition(phase: Phase, event: Event) -> Option<Phase> {
    match (phase, event) {
        (Phase::Prepared, Event::Start) => Some(Phase::Running),
        (Phase::Running, Event::Output) => Some(Phase::Candidate),
        (Phase::Running, Event::Lost) => Some(Phase::Unknown),
        (Phase::Candidate, Event::Verify) => Some(Phase::Accepted),
        (Phase::Prepared, Event::Cancel) => Some(Phase::Cancelled),
        _ => None,
    }
}

/// Reserve the full maximum duration before a foreign runner starts. A stopped
/// process does not refund time until accounting is durably settled once.
pub fn reserve_minutes(used: u64, reserved: u64, request: u64, limit: u64) -> Option<u64> {
    if used > limit || reserved > limit - used || request > limit - used - reserved {
        None
    } else {
        Some(reserved + request)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Attempt {
    pub job: [u8; 32],
    pub assignment: u64,
    pub attempt: u64,
    pub generation: u64,
    pub box_epoch: u64,
}

pub fn same_attempt(a: Attempt, b: Attempt) -> bool {
    a.job == b.job
        && a.assignment == b.assignment
        && a.attempt == b.attempt
        && a.generation == b.generation
        && a.box_epoch == b.box_epoch
}

/// An accepted result is immutable. Verification includes the actual requested
/// OS and a full engine verdict: exit status zero alone is insufficient.
pub fn accept(current: Attempt, result: Attempt, already: bool, verified: bool) -> bool {
    !already && verified && same_attempt(current, result)
}

/// A fork's cache can be reused only in that fork's namespace. Only a trusted
/// default-branch job can populate the protected default-branch namespace.
pub fn publish_protected_cache(fork: bool, default_branch: bool, trusted_revision: bool) -> bool {
    !fork && default_branch && trusted_revision
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_and_deployment_never_borrow_hardware() {
        for visibility in [Visibility::Private, Visibility::Public] {
            for deployment in [false, true] {
                for material in [
                    Material::None,
                    Material::Broker,
                    Material::OwnerOnly,
                    Material::Unrestricted,
                ] {
                    let p = Placement {
                        visibility,
                        deployment,
                        material,
                        owner_hardware: false,
                        fork: false,
                        explicit_unrestricted: true,
                    };
                    if visibility == Visibility::Private || deployment {
                        assert!(!allowed(p));
                    }
                }
            }
        }
    }
    #[test]
    fn fork_never_receives_material() {
        for material in [
            Material::Broker,
            Material::OwnerOnly,
            Material::Unrestricted,
        ] {
            assert!(!allowed(Placement {
                visibility: Visibility::Public,
                owner_hardware: true,
                deployment: false,
                fork: true,
                material,
                explicit_unrestricted: true
            }));
        }
    }
    #[test]
    fn lost_execution_cannot_restart_or_be_declared_successful() {
        assert_eq!(
            transition(Phase::Running, Event::Lost),
            Some(Phase::Unknown)
        );
        for event in [Event::Start, Event::Output, Event::Verify, Event::Cancel] {
            assert_eq!(transition(Phase::Unknown, event), None);
        }
        assert_eq!(transition(Phase::Accepted, Event::Start), None);
    }
    #[test]
    fn quota_overflow_and_overcommit_fail_closed() {
        assert_eq!(reserve_minutes(0, u64::MAX, 1, u64::MAX), None);
        assert_eq!(reserve_minutes(999, 0, 2, 1000), None);
        assert_eq!(reserve_minutes(999, 0, 1, 1000), Some(1));
    }
    #[test]
    fn complete_attempt_identity_is_required() {
        let current = Attempt {
            job: [1; 32],
            assignment: 1,
            attempt: 2,
            generation: 3,
            box_epoch: 4,
        };
        for field in 0..6 {
            let mut other = current;
            match field {
                0 => other.job[31] = 2,
                1 => other.assignment += 1,
                2 => other.attempt += 1,
                3 => other.generation += 1,
                4 => other.box_epoch += 1,
                _ => {}
            }
            assert_eq!(accept(current, other, false, true), field == 5);
        }
        assert!(!accept(current, current, true, true));
        assert!(!accept(current, current, false, false));
    }
}
