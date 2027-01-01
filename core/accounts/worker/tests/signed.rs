// What each signature in the accounts service is over: change any one thing
// said and the bytes to sign are others, and no kind of message reads as
// another.
use commonty_accounts_worker::numbers;
use commonty_accounts_worker::orgs::{self, Seen};
use commonty_accounts_worker::wire::{self, heads_part, Record, SignedHead};
use ed25519_dalek::SigningKey;

const A: [u8; 32] = [1; 32];
const B: [u8; 32] = [2; 32];
const C: [u8; 32] = [3; 32];
const D: [u8; 32] = [4; 32];
const Z: [u8; 32] = [9; 32];

#[test]
fn every_part_of_a_signed_message_is_under_its_signature() {
    let seen = Seen { names: 5, head: D, at: 6 };
    let cases: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("page", {
            let f = |o, r, from, a, by, at| orgs::page_bytes(o, r, from, a, by, at);
            vec![f(&A, &B, 1, &C, &D, 2), f(&Z, &B, 1, &C, &D, 2), f(&A, &Z, 1, &C, &D, 2), f(&A, &B, 9, &C, &D, 2),
                f(&A, &B, 1, &Z, &D, 2), f(&A, &B, 1, &C, &Z, 2), f(&A, &B, 1, &C, &D, 9)]
        }),
        ("place", {
            let f = |o, r, i, h, p| orgs::attest_bytes(o, r, i, h, p);
            vec![f(&A, &B, 1, &C, &D), f(&Z, &B, 1, &C, &D), f(&A, &Z, 1, &C, &D), f(&A, &B, 9, &C, &D),
                f(&A, &B, 1, &Z, &D), f(&A, &B, 1, &C, &Z)]
        }),
        ("change", {
            let f = |o, r, i, a, by, op, s: &Seen| orgs::change_bytes(o, r, i, a, by, op, s);
            vec![f(&A, &B, 1, &C, &D, "x", &seen), f(&Z, &B, 1, &C, &D, "x", &seen), f(&A, &Z, 1, &C, &D, "x", &seen),
                f(&A, &B, 9, &C, &D, "x", &seen), f(&A, &B, 1, &Z, &D, "x", &seen), f(&A, &B, 1, &C, &Z, "x", &seen),
                f(&A, &B, 1, &C, &D, "y", &seen), f(&A, &B, 1, &C, &D, "x", &Seen { names: 9, ..seen }),
                f(&A, &B, 1, &C, &D, "x", &Seen { head: Z, ..seen }), f(&A, &B, 1, &C, &D, "x", &Seen { at: 9, ..seen })]
        }),
        ("mine", {
            let f = |o, a, by, at| orgs::mine_bytes(o, a, by, at);
            vec![f(&A, &B, &C, 1), f(&Z, &B, &C, 1), f(&A, &Z, &C, 1), f(&A, &B, &Z, 1), f(&A, &B, &C, 9)]
        }),
        ("rotate", {
            let f = |o, a, by, r, w, seq| wire::rotate_bytes(o, a, by, r, w, seq);
            vec![f(&A, &B, &C, &D, &A, 1), f(&Z, &B, &C, &D, &A, 1), f(&A, &Z, &C, &D, &A, 1), f(&A, &B, &Z, &D, &A, 1),
                f(&A, &B, &C, &Z, &A, 1), f(&A, &B, &C, &D, &Z, 1), f(&A, &B, &C, &D, &A, 9)]
        }),
        ("ask root", {
            let f = |o, a, by, r, seq| wire::ask_root_bytes(o, a, by, r, seq);
            vec![f(&A, &B, &C, &D, 1), f(&Z, &B, &C, &D, 1), f(&A, &Z, &C, &D, 1), f(&A, &B, &Z, &D, 1),
                f(&A, &B, &C, &Z, 1), f(&A, &B, &C, &D, 9)]
        }),
        ("password", {
            let f = |o, a, by, seq, r: &[u8]| wire::register_bytes(o, a, by, seq, r);
            vec![f(&A, &B, &C, 1, b"r"), f(&Z, &B, &C, 1, b"r"), f(&A, &Z, &C, 1, b"r"), f(&A, &B, &Z, 1, b"r"),
                f(&A, &B, &C, 9, b"r"), f(&A, &B, &C, 1, b"s")]
        }),
        ("email", {
            let f = |o, a, by, seq, e| wire::email_bytes(o, a, by, seq, e);
            vec![f(&A, &B, &C, 1, "e"), f(&Z, &B, &C, 1, "e"), f(&A, &Z, &C, 1, "e"), f(&A, &B, &Z, 1, "e"),
                f(&A, &B, &C, 9, "e"), f(&A, &B, &C, 1, "f")]
        }),
        ("invites", {
            let f = |o, a, by, at| wire::invites_bytes(o, a, by, at);
            vec![f(&A, &B, &C, 1), f(&Z, &B, &C, 1), f(&A, &Z, &C, 1), f(&A, &B, &Z, 1), f(&A, &B, &C, 9)]
        }),
        ("tmdb", {
            let f = |o, a, by, at| wire::tmdb_bytes(o, a, by, at);
            vec![f(&A, &B, &C, 1), f(&Z, &B, &C, 1), f(&A, &Z, &C, 1), f(&A, &B, &Z, 1), f(&A, &B, &C, 9)]
        }),
        ("hold", vec![wire::hold_bytes(&A, &B, b"n"), wire::hold_bytes(&Z, &B, b"n"), wire::hold_bytes(&A, &Z, b"n"), wire::hold_bytes(&A, &B, b"m")]),
        ("head", vec![wire::head_bytes(&A, 1, &B, 2), wire::head_bytes(&Z, 1, &B, 2), wire::head_bytes(&A, 9, &B, 2),
            wire::head_bytes(&A, 1, &Z, 2), wire::head_bytes(&A, 1, &B, 9)]),
        ("number", {
            let f = |r: u8, s, a, t| numbers::request_bytes(&[r; 16], s, a, t);
            vec![f(1, &B, &C, 2), f(9, &B, &C, 2), f(1, &Z, &C, 2), f(1, &B, &Z, 2), f(1, &B, &C, 9)]
        }),
    ];
    let mut all = Vec::new();
    for (name, said) in cases {
        for (i, bytes) in said.into_iter().enumerate() {
            assert!(!all.contains(&bytes), "{name} {i} is the bytes of another");
            all.push(bytes);
        }
    }
}

#[test]
fn two_heads_of_one_length_part_and_a_head_lies_on_its_own_log_only() {
    let k = SigningKey::from_bytes(&A);
    let head = SignedHead::sign(&A, &k, 3, &B, 7);
    assert!(heads_part(&head, &SignedHead::sign(&A, &k, 3, &C, 7)));
    assert!(heads_part(&head, &SignedHead::sign(&A, &k, 3, &B, 8)));
    assert!(!heads_part(&head, &head));
    assert!(!heads_part(&head, &SignedHead::sign(&A, &k, 4, &C, 8)));

    let none: &[Record] = &[];
    assert!(SignedHead::sign(&A, &k, 0, &[0; 32], 0).on(none));
    assert!(!SignedHead::sign(&A, &k, 0, &B, 0).on(none));
    assert!(!SignedHead::sign(&A, &k, 0, &[0; 32], 1).on(none));

    // at a length past none, the record there has the head's hash and time
    let log = [Record { index: 0, at: 7, signed: Default::default(), hash: "02".repeat(32) }];
    assert!(SignedHead::sign(&A, &k, 1, &B, 7).on(&log));
    assert!(!SignedHead::sign(&A, &k, 1, &C, 7).on(&log));
    assert!(!SignedHead::sign(&A, &k, 1, &B, 8).on(&log));
    assert!(!SignedHead::sign(&A, &k, 2, &B, 7).on(&log));
}
