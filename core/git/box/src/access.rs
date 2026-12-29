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
// change as the users Worker stores it), checked here against the names log
// in order, each change chained by hash to the one before and carrying the
// users Worker's signature on its place (`Stored::attest`, under fleet.json's
// usersNamesKey): the Worker orders a record, and nobody else can make
// another history. What the box kept wins at its own indexes; a brought
// change is taken only past it, chained on. Two signed changes at one index
// mean the Worker itself made two histories: the record fails closed
// (`Fork`) and the box says so. A kept change that cannot be checked yet (a
// names log or clock behind it), or a kept index where nothing checks, stops
// the record: nothing is served from less of it. So does the Worker's own next
// change where this box cannot take it: it may be the one that removes someone. Without the names key no
// record counts. The record must be the space owner's (the account whose
// root that is) or an organisation that account founded.
#[derive(Debug)]
pub enum Record {
    // no record, or not this space's
    None,
    // what is kept does not check, or not yet: serve nothing
    Stopped(u64),
    // the users Worker signed two changes at this index: serve nothing
    Fork(u64),
    // the record, the brought changes newly taken, and the kept ones set aside
    Checked { access: Box<Access>, taken: Vec<Stored>, aside: Vec<Stored> },
}

pub fn extend_record(
    log: &crate::names::Checked,
    kept: &[Stored],
    live: &[Stored],
    space_owner: &Key,
    now: u64,
) -> Record {
    use std::collections::BTreeMap;
    let Some(names_key) = log.names_key else {
        return Record::None;
    };
    let mut kept_at: BTreeMap<u64, Vec<&Stored>> = BTreeMap::new();
    for s in kept {
        let v = kept_at.entry(s.change.index).or_default();
        if !v.contains(&s) {
            v.push(s);
        }
    }
    let mut live_at: BTreeMap<u64, Vec<&Stored>> = BTreeMap::new();
    for s in live {
        let v = live_at.entry(s.change.index).or_default();
        if !v.contains(&s) {
            v.push(s);
        }
    }
    let Some(first) = kept_at.get(&0).or_else(|| live_at.get(&0)).and_then(|v| v.first()) else {
        return Record::None;
    };
    let Ok(id) = commonty_accounts::users::hex32(&first.change.record) else {
        return Record::None;
    };
    let not_yet = |s: &Stored| s.names_at > log.records.len() as u64 || s.change.at > now.saturating_add(300);
    let kept_end = kept_at.keys().next_back().map_or(0, |i| i + 1);
    let mut ck = Checker::new(&log.fleet, Some(&log.admins), &id).attested_by(Some(names_key));
    let mut used: Vec<&Stored> = Vec::new();
    let mut taken = Vec::new();
    loop {
        let at = ck.len();
        let kept_here = kept_at.get(&at).map(Vec::as_slice).unwrap_or(&[]);
        let live_here = live_at.get(&at).map(Vec::as_slice).unwrap_or(&[]);
        if kept_here.is_empty() && live_here.is_empty() {
            break;
        }
        if kept_here.iter().any(|s| not_yet(s)) {
            return Record::Stopped(at);
        }
        // every signed change here, kept or brought
        let mut passing: Vec<(Checker, &Stored)> = Vec::new();
        for s in kept_here.iter().chain(live_here.iter()) {
            if passing.iter().any(|(_, p)| p == s) {
                continue;
            }
            let mut c = ck.clone();
            if c.feed(&log.records, s, now).is_ok() {
                passing.push((c, s));
            }
        }
        if passing.len() > 1 {
            eprintln!(
                "commonty-git-box: the users Worker signed two changes at index {at} of access record {}: not served",
                first.change.record
            );
            return Record::Fork(at);
        }
        let Some((c, s)) = passing.pop() else {
            // the Worker's next change, and this box cannot take it (made by a
            // newer version): what it takes away is not known, so nothing is
            // served from the record before it
            if at < kept_end || live_here.iter().any(|s| !not_yet(s) && ck.placed_next(s)) {
                return Record::Stopped(at);
            }
            break;
        };
        // what the box kept wins at its own indexes: a brought change there
        // that is not it never checked (or it would be a Fork above)
        if at < kept_end && !kept_here.contains(&s) {
            return Record::Stopped(at);
        }
        ck = c;
        used.push(s);
        if at >= kept_end {
            taken.push(s.clone());
        }
    }
    let aside: Vec<Stored> = kept.iter().filter(|s| !used.contains(s)).cloned().collect();
    let Ok(ch) = ck.chain() else {
        return Record::None;
    };
    if record_id(&log.fleet, &ch.create.whose) != id || !owns(&log.state.names, &log.state.signin, &ch.create.whose, space_owner) {
        return Record::None;
    }
    Record::Checked { access: Box::new(ch.access), taken, aside }
}

// whether `whose` (a person, or an organisation by its founder) is the
// account whose first root names the space, including after recovery rotation
pub fn owns(names: &log::Names, si: &SignIn, whose: &Key, space_owner: &Key) -> bool {
    let storage = |k: &Key| signin::find(si, k).map(|i| si.accounts[i].storage);
    match log::account_of(&names.accounts, whose).map(|i| names.accounts[i].kind) {
        Some(Kind::Organisation(founder)) => storage(&founder) == Some(*space_owner),
        Some(Kind::Person) => storage(whose) == Some(*space_owner),
        // a guest has no storage and owns no space
        Some(Kind::Guest(_)) | None => false,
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
    // The space identifier grants no override of the access record.
    Signers { owner: *owner, root: None, devices, left: Default::default() }
}

// a repository's thing id in its owner's access record: of its key, so
// every spelling of the name is one thing with one set of grants (names made
// before were lowercase, so their ids are as they were)
pub fn repo_thing(owner: &Key, repo: &str) -> Thing {
    let mut h = blake3::Hasher::new();
    h.update(b"commonty git repo v1\0");
    h.update(owner);
    h.update(commonty_git_core::name::repo_key(repo).as_bytes());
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
            storage: account,
            ways: vec![Way { key: device, kind: DEVICE }],
            removed: Vec::new(),
            last: 1,
            vouched: vec![device],
            pending: Vec::new(),
            vouched_adds: 1,
            other_adds: 0,
            rotations: 0,
            asked_at: 0,
            endorsed: vec![device],
            contested: Vec::new(),
            asks: Vec::new(),
            root_ask: None,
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
            protection: Default::default(),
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
        assert!(!s.accepts(&space), "the space key is not an access override");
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
        w.storage = k(9);
        w.root = k(90); // a rotated recovery key does not move the space
        si.accounts.push(w);
        si.accounts.push(ways(other, k(30)));
        assert!(owns(&names, &si, &person, &k(9)));
        assert!(owns(&names, &si, &org, &k(9)));
        assert!(!owns(&names, &si, &person, &k(90)));
        assert!(!owns(&names, &si, &org, &k(90)));
        assert!(!owns(&names, &si, &other, &k(9)));
        assert!(!owns(&names, &si, &k(7), &k(9)));
    }
}
