//! The promises the core relies on.
use commonty_records_rules::{may_forget, most_num, saw_all, Agreed, Cut, Need, MOST_STEP};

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
    assert_eq!(most_num(0, &[], 0), MOST_STEP);
    assert_eq!(most_num(1, &[need(4, 0, u64::MAX), need(7, 0, 0)], 0), 6 * MOST_STEP);
    assert_eq!(most_num(1, &[need(u64::MAX, 0, 3)], 2), (5 + 2 * MOST_STEP) * MOST_STEP);
    assert_eq!(most_num(u64::MAX, &[], 0), u64::MAX);
    assert_eq!(most_num(0, &[], u64::MAX), u64::MAX);
}
