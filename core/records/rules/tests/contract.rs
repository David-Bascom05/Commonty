//! The promises the core relies on.
use commonty_records_rules::{leave, may_forget, may_switch, most_num, saw_all, Agreed, Cut, Leaving, Need, Vote, MOST_STEP};

#[test]
fn the_rules_at_their_edges() {
    let need = |seen, need, upto| Need { seen, need, upto };
    assert!(saw_all(&[need(3, 5, 3), need(0, 9, 0)]));
    assert!(!saw_all(&[need(2, 5, 3)]));
    let open = |covered, ack| Agreed { covered, ack };
    assert!(may_forget(&[Cut { covered: 2, counted: 2 }], &[open(5, 4)]));
    assert!(!may_forget(&[Cut { covered: 1, counted: 2 }], &[open(5, 4)]));
    assert!(!may_forget(&[], &[open(4, 4)]));
    assert!(!may_forget(&[], &[open(u64::MAX, u64::MAX)]));
    let vote = |held, other| Vote { held, other };
    assert!(may_switch(true, &[vote(true, false), vote(false, true)]));
    assert!(!may_switch(false, &[vote(false, true)]));
    // whoever agreed to both may have made the first whole
    assert!(!may_switch(true, &[vote(true, true), vote(true, false), vote(false, false)]));
    let left = |ends, sent, tried, whole| {
        let l = leave(Leaving { ends, sent, tried, whole });
        (l.from, l.sure)
    };
    let open = u64::MAX;
    // two may have arrived; both held, and with the second lacking
    assert_eq!(left(open, 3, 5, 7), (5, true));
    assert_eq!(left(open, 3, 5, 4), (4, false));
    assert_eq!(left(open, 3, 0, 1), (3, false));
    assert_eq!(left(2, 3, 5, 7), (2, true));
    assert_eq!(most_num(0, &[], 0), MOST_STEP);
    assert_eq!(most_num(1, &[need(4, 0, u64::MAX), need(7, 0, 0)], 0), 6 * MOST_STEP);
    assert_eq!(most_num(1, &[need(u64::MAX, 0, 3)], 2), (5 + 2 * MOST_STEP) * MOST_STEP);
    assert_eq!(most_num(u64::MAX, &[], 0), u64::MAX);
    assert_eq!(most_num(0, &[], u64::MAX), u64::MAX);
}
