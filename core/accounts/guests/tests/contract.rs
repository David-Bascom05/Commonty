//! What commonty-accounts-guests promises: a guest joins only by a link's
//! proof made for their own key, once and before it expires, and reaches only
//! the thing invited to; guests create, invite and chip in nothing; revoking
//! ends reach at once; the accept message and game thing formats are stable.

use commonty_accounts_guests::*;
use ed25519_dalek::{Signature, VerifyingKey};

struct World;

// keys 1..=9 are members who manage everything; 10.. hold guest names
impl Facts for World {
    fn is_member(&self, k: &Key) -> bool {
        k[0] < 10
    }
    fn is_guest(&self, k: &Key) -> bool {
        k[0] >= 10
    }
    fn manages(&self, k: &Key, _thing: &str) -> bool {
        k[0] < 10
    }
}

fn k(n: u8) -> Key {
    [n; 32]
}

fn token(secret: u8) -> Key {
    link_key(&[secret; 32]).verifying_key().to_bytes()
}

fn step(signer: u8, at: u64, action: Action) -> Step {
    Step {
        signer: k(signer),
        action,
        at,
    }
}

fn invite(s: &mut Guests, by: u8, thing: &str, secret: u8, at: u64) -> Result<(), Refused> {
    let action = Action::Invite {
        thing: thing.into(),
        token: token(secret),
    };
    apply(s, &World, &step(by, at, action))
}

fn accept(s: &mut Guests, guest: u8, secret: u8, at: u64) -> Result<(), Refused> {
    let action = Action::Accept {
        token: token(secret),
        name: "Sam".into(),
        proof: prove(&[secret; 32], &k(guest)),
    };
    apply(s, &World, &step(guest, at, action))
}

#[test]
fn the_accept_message_is_context_then_guest_then_token() {
    let m = accept_message(&k(1), &k(2));
    assert_eq!(&m[..25], b"commonty guest accept v1\0");
    assert_eq!(&m[25..57], &k(1));
    assert_eq!(&m[57..], &k(2));
}

#[test]
fn a_proof_verifies_under_the_link_key_for_its_guest_only() {
    let t = token(7);
    let proof = Signature::from_bytes(&prove(&[7; 32], &k(10)));
    let vk = VerifyingKey::from_bytes(&t).unwrap();
    assert!(vk.verify_strict(&accept_message(&k(10), &t), &proof).is_ok());
    assert!(vk.verify_strict(&accept_message(&k(11), &t), &proof).is_err());
}

#[test]
fn a_guest_joins_by_link_once_and_reaches_only_that_thing() {
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 7, 1).unwrap();
    accept(&mut s, 10, 7, 2).unwrap();
    assert!(is_guest(&s, &k(10)));
    assert!(reach(&s, &k(10), "game:a"));
    assert!(!reach(&s, &k(10), "game:b"));
    assert_eq!(reaching(&s, "game:a"), vec![k(10)]);
    assert_eq!(things_of(&s, &k(10)), vec!["game:a".to_string()]);
    assert_eq!(accept(&mut s, 11, 7, 3), Err(Refused::NoInvite));
}

#[test]
fn a_proof_made_for_another_key_is_refused() {
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 7, 1).unwrap();
    let stolen = Action::Accept {
        token: token(7),
        name: "Eve".into(),
        proof: prove(&[7; 32], &k(10)),
    };
    assert_eq!(apply(&mut s, &World, &step(11, 2, stolen)), Err(Refused::BadProof));
    assert!(!reach(&s, &k(11), "game:a"));
    // the link still works for whom it was meant
    accept(&mut s, 10, 7, 3).unwrap();
}

#[test]
fn links_expire_and_members_cannot_become_guests() {
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 7, 1).unwrap();
    assert_eq!(accept(&mut s, 10, 7, 1 + INVITE_LIFE), Err(Refused::Expired));
    invite(&mut s, 1, "game:a", 8, 1 + INVITE_LIFE).unwrap();
    assert_eq!(accept(&mut s, 2, 8, 2 + INVITE_LIFE), Err(Refused::IsMember));
}

#[test]
fn guests_create_invite_and_chip_in_nothing() {
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 7, 1).unwrap();
    accept(&mut s, 10, 7, 2).unwrap();
    for action in [
        Action::Create { thing: "game:x".into() },
        Action::ChipIn { thing: "game:a".into() },
        Action::Invite {
            thing: "game:a".into(),
            token: token(9),
        },
    ] {
        assert_eq!(apply(&mut s, &World, &step(10, 3, action)), Err(Refused::NotForGuests));
    }
}

#[test]
fn revoking_ends_reach_at_once_but_keeps_the_guest() {
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 7, 1).unwrap();
    accept(&mut s, 10, 7, 2).unwrap();
    let revoke = Action::Revoke {
        guest: k(10),
        thing: "game:a".into(),
    };
    assert_eq!(apply(&mut s, &World, &step(11, 3, revoke.clone())), Err(Refused::NotMember));
    apply(&mut s, &World, &step(1, 3, revoke)).unwrap();
    assert!(!reach(&s, &k(10), "game:a"));
    assert!(reaching(&s, "game:a").is_empty());
    assert!(is_guest(&s, &k(10)));
}

#[test]
fn a_step_older_than_the_last_is_refused() {
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 7, 10).unwrap();
    assert_eq!(invite(&mut s, 1, "game:b", 8, 9), Err(Refused::Stale));
}

#[test]
fn a_game_thing_names_its_owner_and_odd_things_name_nobody() {
    let t = game_thing(&k(0xab), "craft");
    assert_eq!(t, format!("game:{}:craft", "ab".repeat(32)));
    assert!(valid_thing(&t));
    assert_eq!(thing_owner(&t), Some(k(0xab)));
    for bad in [
        "game:ab:craft",
        &format!("game:{}:", "ab".repeat(32)),
        &format!("game:{}:craft", "AB".repeat(32)),
        &format!("game:{}é:craft", "a".repeat(62)),
        "files:x",
        "",
    ] {
        assert_eq!(thing_owner(bad), None, "{bad}");
    }
    assert!(!valid_thing("Game:a") && !valid_thing("noservice") && !valid_thing(&"a:".repeat(65)));
}

#[test]
fn display_names_are_short_plain_and_trimmed() {
    assert!(valid_name("Sam") && valid_name(&"x".repeat(40)));
    for bad in ["", " ", " Sam", "Sam ", "a\nb", &"x".repeat(41)] {
        assert!(!valid_name(bad), "{bad:?}");
    }
}
