//! Shared content's ordered head. The caller verifies signatures and obtains
//! current names/access state before applying these rules. Ciphertexts live on
//! boxes; this small receipt is ordered by the users Worker. In particular an
//! old device cannot backdate a write after its removal from the names log.

use crate::access::{self, Access, Rung, Service, Thing, Where};
use crate::log::{same_key, Key};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Edit,
    // Re-encrypt the exact logical manifest, including its random salt. This
    // cannot add, remove or change a filename, metadata or content identifier.
    Reseal,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub sequence: u64,
    pub ciphertext: Key,
    pub blob_root: Key,
    pub blob_bytes: u64,
    pub blob_count: u64,
    pub logical: Key,
    // Service-specific protected metadata (e.g. Git repository settings).
    pub protected: Key,
    pub keyset: Where,
    pub epoch: u64,
    pub generation: u64,
    pub names: u64,
    pub access: u64,
    pub deleted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Stale,
    Permission,
    Keyset,
    Changed,
    Overflow,
}

/// Compare-and-swap one content head. `previous` is the ciphertext digest the
/// signer read (all zeroes before creation). The logical digest commits to a
/// canonical, randomly salted manifest, not a guessable plaintext filename.
/// A deleted thing is a permanent tombstone; creating anew requires a new ID.
#[allow(clippy::too_many_arguments)]
pub fn advance(
    access: &Access,
    account: &Key,
    service: Service,
    thing: &Thing,
    before: Option<Head>,
    previous: &Key,
    next: &Head,
    operation: Operation,
) -> Result<(), Refused> {
    let scope = Where::Thing(service, *thing);
    let rung = match operation {
        Operation::Edit => Rung::Write,
        Operation::Reseal => Rung::Write,
        Operation::Delete => Rung::Owner,
    };
    if !access::allows(access, account, &scope, rung) {
        return Err(Refused::Permission);
    }
    let keys = access::keyset_of(access, service, thing);
    if !access::same_where(&keys.at, &next.keyset) || keys.epoch != next.epoch {
        return Err(Refused::Keyset);
    }
    if same_key(&next.ciphertext, &[0; 32]) || same_key(&next.blob_root, &[0; 32]) || next.blob_count == 0 {
        return Err(Refused::Changed);
    }
    match before {
        None => {
            if !same_key(previous, &[0; 32]) || next.sequence != 0 {
                return Err(Refused::Stale);
            }
            if operation != Operation::Edit || next.deleted {
                return Err(Refused::Changed);
            }
        }
        Some(old) => {
            if old.deleted || !same_key(previous, &old.ciphertext) {
                return Err(Refused::Stale);
            }
            if old.sequence == u64::MAX {
                return Err(Refused::Overflow);
            }
            if next.sequence != old.sequence + 1 || next.names < old.names || next.access < old.access {
                return Err(Refused::Stale);
            }
            // Epochs belong to keysets. A thing returning to its service's
            // keyset can legitimately have a smaller epoch than its own had.
            if access::same_where(&old.keyset, &next.keyset)
                && old.epoch == next.epoch
                && next.generation < old.generation
            {
                return Err(Refused::Keyset);
            }
            if !same_key(&old.protected, &next.protected) && !access::allows(access, account, &scope, Rung::Manage) {
                return Err(Refused::Permission);
            }
            if operation == Operation::Reseal && (!same_key(&old.logical, &next.logical) || !same_key(&old.protected, &next.protected)) {
                return Err(Refused::Changed);
            }
            if next.deleted != (operation == Operation::Delete) {
                return Err(Refused::Changed);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::{new_access, Kind};
    use crate::org::{Member, Role};

    fn fixture() -> (Access, Head) {
        let access = new_access([1; 32], Kind::Work, 1);
        let keys = access::keyset_of(&access, Service::Files, &[9; 32]);
        let head = Head { sequence: 0, ciphertext: [2; 32], blob_root: [4;32], blob_bytes: 1, blob_count: 1, logical: [3; 32], protected: [0; 32],
            keyset: keys.at, epoch: keys.epoch, generation: 0, names: 4,
            access: 1, deleted: false };
        (access, head)
    }

    #[test]
    fn only_writers_create_and_only_owners_delete() {
        let (mut a, h) = fixture();
        a.org.members.push(Member { key: [4; 32], role: Role::Guest, since: 1 });
        assert_eq!(advance(&a, &[1; 32], Service::Files, &[9; 32], None, &[0; 32], &h, Operation::Edit), Ok(()));
        assert_eq!(advance(&a, &[4; 32], Service::Files, &[9; 32], None, &[0; 32], &h, Operation::Edit), Err(Refused::Permission));
        let mut n = h;
        n.sequence = 1;
        n.ciphertext = [5; 32];
        n.deleted = true;
        assert_eq!(advance(&a, &[4; 32], Service::Files, &[9; 32], Some(h), &h.ciphertext, &n, Operation::Delete), Err(Refused::Permission));
        assert_eq!(advance(&a, &[1; 32], Service::Files, &[9; 32], Some(h), &h.ciphertext, &n, Operation::Delete), Ok(()));
    }

    #[test]
    fn writer_reseal_preserves_logical_content_and_cannot_resurrect() {
        let (mut a, h) = fixture();
        a.org.members.push(Member { key: [4; 32], role: Role::Member, since: 1 });
        let mut n = h;
        n.sequence = 1;
        n.ciphertext = [5; 32];
        n.generation = 1;
        assert_eq!(advance(&a, &[4; 32], Service::Files, &[9; 32], Some(h), &h.ciphertext, &n, Operation::Reseal), Ok(()));
        n.logical = [6; 32];
        assert_eq!(advance(&a, &[4; 32], Service::Files, &[9; 32], Some(h), &h.ciphertext, &n, Operation::Reseal), Err(Refused::Changed));
        n.logical = h.logical;
        let mut deleted = h;
        deleted.deleted = true;
        assert_eq!(advance(&a, &[1; 32], Service::Files, &[9; 32], Some(deleted), &h.ciphertext, &n, Operation::Edit), Err(Refused::Stale));
    }

    #[test]
    fn stale_and_overflow_and_key_rollback_fail_closed() {
        let (a, mut h) = fixture();
        h.generation = 3;
        let mut n = h;
        n.sequence = 1;
        n.ciphertext = [5; 32];
        assert_eq!(advance(&a, &[1; 32], Service::Files, &[9; 32], Some(h), &[7; 32], &n, Operation::Edit), Err(Refused::Stale));
        n.generation = 2;
        assert_eq!(advance(&a, &[1; 32], Service::Files, &[9; 32], Some(h), &h.ciphertext, &n, Operation::Edit), Err(Refused::Keyset));
        n.generation = 3;
        n.names = 0;
        assert_eq!(advance(&a, &[1; 32], Service::Files, &[9; 32], Some(h), &h.ciphertext, &n, Operation::Edit), Err(Refused::Stale));
        h.sequence = u64::MAX;
        assert_eq!(advance(&a, &[1; 32], Service::Files, &[9; 32], Some(h), &h.ciphertext, &n, Operation::Edit), Err(Refused::Overflow));
    }

    #[test]
    fn read_does_not_mutate_and_write_does_not_change_protected_settings() {
        let (mut a, h) = fixture();
        a.org.members.push(Member { key: [4; 32], role: Role::Guest, since: 1 });
        a.org.members.push(Member { key: [5; 32], role: Role::Member, since: 1 });
        a.org.members.push(Member { key: [6; 32], role: Role::Admin, since: 1 });
        let mut n = h;
        n.sequence = 1;
        n.ciphertext = [7; 32];
        assert_eq!(advance(&a, &[4; 32], Service::Files, &[9; 32], Some(h), &h.ciphertext, &n, Operation::Reseal), Err(Refused::Permission));
        n.protected = [8; 32];
        assert_eq!(advance(&a, &[5; 32], Service::Files, &[9; 32], Some(h), &h.ciphertext, &n, Operation::Edit), Err(Refused::Permission));
        assert_eq!(advance(&a, &[6; 32], Service::Files, &[9; 32], Some(h), &h.ciphertext, &n, Operation::Edit), Ok(()));
    }
}
