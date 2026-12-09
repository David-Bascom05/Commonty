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
#[allow(clippy::manual_map)] // Keep the explicit extracted transition/proof structure.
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
        // a box reports every two minutes: three silent reports
        now - last_seen >= 360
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

/// All scalar dimensions reserve together; a failed admission changes none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resources {
    pub cpu_millis: u64,
    pub memory_bytes: u64,
    pub scratch_bytes: u64,
}

pub fn reserve_resources(free: Resources, need: Resources) -> Option<Resources> {
    if need.cpu_millis > free.cpu_millis
        || need.memory_bytes > free.memory_bytes
        || need.scratch_bytes > free.scratch_bytes
    {
        None
    } else {
        Some(Resources {
            cpu_millis: free.cpu_millis - need.cpu_millis,
            memory_bytes: free.memory_bytes - need.memory_bytes,
            scratch_bytes: free.scratch_bytes - need.scratch_bytes,
        })
    }
}

/// Used for each constrained resource in a staged, all-or-none reservation.
pub fn reserve_units(free: u64, need: u64) -> Option<u64> {
    free.checked_sub(need)
}

/// Demand has already been bounded by the service contract and trusted ingress.
/// Missing adapters use baseline. Ceiling division avoids addition overflow.
// Explicit remainder keeps the extracted code compatible with MSRV 1.85.
#[allow(clippy::manual_is_multiple_of)]
pub fn desired_replicas(minimum: u64, maximum: u64, demand: u64, per_instance: u64) -> u64 {
    if maximum < minimum || per_instance == 0 {
        minimum
    } else {
        let whole = demand / per_instance;
        let rounded = if demand % per_instance == 0 {
            whole
        } else {
            whole.saturating_add(1)
        };
        rounded.max(minimum).min(maximum)
    }
}

pub fn scale_down_ready(low_since: u64, now: u64) -> bool {
    now >= low_since && now - low_since >= 300
}

/// Routine balancing/scaling never interrupts finite work. A pressure event
/// must describe an imminent essential-service failure after alternatives fail.
pub fn may_interrupt_job(
    canceled: bool,
    excluded: bool,
    emergency: bool,
    alternatives_exhausted: bool,
) -> bool {
    canceled || excluded || (emergency && alternatives_exhausted)
}

/// Receiver equality is essential: an untrusted executor may not invent a
/// greater fence. Epoch advancement is a separately authenticated transition.
pub fn fence_matches(
    current_epoch: u64,
    current_generation: u64,
    grant_epoch: u64,
    grant_generation: u64,
) -> bool {
    current_epoch == grant_epoch && current_generation == grant_generation
}

/// Accepted receiver authority never moves backward, even during restore.
pub fn advance_fence(
    current_epoch: u64,
    current_generation: u64,
    next_epoch: u64,
    next_generation: u64,
) -> bool {
    next_epoch > current_epoch
        || (next_epoch == current_epoch && next_generation >= current_generation)
}

/// Resource authority is scoped to one job, recipient and bounded lifetime.
/// The adapter checks the signed grant and exact opaque names before this gate.
pub fn grant_live(
    now: u64,
    expires: u64,
    revoked: bool,
    job_matches: bool,
    recipient_matches: bool,
) -> bool {
    !revoked && now < expires && job_matches && recipient_matches
}

/// Reserve finite runner minutes without an overflowing used+held sum.
pub fn reserve_minutes(spent: u64, reserved: u64, requested: u64, limit: u64) -> Option<u64> {
    if spent > limit || reserved > limit - spent || requested > limit - spent - reserved {
        None
    } else {
        Some(reserved + requested)
    }
}

/// A box joins when a member's device claims the code the box shows on its
/// screen: the code matches the one the controller issued to that box, it has
/// not expired or been claimed, and the claiming device speaks for a current
/// member allowed to add hardware.
pub fn pair_claim_allowed(code_matches: bool, unexpired: bool, unclaimed: bool, member: bool) -> bool {
    code_matches && unexpired && unclaimed && member
}

/// Wall-clock billing begins at the first controller-accepted execution grant,
/// not placement or input preparation. Clock rollback fails closed; the grant
/// remains the absolute upper bound even after a long outage.
// is_multiple_of is newer than the repository MSRV.
#[allow(clippy::manual_is_multiple_of)]
pub fn wall_minutes(start: u64, now: u64, reserved: u64) -> Option<u64> {
    if now < start || reserved == 0 {
        None
    } else {
        let seconds = now - start;
        let whole = seconds / 60;
        let rounded = if seconds % 60 == 0 {
            whole
        } else {
            whole.saturating_add(1)
        };
        Some(rounded.max(1).min(reserved))
    }
}

/// An admin order is taken only when the names log was read, its signer is a
/// current admin there, the signing device still speaks for it, the order is
/// fresh and signed for this exact action, and its sequence is above the
/// admin's last: so it is taken once, and never with the log away.
pub fn admin_admits(
    log_read: bool,
    current_admin: bool,
    speaks: bool,
    fresh: bool,
    scope_matches: bool,
    floor: u64,
    sequence: u64,
) -> bool {
    log_read && current_admin && speaks && fresh && scope_matches && floor < sequence
}

/// An owner request is taken only with the per-box key's signature and a
/// proof from a device that speaks for the owning account now, the account
/// still allowed the action and the box's keyed tag its own; never with the
/// names log away.
pub fn owner_admits(
    log_read: bool,
    box_key_signed: bool,
    proof_signed: bool,
    speaks: bool,
    allowed: bool,
    tag_matches: bool,
) -> bool {
    log_read && box_key_signed && proof_signed && speaks && allowed && tag_matches
}

/// A placed use of a named resource is granted to the job, or is the box's
/// own observed device or slot that placement added for a typed requirement
/// (never an id the submitter named).
pub fn use_allowed(granted: bool, observed: bool, on_this_box: bool, from_need: bool) -> bool {
    granted || (observed && on_this_box && from_need)
}

/// A box the fleet owner's admin pinned by its key, and nobody owns yet,
/// becomes the fleet owner's when the fleet owner's own device claims it with
/// a current ownership record. No other account, and no owned or unpinned box.
pub fn pin_claim_allowed(fleet_owner: bool, speaks: bool, record_current: bool, pinned: bool, unowned: bool) -> bool {
    fleet_owner && speaks && record_current && pinned && unowned
}

/// A box offers the claim ticket its stick carried: signed by the device it
/// names, that device speaking for a member who may take part, unexpired,
/// never offered before, and the box not anyone's yet.
pub fn ticket_offer_allowed(signed: bool, member: bool, unexpired: bool, unused: bool, unjoined: bool) -> bool {
    signed && member && unexpired && unused && unjoined
}

/// The app completes a claim: the ticket is the one the box offered and still
/// pending, the completing device is the one the ticket names, the ownership
/// record is that ticket's account's and current, and the ticket unexpired.
pub fn ticket_complete_allowed(pending: bool, same_ticket: bool, same_device: bool, same_account: bool, record_current: bool, unexpired: bool) -> bool {
    pending && same_ticket && same_device && same_account && record_current && unexpired
}
