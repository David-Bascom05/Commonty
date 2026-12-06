// Git at its edge (docs/design/accounts.md, Access): who may push to a
// repository an organisation or a sharing person owns. A tip record counts
// when one of its account's ways signed it and the account's rung at the
// repository allows the push, after Git's own rules (`commonty_git_core::rules`)
// say what it needs. Everything is checked from the access record and the
// names log the box checked itself; no box and no Worker is taken at its word.

use commonty_accounts::worker::orgs::{record_id, Checker, Stored};
use commonty_accounts_core::access::{allows, Access, Rung, Service, Thing, Where};
use commonty_accounts_core::log::{self, Key, Kind};
use commonty_accounts_core::signin::{self, SignIn};
use commonty_git_core::rules::{paths_allowed, ref_need, Need, Rules};
use commonty_storage::keys::Signers;

// An organisation's or sharing person's repository in a person's space: the
// access record the pushing devices keep beside it (`access/<hash>`, each
// change as the users Worker stores it), checked here against the names log,
// in order, each change chained by hash to the one before. Two changes that
// both check at one index, kept or brought, are two histories. The users
// Worker serves one history and devices bring what it serves, so the one
// that goes on further is it: a history is taken over another only when it
// is longer, and the box's own is set aside if so; histories of one length
// fail closed (`Fork`) until devices bring more. A kept change that cannot
// be checked yet (a names log or clock behind it), or a kept index where
// nothing checks, stops the record: nothing is served from less of it. The
// record must be the space owner's (the account whose root that is) or an
// organisation that account founded.
#[derive(Debug)]
pub enum Record {
    // no record, or not this space's
    None,
    // what is kept does not check, or not yet: serve nothing
    Stopped(u64),
    // two histories of one length from this index: serve nothing
    Fork(u64),
    // the record, the brought changes newly taken, and the kept ones set aside
    Checked { access: Access, taken: Vec<Stored>, aside: Vec<Stored> },
}

type At<'a> = std::collections::BTreeMap<u64, Vec<&'a Stored>>;

// how far a history goes on from `ck`, following only indexes where one
// change checks (a fork further on ends it there)
fn reach(log: &crate::names::Checked, all: &At, mut ck: Checker, now: u64) -> u64 {
    while let Some(cands) = all.get(&ck.len()) {
        let mut next = None;
        for s in cands {
            let mut c = ck.clone();
            if c.feed(&log.records, s, now).is_ok() {
                if next.is_some() {
                    return ck.len();
                }
                next = Some(c);
            }
        }
        match next {
            Some(c) => ck = c,
            None => break,
        }
    }
    ck.len()
}

pub fn extend_record(
    log: &crate::names::Checked,
    kept: &[Stored],
    live: &[Stored],
    space_owner: &Key,
    now: u64,
) -> Record {
    let mut all: At = At::new();
    for s in kept.iter().chain(live) {
        let v = all.entry(s.change.index).or_default();
        if !v.contains(&s) {
            v.push(s);
        }
    }
    let Some(first) = all.get(&0).and_then(|v| v.first()) else {
        return Record::None;
    };
    let Ok(id) = commonty_accounts::users::hex32(&first.change.record) else {
        return Record::None;
    };
    let not_yet = |s: &Stored| s.names_at > log.records.len() as u64 || s.change.at > now.saturating_add(300);
    let kept_end = kept.iter().map(|s| s.change.index + 1).max().unwrap_or(0);
    let mut ck = Checker::new(&log.fleet, Some(&log.admins), &id);
    let mut used: Vec<&Stored> = Vec::new();
    while let Some(cands) = all.get(&ck.len()) {
        let at = ck.len();
        if at < kept_end && cands.iter().any(|s| kept.contains(s) && not_yet(s)) {
            return Record::Stopped(at);
        }
        if cands.len() == 1 {
            let mut c = ck.clone();
            if c.feed(&log.records, cands[0], now).is_err() {
                break;
            }
            ck = c;
            used.push(cands[0]);
            continue;
        }
        let mut passing: Vec<(Checker, &Stored)> = Vec::new();
        for s in cands {
            let mut c = ck.clone();
            if c.feed(&log.records, s, now).is_ok() {
                passing.push((c, s));
            }
        }
        if passing.is_empty() {
            break;
        }
        if passing.len() > 1 {
            let mut far: Vec<(u64, usize)> = passing.iter().enumerate().map(|(i, (c, _))| (reach(log, &all, c.clone(), now), i)).collect();
            far.sort();
            let (best, i) = far[far.len() - 1];
            if far[far.len() - 2].0 == best {
                return Record::Fork(at);
            }
            let (c, s) = passing.swap_remove(i);
            ck = c;
            used.push(s);
            continue;
        }
        let (c, s) = passing.pop().unwrap_or_else(|| unreachable!());
        ck = c;
        used.push(s);
    }
    if ck.len() < kept_end {
        // less than the box kept checks: serve nothing
        return Record::Stopped(ck.len());
    }
    let taken: Vec<Stored> = used.iter().filter(|s| !kept.contains(s)).map(|s| (*s).clone()).collect();
    let aside: Vec<Stored> = kept.iter().filter(|s| !used.contains(s)).cloned().collect();
    let Ok(ch) = ck.chain() else {
        return Record::None;
    };
    if record_id(&log.fleet, &ch.create.whose) != id || !owns(&log.state.names, &log.state.signin, &ch.create.whose, space_owner) {
        return Record::None;
    }
    Record::Checked { access: ch.access, taken, aside }
}

// whether `whose` (a person, or an organisation by its founder) is the
// account whose root owns the space
pub fn owns(names: &log::Names, si: &SignIn, whose: &Key, space_owner: &Key) -> bool {
    let root = |k: &Key| signin::find(si, k).map(|i| si.accounts[i].root);
    match log::account_of(&names.accounts, whose).map(|i| names.accounts[i].kind) {
        Some(Kind::Organisation(founder)) => root(&founder) == Some(*space_owner),
        Some(Kind::Person) => root(whose) == Some(*space_owner),
        None => false,
    }
}

// the device keys whose records may count for the repository: the ways of
// every account with `rung` on it (Write for tips, each then judged on its
// own ref; Manage for the repository's own record)
pub fn repo_signers(a: &Access, si: &SignIn, owner: &Key, repo: &str, rung: Rung) -> Signers {
    let at = Where::Thing(Service::Git, repo_thing(owner, repo));
    let mut devices = Vec::new();
    for acc in &si.accounts {
        if allows(a, &acc.account, &at, rung) {
            devices.extend(acc.ways.iter().map(|w| w.key));
        }
    }
    Signers { owner: *owner, devices }
}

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

// only the tips whose signers may move their refs
pub fn keep_counted(l: &mut commonty_git::repo::Loaded, a: &Access, si: &SignIn, owner: &Key, repo: &str) {
    let rules = Rules::default();
    for (refname, tips) in l.refs.iter_mut() {
        tips.retain(|(_, t)| tip_counts(a, si, owner, repo, refname, &rules, &t.signer));
    }
    l.refs.retain(|_, v| !v.is_empty());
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

    fn tip(refname: &str, signer: Key) -> (commonty_git_core::tips::Id, commonty_git::record::TipRecord) {
        let t = commonty_git::record::TipRecord {
            owner: k(9),
            repo: "site".into(),
            refname: refname.into(),
            seq: 1,
            prev: None,
            settles: vec![],
            target: None,
            force: false,
            time: 0,
            signer,
            sig: [0; 64],
        };
        ([signer[0]; 32], t)
    }

    #[test]
    fn a_repository_owned_by_a_record_counts_only_the_tips_its_people_may_push() {
        let (owner, c, guest, space) = (k(2), k(4), k(3), k(9));
        let mut a = new_access(owner, Kind::Work, 0);
        act(&mut a, &owner, &Op::Add(guest, Role::Guest), 0, &[]).unwrap();
        let at = Where::Thing(Service::Git, repo_thing(&space, "site"));
        act(&mut a, &owner, &Op::Grant(Grant { who: Who::Person(c), rung: Rung::Write, at }), 0, &[]).unwrap();
        let mut si = new_sign_in();
        si.accounts.push(ways(owner, k(20)));
        si.accounts.push(ways(c, k(40)));
        si.accounts.push(ways(guest, k(41)));
        // the owner's and the contractor's devices sign for it, the guest's not
        let s = repo_signers(&a, &si, &space, "site", Rung::Write);
        assert_eq!(s.devices, vec![k(20), k(40)]);
        // the repository's own record (settings, visibility): Manage only
        assert_eq!(repo_signers(&a, &si, &space, "site", Rung::Manage).devices, vec![k(20)]);
        // with main protected only the owner's tip there counts
        let mut l = commonty_git::repo::Loaded::default();
        l.refs.insert("refs/heads/topic".into(), vec![tip("refs/heads/topic", k(40)), tip("refs/heads/topic", k(41))]);
        l.refs.insert("refs/heads/x".into(), vec![tip("refs/heads/x", k(41))]);
        keep_counted(&mut l, &a, &si, &space, "site");
        assert_eq!(l.refs.len(), 1);
        assert_eq!(l.refs["refs/heads/topic"].len(), 1);
        assert_eq!(l.refs["refs/heads/topic"][0].1.signer, k(40));
    }

    #[test]
    fn a_record_is_the_spaces_only_if_its_owner_or_founder_is() {
        use commonty_accounts_core::log::{new_names, Account, Kind as AK};
        use commonty_accounts_core::username::Name;
        let (person, org, other) = (k(1), k(5), k(6));
        let mut names = new_names(k(100));
        let acct = |key: Key, kind: AK, n: &str| Account {
            key,
            kind,
            name: Name::new(n.as_bytes()).unwrap(),
            old: vec![],
            admin: false,
            renamed_at: 0,
            seen: 0,
        };
        names.accounts.push(acct(person, AK::Person, "ann"));
        names.accounts.push(acct(org, AK::Organisation(person), "acme"));
        names.accounts.push(acct(other, AK::Person, "bob"));
        let mut si = new_sign_in();
        let mut w = ways(person, k(20));
        w.root = k(9);
        si.accounts.push(w);
        si.accounts.push(ways(other, k(30)));
        assert!(owns(&names, &si, &person, &k(9)));
        assert!(owns(&names, &si, &org, &k(9)));
        assert!(!owns(&names, &si, &other, &k(9)));
        assert!(!owns(&names, &si, &k(7), &k(9)));
    }
}
