// The edges of the pure rules: each boundary and each arm the other tests
// pass by (found by mutation testing).
use commonty_accounts_core::access::{act, belongs, new_access, rung_level, level, keys_for, Grant, Kind as AccessKind, Op, Refused, Rung, Service, Where, Who, Made, MADE_WINDOW, MAX_MADE, TEAM_NAME};
use commonty_accounts_core::admission::{ban, participating, transition, Change as Lifecycle, Lifecycle as State};
use commonty_accounts_core::content::{advance, monotone, Head, Operation, Refused as Content};
use commonty_accounts_core::guess::{self, lock_for, LOCK_SECS, MAX_LOCK_SECS};
use commonty_accounts_core::hold::{hold_of, release, Hold};
use commonty_accounts_core::log::{apply, check, fresh, key_in_log, new_names, open_requests, Action, Entry, Key, Names, Refused as Log, GUEST_INVITE_LIFE, HEARTBEAT_GAP, RENAME_GAP};
use commonty_accounts_core::org::{may_assign, succeed, Member, Org, Role, ACTIVE_FOR};
use commonty_accounts_core::policy::EXPORT_SECONDS;
use commonty_accounts_core::signin;
use commonty_accounts_core::usage;
use commonty_accounts_core::username::{same_name, valid, Name};
use proptest::prelude::*;

fn key(i: u8) -> Key {
    [i; 32]
}

fn name(s: &str) -> Name {
    Name::new(s.as_bytes()).unwrap()
}

#[test]
fn a_fleet_participants_lifecycle_is_the_owners_and_a_ban_is_final() {
    use State::{Active, Paused, Retired, Revoked};
    for old in [Active, Paused, Retired, Revoked] {
        for change in [Lifecycle::Pause, Lifecycle::Retire, Lifecycle::Resume] {
            let next = match (old, change) {
                (Active, Lifecycle::Pause) => Some(Paused),
                (Active | Paused, Lifecycle::Retire) => Some(Retired),
                (Paused, Lifecycle::Resume) => Some(Active),
                _ => None,
            };
            assert_eq!(transition(old, change, true), next, "{old:?} {change:?}");
            assert_eq!(transition(old, change, false), None);
        }
        assert_eq!(participating(old), old == Active);
        assert_eq!(ban(old, false), old);
        assert_eq!(ban(old, true), if old == Retired { Retired } else { Revoked });
    }
}

#[test]
fn guesses_lock_after_the_free_ones_for_an_hour_doubling_to_a_week() {
    assert_eq!((LOCK_SECS, MAX_LOCK_SECS), (3600, 604_800));
    assert_eq!([4, 5, 6, 7, 100].map(lock_for), [0, 3600, 7200, 14_400, 604_800]);
    let all = [guess::fresh(&key(1)), guess::fresh(&key(2))];
    assert_eq!(guess::find(&all, &key(1)), Some(0));
    assert_eq!(guess::find(&all, &key(2)), Some(1));
    assert_eq!(guess::find(&all, &key(3)), None);
}

#[test]
fn a_hold_is_the_invites_own_and_live_and_releasing_it_keeps_the_others() {
    let hold = |i: u8, until: u64| Hold { name: name("ann"), invite: key(i), until };
    let holds = [hold(1, 10), hold(2, 100), hold(3, 100)];
    assert_eq!(hold_of(&holds, &key(1), 50), None, "expired");
    assert_eq!(hold_of(&holds, &key(2), 50), Some(1));
    let left = release(&holds, &key(2), 50);
    assert_eq!(left.iter().map(|h| h.invite).collect::<Vec<_>>(), [key(3)]);
}

#[test]
fn nobody_raises_their_own_role_and_keeping_it_is_no_raise() {
    assert!(may_assign(Role::Admin, Role::Admin, Role::Admin, true));
    assert!(may_assign(Role::Admin, Role::Admin, Role::Member, true));
    assert!(!may_assign(Role::Admin, Role::Member, Role::Admin, true));
}

#[test]
fn succession_raises_only_the_heir_and_retires_only_inactive_owners() {
    assert_eq!(ACTIVE_FOR, 31_536_000);
    let m = |i: u8, role, since| Member { key: key(i), role, since };
    let members = vec![m(1, Role::Owner, 1), m(2, Role::Admin, 2), m(3, Role::Admin, 3), m(4, Role::Guest, 4), m(5, Role::Member, 5)];
    let mut o = Org { members, epoch: 0, settings: commonty_accounts_core::org::work() };
    let now = 2 * ACTIVE_FOR;
    // only the second admin is still about
    assert_eq!(succeed(&mut o, &[0, 0, now, 0, 0], now), Ok(2));
    let after: Vec<(Role, u64)> = o.members.iter().map(|m| (m.role, m.since)).collect();
    assert_eq!(after, [(Role::Member, now), (Role::Admin, 2), (Role::Owner, now), (Role::Guest, 4), (Role::Member, 5)]);
}

#[test]
fn the_times_the_rules_wait() {
    assert_eq!(EXPORT_SECONDS, 30 * 86_400);
    assert_eq!(RENAME_GAP, 30 * 86_400);
    assert_eq!(HEARTBEAT_GAP, 86_400);
    assert_eq!(GUEST_INVITE_LIFE, 7 * 86_400);
    assert_eq!(MADE_WINDOW, 86_400);
    assert_eq!(signin::SECOND, 14 * 86_400);
    assert_eq!(signin::ROTATION_MOST, 2 * 86_400);
    assert_eq!((usage::release(10, 3), usage::release(3, 10), usage::release(3, 3)), (7, 0, 0));
}

#[test]
fn names_that_pass_for_another_are_refused_and_a_hyphen_is_no_fault() {
    for ok in ["a-b", "ann-marie", "x-1-y"] {
        assert!(valid(ok.as_bytes()), "{ok}");
    }
    for bad in ["a--b", "s3curity", "5ecur1ty", "0fficial"] {
        assert!(!valid(bad.as_bytes()), "{bad}");
    }
    assert!(same_name(&name("ann"), &name("ann")));
    assert!(!same_name(&name("ann"), &name("bob")));
}

fn say(s: &mut Names, signer: u8, seq: u64, action: Action) {
    apply(s, &Entry { signer: key(signer), seq, action, at: 0 }).unwrap();
}

// the owner 0, and members 1 and 2
fn three() -> Names {
    let mut s = new_names(key(0));
    say(&mut s, 0, 1, Action::Claim(name("david")));
    for (i, n) in [(1u8, "ann"), (2, "bob")] {
        say(&mut s, 0, 1 + i as u64, Action::Invite(key(i)));
        say(&mut s, i, 1, Action::Claim(name(n)));
    }
    s
}

#[test]
fn each_members_requests_and_guest_invites_are_their_own() {
    let mut s = three();
    say(&mut s, 1, 2, Action::RequestInvite(key(10)));
    say(&mut s, 2, 2, Action::RequestInvite(key(11)));
    say(&mut s, 2, 3, Action::RequestInvite(key(12)));
    assert_eq!((open_requests(&s.requests, &key(1)), open_requests(&s.requests, &key(2))), (1, 2));
    say(&mut s, 1, 3, Action::InviteGuest(key(20)));
    say(&mut s, 2, 4, Action::InviteGuest(key(21)));
    // ann is removed: her guest's link goes, bob's and the members' stay
    say(&mut s, 0, 4, Action::Invite(key(30)));
    say(&mut s, 0, 5, Action::Remove(key(1)));
    assert_eq!(s.invited, [key(1), key(2), key(21), key(30)]);
    assert_eq!(s.guest_invites.iter().map(|g| g.key).collect::<Vec<_>>(), [key(21)]);
}

#[test]
fn a_key_named_anywhere_in_the_log_is_in_use() {
    let mut s = three();
    say(&mut s, 1, 2, Action::RequestInvite(key(10)));
    say(&mut s, 0, 4, Action::Invite(key(11)));
    say(&mut s, 0, 5, Action::ProposeAdmin(key(2)));
    for k in [0, 1, 2, 10, 11] {
        assert!(key_in_log(&s, &key(k)), "{k}");
    }
    assert!(!key_in_log(&s, &key(99)));
    let guest = |k| Entry { signer: key(1), seq: 9, action: Action::InviteGuest(key(k)), at: 0 };
    for k in [2, 10, 11] {
        assert_eq!(check(&s, &guest(k)), Err(Log::KeyInUse), "{k}");
    }
    let rename = Entry { signer: key(1), seq: 9, action: Action::Rename(Name::stored(b"s3curity").unwrap()), at: 0 };
    assert_eq!(fresh(&rename), Err(Log::BadName));
}

fn run(a: &mut commonty_accounts_core::access::Access, actor: u8, op: Op) -> Result<(), Refused> {
    act(a, &key(actor), &op, 0, &[])
}

fn grant(who: Who, rung: Rung, at: Where) -> Op {
    Op::Grant(Grant { who, rung, at })
}

// an owner 1, a member 3, and a team 0 holding 5
fn space() -> commonty_accounts_core::access::Access {
    let mut a = new_access(key(1), AccessKind::Work, 0);
    run(&mut a, 1, Op::Add(key(3), Role::Member)).unwrap();
    run(&mut a, 1, Op::AddTeam(b"t".to_vec())).unwrap();
    run(&mut a, 1, Op::Join(0, key(5))).unwrap();
    a
}

proptest! {
    // the person's own grants and their team's, on things of any service in
    // any order: each is reached at the highest of them, and no other thing
    #[test]
    fn a_thing_is_reached_at_the_highest_grant_on_it(
        grants in prop::collection::vec((0usize..4, 0u8..4, 0u8..4, any::<bool>(), 0usize..3), 1..40)
    ) {
        let services = [Service::Files, Service::Git, Service::Photos, Service::Movies];
        let rungs = [Rung::Read, Rung::Comment, Rung::Write];
        let id = |first: u8, last: u8| {
            let mut t = [7; 32];
            t[0] = first;
            t[31] = last;
            t
        };
        let mut a = space();
        for &(s, first, last, team, r) in &grants {
            let who = if team { Who::Team(0) } else { Who::Person(key(5)) };
            run(&mut a, 1, grant(who, rungs[r], Where::Thing(services[s], id(first, last)))).unwrap();
        }
        for (s, service) in services.into_iter().enumerate() {
            for first in 0..4 {
                for last in 0..4 {
                    // a later grant to the same one at the same place replaces
                    let held = |team: bool| grants.iter().rev()
                        .find(|g| (g.0, g.1, g.2, g.3) == (s, first, last, team))
                        .map_or(0, |g| level(rungs[g.4]));
                    let at = Where::Thing(service, id(first, last));
                    prop_assert_eq!(rung_level(&a, &key(5), &at), held(true).max(held(false)));
                }
            }
        }
    }
}

#[test]
fn a_manager_changes_a_grant_at_its_own_rung() {
    let mut a = space();
    let git = Where::Service(Service::Git);
    run(&mut a, 1, grant(Who::Person(key(6)), Rung::Manage, git)).unwrap();
    run(&mut a, 1, grant(Who::Person(key(8)), Rung::Manage, git)).unwrap();
    run(&mut a, 6, grant(Who::Person(key(8)), Rung::Read, git)).unwrap();
    assert_eq!(rung_level(&a, &key(8), &git), level(Rung::Read));
}

#[test]
fn leaving_takes_the_leavers_own_thing_keys_away() {
    let mut a = space();
    let album = Where::Thing(Service::Photos, [4; 32]);
    run(&mut a, 1, grant(Who::Person(key(6)), Rung::Read, album)).unwrap();
    assert!(a.keys.iter().any(|k| k.at == album));
    run(&mut a, 6, Op::Leave).unwrap();
    assert!(!a.keys.iter().any(|k| k.at == album), "a set nobody is granted stays");
}

#[test]
fn a_join_refused_for_the_keys_it_needs_joins_nobody() {
    let mut a = space();
    run(&mut a, 1, Op::AddTeam(b"empty".to_vec())).unwrap();
    run(&mut a, 1, grant(Who::Team(1), Rung::Read, Where::Thing(Service::Files, [4; 32]))).unwrap();
    // the day's sets all made
    a.made = vec![Made { by: key(1), since: 0, sets: MAX_MADE }];
    assert_eq!(run(&mut a, 1, Op::Join(1, key(6))), Err(Refused::Full));
    assert!(!belongs(&a, &key(6)));
}

#[test]
fn teams_are_named_left_and_dropped_by_the_rules() {
    let mut a = space();
    assert!(belongs(&a, &key(5)), "a team's person belongs");
    assert!(!belongs(&a, &key(9)));
    assert_eq!(run(&mut a, 1, grant(Who::Team(7), Rung::Read, Where::Everything)), Err(Refused::NoSuchTeam));
    assert_eq!(run(&mut a, 1, Op::AddTeam(Vec::new())), Err(Refused::BadName));
    assert_eq!(run(&mut a, 1, Op::AddTeam(vec![b'a'; TEAM_NAME + 1])), Err(Refused::BadName));
    run(&mut a, 1, Op::AddTeam(vec![b'a'; TEAM_NAME])).unwrap();
    // a second grant to a team at one place changes the first
    run(&mut a, 1, grant(Who::Team(0), Rung::Read, Where::Service(Service::Git))).unwrap();
    run(&mut a, 1, grant(Who::Team(0), Rung::Write, Where::Service(Service::Git))).unwrap();
    assert_eq!(a.grants.len(), 1);
    assert_eq!(rung_level(&a, &key(5), &Where::Service(Service::Git)), level(Rung::Write));
    // another's leaving is the manager's to do; one's own is one's own
    run(&mut a, 1, Op::Join(0, key(3))).unwrap();
    assert_eq!(run(&mut a, 5, Op::Part(0, key(3))), Err(Refused::NotAllowed));
    assert_eq!(run(&mut a, 1, Op::Part(0, key(9))), Err(Refused::NotPerson));
    run(&mut a, 5, Op::Part(0, key(5))).unwrap();
    assert!(!belongs(&a, &key(5)));
    assert_eq!(run(&mut a, 9, Op::Succeed), Err(Refused::NotPerson));
}

#[test]
fn a_grantee_is_removed_only_by_one_who_could_take_each_grant_away() {
    let mut a = space();
    // 6 manages Git only; 7 has a grant there, 8 one at Files too, 9 is in the team
    run(&mut a, 1, grant(Who::Person(key(6)), Rung::Manage, Where::Service(Service::Git))).unwrap();
    for k in [7, 8, 9] {
        run(&mut a, 1, grant(Who::Person(key(k)), Rung::Read, Where::Service(Service::Git))).unwrap();
    }
    run(&mut a, 1, grant(Who::Person(key(8)), Rung::Read, Where::Service(Service::Files))).unwrap();
    run(&mut a, 1, Op::Join(0, key(9))).unwrap();
    assert_eq!(run(&mut a, 6, Op::Remove(key(8))), Err(Refused::NotAllowed));
    assert_eq!(run(&mut a, 6, Op::Remove(key(9))), Err(Refused::NotAllowed));
    run(&mut a, 6, Op::Remove(key(7))).unwrap();
    assert!(keys_for(&a, &key(7)).is_empty() && !belongs(&a, &key(7)));
    run(&mut a, 1, Op::Remove(key(9))).unwrap();
    assert!(!belongs(&a, &key(9)));
}

#[test]
fn a_head_is_taken_only_whole_and_seen_heads_never_go_back() {
    let a = new_access(key(1), AccessKind::Work, 0);
    let thing = [9; 32];
    let keys = commonty_accounts_core::access::keyset_of(&a, Service::Files, &thing);
    let first = Head { sequence: 0, ciphertext: [2; 32], blob_root: [4; 32], blob_bytes: 1, blob_count: 1, logical: [3; 32], protected: [0; 32],
        keyset: keys.at, epoch: keys.epoch, generation: 0, names: 4, access: 4, deleted: false };
    let take = |before: Option<Head>, previous: [u8; 32], next: Head, op| advance(&a, &key(1), Service::Files, &thing, before, &previous, &next, op);
    let create = |h| take(None, [0; 32], h, Operation::Edit);
    assert_eq!(create(first), Ok(()));
    // under another key set, or another epoch of the right one
    assert_eq!(create(Head { keyset: Where::Service(Service::Git), ..first }), Err(Content::Keyset));
    assert_eq!(create(Head { epoch: first.epoch + 1, ..first }), Err(Content::Keyset));
    for h in [Head { ciphertext: [0; 32], ..first }, Head { blob_root: [0; 32], ..first }, Head { blob_count: 0, ..first }] {
        assert_eq!(create(h), Err(Content::Changed));
    }
    assert_eq!(take(None, [1; 32], first, Operation::Edit), Err(Content::Stale));
    assert_eq!(create(Head { sequence: 1, ..first }), Err(Content::Stale));
    assert_eq!(take(None, [0; 32], first, Operation::Reseal), Err(Content::Changed));
    assert_eq!(create(Head { deleted: true, ..first }), Err(Content::Changed));
    let next = Head { sequence: 1, ciphertext: [5; 32], ..first };
    let after = |old: Head, n| take(Some(old), old.ciphertext, n, Operation::Edit);
    assert_eq!(after(first, next), Ok(()));
    for n in [Head { sequence: 2, ..next }, Head { names: 3, ..next }, Head { access: 3, ..next }] {
        assert_eq!(after(first, n), Err(Content::Stale));
    }
    assert_eq!(after(Head { deleted: true, ..first }, next), Err(Content::Stale));
    assert_eq!(after(first, Head { deleted: true, ..next }), Err(Content::Changed));
    assert!(monotone(&first, &next));
    for n in [Head { names: 3, ..next }, Head { access: 3, ..next }] {
        assert!(!monotone(&first, &n));
    }
    assert!(!monotone(&next, &first));
}
