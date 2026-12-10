use commonty_accounts_core::log::{
    admit, apply, check, fresh_at, holder, last_seq, new_names, open_requests, replay, Action, Entry, Key, Names,
    Refused, HEARTBEAT_GAP, MAX_OLD_NAMES, MAX_OPEN_REQUESTS, RENAME_GAP, is_admin, is_member, Kind, MAX_FOUNDED,
    is_guest, open_guest_invites, guests_of, recent_guests, GUEST_INVITE_LIFE, GUEST_WINDOW, MAX_GUESTS,
};
use commonty_accounts_core::username::{valid, Name};
use proptest::prelude::*;

const OWNER: Key = [0; 32];

fn key(i: u8) -> Key {
    [i; 32]
}

fn name(s: &str) -> Name {
    Name::new(s.as_bytes()).unwrap()
}

fn entry(signer: Key, seq: u64, action: Action) -> Entry {
    entry_at(signer, seq, action, 0)
}

fn entry_at(signer: Key, seq: u64, action: Action, at: u64) -> Entry {
    Entry {
        signer,
        seq,
        action,
        at,
    }
}

fn later(signer: Key, seq: u64, action: Action) -> Entry {
    entry_at(signer, seq, action, RENAME_GAP)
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

// today's rule binds new entries only: a log holding a name claimed before
// the rule grew replays, and admit refuses the same claim made now
#[test]
fn older_names_still_replay() {
    let old = |s: &str| Name::stored(s.as_bytes()).unwrap();
    let (ann, bob) = (key(1), key(2));
    let entries = [
        entry(OWNER, 1, Action::Claim(name("david"))),
        entry(OWNER, 2, Action::Invite(ann)),
        entry(OWNER, 3, Action::Invite(bob)),
        entry(ann, 1, Action::Claim(old("c0mmonty"))),
        entry(bob, 1, Action::Claim(old("notices"))),
        entry(bob, 2, Action::Rename(old("adm1n"))),
    ];
    let s = replay(OWNER, &entries).unwrap();
    assert_eq!(view(&s).len(), 3);
    assert_eq!(holder(&s.accounts, b"c0mmonty"), Some(1));
    // admitted fresh, the same entries are refused for the name alone
    let mut t = new_names(OWNER);
    for e in &entries[..3] {
        assert_eq!(admit(&t, e), Ok(()));
        apply(&mut t, e).unwrap();
    }
    for e in &entries[3..5] {
        assert_eq!(admit(&t, e), Err(Refused::BadName));
        assert_eq!(check(&t, e), Ok(()));
    }
    // a word reserved from the start never stood
    assert!(Name::stored(b"admin").is_none());
    // in the log, only records before the cutover are spared today's rule
    assert_eq!(fresh_at(&entries[3], 2), Ok(()));
    assert_eq!(fresh_at(&entries[3], 3), Err(Refused::BadName));
    assert_eq!(fresh_at(&entries[0], 3), Ok(()));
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
    // renamed at time 0: not again within 30 days
    assert_eq!(
        apply(
            &mut s,
            &entry_at(ann, 8, Action::Rename(name("ann")), RENAME_GAP - 1)
        ),
        Err(Refused::TooSoon)
    );
    assert_eq!(
        apply(&mut s, &later(ann, 8, Action::Rename(name("ann")))),
        Ok(())
    );
    // the log's time does not go back
    assert_eq!(
        apply(&mut s, &entry(bob, 3, Action::Rename(name("bobby")))),
        Err(Refused::Stale)
    );
    // admins: an admin proposes, only the owner approves
    assert_eq!(
        apply(&mut s, &later(bob, 3, Action::ProposeAdmin(ann))),
        Err(Refused::NotAdmin)
    );
    assert_eq!(
        apply(&mut s, &later(OWNER, 4, Action::ApproveAdmin(ann))),
        Err(Refused::NotProposed)
    );
    assert_eq!(
        apply(&mut s, &later(OWNER, 5, Action::ProposeAdmin(ann))),
        Ok(())
    );
    assert_eq!(
        apply(&mut s, &later(ann, 9, Action::ApproveAdmin(ann))),
        Err(Refused::NotOwner)
    );
    assert_eq!(
        apply(&mut s, &later(OWNER, 6, Action::ApproveAdmin(ann))),
        Ok(())
    );
    assert!(s.accounts[1].admin);
    assert_eq!(
        apply(&mut s, &later(OWNER, 7, Action::ApproveAdmin(ann))),
        Err(Refused::AlreadyAdmin)
    );
    // the new admin invites
    assert_eq!(apply(&mut s, &later(ann, 10, Action::Invite(cat))), Ok(()));
    // replayed: an old sequence number, even one never used
    assert_eq!(
        apply(&mut s, &later(ann, 10, Action::Invite(key(9)))),
        Err(Refused::Replayed)
    );
    assert_eq!(
        apply(&mut s, &later(ann, 2, Action::Invite(key(9)))),
        Err(Refused::Replayed)
    );
    assert_eq!(last_seq(&s.counters, &ann), 10);
}

#[test]
fn the_first_account_is_the_owner_and_the_fleet_key_falls_silent() {
    let mut s = new_names(OWNER);
    let (ann, bob, cat) = (key(1), key(2), key(3));
    // before any account the fleet's key invites (the first invite); a new
    // one replaces it, so one is open at a time
    assert_eq!(apply(&mut s, &entry(OWNER, 1, Action::Invite(bob))), Ok(()));
    assert_eq!(apply(&mut s, &entry(OWNER, 2, Action::Invite(ann))), Ok(()));
    assert_eq!(s.invited, vec![ann]);
    assert_eq!(
        apply(&mut s, &entry(bob, 1, Action::Claim(name("bob")))),
        Err(Refused::NotInvited)
    );
    assert_eq!(
        apply(&mut s, &entry(ann, 1, Action::Claim(name("ann")))),
        Ok(())
    );
    // whoever claims first is the owner, and an admin; no first invite is left
    assert_eq!(s.owner, ann);
    assert!(s.accounts[0].admin);
    assert!(s.invited.is_empty());
    // the fleet's key invites nothing more, approves nothing
    assert_eq!(
        apply(&mut s, &entry(OWNER, 3, Action::Invite(cat))),
        Err(Refused::NotAdmin)
    );
    // the owner invites, proposes and approves
    assert_eq!(apply(&mut s, &entry(ann, 2, Action::Invite(bob))), Ok(()));
    assert_eq!(
        apply(&mut s, &entry(bob, 1, Action::Claim(name("bob")))),
        Ok(())
    );
    assert!(!s.accounts[1].admin);
    assert_eq!(apply(&mut s, &entry(ann, 3, Action::Invite(cat))), Ok(()));
    assert_eq!(apply(&mut s, &entry(ann, 4, Action::ProposeAdmin(bob))), Ok(()));
    assert_eq!(
        apply(&mut s, &entry(OWNER, 4, Action::ApproveAdmin(bob))),
        Err(Refused::NotOwner)
    );
    assert_eq!(apply(&mut s, &entry(ann, 5, Action::ApproveAdmin(bob))), Ok(()));
    assert!(s.accounts[1].admin);
}

#[test]
fn limits_on_names_and_requests() {
    let mut s = new_names(OWNER);
    let ann = key(1);
    apply(&mut s, &entry(OWNER, 1, Action::Claim(name("david")))).unwrap();
    apply(&mut s, &entry(OWNER, 2, Action::Invite(ann))).unwrap();
    apply(&mut s, &entry(ann, 1, Action::Claim(name("n0")))).unwrap();
    // five renames, a month apart; the sixth is refused and nothing is freed
    for i in 1..=MAX_OLD_NAMES as u64 {
        let e = entry_at(
            ann,
            1 + i,
            Action::Rename(name(&format!("n{i}"))),
            i * RENAME_GAP,
        );
        assert_eq!(apply(&mut s, &e), Ok(()));
    }
    let e = entry_at(ann, 10, Action::Rename(name("n9")), 9 * RENAME_GAP);
    assert_eq!(apply(&mut s, &e), Err(Refused::TooManyNames));
    assert_eq!(s.accounts[1].old.len(), MAX_OLD_NAMES);
    for i in 0..=MAX_OLD_NAMES {
        assert_eq!(holder(&s.accounts, format!("n{i}").as_bytes()), Some(1));
    }
    // five open requests per member; an admin declines one, an invite answers one
    let t = 9 * RENAME_GAP;
    for i in 0..MAX_OPEN_REQUESTS as u8 {
        let e = entry_at(ann, 20 + i as u64, Action::RequestInvite(key(10 + i)), t);
        assert_eq!(apply(&mut s, &e), Ok(()));
    }
    let e = entry_at(ann, 30, Action::RequestInvite(key(30)), t);
    assert_eq!(apply(&mut s, &e), Err(Refused::TooManyRequests));
    assert_eq!(open_requests(&s.requests, &ann), MAX_OPEN_REQUESTS);
    let decline = entry_at(ann, 31, Action::DeclineRequest(key(10)), t);
    assert_eq!(apply(&mut s, &decline), Err(Refused::NotAdmin));
    let decline = entry_at(OWNER, 10, Action::DeclineRequest(key(10)), t);
    assert_eq!(apply(&mut s, &decline), Ok(()));
    let decline = entry_at(OWNER, 11, Action::DeclineRequest(key(10)), t);
    assert_eq!(apply(&mut s, &decline), Err(Refused::NotRequested));
    apply(&mut s, &entry_at(OWNER, 12, Action::Invite(key(11)), t)).unwrap();
    assert_eq!(open_requests(&s.requests, &ann), MAX_OPEN_REQUESTS - 2);
    let e = entry_at(ann, 32, Action::RequestInvite(key(30)), t);
    assert_eq!(apply(&mut s, &e), Ok(()));
}

#[test]
fn heartbeats_are_daily() {
    let mut s = new_names(OWNER);
    apply(
        &mut s,
        &entry_at(OWNER, 1, Action::Claim(name("david")), 100),
    )
    .unwrap();
    assert_eq!(s.accounts[0].seen, 100);
    let hb = |seq, at| entry_at(OWNER, seq, Action::Heartbeat, at);
    assert_eq!(
        apply(&mut s, &hb(2, 100 + HEARTBEAT_GAP - 1)),
        Err(Refused::TooSoon)
    );
    assert_eq!(apply(&mut s, &hb(2, 100 + HEARTBEAT_GAP)), Ok(()));
    assert_eq!(s.accounts[0].seen, 100 + HEARTBEAT_GAP);
    assert_eq!(
        apply(
            &mut s,
            &entry_at(key(1), 1, Action::Heartbeat, 10 * HEARTBEAT_GAP)
        ),
        Err(Refused::NoAccount)
    );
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
    // log time step: forward a little, a month, or back
    dt: i64,
}

fn step() -> impl Strategy<Value = Step> {
    (
        0u8..5,
        prop::option::weighted(0.2, 0u64..6),
        0u8..13,
        0..POOL.len(),
        0u8..5,
        prop_oneof![4 => 0i64..1000, 4 => Just(RENAME_GAP as i64), 1 => -1000i64..0],
    )
        .prop_map(|(signer, seq, kind, name, target, dt)| Step {
            signer,
            seq,
            kind,
            name,
            target,
            dt,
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
        5 => Action::ApproveAdmin(t),
        6 => Action::DeclineRequest(t),
        7 => Action::CancelInvite(t),
        8 => Action::Demote(t),
        9 => Action::Remove(t),
        11 => Action::InviteGuest(t),
        12 => Action::Close,
        _ => Action::Heartbeat,
    };
    let at = (s.now as i64 + st.dt).max(0) as u64;
    entry_at(signer, seq, action, at)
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
            let now = s.now;
            let owner = s.owner;
            let seen: Vec<u64> = s.accounts.iter().map(|a| a.seen).collect();
            let renamed: Vec<(u64, usize)> = s.accounts.iter().map(|a| (a.renamed_at, a.old.len())).collect();
            let r = apply(&mut s, &e);
            prop_assert_eq!(r, check(&replay(OWNER, &accepted).unwrap(), &e));
            match r {
                Err(why) => {
                    // a refused entry changes nothing
                    prop_assert_eq!(whole(&s), before_whole);
                    if e.seq <= last {
                        prop_assert_eq!(why, Refused::Replayed);
                    } else if e.at < now {
                        prop_assert_eq!(why, Refused::Stale);
                    }
                }
                Ok(()) => {
                    prop_assert!(e.seq > last && e.at >= now && s.now == e.at);
                    // seen moves only by the account's own heartbeat, at most once a day
                    for (i, t) in seen.iter().enumerate() {
                        if s.accounts[i].seen != *t {
                            prop_assert!(matches!(e.action, Action::Heartbeat));
                            prop_assert_eq!(s.accounts[i].key, e.signer);
                            prop_assert!(e.at >= t + HEARTBEAT_GAP && s.accounts[i].seen == e.at);
                        }
                    }
                    // renames of one account at least RENAME_GAP apart
                    for (i, (at, old)) in renamed.iter().enumerate() {
                        if s.accounts[i].old.len() != *old && *old > 0 {
                            prop_assert!(e.at >= at + RENAME_GAP);
                        }
                    }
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
                        // only the owner makes admins; an admin makes one a
                        // member again or removes them, never the owner
                        if a.2 != b.2 {
                            if a.2 {
                                prop_assert!(e.signer == owner);
                            } else {
                                prop_assert!(matches!(e.action, Action::Demote(k) | Action::Remove(k) if k == b.0));
                                prop_assert!(b.0 != owner);
                            }
                        }
                    }
                    // the owner is never removed, the removed stay removed and speak no more
                    prop_assert!(!s.removed.contains(&s.owner));
                    for r in &s.removed {
                        prop_assert!(s.accounts.iter().any(|a| a.key == *r && !a.admin));
                    }
                    let removed_before = replay(OWNER, &accepted[..accepted.len() - 1]).unwrap().removed;
                    if removed_before.contains(&e.signer) {
                        prop_assert!(!matches!(e.action, Action::Rename(_) | Action::RequestInvite(_) | Action::Heartbeat | Action::Close | Action::InviteGuest(_)));
                    }
                    // a new account is the signer's own
                    for a in &after[before.len()..] {
                        prop_assert_eq!(a.0, e.signer);
                        prop_assert_eq!(a.2, before.is_empty());
                    }
                    // one first invite open at most; none once the first account claimed
                    if s.accounts.is_empty() {
                        prop_assert!(s.invited.len() <= 1);
                    }
                    if before.is_empty() && !after.is_empty() {
                        prop_assert!(s.invited.is_empty());
                    }
                    // the owner is the fleet's key until the first claim, then the first account
                    if before.is_empty() && !after.is_empty() {
                        prop_assert_eq!(s.owner, after[0].0);
                    } else {
                        prop_assert_eq!(s.owner, owner);
                    }
                }
            }
            // bounded: at most 6 names per account, 5 open requests and 20 guests per member
            for a in &s.accounts {
                prop_assert!(a.old.len() <= MAX_OLD_NAMES);
                prop_assert!(open_requests(&s.requests, &a.key) <= MAX_OPEN_REQUESTS);
                prop_assert!(guests_of(&s, &a.key) + open_guest_invites(&s.guest_invites, &a.key, s.now) <= MAX_GUESTS);
                prop_assert!(recent_guests(&s, &a.key, s.now) + open_guest_invites(&s.guest_invites, &a.key, s.now) <= MAX_GUESTS);
            }
            // every open guest invite is a member's, and its key is invited
            for g in &s.guest_invites {
                prop_assert!(is_member(&s, &g.by) && s.invited.contains(&g.key));
            }
            // a guest is never a member, and a guest's inviter was one
            for a in &s.accounts {
                if let Kind::Guest(by) = a.kind {
                    prop_assert!(!is_member(&s, &a.key) && !a.admin);
                    prop_assert!(s.accounts.iter().any(|m| m.key == by && m.kind == Kind::Person));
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
        apply(&mut s, &entry(OWNER, 1, Action::Claim(name("first-one")))).unwrap();
        apply(&mut s, &entry(OWNER, 2, Action::Invite(key(first)))).unwrap();
        apply(&mut s, &entry(OWNER, 3, Action::Invite(key(second)))).unwrap();
        let a = apply(&mut s, &entry(key(first), 1, Action::Claim(name(POOL[n]))));
        let b = apply(&mut s, &entry(key(second), 1, Action::Claim(name(POOL[n]))));
        prop_assert_eq!(a, Ok(()));
        prop_assert_eq!(b, Err(Refused::NameHeld));
        prop_assert_eq!(holder(&s.accounts, POOL[n].as_bytes()), Some(1));
    }
}

#[test]
fn admins_cancel_invites_make_members_and_remove_but_never_the_owner() {
    let (ann, bob, cy, dee) = (key(1), key(2), key(3), key(4));
    let mut s = new_names(OWNER);
    for e in [
        entry(OWNER, 1, Action::Claim(name("david"))),
        entry(OWNER, 2, Action::Invite(ann)),
        entry(OWNER, 3, Action::Invite(bob)),
        entry(OWNER, 4, Action::Invite(cy)),
        entry(ann, 1, Action::Claim(name("ann"))),
        entry(bob, 1, Action::Claim(name("bob"))),
        entry(OWNER, 5, Action::ProposeAdmin(ann)),
        entry(OWNER, 6, Action::ApproveAdmin(ann)),
    ] {
        apply(&mut s, &e).unwrap();
    }
    // a member cancels nothing; an admin cancels an open invite, once
    assert_eq!(
        check(&s, &entry(bob, 2, Action::CancelInvite(cy))),
        Err(Refused::NotAdmin)
    );
    apply(&mut s, &entry(ann, 2, Action::CancelInvite(cy))).unwrap();
    assert!(!s.invited.contains(&cy));
    assert_eq!(
        check(&s, &entry(ann, 3, Action::CancelInvite(cy))),
        Err(Refused::NotInvited)
    );
    assert_eq!(
        check(&s, &entry(cy, 1, Action::Claim(name("cy")))),
        Err(Refused::NotInvited)
    );
    // a used invite is no longer open: its key is bob's account
    assert_eq!(check(&s, &entry(ann, 3, Action::CancelInvite(bob))), Err(Refused::HasAccount));
    // the owner is never made a member or removed, even by an admin
    assert_eq!(
        check(&s, &entry(ann, 3, Action::Demote(OWNER))),
        Err(Refused::IsOwner)
    );
    assert_eq!(
        check(&s, &entry(ann, 3, Action::Remove(OWNER))),
        Err(Refused::IsOwner)
    );
    assert_eq!(
        check(&s, &entry(ann, 3, Action::Demote(bob))),
        Err(Refused::NotAnAdmin)
    );
    assert_eq!(
        check(&s, &entry(ann, 3, Action::Demote(dee))),
        Err(Refused::NoAccount)
    );
    // ann made a member again: she may be proposed again
    apply(&mut s, &entry(OWNER, 7, Action::Demote(ann))).unwrap();
    assert!(!s.accounts[1].admin && !s.proposed.contains(&ann));
    assert_eq!(
        check(&s, &entry(ann, 3, Action::Invite(dee))),
        Err(Refused::NotAdmin)
    );
    apply(&mut s, &entry(OWNER, 8, Action::ProposeAdmin(ann))).unwrap();
    // removed: her names stay held, she acts no more and is made an admin no more
    apply(&mut s, &entry(OWNER, 9, Action::Remove(ann))).unwrap();
    assert!(s.removed.contains(&ann) && !s.proposed.contains(&ann));
    assert_eq!(holder(&s.accounts, b"ann"), Some(1));
    assert_eq!(
        check(&s, &entry(OWNER, 10, Action::Remove(ann))),
        Err(Refused::Removed)
    );
    assert_eq!(
        check(&s, &entry(OWNER, 10, Action::ApproveAdmin(ann))),
        Err(Refused::Removed)
    );
    assert_eq!(
        check(&s, &entry(OWNER, 10, Action::ProposeAdmin(ann))),
        Err(Refused::Removed)
    );
    assert_eq!(
        check(&s, &later(ann, 3, Action::Rename(name("ann-two")))),
        Err(Refused::Removed)
    );
    assert_eq!(
        check(&s, &later(ann, 3, Action::Heartbeat)),
        Err(Refused::Removed)
    );
    assert_eq!(
        check(&s, &entry(ann, 3, Action::RequestInvite(dee))),
        Err(Refused::Removed)
    );
    assert_eq!(
        check(&s, &entry(OWNER, 10, Action::Invite(ann))),
        Err(Refused::HasAccount)
    );
    // the owner's account stays an admin throughout
    assert!(s.accounts[0].admin);
}

#[test]
fn organisations_take_names_from_the_same_space() {
    let owner = key(1);
    let mut s = new_names(owner);
    let acme = key(200);
    apply(&mut s, &entry(owner, 1, Action::Claim(name("david")))).unwrap();
    // a name held by a person is refused, and so is a key already in the log
    assert_eq!(
        apply(&mut s, &entry(owner, 2, Action::Found(name("david"), acme))),
        Err(Refused::NameHeld)
    );
    assert_eq!(
        apply(&mut s, &entry(owner, 2, Action::Found(name("acme"), owner))),
        Err(Refused::KeyInUse)
    );
    apply(&mut s, &entry(owner, 2, Action::Found(name("acme"), acme))).unwrap();
    let i = s.accounts.iter().position(|a| a.key == acme).unwrap();
    assert_eq!(s.accounts[i].kind, Kind::Organisation(owner));
    // an organisation is no member: it signs nothing, is never made an admin
    assert!(!is_member(&s, &acme));
    assert!(!is_admin(&s, &acme));
    assert_eq!(
        apply(&mut s, &entry(acme, 1, Action::Heartbeat)),
        Err(Refused::NoAccount)
    );
    assert_eq!(
        apply(&mut s, &entry(acme, 1, Action::Rename(name("acme2")))),
        Err(Refused::NoAccount)
    );
    assert_eq!(
        apply(&mut s, &entry(owner, 3, Action::ProposeAdmin(acme))),
        Err(Refused::NoAccount)
    );
    assert_eq!(
        apply(
            &mut s,
            &entry(acme, 1, Action::Found(name("acme3"), key(201)))
        ),
        Err(Refused::NoAccount)
    );
    // nobody claims its name
    apply(&mut s, &entry(owner, 3, Action::Invite(key(2)))).unwrap();
    assert_eq!(
        apply(&mut s, &entry(key(2), 1, Action::Claim(name("acme")))),
        Err(Refused::NameHeld)
    );
    // a bad name is refused before anything else
    assert_eq!(
        admit(
            &s,
            &entry(
                owner,
                4,
                Action::Found(Name::stored(b"admin2").unwrap(), key(202))
            )
        )
        .err(),
        Some(Refused::BadName)
    );
    // at most MAX_FOUNDED each
    for i in 0..(MAX_FOUNDED as u8 - 1) {
        apply(
            &mut s,
            &entry(
                owner,
                4 + i as u64,
                Action::Found(name(&format!("org-{i}")), key(210 + i)),
            ),
        )
        .unwrap();
    }
    assert_eq!(
        apply(
            &mut s,
            &entry(owner, 20, Action::Found(name("one-more"), key(250)))
        ),
        Err(Refused::TooManyFounded)
    );
}

// Guests (docs/design/games.md, Guests): a member's invite is enough, the
// name comes from the members' namespace, and the account stays until the
// guest closes it or an admin removes it
#[test]
fn guests_take_usernames_from_the_same_space() {
    let (david, ann, sam, link, cat) = (key(1), key(2), key(3), key(4), key(5));
    let mut s = new_names(david);
    apply(&mut s, &entry(david, 1, Action::Claim(name("david")))).unwrap();
    apply(&mut s, &entry(david, 2, Action::Invite(ann))).unwrap();
    apply(&mut s, &entry(ann, 1, Action::Claim(name("ann")))).unwrap();
    // ann, a member and no admin, invites a guest herself
    assert!(!is_admin(&s, &ann));
    apply(&mut s, &entry_at(ann, 2, Action::InviteGuest(sam), 10)).unwrap();
    // nobody else may: not the guest-to-be, not a key nobody invited
    assert_eq!(apply(&mut s, &entry_at(link, 1, Action::InviteGuest(key(9)), 10)), Err(Refused::NoAccount));
    // a key in the log is never invited again
    assert_eq!(apply(&mut s, &entry_at(ann, 3, Action::InviteGuest(sam), 10)), Err(Refused::KeyInUse));
    assert_eq!(apply(&mut s, &entry_at(ann, 3, Action::InviteGuest(david), 10)), Err(Refused::KeyInUse));
    // a name a member holds is refused to the guest
    assert_eq!(apply(&mut s, &entry_at(sam, 1, Action::Claim(name("ann")), 11)), Err(Refused::NameHeld));
    // the guest takes a username of its own
    apply(&mut s, &entry_at(sam, 1, Action::Claim(name("sam")), 11)).unwrap();
    let i = holder(&s.accounts, b"sam").unwrap();
    assert_eq!(s.accounts[i].key, sam);
    assert_eq!(s.accounts[i].kind, Kind::Guest(ann));
    assert!(is_guest(&s, &sam) && !is_member(&s, &sam) && !is_admin(&s, &sam));
    // and a member cannot take it after, by claim, rename or founding
    apply(&mut s, &entry_at(david, 3, Action::Invite(cat), 12)).unwrap();
    assert_eq!(apply(&mut s, &entry_at(cat, 1, Action::Claim(name("sam")), 12)), Err(Refused::NameHeld));
    assert_eq!(apply(&mut s, &entry_at(ann, 3, Action::Rename(name("sam")), 12)), Err(Refused::NameHeld));
    assert_eq!(apply(&mut s, &entry_at(ann, 3, Action::Found(name("sam"), key(200)), 12)), Err(Refused::NameHeld));
    // a guest invites nobody, asks for nobody, founds nothing
    assert_eq!(apply(&mut s, &entry_at(sam, 2, Action::InviteGuest(key(9)), 12)), Err(Refused::NoAccount));
    assert_eq!(apply(&mut s, &entry_at(sam, 2, Action::RequestInvite(key(9)), 12)), Err(Refused::NoAccount));
    assert_eq!(apply(&mut s, &entry_at(sam, 2, Action::Found(name("sams"), key(201)), 12)), Err(Refused::NoAccount));
    // no auto-close: years on, reaching nothing, the guest and its name stay
    let years = 12 + 10 * 365 * 24 * 60 * 60;
    apply(&mut s, &entry_at(david, 4, Action::Invite(key(6)), years)).unwrap();
    assert!(is_guest(&s, &sam));
    assert_eq!(holder(&s.accounts, b"sam"), Some(i));
    // the guest renames like anyone, its old name kept
    apply(&mut s, &entry_at(sam, 2, Action::Rename(name("sam-g")), years)).unwrap();
    assert_eq!(holder(&s.accounts, b"sam"), Some(i));
    // only a guest closes its own account; its names stay held
    assert_eq!(apply(&mut s, &entry_at(ann, 4, Action::Close, years)), Err(Refused::NotAGuest));
    apply(&mut s, &entry_at(sam, 3, Action::Close, years)).unwrap();
    assert!(!is_guest(&s, &sam));
    assert_eq!(apply(&mut s, &entry_at(sam, 4, Action::Rename(name("sam-h")), years + RENAME_GAP)), Err(Refused::Removed));
    assert_eq!(apply(&mut s, &entry_at(key(6), 1, Action::Claim(name("sam")), years)), Err(Refused::NameHeld));
}

#[test]
fn guest_invites_lapse_are_capped_and_an_admin_removes_guests() {
    let (david, ann) = (key(1), key(2));
    let mut s = new_names(david);
    apply(&mut s, &entry(david, 1, Action::Claim(name("david")))).unwrap();
    apply(&mut s, &entry(david, 2, Action::Invite(ann))).unwrap();
    apply(&mut s, &entry(ann, 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut s, &entry_at(ann, 2, Action::InviteGuest(key(10)), 100)).unwrap();
    // a link lapses after its life
    assert_eq!(
        apply(&mut s, &entry_at(key(10), 1, Action::Claim(name("late")), 100 + GUEST_INVITE_LIFE)),
        Err(Refused::Expired)
    );
    // at most MAX_GUESTS guests and open invites at once; lapsed invites no longer count
    let t = 100 + GUEST_INVITE_LIFE;
    for i in 0..MAX_GUESTS as u8 {
        apply(&mut s, &entry_at(ann, 3 + i as u64, Action::InviteGuest(key(20 + i)), t)).unwrap();
    }
    let seq = 3 + MAX_GUESTS as u64;
    assert_eq!(
        apply(&mut s, &entry_at(ann, seq, Action::InviteGuest(key(99)), t)),
        Err(Refused::TooManyGuests)
    );
    // an admin cancels an open guest invite like any other
    apply(&mut s, &entry_at(david, 3, Action::CancelInvite(key(20)), t)).unwrap();
    assert_eq!(apply(&mut s, &entry_at(key(20), 1, Action::Claim(name("gone")), t)), Err(Refused::NotInvited));
    apply(&mut s, &entry_at(ann, seq, Action::InviteGuest(key(99)), t)).unwrap();
    // claimed guests count as invites did: still full
    for i in 1..MAX_GUESTS as u8 {
        apply(&mut s, &entry_at(key(20 + i), 1, Action::Claim(name(&format!("g{i}"))), t)).unwrap();
    }
    assert_eq!(guests_of(&s, &ann), MAX_GUESTS - 1);
    assert_eq!(
        apply(&mut s, &entry_at(ann, seq + 1, Action::InviteGuest(key(120)), t)),
        Err(Refused::TooManyGuests)
    );
    // a guest gone frees no place within the window, and never its name
    apply(&mut s, &entry_at(key(21), 2, Action::Close, t)).unwrap();
    assert_eq!(
        apply(&mut s, &entry_at(ann, seq + 1, Action::InviteGuest(key(120)), t)),
        Err(Refused::TooManyGuests)
    );
    let later = t + GUEST_WINDOW;
    apply(&mut s, &entry_at(ann, seq + 1, Action::InviteGuest(key(120)), later)).unwrap();
    assert_eq!(apply(&mut s, &entry_at(key(120), 1, Action::Claim(name("g1")), later)), Err(Refused::NameHeld));
    // an admin removes a guest; its name stays held
    apply(&mut s, &entry_at(david, 4, Action::Remove(key(22)), later)).unwrap();
    assert!(!is_guest(&s, &key(22)));
    assert!(holder(&s.accounts, b"g2").is_some());
}

#[test]
fn a_removed_members_guest_invites_go_with_them() {
    let (david, ann) = (key(1), key(2));
    let mut s = new_names(david);
    apply(&mut s, &entry(david, 1, Action::Claim(name("david")))).unwrap();
    apply(&mut s, &entry(david, 2, Action::Invite(ann))).unwrap();
    apply(&mut s, &entry(ann, 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut s, &entry(ann, 2, Action::InviteGuest(key(10)))).unwrap();
    apply(&mut s, &entry(ann, 3, Action::InviteGuest(key(11)))).unwrap();
    apply(&mut s, &entry(key(11), 1, Action::Claim(name("sam")))).unwrap();
    apply(&mut s, &entry(david, 3, Action::Remove(ann))).unwrap();
    // the open link claims nothing, as a guest or as a member
    assert_eq!(apply(&mut s, &entry(key(10), 1, Action::Claim(name("late")))), Err(Refused::NotInvited));
    assert!(s.guest_invites.is_empty() && !s.invited.contains(&key(10)));
    // a guest already in stays: an admin removes it if need be
    assert!(is_guest(&s, &key(11)));
}

// Churn squats nothing: closing a guest frees no place within GUEST_WINDOW
#[test]
fn closed_guests_count_for_a_month() {
    let (david, ann) = (key(1), key(2));
    let mut s = new_names(david);
    apply(&mut s, &entry(david, 1, Action::Claim(name("david")))).unwrap();
    apply(&mut s, &entry(david, 2, Action::Invite(ann))).unwrap();
    apply(&mut s, &entry(ann, 1, Action::Claim(name("ann")))).unwrap();
    let t = 100;
    let mut seq = 2;
    for i in 0..MAX_GUESTS as u8 {
        apply(&mut s, &entry_at(ann, seq, Action::InviteGuest(key(30 + i)), t)).unwrap();
        seq += 1;
        apply(&mut s, &entry_at(key(30 + i), 1, Action::Claim(name(&format!("c{i}"))), t)).unwrap();
        apply(&mut s, &entry_at(key(30 + i), 2, Action::Close, t)).unwrap();
    }
    // none live, yet the month's guests are spent
    assert_eq!(guests_of(&s, &ann), 0);
    assert_eq!(recent_guests(&s, &ann, t), MAX_GUESTS);
    assert_eq!(
        apply(&mut s, &entry_at(ann, seq, Action::InviteGuest(key(99)), t + GUEST_WINDOW - 1)),
        Err(Refused::TooManyGuests)
    );
    // a month on, the window has passed
    apply(&mut s, &entry_at(ann, seq, Action::InviteGuest(key(99)), t + GUEST_WINDOW)).unwrap();
}
