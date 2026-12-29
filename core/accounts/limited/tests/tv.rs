//! A TV's pass (docs/design/tv.md): it reads back only as written, reaches
//! only what it names, and a box's memory of it never goes back.

use commonty_accounts_limited::list::{Auth, Refused, Stale, FRESH};
use commonty_accounts_limited::ordered::Order;
use commonty_accounts_limited::rules::{Maker, MAX_LIFE};
use commonty_accounts_limited::token::new_id;
use commonty_accounts_limited::tv::{Held, Pass, Wants, NOTE_MOST, OBJECTS_MOST};
use std::collections::BTreeSet;

const T: u64 = 1_800_000_000;
const TV: [u8; 32] = [7; 32];

fn pass() -> Pass {
    Pass::new([1; 32], [2; 32], [3; 32], &new_id().unwrap(), &TV, T).unwrap()
}
fn held(p: &Pass) -> Held {
    Held::new(p.clone(), &p.order(), T, None).unwrap()
}
fn may(h: &Held, public: &[u8; 32], wants: Wants, time: u64) -> bool {
    h.may(public, wants, Maker::Own, time).is_ok()
}

#[test]
fn a_pass_reads_back_only_as_it_was_written() {
    let p = pass().with_objects(BTreeSet::from([[1; 32], [2; 32], [9; 32]])).unwrap();
    let bytes = p.encode();
    assert_eq!(Pass::decode(&bytes).unwrap(), p);
    for n in 0..bytes.len() {
        // cut at a whole object it is another pass, with another digest
        if let Ok(q) = Pass::decode(&bytes[..n]) {
            assert_ne!(q.order(), p.order());
        }
    }
    for at in 0..bytes.len() {
        let mut bent = bytes.clone();
        bent[at] ^= 1;
        if let Ok(q) = Pass::decode(&bent) {
            assert_ne!(q.order(), p.order(), "byte {at}");
        }
    }
    // two objects the other way round, or one twice
    let n = bytes.len();
    let mut swapped = bytes.clone();
    swapped[n - 64..].rotate_left(32);
    assert!(Pass::decode(&swapped).is_err());
    assert!(Pass::decode(&[bytes.as_slice(), &[9; 32]].concat()).is_err());
}

#[test]
fn a_pass_reaches_what_it_names_and_only_its_own_tv() {
    let h = held(&pass().with_objects(BTreeSet::from([[1; 32]])).unwrap());
    assert!(may(&h, &TV, Wants::Object([1; 32]), T));
    assert!(may(&h, &TV, Wants::File("titles"), T));
    assert!(may(&h, &TV, Wants::Note(NOTE_MOST), T));
    assert!(!may(&h, &TV, Wants::Object([4; 32]), T));
    assert!(!may(&h, &TV, Wants::Note(NOTE_MOST + 1), T));
    assert!(!may(&h, &[8; 32], Wants::Object([1; 32]), T));
    assert!(h.may(&TV, Wants::File("titles"), Maker::Gone, T).is_err());
}

#[test]
fn a_pass_lasts_a_year_at_most_and_a_word_ten_seconds() {
    let p = pass();
    let e = p.keys.keys.values().next().unwrap();
    assert_eq!(e.grant.ends - e.grant.made, MAX_LIFE);
    assert_eq!(e.auth, Auth::Proof { public: "07".repeat(32) });
    let h = held(&p);
    assert!(may(&h, &TV, Wants::File("titles"), T + FRESH - 1));
    assert!(!may(&h, &TV, Wants::File("titles"), T + FRESH));
}

#[test]
fn a_removed_tv_has_no_key_and_no_objects() {
    let p = pass().with_objects(BTreeSet::from([[1; 32]])).unwrap();
    let gone = p.removed(T).unwrap();
    assert!(gone.keys.keys.is_empty() && gone.objects.is_empty() && gone.number == p.number + 1);
    assert!(!may(&held(&gone), &TV, Wants::File("titles"), T));
}

#[test]
fn what_a_box_goes_by_never_goes_back() {
    let one = pass();
    let two = one.with_objects(BTreeSet::from([[1; 32]])).unwrap();
    let mut h = held(&two);
    assert_eq!(h.renew(&one.order(), T), Err(Stale::Back));
    assert_eq!(h.renew(&Order { digest: [0; 32], ..two.order() }, T), Err(Stale::Back), "two passes under one number");
    assert_eq!(Held::new(one.clone(), &one.order(), T, Some(&h)).unwrap_err(), Stale::Back);
    assert_eq!(Held::new(one.clone(), &two.order(), T, None).unwrap_err(), Stale::Changed);
    assert_eq!(h.renew(&two.order(), T + 5), Ok(()));
    assert!(may(&h, &TV, Wants::File("titles"), T + FRESH + 4));
}

#[test]
fn a_pass_past_its_most_objects_is_not_made() {
    let many = (0..=OBJECTS_MOST as u32).map(|i| {
        let mut o = [0; 32];
        o[..4].copy_from_slice(&i.to_be_bytes());
        o
    });
    assert_eq!(pass().with_objects(many.collect()), Err(Refused::Full));
}
