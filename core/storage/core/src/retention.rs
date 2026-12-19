//! Pure admission and reclamation rules. Evidence validity, live references
//! and pins are established by the isolated retention authority, not clients.

pub const MINIMUM_SECONDS: u64 = 90 * 86_400;

/// Once verified protection has been established, no later event downgrades it.
pub fn advance_policy(established: bool, complete_verified: bool) -> bool {
    established || complete_verified
}

/// Best effort can accept pending data; established protection requires a
/// complete verified recovery commitment before protected acknowledgement.
pub fn admit(established: bool, candidate_verified: bool) -> bool {
    !established || candidate_verified
}

/// Bounds come from challenge-bound independent signed time evidence. Use
/// subtraction after ordering, so overflow cannot authorize early expiry.
pub fn elapsed(retirement_upper: u64, current_lower: u64) -> bool {
    if current_lower < retirement_upper {
        false
    } else {
        current_lower - retirement_upper >= MINIMUM_SECONDS
    }
}

/// No owner override, storage-pressure exception, or unsigned-clock fallback.
pub fn reclaim(live: bool, pinned: bool, retired: bool, evidence_valid: bool,
    retirement_upper: u64, current_lower: u64) -> bool {
    !live && !pinned && retired && evidence_valid && elapsed(retirement_upper, current_lower)
}
