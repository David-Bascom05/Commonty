use commonty_accounts_core::log::{
    apply, check, holder, last_seq, new_names, replay, Action, Entry, Key, Names, Refused,
};
use commonty_accounts_core::name::{valid, Name};
use proptest::prelude::*;

const OWNER: Key = [0; 32];

fn key(i: u8) -> Key {
    [i; 32]
}

fn name(s: &str) -> Name {
    Name::new(s.as_bytes()).unwrap()
}

fn entry(signer: Key, seq: u64, action: Action) -> Entry {
    Entry {
        signer,
        seq,
        action,
    }
}

// what can be compared: per account its key, names (current first) and admin flag
fn view(s: &Names) -> Vec<(Key, Vec<Vec<u8>>, bool)> {
    s.accounts
        .iter()
        .map(|a| {
            let mut n = vec![a.name.bytes().to_vec()];
            n.extend(a.old.iter().map(|o| o.bytes().to_vec()));
            (a.key, n, a.admin)
        })
        .collect()
}

fn whole(s: &Names) -> String {
    format!("{s:?}")
}

#[test]
fn join_rename_and_admins() {
    let mut s = new_names(OWNER);
    let (ann, bob, cat) = (key(1), key(2), key(3));
    assert_eq!(
        apply(&mut s, &entry(OWNER, 1, Action::Claim(name("david")))),
        Ok(())
    );
    assert!(s.accounts[0].admin);
    // not invited
    assert_eq!(
        apply(&mut s, &entry(ann, 1, Action::Claim(name("ann")))),
        Err(Refused::NotInvited)
    );
    assert_eq!(apply(&mut s, &entry(OWNER, 2, Action::Invite(ann))), Ok(()));
    assert_eq!(
        apply(&mut s, &entry(ann, 1, Action::Claim(name("david")))),
        Err(Refused::NameHeld)
    );
    assert_eq!(
        apply(&mut s, &entry(ann, 1, Action::Claim(name("ann")))),
        Ok(())
    );
    assert_eq!(
        apply(&mut s, &entry(ann, 2, Action::Claim(name("ann-2")))),
        Err(Refused::HasAccount)
    );
    // a member asks, an admin invites; the member cannot invite
    assert_eq!(
        apply(&mut s, &entry(ann, 3, Action::Invite(bob))),
        Err(Refused::NotAdmin)
    );
    assert_eq!(
        apply(&mut s, &entry(ann, 4, Action::RequestInvite(bob))),
        Ok(())
    );
    assert_eq!(
        apply(&mut s, &entry(ann, 5, Action::RequestInvite(bob))),
        Err(Refused::AlreadyRequested)
    );
    assert_eq!(
        apply(&mut s, &entry(bob, 1, Action::RequestInvite(cat))),
        Err(Refused::NoAccount)
    );
    assert_eq!(apply(&mut s, &entry(OWNER, 3, Action::Invite(bob))), Ok(()));
    assert_eq!(
        apply(&mut s, &entry(bob, 1, Action::Claim(name("bob")))),
        Ok(())
    );
    // rename: the old name stays ann's; bob cannot take it; ann can go back
    assert_eq!(
        apply(&mut s, &entry(ann, 6, Action::Rename(name("anna")))),
        Ok(())
    );
    assert_eq!(
        apply(&mut s, &entry(bob, 2, Action::Rename(name("ann")))),
        Err(Refused::NameHeld)
    );
    assert_eq!(holder(&s.accounts, b"ann"), Some(1));
    assert_eq!(
        apply(&mut s, &entry(ann, 7, Action::Rename(name("anna")))),
        Err(Refused::SameName)
    );
    assert_eq!(
        apply(&mut s, &entry(ann, 8, Action::Rename(name("ann")))),
        Ok(())
    );
    // admins: an admin proposes, only the owner approves
    assert_eq!(
        apply(&mut s, &entry(bob, 3, Action::ProposeAdmin(ann))),
        Err(Refused::NotAdmin)
    );
    assert_eq!(
        apply(&mut s, &entry(OWNER, 4, Action::ApproveAdmin(ann))),
        Err(Refused::NotProposed)
    );
    assert_eq!(
        apply(&mut s, &entry(OWNER, 5, Action::ProposeAdmin(ann))),
        Ok(())
    );
    assert_eq!(
        apply(&mut s, &entry(ann, 9, Action::ApproveAdmin(ann))),
        Err(Refused::NotOwner)
    );
    assert_eq!(
        apply(&mut s, &entry(OWNER, 6, Action::ApproveAdmin(ann))),
        Ok(())
    );
    assert!(s.accounts[1].admin);
    assert_eq!(
        apply(&mut s, &entry(OWNER, 7, Action::ApproveAdmin(ann))),
        Err(Refused::AlreadyAdmin)
    );
    // the new admin invites
    assert_eq!(apply(&mut s, &entry(ann, 10, Action::Invite(cat))), Ok(()));
    // replayed: an old sequence number, even one never used
    assert_eq!(
        apply(&mut s, &entry(ann, 10, Action::Invite(key(9)))),
        Err(Refused::Replayed)
    );
    assert_eq!(
        apply(&mut s, &entry(ann, 2, Action::Invite(key(9)))),
        Err(Refused::Replayed)
    );
    assert_eq!(last_seq(&s.counters, &ann), 10);
}

#[test]
fn replay_rebuilds_and_rejects_a_bad_log() {
    let log = vec![
        entry(OWNER, 1, Action::Claim(name("david"))),
        entry(OWNER, 2, Action::Invite(key(1))),
        entry(key(1), 1, Action::Claim(name("ann"))),
    ];
    let s = replay(OWNER, &log).unwrap();
    assert_eq!(s.accounts.len(), 2);
    let mut forged = log.clone();
    forged.push(entry(key(2), 1, Action::Claim(name("bob"))));
    assert_eq!(replay(OWNER, &forged).err(), Some((3, Refused::NotInvited)));
    let mut replayed = log.clone();
    replayed.push(log[1].clone());
    assert_eq!(replay(OWNER, &replayed).err(), Some((3, Refused::Replayed)));
    // a different owner key does not accept this fleet's log
    assert!(replay(key(7), &log).is_err());
}

const POOL: &[&str] = &["ann", "bob", "cat", "dan", "ann-2", "x1", "zz"];

#[derive(Clone, Debug)]
struct Step {
    signer: u8,
    // None: the signer's next number; Some: any number, replays included
    seq: Option<u64>,
    kind: u8,
    name: usize,
    target: u8,
}

fn step() -> impl Strategy<Value = Step> {
    (
        0u8..5,
        prop::option::weighted(0.2, 0u64..6),
        0u8..6,
        0..POOL.len(),
        0u8..5,
    )
        .prop_map(|(signer, seq, kind, name, target)| Step {
            signer,
            seq,
            kind,
            name,
            target,
        })
}

fn to_entry(s: &Names, st: &Step) -> Entry {
    let signer = key(st.signer);
    let seq = st.seq.unwrap_or(last_seq(&s.counters, &signer) + 1);
    let n = name(POOL[st.name]);
    let t = key(st.target);
    let action = match st.kind {
        0 => Action::Claim(n),
        1 => Action::Rename(n),
        2 => Action::Invite(t),
        3 => Action::RequestInvite(t),
        4 => Action::ProposeAdmin(t),
        _ => Action::ApproveAdmin(t),
    };
    entry(signer, seq, action)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn the_log_keeps_its_promises(steps in prop::collection::vec(step(), 1..60)) {
        let mut s = new_names(OWNER);
        let mut accepted = Vec::new();
        for st in &steps {
            let e = to_entry(&s, st);
            let before = view(&s);
            let before_whole = whole(&s);
            let last = last_seq(&s.counters, &e.signer);
            let r = apply(&mut s, &e);
            prop_assert_eq!(r, check(&replay(OWNER, &accepted).unwrap(), &e));
            match r {
                Err(why) => {
                    // a refused entry changes nothing
                    prop_assert_eq!(whole(&s), before_whole);
                    if e.seq <= last {
                        prop_assert_eq!(why, Refused::Replayed);
                    }
                }
                Ok(()) => {
                    prop_assert!(e.seq > last);
                    prop_assert_eq!(last_seq(&s.counters, &e.signer), e.seq);
                    // replayed at once: refused
                    let mut again = s.clone();
                    prop_assert_eq!(apply(&mut again, &e), Err(Refused::Replayed));
                    accepted.push(e.clone());
                    let after = view(&s);
                    prop_assert!(after.len() >= before.len());
                    for (i, b) in before.iter().enumerate() {
                        let a = &after[i];
                        prop_assert_eq!(a.0, b.0);
                        // only the account's own key changes its names
                        if a.1 != b.1 {
                            prop_assert_eq!(e.signer, b.0);
                        }
                        // names are never lost: earlier ones stay reserved
                        for n in &b.1 {
                            prop_assert!(a.1.contains(n));
                        }
                        // only the owner makes admins, and never undoes one
                        if a.2 != b.2 {
                            prop_assert!(a.2 && e.signer == OWNER);
                        }
                    }
                    // a new account is the signer's own
                    for a in &after[before.len()..] {
                        prop_assert_eq!(a.0, e.signer);
                        prop_assert_eq!(a.2, e.signer == OWNER);
                    }
                }
            }
            // no two accounts ever hold one name, and every name held is valid
            let v = view(&s);
            for (i, a) in v.iter().enumerate() {
                for n in &a.1 {
                    prop_assert!(valid(n));
                    prop_assert_eq!(holder(&s.accounts, n), Some(i));
                    for b in &v[i + 1..] {
                        prop_assert!(!b.1.contains(n));
                    }
                }
                for b in &v[i + 1..] {
                    prop_assert!(a.0 != b.0);
                }
            }
        }
        // a client replaying what the Worker accepted reaches the same state
        prop_assert_eq!(whole(&replay(OWNER, &accepted).unwrap()), whole(&s));
    }

    // two people racing for one name, in either order: exactly one gets it
    #[test]
    fn interleaved_claims(first in 1u8..4, off in 1u8..3, n in 0..POOL.len()) {
        let second = (first - 1 + off) % 3 + 1;
        let mut s = new_names(OWNER);
        apply(&mut s, &entry(OWNER, 1, Action::Invite(key(first)))).unwrap();
        apply(&mut s, &entry(OWNER, 2, Action::Invite(key(second)))).unwrap();
        let a = apply(&mut s, &entry(key(first), 1, Action::Claim(name(POOL[n]))));
        let b = apply(&mut s, &entry(key(second), 1, Action::Claim(name(POOL[n]))));
        prop_assert_eq!(a, Ok(()));
        prop_assert_eq!(b, Err(Refused::NameHeld));
        prop_assert_eq!(holder(&s.accounts, POOL[n].as_bytes()), Some(0));
    }
}
