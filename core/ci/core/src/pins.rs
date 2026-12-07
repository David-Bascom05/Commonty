//! An action pin moves only visibly (docs/design/ci.md, Actions; Required
//! proofs 10), as one rule per pin between two signed action locks, proved
//! on this code (proofs/code/ci-lean): a pin that was there stays at its
//! commit, or moves to another only by naming the commit it replaces; it is
//! never dropped. A new pin needs nothing.

pub type Commit = [u8; 20];

/// The newer lock's entry for one key, given the older lock's.
pub fn pin_step(old: Option<Commit>, new: Option<Commit>, replaces: Option<Commit>) -> bool {
    match (old, new) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(o), Some(n)) => {
            if o == n {
                true
            } else {
                match replaces {
                    Some(r) => r == o,
                    None => false,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moves_only_visibly() {
        let (a, b) = ([1; 20], [2; 20]);
        assert!(pin_step(None, Some(a), None));
        assert!(pin_step(Some(a), Some(a), None));
        assert!(!pin_step(Some(a), Some(b), None));
        assert!(!pin_step(Some(a), Some(b), Some(b)));
        assert!(pin_step(Some(a), Some(b), Some(a)));
        assert!(!pin_step(Some(a), None, None));
    }
}
