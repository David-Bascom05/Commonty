use commonty_pages_core::seen::*;
use proptest::prelude::*;
use std::collections::BTreeMap;

const A: [u8; 32] = [1; 32];
const B: [u8; 32] = [2; 32];

// T9: every object taken again changes nothing
#[test]
fn replaying_objects_changes_nothing() {
    let mut s = Seen::default();
    assert_eq!(s.take(&A, 1), Take::New);
    assert_eq!(s.take(&A, 1), Take::Again);
    assert_eq!(s.take(&A, 3), Take::New);
    assert_eq!(s.take(&A, 3), Take::Again);
    let before = s.clone();
    s.take(&A, 1);
    s.take(&A, 3);
    assert_eq!(s, before);
}

// T8: a withheld update shows as a gap until it comes
#[test]
fn a_withheld_update_is_named_until_it_comes() {
    let mut s = Seen::default();
    for q in [1, 2, 4, 5] {
        s.take(&A, q);
    }
    s.take(&B, 2);
    assert_eq!(s.gaps(), vec![(A, 3), (B, 1)]);
    s.take(&A, 3);
    s.take(&B, 1);
    assert!(s.gaps().is_empty());
    assert!(s.has(&A, 5) && !s.has(&A, 6));
}

fn claim(a: u64, b: u64, h: u8) -> SnapshotClaim {
    SnapshotClaim { covers: BTreeMap::from([(A, a), (B, b)]), state_hash: [h; 32] }
}

fn seen(a: u64, b: u64) -> Seen {
    let mut s = Seen::default();
    for q in 1..=a {
        s.take(&A, q);
    }
    for q in 1..=b {
        s.take(&B, q);
    }
    s
}

// T7: a snapshot that drops something is flagged by a device that holds the
// updates, and a device that cannot check says so
#[test]
fn a_rewritten_snapshot_is_flagged_by_a_device_with_the_updates() {
    let s = seen(5, 3);
    assert_eq!(judge(&s, &claim(5, 3, 9), Some([9; 32])), Verdict::Matches);
    assert_eq!(judge(&s, &claim(5, 3, 8), Some([9; 32])), Verdict::Rewritten);
    assert_eq!(judge(&seen(4, 3), &claim(5, 3, 9), None), Verdict::CannotCheck);
    // an old snapshot is ignored, and still flagged when its state is wrong
    assert_eq!(judge(&seen(6, 3), &claim(5, 3, 9), Some([9; 32])), Verdict::Older);
    assert_eq!(judge(&seen(6, 3), &claim(5, 3, 8), Some([9; 32])), Verdict::Rewritten);
}

#[test]
fn loading_a_snapshot_counts_what_it_covers() {
    let mut s = Seen::default();
    s.take(&A, 7);
    s.take_snapshot(&BTreeMap::from([(A, 5), (B, 2)]));
    assert!(s.has(&A, 5) && s.has(&A, 7) && !s.has(&A, 6) && s.has(&B, 2));
    assert_eq!(s.gaps(), vec![(A, 6)]);
    assert_ne!(version_hash(&BTreeMap::from([(A, 5)])), version_hash(&BTreeMap::from([(A, 6)])));
}

proptest! {
    // T10's bookkeeping: any order, any repeats, the same result
    #[test]
    fn any_order_and_repeats_give_the_same_seen(mut order in proptest::collection::vec(1u64..40, 1..120), seed in 0u64..1000) {
        let mut a = Seen::default();
        for q in &order { a.take(&A, *q); }
        order.rotate_left((seed as usize) % order.len());
        order.extend(order.clone());
        let mut b = Seen::default();
        for q in &order { b.take(&A, *q); }
        prop_assert_eq!(a.gaps(), b.gaps());
        for q in 1..40 { prop_assert_eq!(a.has(&A, q), b.has(&A, q)); }
    }
}
