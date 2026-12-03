use commonty_storage_core::ratio::{
    apply, current, lose_new, new_complete, next_step, piece_len, ratio_for, readable, start, Rule,
    Step,
};
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Event {
    // the migrator does what next_step says
    Follow,
    // a confused or malicious caller drops an old piece early
    DropEarly(u8),
    // a new piece written before the switch did not last (a crash, a failed
    // box); after the switch losses are repair's business
    LoseNew(u8),
    // the process stops here and starts again later: nothing in memory survives
    Restart,
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        6 => Just(Event::Follow),
        1 => any::<u8>().prop_map(Event::DropEarly),
        1 => any::<u8>().prop_map(Event::LoseNew),
        1 => Just(Event::Restart),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    // property 4: old pieces stay until the new set is complete, stopped anywhere
    #[test]
    fn changing_the_ratio_is_safe(
        ok in 1u64..5, om in 0u64..3, nk in 1u64..5, nm in 0u64..3,
        events in prop::collection::vec(event(), 0..60),
    ) {
        let mut s = start(ok, om, nk, nm).unwrap();
        for e in events {
            s = match e {
                Event::Follow => apply(&s, next_step(&s)),
                Event::DropEarly(i) => apply(&s, Step::DropOld(i as u64 % (ok + om))),
                Event::LoseNew(i) if !new_complete(&s) => lose_new(&s, i as u64 % (nk + nm)),
                Event::LoseNew(_) => s.clone(),
                Event::Restart => s.clone(),
            };
            prop_assert!(readable(&s));
            if !new_complete(&s) {
                prop_assert!(s.old_have.iter().all(|&h| h));
                prop_assert_eq!(current(&s), (ok, om));
            }
        }
        // left alone it always finishes
        let mut guard = 0;
        while next_step(&s) != Step::Done {
            s = apply(&s, next_step(&s));
            guard += 1;
            prop_assert!(guard < 100);
        }
        prop_assert_eq!(current(&s), (nk, nm));
        prop_assert!(s.old_have.iter().all(|&h| !h));
    }

    #[test]
    fn pieces_cover_the_bundle(len in 0u64..10_000_000, k in 1u64..16) {
        let p = piece_len(len, k).unwrap();
        prop_assert!(p * k >= len);
        prop_assert_eq!(p % 64, 0);
        prop_assert!(p > 0);
        prop_assert!(p < len / k + 64 + 64);
    }
}

#[test]
fn deepest_folder_rule_wins() {
    let rules = vec![
        Rule {
            folder: b"photos".to_vec(),
            k: 4,
            m: 2,
        },
        Rule {
            folder: b"photos/raw".to_vec(),
            k: 2,
            m: 2,
        },
        Rule {
            folder: b"phot".to_vec(),
            k: 9,
            m: 9,
        },
    ];
    assert_eq!(ratio_for(&rules, b"photos/a.jpg"), (4, 2));
    assert_eq!(ratio_for(&rules, b"photos/raw/a.cr2"), (2, 2));
    assert_eq!(ratio_for(&rules, b"photos"), (4, 2));
    // a rule for "phot" is not a rule for "photos"
    assert_eq!(ratio_for(&rules, b"photography/x"), (2, 1));
    assert_eq!(ratio_for(&[], b"anything"), (2, 1));
}
