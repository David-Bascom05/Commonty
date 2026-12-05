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
    apply(&mut w, &s, &step(OWNER, key(50), 3, Change::Remove(key(51)))).unwrap();
    assert!(!speaker_ok(&w, &s, &OWNER, &key(51)));
    assert_eq!(
        apply(&mut w, &s, &step(OWNER, key(51), 4, Change::Add(Way { key: key(52), kind: DEVICE }))),
        Err(SignInRefused::NotSpeaker)
    );
    assert_eq!(
        apply(&mut w, &s, &step(OWNER, key(50), 4, Change::Add(Way { key: key(51), kind: DEVICE }))),
        Err(SignInRefused::Taken),
        "never added back"
    );
    // replays
    assert_eq!(
        apply(&mut w, &s, &step(OWNER, key(50), 3, Change::Add(Way { key: key(53), kind: DEVICE }))),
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
    apply(&mut w, &s, &at(step(key(1), key(60), 5, Change::Remove(key(61))), 1000 + signin::WAIT)).unwrap();
    assert!(speaker_ok(&w, &s, &key(1), &key(61)), "asked again, not removed");
    // a stranger or the thief's way contests nothing
    assert_eq!(apply(&mut w, &s, &step(key(1), key(80), 6, Change::Contest)), Err(SignInRefused::NotSpeaker));
    // a way the owner's device adds is vouched; it may remove the thief's at once
    apply(&mut w, &s, &step(key(1), key(61), 6, Change::Add(Way { key: key(62), kind: DEVICE }))).unwrap();
    assert!(w.accounts[i].vouched.contains(&key(62)));
    apply(&mut w, &s, &step(key(1), key(62), 7, Change::Remove(key(80)))).unwrap();
    assert!(!speaker_ok(&w, &s, &key(1), &key(80)));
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
    apply(&mut w, &s, &at(step(key(1), key(90), 5, Change::Remove(key(61))), 5000 + signin::WAIT)).unwrap();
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
            // a vouched way revokes one: always allowed, at once
            apply(&mut w, &s, &step(OWNER, key(50), seq, Change::Remove(k(next)))).unwrap();
            seq += 1;
        }
        assert!(next < 1000);
    }
    assert!(w.accounts[0].ways.len() + w.accounts[0].removed.len() >= MAX_KEYS);
    // still every listed way can be revoked, by the root or another way
    let listed: Vec<Key> = w.accounts[0].ways.iter().map(|x| x.key).filter(|x| *x != key(50)).collect();
    for x in listed {
        apply(&mut w, &s, &step(OWNER, key(50), seq, Change::Remove(x))).unwrap();
        seq += 1;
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
        let by = if by_root { OWNER } else {
            match ways.iter().find(|x| x.key != target) { Some(x) => x.key, None => OWNER }
        };
        let last = w.accounts[0].last;
        // (the steps above ran at log time 0)
        prop_assert_eq!(apply(&mut w, &s, &at(step(OWNER, by, last + 1, Change::Remove(target)), signin::WAIT)), Ok(()));
        // a vouched way removed by the root or an unvouched way: asked now,
        // done once the wait is over
        if speaker_ok(&w, &s, &OWNER, &target) {
            let last = w.accounts[0].last;
            prop_assert_eq!(apply(&mut w, &s, &at(step(OWNER, by, last + 1, Change::Remove(target)), 3 * signin::WAIT)), Ok(()));
        }
        prop_assert!(!speaker_ok(&w, &s, &OWNER, &target));
    }
}
