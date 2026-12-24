use commonty_accounts_core::guess::{self, FREE_GUESSES, LOCK_SECS, MAX_LOCK_SECS};
use commonty_accounts_core::hold::{self, check_hold, place, Hold, HoldRefused, HOLD_SECS};
use commonty_accounts_core::log::{apply as log_apply, is_member, new_names, Action, Entry, Key, Names};
use commonty_accounts_core::signin::{
    self, apply, check_entry, new_sign_in, reminder, speaker_ok, Change, SignIn, SignInRefused,
    Step, Way, DEVICE, PASSWORD, SECURITY_KEY,
};
use commonty_accounts_core::username::Name;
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
        at: 0,
    }
}

// the owner's account (the fleet's key claimed first here), and its invites for keys 1..=n
fn invited(n: u8) -> Names {
    let mut s = new_names(OWNER);
    log_apply(&mut s, &entry(OWNER, 1, Action::Claim(name("david")))).unwrap();
    for i in 1..=n {
        log_apply(&mut s, &entry(OWNER, 1 + i as u64, Action::Invite(key(i)))).unwrap();
    }
    s
}

#[test]
fn a_hold_keeps_the_name_from_everyone_else_for_thirty_minutes() {
    let s = invited(2);
    let holds = place(&s, &[], &key(1), &name("ann"), 100).unwrap();
    assert_eq!(holds[0].until, 100 + HOLD_SECS);
    assert_eq!(
        check_hold(&s, &holds, &key(2), &name("ann"), 100 + HOLD_SECS - 1),
        Err(HoldRefused::HeldByOther)
    );
    assert!(!hold::may_claim(&holds, &key(2), b"ann", 100 + HOLD_SECS - 1));
    assert!(hold::may_claim(&holds, &key(1), b"ann", 100));
    // over at thirty minutes
    assert!(hold::may_claim(&holds, &key(2), b"ann", 100 + HOLD_SECS));
    let later = place(&s, &holds, &key(2), &name("ann"), 100 + HOLD_SECS).unwrap();
    assert_eq!(later.len(), 1);
    assert_eq!(later[0].invite, key(2));
}

#[test]
fn one_invite_holds_one_name_and_holding_again_does_not_extend() {
    let s = invited(2);
    let h = place(&s, &[], &key(1), &name("ann"), 0).unwrap();
    let again = place(&s, &h, &key(1), &name("ann"), 600).unwrap();
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].until, HOLD_SECS);
    let other = place(&s, &again, &key(1), &name("anna"), 700).unwrap();
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].name.bytes(), b"anna");
    // the old name is free again at once
    assert!(place(&s, &other, &key(2), &name("ann"), 701).is_ok());
}

#[test]
fn only_invites_hold_and_never_a_taken_name() {
    let mut s = invited(1);
    assert_eq!(
        check_hold(&s, &[], &key(9), &name("ann"), 0),
        Err(HoldRefused::NotInvited)
    );
    assert_eq!(
        check_hold(&s, &[], &key(1), &name("david"), 0),
        Err(HoldRefused::NameHeld)
    );
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    assert_eq!(
        check_hold(&s, &[], &key(1), &name("bob"), 0),
        Err(HoldRefused::HasAccount)
    );
    assert_eq!(
        place(&invited(1), &[], &key(1), &name("ann"), u64::MAX - 5).unwrap_err(),
        HoldRefused::Clock
    );
}

#[derive(Debug, Clone)]
enum Op {
    Hold(u8, u8, u64),
    Claim(u8, u8, u64),
}

fn names() -> [&'static str; 3] {
    ["ann", "bob", "cat"]
}

proptest! {
    // Whatever invites do in whatever order: no claim gets a name another
    // invite holds live, and no hold ever lasts past 30 minutes from when it
    // was placed.
    #[test]
    fn holds_are_exclusive_and_short(ops in prop::collection::vec(
        prop_oneof![
            (1u8..4, 0u8..3, 0u64..200).prop_map(|(i, n, d)| Op::Hold(i, n, d)),
            (1u8..4, 0u8..3, 0u64..200).prop_map(|(i, n, d)| Op::Claim(i, n, d)),
        ], 1..40)) {
        let mut s = invited(3);
        let mut holds: Vec<Hold> = vec![];
        let mut placed: Vec<(Key, Vec<u8>, u64)> = vec![];
        let mut now = 0u64;
        for op in ops {
            match op {
                Op::Hold(i, n, d) => {
                    now += d * 20;
                    let nm = name(names()[n as usize]);
                    if let Ok(h) = place(&s, &holds, &key(i), &nm, now) {
                        let was = hold::hold_of(&holds, &key(i), now)
                            .map(|j| holds[j].clone());
                        holds = h;
                        if !matches!(&was, Some(w) if w.name.bytes() == nm.bytes()) {
                            placed.push((key(i), nm.bytes().to_vec(), now));
                        }
                    }
                }
                Op::Claim(i, n, d) => {
                    now += d * 20;
                    let nm = names()[n as usize];
                    let other_live = holds.iter().any(|h| hold::live(h, now)
                        && h.name.bytes() == nm.as_bytes() && h.invite != key(i));
                    if hold::may_claim(&holds, &key(i), nm.as_bytes(), now) {
                        prop_assert!(!other_live);
                        let seq = 1;
                        if log_apply(&mut s, &entry(key(i), seq, Action::Claim(name(nm)))).is_ok() {
                            holds = hold::release(&holds, &key(i), now);
                        }
                    } else {
                        prop_assert!(other_live);
                    }
                }
            }
            for h in &holds {
                // each hold was placed at most 30 minutes before it ends
                let at = placed.iter().rev()
                    .find(|(k, n, _)| *k == h.invite && n.as_slice() == h.name.bytes())
                    .map(|p| p.2).unwrap();
                prop_assert_eq!(h.until, at + HOLD_SECS);
                prop_assert!(h.until <= now + HOLD_SECS);
            }
            // at most one live hold per name and per invite
            for (a, ha) in holds.iter().enumerate() {
                for hb in holds.iter().skip(a + 1) {
                    if hold::live(ha, now) && hold::live(hb, now) {
                        prop_assert!(ha.name.bytes() != hb.name.bytes());
                        prop_assert!(ha.invite != hb.invite);
                    }
                }
            }
        }
    }
}

// the owner's account (its own key is its root) with one device
fn owner_signed_in() -> (Names, SignIn) {
    let s = invited(2);
    let mut w = new_sign_in();
    apply(
        &mut w,
        &s,
        &Step {
            account: OWNER,
            by: OWNER,
            seq: 1,
            change: Change::Register(OWNER, Way { key: key(50), kind: DEVICE }),
            proven: true,
            at: 0,
        },
    )
    .unwrap();
    (s, w)
}

fn step(account: Key, by: Key, seq: u64, change: Change) -> Step {
    Step {
        account,
        by,
        seq,
        change,
        proven: true,
        at: 0,
    }
}

#[test]
fn an_invited_account_registers_once_and_then_its_invite_key_is_silent() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    let reg = step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }));
    apply(&mut w, &s, &reg).unwrap();
    assert_eq!(apply(&mut w, &s, &reg), Err(SignInRefused::Registered));
    assert!(!speaker_ok(&w, &s, &key(1), &key(1)), "the emailed invite key no longer speaks");
    assert!(speaker_ok(&w, &s, &key(1), &key(60)), "the recovery key does");
    assert!(speaker_ok(&w, &s, &key(1), &key(61)));
    assert!(reminder(&w, &key(1)));
    // a password is not a second way in
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: PASSWORD }))).unwrap();
    assert!(reminder(&w, &key(1)));
    apply(&mut w, &s, &step(key(1), key(61), 3, Change::Add(Way { key: key(63), kind: SECURITY_KEY }))).unwrap();
    assert!(!reminder(&w, &key(1)));
}

// removed from the names log: nothing the account's ways or root sign is
// taken, no way is added or removed, its ways are dropped and stay taken
#[test]
fn a_removed_account_speaks_no_more() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: PASSWORD }))).unwrap();
    assert!(is_member(&s, &key(1)));
    log_apply(&mut s, &entry(OWNER, 20, Action::Remove(key(1)))).unwrap();
    assert!(!is_member(&s, &key(1)));
    signin::drop_ways(&mut w, &key(1));
    for by in [key(60), key(61), key(62), key(1)] {
        assert!(!speaker_ok(&w, &s, &key(1), &by));
        let hb = Entry { signer: key(1), seq: 9, action: Action::Heartbeat, at: 0 };
        assert_eq!(check_entry(&w, &s, &hb, &by), Err(SignInRefused::NotSpeaker));
    }
    assert_eq!(
        apply(&mut w, &s, &step(key(1), key(61), 3, Change::Add(Way { key: key(63), kind: DEVICE }))),
        Err(SignInRefused::Removed)
    );
    assert_eq!(apply(&mut w, &s, &step(key(1), key(60), 3, Change::Remove(key(61)))), Err(SignInRefused::Removed));
    let i = signin::find(&w, &key(1)).unwrap();
    assert!(w.accounts[i].ways.is_empty());
    // the dropped keys stay taken: none becomes anyone else's way
    for k in [61, 62] {
        assert!(signin::taken(&w, &key(k)));
    }
}

#[test]
fn a_removed_way_is_refused_for_good() {
    let (s, mut w) = owner_signed_in();
    apply(&mut w, &s, &step(OWNER, key(50), 2, Change::Add(Way { key: key(51), kind: DEVICE }))).unwrap();
    assert_eq!(
        apply(&mut w, &s, &step(OWNER, key(51), 3, Change::Remove(key(51)))),
        Err(SignInRefused::Itself)
    );
    // a vouched device removes another after a day
    apply(&mut w, &s, &step(OWNER, key(50), 3, Change::Remove(key(51)))).unwrap();
    assert!(still_listed(&w, &OWNER, &key(51)), "asked: a day to go");
    assert!(speaker_ok(&w, &s, &OWNER, &key(51)), "it still speaks meanwhile");
    apply(&mut w, &s, &at(step(OWNER, key(50), 4, Change::Remove(key(51))), signin::DAY)).unwrap();
    assert!(!still_listed(&w, &OWNER, &key(51)));
    assert_eq!(
        apply(&mut w, &s, &step(OWNER, key(51), 5, Change::Add(Way { key: key(52), kind: DEVICE }))),
        Err(SignInRefused::NotSpeaker)
    );
    assert_eq!(
        apply(&mut w, &s, &step(OWNER, key(50), 5, Change::Add(Way { key: key(51), kind: DEVICE }))),
        Err(SignInRefused::Taken),
        "never added back"
    );
    // replays
    assert_eq!(
        apply(&mut w, &s, &step(OWNER, key(50), 4, Change::Add(Way { key: key(53), kind: DEVICE }))),
        Err(SignInRefused::Replayed)
    );
    // a names-log entry signed by the removed device is refused
    let e = entry(OWNER, 20, Action::Heartbeat);
    assert_eq!(check_entry(&w, &s, &e, &key(51)), Err(SignInRefused::NotSpeaker));
    assert_eq!(check_entry(&w, &s, &e, &key(50)), Ok(()));
}

fn at(st: Step, t: u64) -> Step {
    Step { at: t, ..st }
}

// The recovery key replaced: only the root in force hands over, witnessed by
// a vouched way and co-signed by a key nobody uses; the old root speaks for
// nobody from then on and is never anyone's again; the account's storage
// name stays the first root.
#[test]
fn only_the_root_hands_over_and_the_old_root_speaks_no_more() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    // a device, the account's key or a stranger hands nothing over
    for by in [key(61), key(1), key(99)] {
        assert_eq!(apply(&mut w, &s, &step(key(1), by, 2, Change::Root(key(70), key(61)))), Err(SignInRefused::NotSpeaker));
    }
    // not without the co-signatures
    let mut unproven = step(key(1), key(60), 2, Change::Root(key(70), key(61)));
    unproven.proven = false;
    assert_eq!(apply(&mut w, &s, &unproven), Err(SignInRefused::NotProven));
    // never to a key in use or waiting: a way, another account's root or way, an invitee
    for k in [key(61), key(50), key(2), OWNER] {
        assert_eq!(apply(&mut w, &s, &step(key(1), key(60), 2, Change::Root(k, key(61)))), Err(SignInRefused::Taken));
    }
    apply(&mut w, &s, &step(key(1), key(60), 2, Change::Root(key(70), key(61)))).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    assert_eq!(w.accounts[i].root, key(70));
    assert_eq!(w.accounts[i].storage, key(60), "the storage name stays");
    assert!(!speaker_ok(&w, &s, &key(1), &key(60)), "the old root speaks no more");
    assert!(speaker_ok(&w, &s, &key(1), &key(70)));
    assert!(speaker_ok(&w, &s, &key(1), &key(61)), "the devices still do");
    assert_eq!(
        apply(&mut w, &s, &step(key(1), key(60), 2, Change::Add(Way { key: key(62), kind: DEVICE }))),
        Err(SignInRefused::NotSpeaker)
    );
    assert_eq!(apply(&mut w, &s, &step(key(1), key(60), 3, Change::Root(key(71), key(61)))), Err(SignInRefused::NotSpeaker));
    let hb = entry(key(1), 2, Action::Heartbeat);
    assert_eq!(check_entry(&w, &s, &hb, &key(60)), Err(SignInRefused::NotSpeaker));
    // replayed, it is refused: its signer is no longer the root
    assert_eq!(apply(&mut w, &s, &step(key(1), key(60), 2, Change::Root(key(70), key(61)))), Err(SignInRefused::NotSpeaker));
    // a step skipping ahead is refused: numbers go one by one
    assert_eq!(
        apply(&mut w, &s, &step(key(1), key(70), u64::MAX, Change::Add(Way { key: key(63), kind: DEVICE }))),
        Err(SignInRefused::Replayed)
    );
    assert!(signin::taken(&w, &key(60)));
    assert_eq!(
        apply(&mut w, &s, &step(key(1), key(70), 2, Change::Add(Way { key: key(60), kind: DEVICE }))),
        Err(SignInRefused::Taken)
    );
    assert_eq!(apply(&mut w, &s, &step(key(1), key(70), 3, Change::Root(key(60), key(61)))), Err(SignInRefused::Taken));
    apply(&mut w, &s, &step(key(1), key(70), 3, Change::Root(key(71), key(61)))).unwrap();
    assert!(!speaker_ok(&w, &s, &key(1), &key(70)));
}

// The old key alone: it adds a way of its own, which nobody vouched for; that
// way witnesses no hand-over while a vouched one is listed. Its removal of the
// owner's vouched device is only asked, and the device's next step cancels it.
#[test]
fn the_old_key_alone_hands_over_nothing_and_removes_no_vouched_way() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    assert_eq!(w.accounts[i].vouched, vec![key(61)]);
    // the thief's way, by the root: not vouched
    apply(&mut w, &s, &step(key(1), key(60), 2, Change::Add(Way { key: key(80), kind: DEVICE }))).unwrap();
    assert_eq!(w.accounts[i].vouched, vec![key(61)]);
    assert_eq!(apply(&mut w, &s, &step(key(1), key(60), 3, Change::Root(key(70), key(80)))), Err(SignInRefused::NotSpeaker));
    // the root asks to remove the owner's device: still listed, still speaks
    apply(&mut w, &s, &at(step(key(1), key(60), 3, Change::Remove(key(61))), 1000)).unwrap();
    assert!(speaker_ok(&w, &s, &key(1), &key(61)));
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(80), 4, Change::Remove(key(61))), 2000)), Err(SignInRefused::Waiting));
    // the owner's device contests: the asking is gone, and a new one starts over
    apply(&mut w, &s, &step(key(1), key(61), 4, Change::Contest)).unwrap();
    assert!(w.accounts[i].pending.is_empty());
    // a way the owner's device adds is vouched; it may remove the thief's at once
    apply(&mut w, &s, &step(key(1), key(61), 5, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    assert!(w.accounts[i].vouched.contains(&key(62)));
    apply(&mut w, &s, &step(key(1), key(62), 6, Change::Remove(key(80)))).unwrap();
    assert!(!speaker_ok(&w, &s, &key(1), &key(80)));
    // a stranger contests nothing
    assert_eq!(apply(&mut w, &s, &step(key(1), key(80), 7, Change::Contest)), Err(SignInRefused::NotSpeaker));
    // the root asks again: not contested now, and two weeks; the device asked
    // of adds and removes nothing meanwhile
    apply(&mut w, &s, &at(step(key(1), key(60), 7, Change::Remove(key(61))), 1000 + signin::WAIT)).unwrap();
    assert!(still_listed(&w, &key(1), &key(61)), "asked again, not removed");
    assert_eq!(apply(&mut w, &s, &step(key(1), key(61), 8, Change::Contest)), Err(SignInRefused::NotListed));
    assert_eq!(apply(&mut w, &s, &step(key(1), key(61), 8, Change::Remove(key(62)))), Err(SignInRefused::Waiting));
}

// The old root queues a removal of the owner's vouched device and adds a
// way of its own; the owner rotates (witnessed by that device): the queued
// removal never applies, and the old root's way is gone
#[test]
fn a_rotation_drops_what_the_old_root_queued_and_added() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    apply(&mut w, &s, &step(key(1), key(60), 2, Change::Add(Way { key: key(80), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(60), 3, Change::Remove(key(61))), 100)).unwrap();
    assert!(!w.accounts[i].pending.is_empty());
    apply(&mut w, &s, &step(key(1), key(60), 4, Change::Root(key(70), key(61)))).unwrap();
    assert!(w.accounts[i].pending.is_empty());
    assert!(!speaker_ok(&w, &s, &key(1), &key(80)), "the old root's way is gone");
    assert!(speaker_ok(&w, &s, &key(1), &key(61)), "the vouched device stays");
    assert!(signin::taken(&w, &key(80)));
    // a week later nothing applies: the removal is not asked any more
    assert!(speaker_ok(&w, &s, &key(1), &key(61)));
    apply(&mut w, &s, &at(step(key(1), key(70), 4, Change::Remove(key(61))), 100 + signin::WAIT)).unwrap();
    assert!(speaker_ok(&w, &s, &key(1), &key(61)), "asked anew by the new root, not done");
}

// Every device lost: the recovery key alone adds a new way and uses the
// account; it asks to remove the lost device and, a week of log time later
// with nobody contesting, removes it; with no vouched way left the new way
// witnesses the hand-over, which vouches for it.
#[test]
fn every_device_lost_the_recovery_key_waits_and_then_hands_over() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    // someone else with the old key adds a way of their own first
    apply(&mut w, &s, &step(key(1), key(60), 2, Change::Add(Way { key: key(81), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(60), 3, Change::Add(Way { key: key(90), kind: DEVICE }))).unwrap();
    assert!(speaker_ok(&w, &s, &key(1), &key(90)), "the new device signs in at once");
    apply(&mut w, &s, &at(step(key(1), key(60), 4, Change::Remove(key(61))), 5000)).unwrap();
    assert_eq!(
        apply(&mut w, &s, &at(step(key(1), key(60), 5, Change::Remove(key(61))), 5000 + signin::WAIT - 1)),
        Err(SignInRefused::Waiting)
    );
    apply(&mut w, &s, &at(step(key(1), key(60), 5, Change::Remove(key(61))), 5000 + signin::WAIT)).unwrap();
    assert!(!speaker_ok(&w, &s, &key(1), &key(61)));
    assert!(w.accounts[i].vouched.is_empty());
    apply(&mut w, &s, &step(key(1), key(60), 9, Change::Root(key(70), key(90)))).unwrap();
    // the hand-over vouches for its witness alone: the other way goes
    assert_eq!(w.accounts[i].vouched, vec![key(90)]);
    assert!(speaker_ok(&w, &s, &key(1), &key(90)));
    assert!(!speaker_ok(&w, &s, &key(1), &key(81)), "a way the old key alone added is dropped");
    assert!(!speaker_ok(&w, &s, &key(1), &key(60)));
}

// Records before the cut-over met the first rules: a number above the last,
// and the root removes a vouched way at once. They replay so; later ones
// meet today's rules
#[test]
fn records_before_the_cut_over_replay_under_the_first_rules() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    let add = step(key(1), key(61), 5, Change::Add(Way { key: key(62), kind: DEVICE }));
    let mut later = w.clone();
    assert_eq!(signin::apply_at(&mut later, &s, &add, signin::SIGNIN_CUTOVER), Err(SignInRefused::Replayed));
    signin::apply_at(&mut w, &s, &add, 1).unwrap();
    let remove = step(key(1), key(60), 9, Change::Remove(key(61)));
    let mut later = w.clone();
    signin::apply_at(&mut later, &s, &step(key(1), key(60), 6, Change::Remove(key(61))), signin::SIGNIN_CUTOVER).unwrap();
    assert!(speaker_ok(&later, &s, &key(1), &key(61)), "today: only asked");
    signin::apply_at(&mut w, &s, &remove, 2).unwrap();
    assert!(!speaker_ok(&w, &s, &key(1), &key(61)), "then: done at once");
    assert!(!w.accounts[i].vouched.contains(&key(61)));
}

// The old recovery key adds and removes keys of its own until its share of
// the cap is used up: the owner's vouched way still adds, and the rotation is
// never refused for room; after it the root's share starts again
#[test]
fn the_old_key_never_uses_up_the_owners_room_or_blocks_a_rotation() {
    use commonty_accounts_core::signin::MAX_KEYS;
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    let k = |n: u32| {
        let mut b = [9u8; 32];
        b[..4].copy_from_slice(&n.to_be_bytes());
        b
    };
    let mut seq = 2;
    let mut n = 0;
    loop {
        n += 1;
        if apply(&mut w, &s, &step(key(1), key(60), seq, Change::Add(Way { key: k(n), kind: DEVICE }))).is_err() {
            break;
        }
        seq += 1;
        apply(&mut w, &s, &step(key(1), key(60), seq, Change::Remove(k(n)))).unwrap();
        seq += 1;
    }
    assert_eq!(n as usize, MAX_KEYS + 1);
    assert_eq!(signin::MAX_ADDS, MAX_KEYS as u64);
    apply(&mut w, &s, &step(key(1), key(61), seq, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(60), 0, Change::Root(key(70), key(61)))).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    assert_eq!(w.accounts[i].root, key(70));
    assert_eq!(w.accounts[i].other_adds, 0);
}

#[test]
fn a_key_in_use_is_never_invited_or_claims() {
    let (s, w) = owner_signed_in();
    let e = entry(OWNER, 20, Action::Invite(key(50)));
    assert_eq!(check_entry(&w, &s, &e, &OWNER), Err(SignInRefused::Taken));
    let e = entry(key(50), 1, Action::Claim(name("zed")));
    assert_eq!(check_entry(&w, &s, &e, &key(50)), Err(SignInRefused::Taken));
}

proptest! {
    // Through any steps: every key speaks for at most one account, and a
    // removed key never speaks again.
    #[test]
    fn keys_speak_for_one_account_and_removed_ones_never(steps in prop::collection::vec(
        (0u8..3, 0u8..8, 0u8..3, 40u8..56), 1..60)) {
        let mut s = invited(2);
            log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
        log_apply(&mut s, &entry(key(2), 1, Action::Claim(name("bob")))).unwrap();
        let accounts = [OWNER, key(1), key(2)];
        let mut w = new_sign_in();
        let mut removed: Vec<(Key, Key)> = vec![];
        let mut seq = 1;
        for (a, by, what, k) in steps {
            let account = accounts[a as usize];
            let by = if by == 0 { account } else { key(40 + by) };
            seq += 1;
            let change = match what {
                0 => Change::Register(key(k), Way { key: key(k.wrapping_add(16)), kind: DEVICE }),
                1 => Change::Add(Way { key: key(k), kind: DEVICE }),
                _ => Change::Remove(key(k)),
            };
            if apply(&mut w, &s, &step(account, by, seq, change)).is_ok() {
                if let Change::Remove(k) = change {
                    removed.push((account, k));
                }
            }
            for k in 0..=255u8 {
                let n = accounts.iter().filter(|acc| {
                    signin::find(&w, acc).is_some() && speaker_ok(&w, &s, acc, &key(k))
                }).count();
                prop_assert!(n <= 1, "key {} speaks for {} accounts", k, n);
            }
            for (acc, k) in &removed {
                prop_assert!(!speaker_ok(&w, &s, acc, k));
            }
        }
    }
}

#[test]
fn guesses_lock_after_five_and_the_lock_doubles() {
    let mut g = guess::fresh(&key(1));
    let mut now = 0;
    for _ in 0..FREE_GUESSES - 1 {
        assert!(guess::may_guess(&g, now));
        g = guess::guessed(&g, now);
    }
    assert!(guess::may_guess(&g, now));
    g = guess::guessed(&g, now);
    assert!(!guess::may_guess(&g, now));
    assert!(!guess::may_guess(&g, LOCK_SECS - 1));
    now = LOCK_SECS;
    assert!(guess::may_guess(&g, now));
    g = guess::guessed(&g, now);
    assert_eq!(g.locked_until, now + 2 * LOCK_SECS);
    assert_eq!(guess::lock_for(1000), MAX_LOCK_SECS);
    assert!(guess::may_guess(&guess::finished(&g), now));
}

proptest! {
    // In any run, between two finished logins, at most FREE_GUESSES guesses
    // come before the first lock, and none while locked.
    #[test]
    fn no_guess_while_locked(gaps in prop::collection::vec(0u64..5000, 1..100)) {
        let mut g = guess::fresh(&key(1));
        let mut now = 0;
        let mut unlocked_run = 0;
        for d in gaps {
            now += d;
            if guess::may_guess(&g, now) {
                let before = g;
                g = guess::guessed(&g, now);
                if before.locked_until == 0 {
                    unlocked_run += 1;
                }
            }
            prop_assert!(unlocked_run <= FREE_GUESSES);
        }
    }
}

#[test]
fn an_added_key_must_cosign_and_never_be_someone_elses_to_be() {
    let (mut s, mut w) = owner_signed_in();
    let mut st = step(OWNER, key(50), 2, Change::Add(Way { key: key(51), kind: DEVICE }));
    st.proven = false;
    assert_eq!(apply(&mut w, &s, &st), Err(SignInRefused::NotProven));
    // invited (key 1, 2), the owner, and a key someone asked to invite are not squatted
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    log_apply(&mut s, &entry(key(1), 2, Action::RequestInvite(key(70)))).unwrap();
    for k in [key(2), OWNER, key(70), key(1)] {
        assert_eq!(
            apply(&mut w, &s, &step(OWNER, key(50), 2, Change::Add(Way { key: k, kind: DEVICE }))),
            Err(SignInRefused::Taken),
            "{k:?}"
        );
    }
    assert_eq!(
        apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(2), Way { key: key(80), kind: DEVICE }))),
        Err(SignInRefused::Taken)
    );
    let mut reg = step(key(1), key(1), 1, Change::Register(key(81), Way { key: key(80), kind: DEVICE }));
    reg.proven = false;
    assert_eq!(apply(&mut w, &s, &reg), Err(SignInRefused::NotProven));
}

#[test]
fn adding_stops_at_the_limit_and_removing_never_does() {
    use commonty_accounts_core::signin::{MAX_KEYS, MAX_WAYS};
    let (s, mut w) = owner_signed_in();
    let mut seq = 2;
    let mut next = 0u32;
    let k = |n: u32| {
        let mut b = [7u8; 32];
        b[..4].copy_from_slice(&n.to_be_bytes());
        b
    };
    loop {
        next += 1;
        let r = apply(&mut w, &s, &step(OWNER, key(50), seq, Change::Add(Way { key: k(next), kind: DEVICE })));
        if r.is_err() {
            assert_eq!(r, Err(SignInRefused::TooManyWays));
            break;
        }
        seq += 1;
        if w.accounts[0].ways.len() >= MAX_WAYS {
            // a vouched way revokes one: always allowed, after a day
            apply(&mut w, &s, &step(OWNER, key(50), seq, Change::Remove(k(next)))).unwrap();
            apply(&mut w, &s, &at(step(OWNER, key(50), seq + 1, Change::Remove(k(next))), signin::DAY)).unwrap();
            seq += 2;
        }
        assert!(next < 1000);
    }
    assert!(w.accounts[0].ways.len() + w.accounts[0].removed.len() >= MAX_KEYS);
    // still every listed way can be revoked, by the root or another way
    let listed: Vec<Key> = w.accounts[0].ways.iter().map(|x| x.key).filter(|x| *x != key(50)).collect();
    for x in listed {
        apply(&mut w, &s, &step(OWNER, key(50), seq, Change::Remove(x))).unwrap();
        seq += 1;
        if speaker_ok(&w, &s, &OWNER, &x) {
            apply(&mut w, &s, &at(step(OWNER, key(50), seq, Change::Remove(x)), signin::DAY)).unwrap();
            seq += 1;
        }
    }
    // the root removes the last vouched way: asked, then done a week later
    apply(&mut w, &s, &step(OWNER, OWNER, seq, Change::Remove(key(50)))).unwrap();
    assert!(speaker_ok(&w, &s, &OWNER, &key(50)));
    apply(&mut w, &s, &at(step(OWNER, OWNER, seq + 1, Change::Remove(key(50))), signin::WAIT)).unwrap();
    assert!(!speaker_ok(&w, &s, &OWNER, &key(50)));
}

proptest! {
    // From any state the steps reach, revoking a listed way by the root, or
    // by another listed way, with a fresh sequence number succeeds.
    #[test]
    fn a_revoke_always_succeeds(steps in prop::collection::vec((0u8..3, 0u8..4, 40u8..72), 0..80),
                                pick in 0usize..64, by_root in any::<bool>()) {
        let (s, mut w) = owner_signed_in();
        let mut seq = 1;
        for (what, by, k) in steps {
            seq += 1;
            let by = if by == 0 { OWNER } else { key(46 + by) };
            let change = match what {
                0 | 1 => Change::Add(Way { key: key(k), kind: DEVICE }),
                _ => Change::Remove(key(k)),
            };
            let by = if by == OWNER || speaker_ok(&w, &s, &OWNER, &by) { by } else { key(50) };
            let _ = apply(&mut w, &s, &step(OWNER, by, seq, change));
        }
        let ways = w.accounts[0].ways.clone();
        // the steps may have revoked every way: then there is none left to revoke
        if ways.is_empty() {
            return Ok(());
        }
        let target = ways[pick % ways.len()].key;
        // a way some removal is asked of removes nothing meanwhile: the root
        // revokes then
        let asked_of = |k: &Key| w.accounts[0].pending.iter().any(|p| p.key == *k);
        let by = if by_root { OWNER } else {
            match ways.iter().find(|x| x.key != target && !asked_of(&x.key)) { Some(x) => x.key, None => OWNER }
        };
        let last = w.accounts[0].last;
        // (the steps above ran at log time 0): taken now, or waiting on an
        // ask of the same one's
        let r = apply(&mut w, &s, &at(step(OWNER, by, last + 1, Change::Remove(target)), signin::WAIT));
        prop_assert!(r == Ok(()) || r == Err(SignInRefused::Waiting), "{:?}", r);
        // a vouched way: asked now. The recovery key calls off what bars the
        // one that asked, then that one completes it once the wait is over
        // (or the recovery key at once, for a vouched way's ask)
        if let Some(p) = signin::pending_of(&w.accounts[0].pending, &target) {
            let others: Vec<Key> = w.accounts[0].pending.iter().map(|q| q.key).filter(|k| *k != target).collect();
            for k in others {
                let last = w.accounts[0].last;
                prop_assert_eq!(apply(&mut w, &s, &step(OWNER, OWNER, last + 1, Change::Cancel(k))), Ok(()));
            }
            let last = w.accounts[0].last;
            let done = if !p.contestable && p.by != OWNER { OWNER } else { p.by };
            prop_assert_eq!(apply(&mut w, &s, &at(step(OWNER, done, last + 1, Change::Remove(target)), 3 * signin::WAIT)), Ok(()));
        }
        prop_assert!(!still_listed(&w, &OWNER, &target));
    }
}

// An account replaces its recovery key at most MAX_ROTATIONS times: each keeps
// what it drops among the removed, so the state stays bounded
#[test]
fn rotations_are_bounded() {
    use commonty_accounts_core::signin::MAX_ROTATIONS;
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    let k = |n: u64| {
        let mut b = [8u8; 32];
        b[..8].copy_from_slice(&n.to_be_bytes());
        b
    };
    let mut root = key(60);
    for n in 0..MAX_ROTATIONS {
        apply(&mut w, &s, &step(key(1), root, 0, Change::Root(k(n), key(61)))).unwrap();
        root = k(n);
    }
    assert_eq!(
        apply(&mut w, &s, &step(key(1), root, 0, Change::Root(k(999), key(61)))),
        Err(SignInRefused::TooManyRotations)
    );
}

// A passkey or password the owner's vouched device added stays at a rotation
// (it is not vouched, so it never witnesses one); one the root added goes
#[test]
fn a_rotation_keeps_the_ways_a_vouched_device_added() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: PASSWORD }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(60), 3, Change::Add(Way { key: key(63), kind: PASSWORD }))).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    assert!(!w.accounts[i].vouched.contains(&key(62)));
    // the password the device added does not witness
    assert_eq!(apply(&mut w, &s, &step(key(1), key(60), 0, Change::Root(key(70), key(62)))), Err(SignInRefused::NotSpeaker));
    apply(&mut w, &s, &step(key(1), key(60), 0, Change::Root(key(70), key(61)))).unwrap();
    assert!(speaker_ok(&w, &s, &key(1), &key(62)), "kept");
    assert!(!speaker_ok(&w, &s, &key(1), &key(63)), "the root's own goes");
}

// a rotation good until further ahead than ROTATION_MOST is refused: no step
// signed on a fast clock lands long after the owner gave it up
#[test]
fn a_rotation_is_good_for_a_bounded_time() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    let far = signin::ROTATION_MOST + 1;
    assert_eq!(apply(&mut w, &s, &step(key(1), key(60), far, Change::Root(key(70), key(61)))), Err(SignInRefused::Replayed));
    apply(&mut w, &s, &step(key(1), key(60), far - 1, Change::Root(key(70), key(61)))).unwrap();
}

// A record before the cut-over replays as it was taken, the bound on how far
// ahead a rotation is good not applied to it; after it, it is
#[test]
fn the_rotation_bound_does_not_touch_records_before_the_cut_over() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    let far = step(key(1), key(60), signin::ROTATION_MOST + 100, Change::Root(key(70), key(61)));
    let mut later = w.clone();
    assert_eq!(signin::apply_at(&mut later, &s, &far, signin::SIGNIN_CUTOVER), Err(SignInRefused::Replayed));
    signin::apply_at(&mut w, &s, &far, signin::SIGNIN_CUTOVER - 1).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    assert_eq!(w.accounts[i].root, key(70));
}

// David's rules for removing a vouched device (accounts.md, Losing things):
// a vouched device's removal of another waits a day; meanwhile the one it
// is asked of removes nothing and its contests leave the ask standing; the
// recovery key cancels it, or decides it at once
#[test]
fn a_vouched_device_removal_waits_a_day_and_the_recovery_key_decides() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    // the owner's second and third devices, approved by the first
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 3, Change::Add(Way { key: key(63), kind: DEVICE }))).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    // 63 is stolen; the owner revokes it from 61: a day to go
    apply(&mut w, &s, &at(step(key(1), key(61), 4, Change::Remove(key(63))), 100)).unwrap();
    assert!(still_listed(&w, &key(1), &key(63)));
    assert!(speaker_ok(&w, &s, &key(1), &key(63)), "it still speaks: no device silences another");
    // meanwhile the thief removes nothing of the owner's
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(63), 5, Change::Remove(key(62))), 200)), Err(SignInRefused::Waiting));
    // and its contest leaves the owner's ask standing (nothing it may cancel)
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(63), 5, Change::Contest), 200)), Err(SignInRefused::NotListed));
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(61), 5, Change::Remove(key(63))), 100 + signin::DAY - 1)), Err(SignInRefused::Waiting));
    // after the day the one that asked completes it, nobody else
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(62), 5, Change::Remove(key(63))), 100 + signin::DAY)), Err(SignInRefused::Waiting));
    apply(&mut w, &s, &at(step(key(1), key(61), 5, Change::Remove(key(63))), 100 + signin::DAY)).unwrap();
    assert!(!speaker_ok(&w, &s, &key(1), &key(63)));
    // a thief's device asking first: the recovery key cancels it
    apply(&mut w, &s, &step(key(1), key(61), 6, Change::Add(Way { key: key(64), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(64), 7, Change::Remove(key(62))), 1000)).unwrap();
    assert_eq!(apply(&mut w, &s, &step(key(1), key(62), 8, Change::Cancel(key(62)))), Err(SignInRefused::NotSpeaker), "only the recovery key cancels");
    apply(&mut w, &s, &step(key(1), key(60), 8, Change::Cancel(key(62)))).unwrap();
    assert!(w.accounts[i].pending.is_empty());
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(64), 9, Change::Remove(key(62))), 1000 + signin::DAY)), Ok(()), "asked anew");
    assert!(still_listed(&w, &key(1), &key(62)));
    // or decides it at once
    apply(&mut w, &s, &at(step(key(1), key(60), 10, Change::Remove(key(62))), 1000 + signin::DAY)).unwrap();
    assert!(!still_listed(&w, &key(1), &key(62)));
}

// The root's removal of a vouched device, contested, asked again: the second
// ask is not contested and completes after SECOND
#[test]
fn the_roots_second_ask_after_a_contest_waits_two_weeks_and_is_not_contested() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(60), 3, Change::Remove(key(62))), 100)).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(62), 4, Change::Contest), 200)).unwrap();
    let t = 200 + signin::ASK_EVERY;
    apply(&mut w, &s, &at(step(key(1), key(60), 5, Change::Remove(key(62))), t)).unwrap();
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(62), 6, Change::Contest), t + 1)), Err(SignInRefused::NotListed));
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(60), 6, Change::Remove(key(62))), t + signin::WAIT)), Err(SignInRefused::Waiting));
    apply(&mut w, &s, &at(step(key(1), key(60), 6, Change::Remove(key(62))), t + signin::SECOND)).unwrap();
    assert!(!speaker_ok(&w, &s, &key(1), &key(62)));
}

fn still_listed(w: &SignIn, account: &Key, k: &Key) -> bool {
    match signin::find(w, account) {
        Some(i) => signin::listed(&w.accounts[i].ways, k),
        None => false,
    }
}

// Another vouched device disputes a device's ask: the recovery key alone
// decides it, and the one that asked removes nothing meanwhile
#[test]
fn a_disputed_removal_is_left_to_the_recovery_key() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 3, Change::Add(Way { key: key(63), kind: DEVICE }))).unwrap();
    // 63 (stolen) asks to remove 61
    apply(&mut w, &s, &at(step(key(1), key(63), 4, Change::Remove(key(61))), 100)).unwrap();
    // the asker disputes nothing of its own; a stranger nothing at all
    assert_eq!(apply(&mut w, &s, &step(key(1), key(63), 5, Change::Dispute(key(61)))), Err(SignInRefused::NotListed));
    assert_eq!(apply(&mut w, &s, &step(key(1), key(60), 5, Change::Dispute(key(61)))), Err(SignInRefused::NotSpeaker));
    // 62 disputes it
    apply(&mut w, &s, &step(key(1), key(62), 5, Change::Dispute(key(61)))).unwrap();
    assert_eq!(apply(&mut w, &s, &step(key(1), key(62), 6, Change::Dispute(key(61)))), Err(SignInRefused::NotListed), "once");
    // past the day the asker cannot complete it, and asks nothing else
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(63), 6, Change::Remove(key(61))), 100 + 10 * signin::DAY)), Err(SignInRefused::Waiting));
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(63), 6, Change::Remove(key(62))), 100 + 10 * signin::DAY)), Err(SignInRefused::Waiting));
    // everyone still speaks; the recovery key decides: removes the thief at once
    assert!(speaker_ok(&w, &s, &key(1), &key(61)) && speaker_ok(&w, &s, &key(1), &key(62)));
    apply(&mut w, &s, &step(key(1), key(60), 6, Change::Cancel(key(61)))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 7, Change::Remove(key(63)))).unwrap();
    apply(&mut w, &s, &step(key(1), key(60), 8, Change::Remove(key(63)))).unwrap();
    assert!(!still_listed(&w, &key(1), &key(63)));
}

// One stolen device asks to remove every other device at once: none is
// silenced, each may dispute, and none of its asks completes before a day
#[test]
fn one_device_silences_no_other() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    let mut seq = 2;
    for k in 62..=65 {
        apply(&mut w, &s, &step(key(1), key(61), seq, Change::Add(Way { key: key(k), kind: DEVICE }))).unwrap();
        seq += 1;
    }
    // 65 is stolen: it asks to remove all the others
    for k in 61..=64 {
        apply(&mut w, &s, &at(step(key(1), key(65), seq, Change::Remove(key(k))), 100)).unwrap();
        seq += 1;
    }
    for k in 61..=64 {
        assert!(speaker_ok(&w, &s, &key(1), &key(k)), "{k} still speaks");
        // each adds, and none asks a removal while its own waits
        assert_eq!(apply(&mut w, &s, &at(step(key(1), key(k), seq, Change::Remove(key(65))), 200)), Err(SignInRefused::Waiting));
    }
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(65), seq, Change::Remove(key(61))), 100 + signin::DAY - 1)), Err(SignInRefused::Waiting));
    // one of them disputes: that ask is left to the recovery key, and the thief removes nothing more
    apply(&mut w, &s, &at(step(key(1), key(62), seq, Change::Dispute(key(61))), 300)).unwrap();
    seq += 1;
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(65), seq, Change::Remove(key(62))), 100 + signin::DAY)), Err(SignInRefused::Waiting));
    assert!(still_listed(&w, &key(1), &key(62)));
}

// Two stolen devices: one asks, the other cannot complete it for it
#[test]
fn two_stolen_devices_complete_nothing_for_each_other() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 3, Change::Add(Way { key: key(63), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(62), 4, Change::Remove(key(61))), 100)).unwrap();
    // 63 (the thief's second) cannot complete it for 62, nor dispute it to
    // freeze anyone; the one asked of disputes nothing of its own either
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(63), 5, Change::Remove(key(61))), 100 + signin::DAY)), Err(SignInRefused::Waiting));
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(61), 5, Change::Dispute(key(61))), 200)), Err(SignInRefused::NotListed));
    // the recovery key calls it off in time
    apply(&mut w, &s, &at(step(key(1), key(60), 5, Change::Cancel(key(61))), 200)).unwrap();
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(62), 6, Change::Remove(key(61))), 100 + signin::DAY)), Ok(()), "asked anew");
    assert!(still_listed(&w, &key(1), &key(61)));
}

// A way whose removal is asked keeps ordinary use but grants nothing: it
// adds no way and signs no invite, so it never escapes its removal through
// a way of its own; a heartbeat it still signs
#[test]
fn a_target_cannot_escape_its_own_removal() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(61), 3, Change::Remove(key(62))), 100)).unwrap();
    for kind in [DEVICE, PASSWORD, SECURITY_KEY] {
        assert_eq!(apply(&mut w, &s, &step(key(1), key(62), 4, Change::Add(Way { key: key(70), kind }))), Err(SignInRefused::Waiting));
    }
    assert_eq!(apply(&mut w, &s, &step(key(1), key(62), 4, Change::Remove(key(61)))), Err(SignInRefused::Waiting));
    assert_eq!(check_entry(&w, &s, &entry(key(1), 2, Action::Invite(key(90))), &key(62)), Err(SignInRefused::Waiting));
    assert_eq!(check_entry(&w, &s, &entry(key(1), 2, Action::Heartbeat), &key(62)), Ok(()));
    apply(&mut w, &s, &at(step(key(1), key(61), 4, Change::Remove(key(62))), 100 + signin::DAY)).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    assert_eq!(w.accounts[i].ways.iter().map(|x| x.key).collect::<Vec<_>>(), vec![key(61)], "nothing of its own stays");
}

// The old recovery key cannot skip the week: a way it adds asks, and the
// root does not hurry that ask; a vouched device's step cancels it
#[test]
fn the_root_never_hurries_an_unvouched_ask() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(60), 2, Change::Add(Way { key: key(80), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(80), 3, Change::Remove(key(61))), 100)).unwrap();
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(60), 4, Change::Remove(key(61))), 101)), Err(SignInRefused::Waiting));
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(80), 4, Change::Remove(key(61))), 100 + signin::WAIT - 1)), Err(SignInRefused::Waiting));
    assert!(still_listed(&w, &key(1), &key(61)));
    apply(&mut w, &s, &step(key(1), key(61), 4, Change::Contest)).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    assert!(w.accounts[i].pending.is_empty());
}

// The permission table (accounts.md, Who may do what), every state of a way
// against every power, without holds and with one
#[test]
fn the_permission_table() {
    use signin::{may, HoldRef, Power};
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    let mut seq = 2;
    for k in 62..=67 {
        apply(&mut w, &s, &step(key(1), key(61), seq, Change::Add(Way { key: key(k), kind: DEVICE }))).unwrap();
        seq += 1;
    }
    apply(&mut w, &s, &step(key(1), key(60), seq, Change::Add(Way { key: key(80), kind: DEVICE }))).unwrap();
    seq += 1;
    // 62: asked by an unvouched way (contestable); 63: asked by 61; 65: asked
    // by 64, which 66 disputed
    for (by, k) in [(80, 62), (61, 63), (64, 65)] {
        apply(&mut w, &s, &at(step(key(1), key(by), seq, Change::Remove(key(k))), 100)).unwrap();
        seq += 1;
    }
    apply(&mut w, &s, &step(key(1), key(66), seq, Change::Dispute(key(65)))).unwrap();
    let a = &w.accounts[signin::find(&w, &key(1)).unwrap()];
    let powers = [Power::Use, Power::SignIn, Power::Contest, Power::Dispute, Power::Remove, Power::Grant, Power::Redirect, Power::Witness];
    let row = |holds: &[HoldRef], k: u8| -> String {
        powers.iter().map(|p| match may(a, holds, &key(k), *p) {
            Ok(()) => 'y',
            Err(SignInRefused::Held) => 'H',
            Err(SignInRefused::Waiting) => 'w',
            Err(_) => '?',
        }).collect()
    };
    //            Use SignIn Contest Dispute Remove Grant Redirect Witness
    assert_eq!(row(&[], 60), "yyyyyyyy", "the root");
    assert_eq!(row(&[], 67), "yyyyyyyy", "a way in no state");
    assert_eq!(row(&[], 62), "ywyywwwy", "asked of, contestable");
    assert_eq!(row(&[], 63), "ywyywwww", "asked of by a vouched way");
    assert_eq!(row(&[], 61), "yyyyyyyy", "asked, not disputed");
    assert_eq!(row(&[], 64), "yyyywyyy", "its ask disputed");
    // 61's ask of 63 held from email
    let holds = [HoldRef { key: key(63), by: key(61), since: 100 }];
    assert_eq!(row(&holds, 60), "yyyyyyyy", "the root, held or not");
    assert_eq!(row(&holds, 63), "HHyHHHHH", "held: only contests");
    assert_eq!(row(&holds, 61), "yyyHHHHH", "its ask held");
    assert_eq!(row(&holds, 67), "yyyyyHHy", "frozen: nothing granted or redirected");
    assert_eq!(row(&holds, 62), "ywyywHHy", "asked of, while frozen");
}

// What a removed way asked goes with it: nothing waits on a way that is gone
#[test]
fn a_removed_way_takes_its_asks_with_it() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 3, Change::Add(Way { key: key(63), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(63), 4, Change::Remove(key(62))), 100)).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(61), 5, Change::Remove(key(63))), 100)).unwrap();
    // the recovery key confirms 61's ask of 63: 63's own ask of 62 goes too
    apply(&mut w, &s, &step(key(1), key(60), 6, Change::Remove(key(63)))).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    assert!(w.accounts[i].pending.is_empty());
    apply(&mut w, &s, &step(key(1), key(62), 7, Change::Add(Way { key: key(64), kind: DEVICE }))).unwrap();
}

// A way whose removal is asked witnesses no rotation: a thief holding the
// old key and a device being revoked cannot hand the root over with it
#[test]
fn a_way_asked_of_witnesses_no_rotation() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(61), 3, Change::Remove(key(62))), 100)).unwrap();
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(60), 100 + signin::DAY, Change::Root(key(70), key(62))), 200)), Err(SignInRefused::Waiting));
    apply(&mut w, &s, &at(step(key(1), key(60), 100 + signin::DAY, Change::Root(key(70), key(61))), 200)).unwrap();
}

// After a contest, an unvouched way does not ask again for the same way;
// the recovery key may (two weeks, not contested)
#[test]
fn an_unvouched_way_asks_once_per_contest() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(60), 2, Change::Add(Way { key: key(80), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(80), 3, Change::Remove(key(61))), 100)).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 4, Change::Contest)).unwrap();
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(80), 5, Change::Remove(key(61))), 100 + 2 * signin::ASK_EVERY)), Err(SignInRefused::Waiting));
    apply(&mut w, &s, &at(step(key(1), key(60), 5, Change::Remove(key(61))), 100 + 2 * signin::ASK_EVERY)).unwrap();
}

// A stolen device that asks its fill stops only itself: the recovery key and
// the owner's other devices still ask, cancel and remove
#[test]
fn a_thief_filling_its_asks_stops_only_itself() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 3, Change::Add(Way { key: key(63), kind: DEVICE }))).unwrap();
    let mut seq = 4;
    // 63 (stolen) asks and the recovery key calls off, until 63's count is full
    loop {
        let r = apply(&mut w, &s, &at(step(key(1), key(63), seq, Change::Remove(key(62))), 100));
        if r == Err(SignInRefused::TooManyWays) {
            break;
        }
        r.unwrap();
        seq += 1;
        apply(&mut w, &s, &step(key(1), key(60), seq, Change::Cancel(key(62)))).unwrap();
        seq += 1;
        assert!(seq < 1000);
    }
    // the owner's device and the recovery key still ask and remove
    apply(&mut w, &s, &at(step(key(1), key(61), seq, Change::Remove(key(63))), 200)).unwrap();
    apply(&mut w, &s, &step(key(1), key(60), seq + 1, Change::Remove(key(63)))).unwrap();
    assert!(!still_listed(&w, &key(1), &key(63)));
}

// An answer stops nothing begun: the owner's device asks to remove a stolen
// one; the stolen one (or a way it added) asks back; the owner's device still
// finishes its own ask after the day
#[test]
fn an_ask_back_stops_nothing_begun() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(62), 3, Change::Add(Way { key: key(80), kind: signin::PASSKEY }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(61), 4, Change::Remove(key(62))), 100)).unwrap();
    // the stolen device's passkey asks to remove the owner's device
    apply(&mut w, &s, &at(step(key(1), key(80), 5, Change::Remove(key(61))), 200)).unwrap();
    // the owner's device asks nothing new, but finishes its own ask
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(61), 6, Change::Remove(key(80))), 300)), Err(SignInRefused::Waiting));
    apply(&mut w, &s, &at(step(key(1), key(61), 6, Change::Remove(key(62))), 100 + signin::DAY)).unwrap();
    assert!(!still_listed(&w, &key(1), &key(62)));
}

// A lost recovery key replaced from a device (accounts.md, Losing things):
// a vouched device asks with the new key's co-signature, one ask at a time;
// any device or the root calls it off; after WAIT that device alone
// completes it, for the key it named; a rotation or the asker's removal
// ends the ask; the old root then speaks for nobody
#[test]
fn a_device_replaces_a_lost_recovery_key_after_the_wait_unless_called_off() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    // a second device the first approved (vouched), and a password (never vouched)
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 3, Change::Add(Way { key: key(63), kind: PASSWORD }))).unwrap();
    // a device the recovery key alone added is not vouched: it asks nothing
    apply(&mut w, &s, &step(key(1), key(60), 4, Change::Add(Way { key: key(64), kind: DEVICE }))).unwrap();
    for by in [key(63), key(64), key(1), key(99)] {
        assert_eq!(apply(&mut w, &s, &at(step(key(1), by, 5, Change::AskRoot(key(70))), 100)), Err(SignInRefused::NotSpeaker), "{by:?}");
    }
    let mut unproven = at(step(key(1), key(61), 5, Change::AskRoot(key(70))), 100);
    unproven.proven = false;
    assert_eq!(apply(&mut w, &s, &unproven), Err(SignInRefused::NotProven));
    for k in [key(62), key(60), OWNER, key(2)] {
        assert_eq!(apply(&mut w, &s, &at(step(key(1), key(61), 5, Change::AskRoot(k)), 100)), Err(SignInRefused::Taken));
    }
    apply(&mut w, &s, &at(step(key(1), key(61), 5, Change::AskRoot(key(70))), 100)).unwrap();
    let i = signin::find(&w, &key(1)).unwrap();
    assert_eq!(w.accounts[i].root_ask, Some(signin::RootAsk { new: key(70), by: key(61), since: 100, old: key(60) }));
    // one at a time
    assert_eq!(apply(&mut w, &s, &at(step(key(1), key(62), 6, Change::AskRoot(key(71))), 101)), Err(SignInRefused::Waiting));
    // not before the wait, nor by another, nor for another key
    let done = |by: Key, k: Key, t: u64| at(step(key(1), by, t + 3600, Change::RootByDevice(k)), t);
    assert_eq!(apply(&mut w, &s, &done(key(61), key(70), 100 + signin::WAIT - 1)), Err(SignInRefused::Waiting));
    let after = 100 + signin::WAIT;
    assert_eq!(apply(&mut w, &s, &done(key(62), key(70), after)), Err(SignInRefused::NotSpeaker));
    assert_eq!(apply(&mut w, &s, &done(key(61), key(71), after)), Err(SignInRefused::NotSpeaker));
    let mut stale = done(key(61), key(70), after);
    stale.seq = after - 1;
    assert_eq!(apply(&mut w, &s, &stale), Err(SignInRefused::Replayed), "good until before it lands");
    let mut unproven = done(key(61), key(70), after);
    unproven.proven = false;
    assert_eq!(apply(&mut w, &s, &unproven), Err(SignInRefused::NotProven));
    // any device calls it off, even one the recovery key added; then nothing completes
    let mut called = w.clone();
    apply(&mut called, &s, &step(key(1), key(64), 6, Change::CancelRoot)).unwrap();
    assert_eq!(called.accounts[i].root_ask, None);
    assert_eq!(apply(&mut called, &s, &done(key(61), key(70), after)), Err(SignInRefused::NotListed));
    assert_eq!(apply(&mut called, &s, &step(key(1), key(63), 7, Change::CancelRoot)), Err(SignInRefused::NotSpeaker), "a password is no device");
    // so does the recovery key
    let mut by_root = w.clone();
    apply(&mut by_root, &s, &step(key(1), key(60), 6, Change::CancelRoot)).unwrap();
    assert_eq!(by_root.accounts[i].root_ask, None);
    // the root replaced meanwhile (the key was not lost): the ask is void
    let mut rotated = w.clone();
    apply(&mut rotated, &s, &at(step(key(1), key(60), 300, Change::Root(key(72), key(62))), 200)).unwrap();
    assert_eq!(apply(&mut rotated, &s, &done(key(61), key(70), after)), Err(SignInRefused::NotSpeaker));
    apply(&mut rotated, &s, &at(step(key(1), key(62), 6, Change::AskRoot(key(73))), 300)).unwrap();
    // the asker removed: nobody completes it, and another device may ask
    let mut gone = w.clone();
    apply(&mut gone, &s, &at(step(key(1), key(60), 6, Change::Remove(key(61))), 200)).unwrap();
    apply(&mut gone, &s, &at(step(key(1), key(60), 7, Change::Remove(key(61))), 200 + signin::WAIT)).unwrap();
    assert_eq!(apply(&mut gone, &s, &done(key(61), key(70), after + signin::WAIT)), Err(SignInRefused::NotSpeaker));
    apply(&mut gone, &s, &at(step(key(1), key(62), 8, Change::AskRoot(key(74))), after + signin::WAIT)).unwrap();
    // completed after the wait: the old root speaks no more, the ask is spent
    apply(&mut w, &s, &done(key(61), key(70), after)).unwrap();
    assert_eq!(w.accounts[i].root, key(70));
    assert_eq!(w.accounts[i].root_ask, None);
    assert!(!speaker_ok(&w, &s, &key(1), &key(60)));
    assert!(speaker_ok(&w, &s, &key(1), &key(62)), "the vouched devices stay");
    assert!(!speaker_ok(&w, &s, &key(1), &key(64)), "a way the old root alone added goes");
    assert_eq!(apply(&mut w, &s, &done(key(61), key(70), after + 1)), Err(SignInRefused::NotListed));
}

#[test]
fn the_times_a_removal_waits() {
    assert_eq!((signin::WAIT, signin::ASK_EVERY, signin::DAY), (7 * 86_400, 3600, 86_400));
    assert_eq!((signin::SECOND, signin::ROTATION_MOST), (14 * 86_400, 2 * 86_400));
}

#[test]
fn a_way_is_of_a_known_kind() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    let reg = |kind| step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind }));
    assert_eq!(apply(&mut w, &s, &reg(PASSWORD + 1)), Err(SignInRefused::BadKind));
    // a root that is someone's way, and a first way that is someone's
    let taken_root = step(key(1), key(1), 1, Change::Register(key(50), Way { key: key(61), kind: DEVICE }));
    assert_eq!(apply(&mut w, &s, &taken_root), Err(SignInRefused::Taken));
    let taken_way = step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(50), kind: DEVICE }));
    assert_eq!(apply(&mut w, &s, &taken_way), Err(SignInRefused::Taken));
    // the same key as root and way
    let same = step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(60), kind: DEVICE }));
    assert_eq!(apply(&mut w, &s, &same), Err(SignInRefused::Taken));
    apply(&mut w, &s, &reg(PASSWORD)).unwrap();
}

#[test]
fn a_key_is_named_by_the_log_only_when_the_log_holds_it() {
    let (mut s, w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    log_apply(&mut s, &entry(key(1), 2, Action::RequestInvite(key(20)))).unwrap();
    assert!(signin::asked_for(&s, &key(20)) && !signin::asked_for(&s, &key(21)));
    assert!(signin::named(&s, &key(20)) && !signin::named(&s, &key(21)));
    assert!(commonty_accounts_core::log::key_in_log(&s, &key(20)));
    assert!(!commonty_accounts_core::log::key_in_log(&s, &key(21)));
    // an organisation's key is an account nobody was invited as
    let n = s.accounts.len();
    log_apply(&mut s, &entry(OWNER, 4, Action::Found(name("acme"), key(40)))).unwrap();
    assert_eq!(s.accounts.len(), n + 1);
    assert!(signin::named(&s, &key(40)));
    assert!(commonty_accounts_core::log::key_in_log(&s, &key(40)));
    // no way's key is invited, asked for or made a guest's link
    for (seq, action) in [
        (5, Action::Invite(key(50))),
        (5, Action::RequestInvite(key(50))),
        (5, Action::InviteGuest(key(50))),
    ] {
        assert_eq!(check_entry(&w, &s, &entry(OWNER, seq, action.clone()), &OWNER), Err(SignInRefused::Taken), "{action:?}");
    }
    assert_eq!(check_entry(&w, &s, &entry(OWNER, 5, Action::InviteGuest(key(30))), &OWNER), Ok(()));
}

#[test]
fn a_removal_asked_is_remembered_from_when_it_was_asked() {
    use commonty_accounts_core::signin::{pending_since, Pending};
    let p = |k: u8, since| Pending {
        key: key(k), since, by: key(9), wait: signin::WAIT, contestable: false, disputed: false,
    };
    let all = [p(1, 77), p(2, 88)];
    assert_eq!(pending_since(&all, &key(1)), Some(77));
    assert_eq!(pending_since(&all, &key(2)), Some(88));
    assert_eq!(pending_since(&all, &key(3)), None);
}

#[test]
fn a_guest_signs_in_with_ways_of_its_own() {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(OWNER, 4, Action::InviteGuest(key(30)))).unwrap();
    let reg = step(key(30), key(30), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }));
    assert_eq!(apply(&mut w, &s, &reg), Err(SignInRefused::NoAccount), "no name yet");
    log_apply(&mut s, &entry(key(30), 1, Action::Claim(name("gus")))).unwrap();
    apply(&mut w, &s, &reg).unwrap();
    assert!(speaker_ok(&w, &s, &key(30), &key(61)));
}

// a member's account: recovery key 60, device 61, a second device 62 it approved
fn ann_with_two_devices() -> (Names, SignIn) {
    let (mut s, mut w) = owner_signed_in();
    log_apply(&mut s, &entry(key(1), 1, Action::Claim(name("ann")))).unwrap();
    apply(&mut w, &s, &step(key(1), key(1), 1, Change::Register(key(60), Way { key: key(61), kind: DEVICE }))).unwrap();
    apply(&mut w, &s, &step(key(1), key(61), 2, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    (s, w)
}

// a rotation by a device is good from when it lands to at most two days on
#[test]
fn a_rotation_by_a_device_is_good_for_a_bounded_time() {
    let (s, mut w) = ann_with_two_devices();
    apply(&mut w, &s, &at(step(key(1), key(61), 3, Change::AskRoot(key(70))), 100)).unwrap();
    let t = 100 + signin::WAIT;
    let done = |until: u64| at(step(key(1), key(61), until, Change::RootByDevice(key(70))), t);
    for until in [t, t + 1, t + signin::ROTATION_MOST] {
        assert_eq!(apply(&mut w.clone(), &s, &done(until)), Ok(()), "{until}");
    }
    for until in [t - 1, t + signin::ROTATION_MOST + 1] {
        assert_eq!(apply(&mut w.clone(), &s, &done(until)), Err(SignInRefused::Replayed), "{until}");
    }
}

// the records from before the cut-over replay under the first rules, which
// still say who may remove
#[test]
fn the_first_rules_still_say_who_removes() {
    let (s, w) = ann_with_two_devices();
    let first = |by: u8, k: u8, seq: u64| signin::check_rules(&w, &s, &step(key(1), key(by), seq, Change::Remove(key(k))), true);
    assert_eq!(first(61, 62, 3), Ok(()));
    assert_eq!(first(99, 62, 3), Err(SignInRefused::NotSpeaker));
    assert_eq!(first(61, 99, 3), Err(SignInRefused::NotListed));
    assert_eq!(first(61, 61, 3), Err(SignInRefused::Itself));
    assert_eq!(first(61, 62, 2), Err(SignInRefused::Replayed), "a number used");
    assert_eq!(first(61, 62, 900), Ok(()), "any number above the last");
    let used = step(key(1), key(61), 2, Change::Remove(key(62)));
    assert_eq!(signin::check(&w, &s, &used), Err(SignInRefused::Replayed));
}

#[test]
fn a_passkey_or_password_a_vouched_device_added_asks_as_the_owner_does() {
    let (s, mut w) = ann_with_two_devices();
    apply(&mut w, &s, &step(key(1), key(61), 3, Change::Add(Way { key: key(63), kind: SECURITY_KEY }))).unwrap();
    apply(&mut w, &s, &at(step(key(1), key(63), 4, Change::Remove(key(62))), 100)).unwrap();
    let a = &w.accounts[signin::find(&w, &key(1)).unwrap()];
    let p = signin::pending_of(&a.pending, &key(62)).unwrap();
    assert_eq!((p.wait, p.contestable), (signin::DAY, false));
    // the step that completes it asks the power to finish one's own ask
    let finish = step(key(1), key(63), 5, Change::Remove(key(62)));
    assert_eq!(signin::step_power(&w, &finish), signin::Power::Finish(100));
    let other = step(key(1), key(61), 5, Change::Remove(key(62)));
    assert_eq!(signin::step_power(&w, &other), signin::Power::Remove);
}

#[test]
fn a_hold_is_of_one_ask_by_its_key_asker_and_time() {
    use commonty_accounts_core::signin::{is_held, HoldRef, Pending};
    let p = Pending { key: key(1), since: 5, by: key(2), wait: signin::DAY, contestable: false, disputed: false };
    let h = |k: u8, by: u8, since| HoldRef { key: key(k), by: key(by), since };
    assert!(is_held(&[h(9, 9, 9), h(1, 2, 5)], &p));
    for wrong in [h(9, 2, 5), h(1, 9, 5), h(1, 2, 9), h(9, 9, 5), h(1, 9, 9), h(9, 2, 9)] {
        assert!(!is_held(&[wrong], &p), "{wrong:?}");
    }
}
