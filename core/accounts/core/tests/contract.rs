//! What commonty-accounts-core promises: usernames are lowercase, plain and
//! never reserved; the names log gives a name to one account for good, only
//! to a key that signed for it, in order and never replayed; a removed member
//! speaks no more; the access ladder, sanctions, guesses and storage limits
//! hold as the design says.

use commonty_accounts_core::access::{self, new_access, Kind as AccessKind, Rung, Service, Where};
use commonty_accounts_core::admission;
use commonty_accounts_core::guess;
use commonty_accounts_core::log::*;
use commonty_accounts_core::policy::{self, Purpose, Status};
use commonty_accounts_core::usage;
use commonty_accounts_core::username::{valid, Name};

const OWNER: Key = [0; 32];

fn key(i: u8) -> Key {
    [i; 32]
}

fn name(s: &str) -> Name {
    Name::new(s.as_bytes()).unwrap()
}

fn e(signer: Key, seq: u64, action: Action, at: u64) -> Entry {
    Entry {
        signer,
        seq,
        action,
        at,
    }
}

// owner "david", then ann invited and claimed
fn fleet() -> Names {
    replay(
        OWNER,
        &[
            e(OWNER, 1, Action::Claim(name("david")), 0),
            e(OWNER, 2, Action::Invite(key(1)), 0),
            e(key(1), 1, Action::Claim(name("ann")), 0),
        ],
    )
    .unwrap()
}

#[test]
fn usernames_are_lowercase_plain_and_not_reserved() {
    for ok in ["ann", "a1", "ann-b", &"x".repeat(39)] {
        assert!(valid(ok.as_bytes()), "{ok}");
        assert!(Name::new(ok.as_bytes()).is_some());
    }
    for bad in ["", "a", "Ann", "-ann", "ann-", "a--b", "a.b", "a_b", "é", "admin", "c0mmonty", &"x".repeat(40)] {
        assert!(!valid(bad.as_bytes()), "{bad}");
        assert!(Name::new(bad.as_bytes()).is_none());
    }
}

#[test]
fn a_name_has_one_holder_and_old_names_stay_with_their_account() {
    let mut s = fleet();
    assert_eq!(holder(&s.accounts, b"ann"), Some(1));
    let bob = key(2);
    apply(&mut s, &e(OWNER, 3, Action::Invite(bob), 0)).unwrap();
    assert_eq!(apply(&mut s, &e(bob, 1, Action::Claim(name("ann")), 0)).unwrap_err(), Refused::NameHeld);
    apply(&mut s, &e(key(1), 2, Action::Rename(name("anna")), 0)).unwrap();
    assert_eq!(holder(&s.accounts, b"anna"), Some(1));
    assert_eq!(holder(&s.accounts, b"ann"), Some(1));
    assert_eq!(apply(&mut s, &e(bob, 1, Action::Claim(name("ann")), 0)).unwrap_err(), Refused::NameHeld);
}

#[test]
fn only_an_invited_key_claims_and_only_once() {
    let mut s = fleet();
    assert_eq!(apply(&mut s, &e(key(5), 1, Action::Claim(name("eve")), 0)).unwrap_err(), Refused::NotInvited);
    assert_eq!(apply(&mut s, &e(key(1), 2, Action::Claim(name("ann-2")), 0)).unwrap_err(), Refused::HasAccount);
    assert_eq!(apply(&mut s, &e(key(1), 3, Action::Invite(key(5)), 0)).unwrap_err(), Refused::NotAdmin);
}

#[test]
fn an_entry_is_never_replayed_and_log_time_never_goes_back() {
    let mut s = fleet();
    apply(&mut s, &e(OWNER, 3, Action::Invite(key(2)), 10)).unwrap();
    assert_eq!(apply(&mut s, &e(OWNER, 3, Action::Invite(key(3)), 10)).unwrap_err(), Refused::Replayed);
    assert_eq!(apply(&mut s, &e(OWNER, 4, Action::Invite(key(3)), 9)).unwrap_err(), Refused::Stale);
    assert_eq!(last_seq(&s.counters, &OWNER), 3);
}

#[test]
fn a_refused_entry_changes_nothing_and_replay_names_where_it_broke() {
    let mut s = fleet();
    let before = format!("{s:?}");
    assert!(apply(&mut s, &e(key(9), 1, Action::Claim(name("zed")), 0)).is_err());
    assert_eq!(format!("{s:?}"), before);
    let bad = [
        e(OWNER, 1, Action::Claim(name("david")), 0),
        e(key(9), 1, Action::Claim(name("zed")), 0),
    ];
    assert_eq!(replay(OWNER, &bad).unwrap_err(), (1, Refused::NotInvited));
}

#[test]
fn a_removed_member_speaks_no_more_and_keeps_its_names() {
    let mut s = fleet();
    assert!(is_member(&s, &key(1)));
    apply(&mut s, &e(OWNER, 3, Action::Remove(key(1)), 0)).unwrap();
    assert!(!is_member(&s, &key(1)));
    assert!(is_removed(&s, &key(1)));
    assert_eq!(account_of(&s.accounts, &key(1)), Some(1));
    assert_eq!(holder(&s.accounts, b"ann"), Some(1));
    assert!(apply(&mut s, &e(key(1), 2, Action::Rename(name("anna")), 0)).is_err());
    assert!(apply(&mut s, &e(OWNER, 4, Action::Invite(key(1)), 0)).is_err());
    assert!(apply(&mut s, &e(key(1), 3, Action::Remove(OWNER), 0)).is_err());
}

#[test]
fn the_founder_owns_everything_and_a_stranger_reaches_nothing() {
    let a = new_access(key(1), AccessKind::Work, 0);
    let thing = Where::Thing(Service::Git, [7; 32]);
    for at in [Where::Everything, Where::Service(Service::Files), thing] {
        assert!(access::allows(&a, &key(1), &at, Rung::Owner));
        assert!(!access::allows(&a, &key(2), &at, Rung::Read));
    }
    assert!(access::covers(&Where::Service(Service::Git), &thing));
    assert!(!access::covers(&thing, &Where::Service(Service::Git)));
}

#[test]
fn a_ban_keeps_sign_in_and_export_but_never_writes() {
    let p = policy::current(&[], &key(1));
    assert_eq!(p.status, Status::Active);
    let banned = policy::advance(p, 1, policy::Change::Ban { at: 100 }, true).unwrap();
    let dl = 100 + policy::EXPORT_SECONDS;
    assert_eq!(banned.status, Status::Export { since: 100, deadline: dl });
    assert!(policy::allows(banned.status, Purpose::CredentialMaintenance, dl + 1));
    assert!(policy::allows(banned.status, Purpose::ReadExisting, dl - 1));
    assert!(!policy::allows(banned.status, Purpose::ReadExisting, dl));
    assert!(!policy::allows(banned.status, Purpose::ContentWrite, 101));
    // exactly the next revision, by an admin, and a purge is final
    assert!(policy::advance(banned, 3, policy::Change::Purge { at: dl }, true).is_err());
    assert!(policy::advance(banned, 2, policy::Change::Purge { at: dl }, false).is_err());
    let purged = policy::advance(banned, 2, policy::Change::Purge { at: dl }, true).unwrap();
    assert!(policy::advance(purged, 3, policy::Change::Extend { deadline: dl * 2 }, true).is_err());
}

#[test]
fn a_ticket_is_fresh_only_inside_its_bounded_life() {
    assert!(admission::fresh(10, 20, 10, 10));
    assert!(!admission::fresh(10, 20, 20, 10));
    assert!(!admission::fresh(11, 20, 10, 10));
    assert!(!admission::fresh(10, 31, 15, 20));
    assert!(!admission::fresh(20, 10, 15, 100));
}

#[test]
fn passwords_lock_after_five_guesses() {
    let mut g = guess::fresh(&key(1));
    for _ in 0..guess::FREE_GUESSES - 1 {
        g = guess::guessed(&g, 0);
        assert!(guess::may_guess(&g, 0));
    }
    g = guess::guessed(&g, 0);
    assert!(!guess::may_guess(&g, guess::LOCK_SECS - 1));
    assert!(guess::may_guess(&g, guess::LOCK_SECS));
    assert_eq!(guess::lock_for(u64::MAX), guess::MAX_LOCK_SECS);
    assert_eq!(guess::finished(&g).spent, 0);
}

#[test]
fn usage_never_passes_the_limit_and_never_overflows() {
    assert_eq!(usage::charge(90, 100, 10), Some(100));
    assert_eq!(usage::charge(90, 100, 11), None);
    assert_eq!(usage::charge(u64::MAX, u64::MAX, 1), None);
    assert_eq!(usage::release(5, 10), 0);
    assert_eq!(usage::stored(10, 2, 1), Some(15));
    assert_eq!(usage::stored(1, 0, 1), None);
    assert_eq!(usage::stored(u64::MAX, 1, 1), None);
    assert_eq!(usage::limit(5, 9), 9);
}
