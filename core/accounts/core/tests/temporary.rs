// Temporary devices (docs/design/device-backups.md, Signing in on a blank
// machine): the Commonty USB signs in as one, uses the account, grants and
// removes nothing, signs itself out at once, and is gone by itself 24 hours
// of log time after it was added.
use commonty_accounts_core::log::{apply as log_apply, new_names, Action, Entry, Key, Names};
use commonty_accounts_core::username::Name;
use commonty_accounts_core::signin::{
    self, apply, check_entry, may, new_sign_in, speaker_ok, step_power, Change, Power, SignIn, SignInRefused, Step,
    Way, DEVICE, PASSWORD, TEMPORARY, TEMPORARY_LIFE,
};

const OWNER: Key = [0; 32];
const PHONE: Key = [50; 32];
const USB: Key = [70; 32];

fn key(i: u8) -> Key {
    [i; 32]
}

fn step(by: Key, seq: u64, change: Change, at: u64) -> Step {
    Step { account: OWNER, by, seq, change, proven: true, at }
}

// the owner with a phone, which approved the USB at log time 1000
fn with_usb() -> (Names, SignIn) {
    let mut names = new_names(OWNER);
    let claim = Entry { signer: OWNER, seq: 1, action: Action::Claim(Name::new(b"david").unwrap()), at: 0 };
    log_apply(&mut names, &claim).unwrap();
    let mut s = new_sign_in();
    apply(&mut s, &names, &step(OWNER, 1, Change::Register(OWNER, Way { key: PHONE, kind: DEVICE }), 0)).unwrap();
    apply(&mut s, &names, &step(PHONE, 2, Change::Add(Way { key: USB, kind: TEMPORARY }), 1000)).unwrap();
    (names, s)
}

fn ways(s: &SignIn) -> &signin::Ways {
    &s.accounts[signin::find(s, &OWNER).unwrap()]
}

#[test]
fn usb_device_removes_itself() {
    let (names, mut s) = with_usb();
    assert!(signin::listed(&ways(&s).ways, &USB));
    assert!(!ways(&s).vouched.contains(&USB), "never vouched");
    // its own removal asks only use, and is taken at once, not asked first
    let leave = step(USB, 3, Change::Remove(USB), 1100);
    assert_eq!(step_power(&s, &leave), Power::Use);
    apply(&mut s, &names, &leave).unwrap();
    assert!(!signin::listed(&ways(&s).ways, &USB));
    assert!(ways(&s).pending.is_empty());
    assert!(ways(&s).temporary.is_empty());
    assert!(!speaker_ok(&s, &names, &OWNER, &USB));
    assert_eq!(
        apply(&mut s, &names, &step(OWNER, 4, Change::Add(Way { key: USB, kind: DEVICE }), 1200)),
        Err(SignInRefused::Taken),
        "never added back"
    );
    // a device that is not temporary still never removes itself
    assert_eq!(apply(&mut s, &names, &step(PHONE, 4, Change::Remove(PHONE), 1200)), Err(SignInRefused::Itself));
}

#[test]
fn temporary_device_expires_after_24h() {
    let (names, mut s) = with_usb();
    assert_eq!(ways(&s).temporary[0].until, 1000 + TEMPORARY_LIFE);
    signin::expire(&mut s, 1000 + TEMPORARY_LIFE - 1);
    assert!(signin::listed(&ways(&s).ways, &USB), "a second before its time it is still in");
    let hb = Entry { signer: OWNER, seq: 2, action: Action::Heartbeat, at: 0 };
    assert_eq!(check_entry(&s, &names, &hb, &USB), Ok(()));
    signin::expire(&mut s, 1000 + TEMPORARY_LIFE);
    assert!(!signin::listed(&ways(&s).ways, &USB));
    assert!(ways(&s).removed.contains(&USB), "kept as removed: it never speaks again");
    assert!(ways(&s).temporary.is_empty());
    assert_eq!(check_entry(&s, &names, &hb, &USB), Err(SignInRefused::NotSpeaker));
    assert!(signin::listed(&ways(&s).ways, &PHONE), "nothing else goes");
    // its own late step is refused, as any removed way's
    assert_eq!(
        apply(&mut s, &names, &step(USB, 3, Change::Remove(USB), 1000 + TEMPORARY_LIFE)),
        Err(SignInRefused::NotSpeaker)
    );
}

#[test]
fn temporary_device_cannot_grant() {
    let (names, mut s) = with_usb();
    let w = ways(&s);
    assert_eq!(may(w, &[], &USB, Power::Use), Ok(()));
    for p in [
        Power::SignIn,
        Power::Contest,
        Power::Dispute,
        Power::Remove,
        Power::Finish(0),
        Power::Grant,
        Power::Redirect,
        Power::Witness,
    ] {
        assert_eq!(may(w, &[], &USB, p), Err(SignInRefused::Temporary), "{p:?}");
    }
    // adds no way, removes no other way, and witnesses no new root
    assert_eq!(
        apply(&mut s, &names, &step(USB, 3, Change::Add(Way { key: key(71), kind: DEVICE }), 1100)),
        Err(SignInRefused::Temporary)
    );
    assert_eq!(
        apply(&mut s, &names, &step(USB, 3, Change::Add(Way { key: key(71), kind: PASSWORD }), 1100)),
        Err(SignInRefused::Temporary)
    );
    assert_eq!(apply(&mut s, &names, &step(USB, 3, Change::Remove(PHONE), 1100)), Err(SignInRefused::Temporary));
    assert_eq!(
        apply(&mut s, &names, &Step { seq: 1100 + 3600, ..step(OWNER, 0, Change::Root(key(80), USB), 1100) }),
        Err(SignInRefused::NotSpeaker),
        "only a device witnesses"
    );
    // names-log steps but the heartbeat ask grant
    let invite = Entry { signer: OWNER, seq: 2, action: Action::Invite(key(90)), at: 0 };
    assert_eq!(check_entry(&s, &names, &invite, &USB), Err(SignInRefused::Temporary));
    // a way it never vouched: a temporary device is never the first way
    let mut fresh = new_sign_in();
    assert_eq!(
        apply(&mut fresh, &names, &step(OWNER, 1, Change::Register(OWNER, Way { key: USB, kind: TEMPORARY }), 0)),
        Err(SignInRefused::BadKind)
    );
    // the phone removes it at once: it was never vouched
    apply(&mut s, &names, &step(PHONE, 3, Change::Remove(USB), 1100)).unwrap();
    assert!(!signin::listed(&ways(&s).ways, &USB));
}

#[test]
fn a_rotation_drops_a_temporary_device() {
    let (names, mut s) = with_usb();
    apply(&mut s, &names, &Step { seq: 1100 + 3600, ..step(OWNER, 0, Change::Root(key(80), PHONE), 1100) }).unwrap();
    assert!(!signin::listed(&ways(&s).ways, &USB));
    assert!(signin::listed(&ways(&s).ways, &PHONE));
}
