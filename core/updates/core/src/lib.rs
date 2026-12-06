//! Pure update-policy decisions, extracted with Aeneas. Signatures, artifact
//! hashes, persistent IO and host execution are checked outside this crate.

pub enum Decision {
    Try,
    Old,
    Failed,
}

/// A retry of the highest incomplete authorization is allowed. An older one,
/// a kept one, or a failed/withdrawn one is never eligible.
pub fn plan(
    kept: Option<u64>,
    authorized: Option<u64>,
    candidate: u64,
    failed: bool,
    withdrawn: bool,
) -> Decision {
    if let Some(kept) = kept {
        if candidate <= kept {
            return Decision::Old;
        }
    }
    if let Some(authorized) = authorized {
        if candidate < authorized {
            return Decision::Old;
        }
    }
    if failed || withdrawn {
        Decision::Failed
    } else {
        Decision::Try
    }
}

/// Software recovery must not lower the latest observed authorization.
pub fn authorize(authorized: Option<u64>, candidate: u64) -> u64 {
    match authorized {
        Some(old) => {
            if old > candidate {
                old
            } else {
                candidate
            }
        }
        None => candidate,
    }
}

/// `compatible` and `same_signers` are established from the verified artifact
/// metadata and this agent's current trust. This function does not verify a
/// signature, a hash, current admin membership, or global freshness.
pub fn rollback_allowed(
    target: u64,
    withdrawn: u64,
    order: u64,
    urgent: bool,
    compatible: bool,
    same_signers: bool,
) -> bool {
    target < withdrawn && withdrawn < order && urgent && compatible && same_signers
}

/// A rollback is a new release; exhausting the counter never wraps it.
pub fn next_counter(current: u64) -> Option<u64> {
    current.checked_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_and_security_boundaries() {
        assert!(matches!(plan(None, None, 0, false, false), Decision::Try));
        assert!(matches!(
            plan(Some(4), Some(9), 8, false, false),
            Decision::Old
        ));
        assert!(matches!(
            plan(Some(4), Some(9), 9, false, false),
            Decision::Try
        ));
        assert!(matches!(
            plan(Some(4), Some(9), 9, true, false),
            Decision::Failed
        ));
        assert!(matches!(
            plan(Some(4), Some(9), 9, false, true),
            Decision::Failed
        ));
        assert_eq!(authorize(Some(9), 4), 9);
        assert_eq!(authorize(None, 0), 0);
        assert!(rollback_allowed(4, 8, 9, true, true, true));
        assert!(!rollback_allowed(4, 8, 9, true, true, false));
        assert!(!rollback_allowed(4, 8, 9, true, false, true));
        assert!(!rollback_allowed(8, 8, 9, true, true, true));
        assert_eq!(next_counter(u64::MAX), None);
        assert_eq!(next_counter(u64::MAX - 1), Some(u64::MAX));
    }
}
