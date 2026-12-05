// Git at its edge (docs/design/accounts.md, Access): who may push to a
// repository an organisation or a sharing person owns. A tip record counts
// when one of its account's ways signed it and the account's rung at the
// repository allows the push, after Git's own rules (`commonty_git_core::rules`)
// say what it needs. Everything is checked from the access record and the
// names log the box checked itself; no box and no Worker is taken at its word.

use commonty_accounts_core::access::{allows, Access, Rung, Service, Thing, Where};
use commonty_accounts_core::log::Key;
use commonty_accounts_core::signin::SignIn;
use commonty_git_core::rules::{paths_allowed, ref_need, Need, Rules};

// a repository's thing id in its owner's access record
pub fn repo_thing(owner: &Key, repo: &str) -> Thing {
    let mut h = blake3::Hasher::new();
    h.update(b"commonty git repo v1\0");
    h.update(owner);
    h.update(repo.as_bytes());
    *h.finalize().as_bytes()
}

fn rung(n: Need) -> Rung {
    match n {
        Need::Write => Rung::Write,
        Need::Manage => Rung::Manage,
    }
}

// may `account` move `refname` of the owner's repository, touching `paths`
pub fn may_push(a: &Access, owner: &Key, repo: &str, account: &Key, refname: &str, rules: &Rules, paths: &[Vec<u8>]) -> bool {
    let at = Where::Thing(Service::Git, repo_thing(owner, repo));
    allows(a, account, &at, rung(ref_need(rules, refname.as_bytes()))) && paths_allowed(rules, paths)
}

// the device keys whose tip records count for this ref: the ways of every
// account the access record lets push it
pub fn push_signers(a: &Access, si: &SignIn, owner: &Key, repo: &str, refname: &str, rules: &Rules) -> Vec<Key> {
    let mut out = Vec::new();
    for acc in &si.accounts {
        if may_push(a, owner, repo, &acc.account, refname, rules, &[]) {
            for w in &acc.ways {
                out.push(w.key);
            }
        }
    }
    out
}

// whether a tip record's signer may push it
pub fn tip_counts(a: &Access, si: &SignIn, owner: &Key, repo: &str, refname: &str, rules: &Rules, signer: &Key) -> bool {
    si.accounts
        .iter()
        .find(|acc| acc.ways.iter().any(|w| w.key == *signer))
        .is_some_and(|acc| may_push(a, owner, repo, &acc.account, refname, rules, &[]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_accounts_core::access::{act, new_access, Grant, Kind, Op, Who};
    use commonty_accounts_core::org::Role;
    use commonty_accounts_core::signin::{new_sign_in, Way, Ways, DEVICE};

    fn k(i: u8) -> Key {
        [i; 32]
    }

    fn ways(account: Key, device: Key) -> Ways {
        Ways {
            account,
            root: account,
            ways: vec![Way { key: device, kind: DEVICE }],
            removed: Vec::new(),
            last: 1,
        }
    }

    #[test]
    fn the_ladder_decides_and_protection_narrows() {
        let (org, owner, guest, c) = (k(1), k(2), k(3), k(4));
        let mut a = new_access(owner, Kind::Work, 0);
        act(&mut a, &owner, &Op::Add(guest, Role::Guest), 0, &[]).unwrap();
        let at = Where::Thing(Service::Git, repo_thing(&org, "site"));
        act(&mut a, &owner, &Op::Grant(Grant { who: Who::Person(c), rung: Rung::Write, at }), 0, &[]).unwrap();
        let none = Rules::default();
        assert!(may_push(&a, &org, "site", &owner, "refs/heads/main", &none, &[]));
        assert!(may_push(&a, &org, "site", &c, "refs/heads/main", &none, &[]));
        assert!(!may_push(&a, &org, "site", &guest, "refs/heads/main", &none, &[]));
        assert!(!may_push(&a, &org, "other", &c, "refs/heads/main", &none, &[]));
        // a protected branch needs Manage: the contractor's Write is not enough
        let main = Rules { protected: vec![b"refs/heads/main".to_vec()] };
        assert!(!may_push(&a, &org, "site", &c, "refs/heads/main", &main, &[]));
        assert!(may_push(&a, &org, "site", &c, "refs/heads/topic", &main, &[]));
        assert!(may_push(&a, &org, "site", &owner, "refs/heads/main", &main, &[]));
        // tip records count by the signing device's account
        let mut si = new_sign_in();
        si.accounts.push(ways(c, k(40)));
        si.accounts.push(ways(guest, k(41)));
        assert!(tip_counts(&a, &si, &org, "site", "refs/heads/topic", &none, &k(40)));
        assert!(!tip_counts(&a, &si, &org, "site", "refs/heads/topic", &none, &k(41)));
        assert!(!tip_counts(&a, &si, &org, "site", "refs/heads/topic", &none, &k(42)));
        assert_eq!(push_signers(&a, &si, &org, "site", "refs/heads/topic", &none), vec![k(40)]);
    }
}
