use commonty_git_core::tips::{conflicts, mark, next_seq, not_behind, winner, Id, Tip};
use proptest::prelude::*;

fn id(n: u8) -> Id {
    [n; 32]
}

fn tip(n: u8, seq: u64, prev: Option<u8>) -> Tip {
    Tip {
        id: id(n),
        seq,
        prev: prev.map(id),
        settles: vec![],
        live: true,
    }
}

#[test]
fn a_line_of_pushes_ends_at_the_last() {
    let t = vec![tip(1, 1, None), tip(2, 2, Some(1)), tip(3, 3, Some(2))];
    assert_eq!(winner(&t), Some(2));
    assert!(conflicts(&t).is_empty());
    assert_eq!(next_seq(&t), Some(4));
    assert_eq!(next_seq(&[]), Some(1));
}

#[test]
fn two_devices_apart_make_one_conflict_until_settled() {
    let mut t = vec![tip(1, 1, None), tip(7, 2, Some(1)), tip(9, 2, Some(1))];
    // the higher id wins the tie
    assert_eq!(winner(&t), Some(2));
    assert_eq!(conflicts(&t), vec![1]);
    let mut settle = tip(4, 3, Some(9));
    settle.settles = vec![id(7)];
    t.push(settle);
    assert_eq!(winner(&t), Some(3));
    assert!(conflicts(&t).is_empty());
}

#[test]
fn a_deleted_branch_has_no_conflict_of_its_own() {
    let mut gone = tip(5, 2, Some(1));
    gone.live = false;
    let t = vec![tip(1, 1, None), gone];
    assert_eq!(winner(&t), Some(1));
    assert!(!t[1].live);
    assert!(conflicts(&t).is_empty());
}

#[test]
fn a_reader_refuses_to_go_back() {
    let seen = mark(&tip(5, 3, None));
    assert!(not_behind(&seen, &mark(&tip(5, 3, None))));
    assert!(not_behind(&seen, &mark(&tip(1, 4, None))));
    assert!(!not_behind(&seen, &mark(&tip(9, 2, None))));
    assert!(!not_behind(&seen, &mark(&tip(4, 3, None))));
    assert!(not_behind(&seen, &mark(&tip(6, 3, None))));
}

fn tips() -> impl Strategy<Value = Vec<Tip>> {
    prop::collection::vec((0u8..40, 0u64..6, prop::option::of(0u8..40), any::<bool>()), 0..12)
        .prop_map(|v| {
            v.into_iter()
                .map(|(n, s, p, live)| Tip {
                    id: id(n),
                    seq: s,
                    prev: p.map(id),
                    settles: vec![],
                    live,
                })
                .collect()
        })
}

proptest! {
    // every device and box agrees on the tip, whatever order records came in
    #[test]
    fn the_tip_does_not_depend_on_order(t in tips(), rot in 0usize..12) {
        let mut u = t.clone();
        if !u.is_empty() {
            let k = rot % u.len();
            u.rotate_left(k);
            u.reverse();
        }
        let a = winner(&t).map(|i| (t[i].seq, t[i].id));
        let b = winner(&u).map(|i| (u[i].seq, u[i].id));
        prop_assert_eq!(a, b);
    }

    // holding more records never gives an older tip
    #[test]
    fn more_records_never_go_back(t in tips(), more in tips()) {
        let mut all = t.clone();
        all.extend(more);
        if let Some(i) = winner(&t) {
            let j = winner(&all).unwrap();
            prop_assert!(not_behind(&mark(&t[i]), &mark(&all[j])));
        }
    }

    // the tip is one of the records, and no conflict is the tip
    #[test]
    fn conflicts_are_never_the_tip(t in tips()) {
        if let Some(w) = winner(&t) {
            for c in conflicts(&t) {
                prop_assert!(t[c].id != t[w].id);
                prop_assert!(t[c].live);
            }
        } else {
            prop_assert!(t.is_empty());
        }
    }
}
