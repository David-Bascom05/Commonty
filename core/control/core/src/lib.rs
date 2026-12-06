//! Security-relevant policy shared by the Worker and cooperating box agent.
//! IO, authenticated admission, signature verification and durability are adapter
//! obligations. A malicious controller cannot be made honest by this module.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capacity {
    pub cpu: u64,
    pub memory: u64,
}

/// Remaining capacity already excludes OS headroom and *all* outstanding
/// reservations, including unacknowledged plans. None leaves it unchanged.
pub fn reserve(free: Capacity, request: Capacity) -> Option<Capacity> {
    if request.cpu > free.cpu || request.memory > free.memory {
        None
    } else {
        Some(Capacity {
            cpu: free.cpu - request.cpu,
            memory: free.memory - request.memory,
        })
    }
}

/// Exhaustion fails closed; never wrap persistent epochs/generations/sequences.
pub fn successor(current: u64) -> Option<u64> {
    current.checked_add(1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Issued {
    pub remaining: Capacity,
    pub generation: u64,
}

/// The actual assignment admission transition, used by the Worker immediately
/// before appending the durable reservation. No mutation is returned on denial.
pub fn issue(free: Capacity, request: Capacity, generation: u64, allowed: bool) -> Option<Issued> {
    if !allowed {
        return None;
    }
    match reserve(free, request) {
        None => None,
        Some(remaining) => match successor(generation) {
            None => None,
            Some(next) => Some(Issued {
                remaining,
                generation: next,
            }),
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Pure,
    ReceiverIdempotent,
    ReceiverFenced,
    Unknown,
}

/// Receipt means the external recipient durably installed the replacement
/// fence/idempotency state. A box acknowledgement is NOT such a receipt.
pub fn retry_allowed(effect: Effect, receiver_receipt: bool) -> bool {
    match effect {
        Effect::Pure => true,
        Effect::ReceiverIdempotent | Effect::ReceiverFenced => receiver_receipt,
        Effect::Unknown => false,
    }
}

/// The runtime derives each input from authenticated records, not box claims.
/// A closed interface is represented by false, never a development default.
pub fn eligible(
    admitted: bool,
    active: bool,
    compatible: bool,
    ready: bool,
    private: bool,
    owner_grant: bool,
) -> bool {
    admitted && active && compatible && ready && (!private || owner_grant)
}

/// Atomically choosing one result is distinct from physical exactly-once.
/// Current assignment identity includes epoch, attempt and generation in the
/// adapter. Digest/verifier checks happen before this pure transition.
pub fn accept_result(accepted: bool, current: bool, verified: bool) -> bool {
    accepted || (current && verified)
}

/// Acceptance is sticky, but a stale/invalid result must never be published.
pub fn first_acceptance(accepted: bool, current: bool, verified: bool) -> bool {
    !accepted && current && verified
}

/// Agent replay gate. Equality is an idempotent reapplication only when the
/// adapter also verifies the persisted payload digest and assignment identity.
pub fn plan_allowed(
    pinned_epoch: u64,
    plan_epoch: u64,
    high_water: u64,
    generation: u64,
    matching: bool,
) -> bool {
    matching && pinned_epoch == plan_epoch && generation >= high_water
}

/// Recovery is authorized for one missing node only after recovery grace and
/// the failure window. Time regression or a fleet-wide incident stays unknown.
pub fn lost(last_seen: u64, now: u64, recovery_until: u64, incident: bool) -> bool {
    if incident || now < recovery_until || now < last_seen {
        false
    } else {
        now - last_seen >= 120
    }
}

/// Stable choice: existing eligible assignments beat new homes; different
/// observed homes beat same-home additions; box id provides deterministic ties.
pub fn prefer(
    existing: bool,
    independent: bool,
    id: u64,
    best_existing: bool,
    best_independent: bool,
    best_id: u64,
) -> bool {
    if existing != best_existing {
        existing
    } else if independent != best_independent {
        independent
    } else {
        id < best_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reservations_fail_without_wrapping() {
        assert_eq!(
            reserve(
                Capacity { cpu: 1, memory: 2 },
                Capacity { cpu: 2, memory: 1 }
            ),
            None
        );
        assert_eq!(
            reserve(
                Capacity { cpu: 1, memory: 2 },
                Capacity { cpu: 1, memory: 2 }
            ),
            Some(Capacity { cpu: 0, memory: 0 })
        );
        assert_eq!(successor(u64::MAX), None);
    }
    #[test]
    fn no_authority_from_timeout_or_private_claim() {
        assert!(!retry_allowed(Effect::Unknown, true));
        assert!(!retry_allowed(Effect::ReceiverFenced, false));
        assert!(!eligible(true, true, true, true, true, false));
        assert!(!lost(500, 1, 0, false));
        assert!(!lost(1, 500, 0, true));
    }
}
