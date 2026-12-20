use super::*;
use proptest::prelude::*;

// members 1..=3 (1 manages game:a, 2 manages game:b, 3 manages nothing),
// guests' usernames 4..=59 in the names log, everyone else neither
struct F;
impl Facts for F {
    fn is_member(&self, k: &Key) -> bool {
        (1..=3).contains(&k[0])
    }
    fn is_guest(&self, k: &Key) -> bool {
        (4..=59).contains(&k[0])
    }
    fn manages(&self, k: &Key, thing: &str) -> bool {
        matches!((k[0], thing), (1, "game:a") | (2, "game:b"))
    }
}

fn k(n: u8) -> Key {
    [n; 32]
}

fn step(signer: u8, at: u64, action: Action) -> Step {
    Step { signer: k(signer), action, at }
}

// a link's secret, from a small number; its invite's token is the key it makes
fn secret(n: u8) -> [u8; 32] {
    [n; 32]
}

fn lock(n: u8) -> Key {
    link_key(&secret(n)).verifying_key().to_bytes()
}

fn invite(s: &mut Guests, by: u8, thing: &str, token: u8, at: u64) -> Result<(), Refused> {
    apply(s, &F, &step(by, at, Action::Invite { thing: thing.into(), token: lock(token) }))
}

fn accept(s: &mut Guests, guest: u8, token: u8, at: u64) -> Result<(), Refused> {
    let proof = prove(&secret(token), &k(guest));
    apply(s, &F, &step(guest, at, Action::Accept { token: lock(token), name: "Sam".into(), proof }))
}

#[test]
fn the_record_alone_grants_nothing() {
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 100, 1).unwrap();
    // someone who read the record: the stored value, and no secret
    let stored = s.invites[0].token;
    let forged = apply(&mut s, &F, &step(50, 2, Action::Accept { token: stored, name: "Eve".into(), proof: [0; 64] }));
    assert_eq!(forged, Err(Refused::BadProof));
    // an Accept seen on its way, replayed under another key
    let sams = prove(&secret(100), &k(51));
    let replayed = apply(&mut s, &F, &step(52, 2, Action::Accept { token: stored, name: "Eve".into(), proof: sams }));
    assert_eq!(replayed, Err(Refused::BadProof));
    assert!(s.grants.is_empty() && s.invites.len() == 1);
    // the link's holder gets in, once
    apply(&mut s, &F, &step(51, 3, Action::Accept { token: stored, name: "Sam".into(), proof: sams })).unwrap();
    assert!(reach(&s, &k(51), "game:a"));
    assert_eq!(apply(&mut s, &F, &step(51, 4, Action::Accept { token: stored, name: "Sam".into(), proof: sams })), Err(Refused::NoInvite));
}

#[test]
fn a_guest_joins_by_link_once() {
    let mut s = Guests::default();
    assert_eq!(invite(&mut s, 3, "game:a", 100, 1), Err(Refused::NotManager));
    assert_eq!(invite(&mut s, 9, "game:a", 100, 1), Err(Refused::NotMember));
    assert_eq!(invite(&mut s, 1, "Game A", 100, 1), Err(Refused::BadThing));
    invite(&mut s, 1, "game:a", 100, 1).unwrap();
    assert_eq!(accept(&mut s, 2, 100, 2), Err(Refused::IsMember));
    // a guest takes a username in the names log first
    assert_eq!(accept(&mut s, 60, 100, 2), Err(Refused::NoName));
    accept(&mut s, 50, 100, 2).unwrap();
    assert!(reach(&s, &k(50), "game:a") && !reach(&s, &k(50), "game:b"));
    // the link worked once
    assert_eq!(accept(&mut s, 51, 100, 3), Err(Refused::NoInvite));
    assert_eq!(reaching(&s, "game:a"), vec![k(50)]);
}

#[test]
fn links_expire_and_are_not_capped() {
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 100, 1).unwrap();
    assert_eq!(accept(&mut s, 50, 100, 1 + INVITE_LIFE), Err(Refused::Expired));
    for t in 0..60u8 {
        invite(&mut s, 1, "game:a", 120 + t, 2).unwrap();
    }
    assert_eq!(invite(&mut s, 2, "game:b", 100, 2), Err(Refused::TokenInUse));
    // a link run out is dropped, not kept
    tidy(&mut s, &F, 1 + INVITE_LIFE);
    assert!(!s.invites.iter().any(|i| i.token == lock(100)) && s.invites.len() == 60);
}

#[test]
fn guests_create_invite_and_chip_in_nothing() {
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 100, 1).unwrap();
    accept(&mut s, 50, 100, 2).unwrap();
    let before = s.clone();
    for a in [
        Action::Invite { thing: "game:a".into(), token: lock(101) },
        Action::Create { thing: "game:c".into() },
        Action::ChipIn { thing: "game:a".into() },
        Action::CancelInvite { token: lock(100) },
    ] {
        assert_eq!(apply(&mut s, &F, &step(50, 3, a)), Err(Refused::NotForGuests));
    }
    assert_eq!(s, before);
}

#[test]
fn revoking_is_immediate_and_by_the_right_people() {
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 100, 1).unwrap();
    accept(&mut s, 50, 100, 2).unwrap();
    let revoke = |by: u8| step(by, 3, Action::Revoke { guest: k(50), thing: "game:a".into() });
    assert_eq!(apply(&mut s, &F, &revoke(2)), Err(Refused::NotManager));
    assert_eq!(apply(&mut s, &F, &revoke(50)), Err(Refused::NotMember));
    apply(&mut s, &F, &revoke(1)).unwrap();
    assert!(!reach(&s, &k(50), "game:a"));
    assert!(is_guest(&s, &k(50)));
    // a new invite brings them back, to the same account
    invite(&mut s, 1, "game:a", 101, 4).unwrap();
    accept(&mut s, 50, 101, 5).unwrap();
    assert!(reach(&s, &k(50), "game:a"));
    assert_eq!(s.guests.len(), 1);
}

#[test]
fn tidy_drops_what_lost_its_inviter_and_never_closes_a_guest() {
    struct Gone;
    impl Facts for Gone {
        fn is_member(&self, k: &Key) -> bool {
            (2..=3).contains(&k[0])
        }
        fn is_guest(&self, k: &Key) -> bool {
            (4..=59).contains(&k[0])
        }
        fn manages(&self, k: &Key, thing: &str) -> bool {
            matches!((k[0], thing), (2, "game:b"))
        }
    }
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 100, 1).unwrap();
    accept(&mut s, 50, 100, 2).unwrap();
    invite(&mut s, 1, "game:a", 101, 3).unwrap();
    tidy(&mut s, &Gone, 10);
    assert!(!reach(&s, &k(50), "game:a") && s.invites.is_empty());
    // reaching nothing, unused for years: still a guest
    tidy(&mut s, &Gone, 10 + 10 * 365 * 24 * 60 * 60);
    assert!(is_guest(&s, &k(50)));
}

#[test]
fn a_guest_goes_only_when_closed_or_removed() {
    // guest 50 closed its account (or an admin removed it) in the names log
    struct Closed;
    impl Facts for Closed {
        fn is_member(&self, k: &Key) -> bool {
            (1..=3).contains(&k[0])
        }
        fn is_guest(&self, k: &Key) -> bool {
            (4..=59).contains(&k[0]) && k[0] != 50
        }
        fn manages(&self, k: &Key, thing: &str) -> bool {
            matches!((k[0], thing), (1, "game:a") | (2, "game:b"))
        }
    }
    let mut s = Guests::default();
    invite(&mut s, 1, "game:a", 100, 1).unwrap();
    accept(&mut s, 50, 100, 2).unwrap();
    invite(&mut s, 1, "game:a", 101, 3).unwrap();
    accept(&mut s, 51, 101, 4).unwrap();
    tidy(&mut s, &Closed, 5);
    assert!(!is_guest(&s, &k(50)) && !reach(&s, &k(50), "game:a"));
    assert!(is_guest(&s, &k(51)) && reach(&s, &k(51), "game:a"));
}

#[test]
fn names() {
    assert!(valid_name("Sam") && valid_name("Ana María"));
    assert!(!valid_name("") && !valid_name(" Sam") && !valid_name("a\nb") && !valid_name(&"x".repeat(41)));
    assert!(valid_thing("game:valheim1") && !valid_thing("valheim1") && !valid_thing("game:A"));
}

fn arb_action() -> impl Strategy<Value = (u8, Action)> {
    let thing = prop_oneof![Just("game:a".to_string()), Just("game:b".to_string())];
    let who = 1u8..=6;
    let token = 100u8..104;
    prop_oneof![
        (who.clone(), thing.clone(), token.clone()).prop_map(|(w, t, tok)| (w, Action::Invite { thing: t, token: lock(tok) })),
        // with the link's secret, or a proof made for someone else
        (4u8..=6, token.clone(), any::<bool>()).prop_map(|(w, tok, own)| (w, Action::Accept { token: lock(tok), name: "G".into(),
            proof: prove(&secret(tok), &k(if own { w } else { 7 })) })),
        (who.clone(), 4u8..=6, thing.clone()).prop_map(|(w, g, t)| (w, Action::Revoke { guest: k(g), thing: t })),
        (who.clone(), token).prop_map(|(w, tok)| (w, Action::CancelInvite { token: lock(tok) })),
        (who.clone(), thing.clone()).prop_map(|(w, t)| (w, Action::Create { thing: t })),
        (who.clone(), thing.clone()).prop_map(|(w, t)| (w, Action::ChipIn { thing: t })),
        (4u8..=6).prop_map(|w| (w, Action::Leave { thing: None })),
    ]
}

proptest! {
    // the model's theorems, on the code: a guest's step adds no grant, no invite;
    // every grant was made by a member who managed the thing; and a guest out
    // of a thing stays out until a member's new invite for it is accepted
    #[test]
    fn guests_rights_hold(steps in proptest::collection::vec(arb_action(), 1..40)) {
        let mut s = Guests::default();
        let mut out_of: Vec<(Key, String)> = Vec::new();
        for (n, (signer, action)) in steps.into_iter().enumerate() {
            let before = s.clone();
            let was_guest = is_guest(&s, &k(signer));
            let e = step(signer, n as u64, action.clone());
            let r = apply(&mut s, &F, &e);
            if was_guest {
                prop_assert!(s.invites.len() <= before.invites.len());
                let accepting = matches!(action, Action::Accept { .. });
                let own = s.grants.iter().all(|g| before.grants.contains(g) || g.guest == k(signer) && accepting);
                prop_assert!(own);
            }
            for g in &s.grants {
                prop_assert!(F.is_member(&g.by) && F.manages(&g.by, &g.thing) && !F.is_member(&g.guest));
            }
            if let (Ok(()), Action::Accept { proof, token, .. }) = (&r, &action) {
                prop_assert!(*proof == prove(&[token_seed(token); 32], &k(signer)));
            }
            if let (Ok(()), Action::Revoke { guest, thing }) = (&r, &action) {
                prop_assert!(!reach(&s, guest, thing));
                out_of.push((*guest, thing.clone()));
            }
            // still out unless this step was the guest taking a fresh invite to it
            out_of.retain(|(g, t)| {
                let back = matches!((&r, &action), (Ok(()), Action::Accept { .. })) && k(signer) == *g && reach(&s, g, t);
                !back
            });
            for (g, t) in &out_of {
                prop_assert!(!reach(&s, g, t));
            }
        }
    }
}

fn token_seed(t: &Key) -> u8 {
    (100u8..104).find(|n| &lock(*n) == t).unwrap()
}

#[test]
fn a_game_servers_thing_names_its_owner() {
    let t = game_thing(&[0xab; 32], "craft");
    assert!(valid_thing(&t));
    assert_eq!(thing_owner(&t), Some([0xab; 32]));
    assert_eq!(thing_owner("game:abab:craft"), None);
    assert_eq!(thing_owner(&t.replace("game:", "site:")), None);
    assert_eq!(thing_owner(&format!("game:{}:", "ab".repeat(32))), None);
    assert_eq!(thing_owner(&format!("game:{}:Craft", "ab".repeat(32))), None);
}
