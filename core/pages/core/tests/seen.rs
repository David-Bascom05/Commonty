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
    assert_eq!(s.gaps(), vec![(A, 3, 3), (B, 1, 1)]);
    s.take(&A, 3);
    s.take(&B, 1);
    assert!(s.gaps().is_empty());
    assert!(s.has(&A, 5) && !s.has(&A, 6));
}

// a sequence number far ahead is refused, and a long run of missing numbers
// is one entry, so neither costs the receiver more than one step
#[test]
fn a_far_jump_is_refused_and_gaps_come_as_runs() {
    let mut s = Seen::default();
    s.take(&A, 1);
    assert_eq!(s.take(&A, u64::MAX), Take::TooFar);
    assert_eq!(s.take(&A, 2 + MAX_AHEAD), Take::TooFar);
    assert_eq!(s.take(&A, 1 + MAX_AHEAD), Take::New);
    s.take(&A, 50);
    assert_eq!(s.gaps(), vec![(A, 2, 49), (A, 51, MAX_AHEAD)]);
    assert!(!s.has(&A, u64::MAX));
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
    s.take_snapshot(&BTreeMap::from([(A, 5), (B, 2)])).unwrap();
    assert!(s.has(&A, 5) && s.has(&A, 7) && !s.has(&A, 6) && s.has(&B, 2));
    assert_eq!(s.gaps(), vec![(A, 6, 6)]);
    assert_ne!(version_hash(&BTreeMap::from([(A, 5)])), version_hash(&BTreeMap::from([(A, 6)])));
}

proptest! {
    // T10's bookkeeping: any order, any repeats, the same result
    #[test]
    fn any_order_and_repeats_give_the_same_seen(mut order in proptest::collection::vec(1u64..40, 1..120), seed in 0u64..1000) {
        let mut a = Seen::default();
        for q in &order { a.take(&A, *q); }
        let n = order.len();
        order.rotate_left((seed as usize) % n);
        order.extend(order.clone());
        let mut b = Seen::default();
        for q in &order { b.take(&A, *q); }
        prop_assert_eq!(a.gaps(), b.gaps());
        for q in 1..40 { prop_assert_eq!(a.has(&A, q), b.has(&A, q)); }
    }
}

// A snapshot's claim is checked whole and never makes a real update look already seen

#[test]
fn a_claim_too_far_ahead_is_refused_as_a_unit() {
    let mut s = Seen::default();
    s.take(&A, 1);
    let before = s.clone();
    // one honest number and one a lifetime ahead: neither is taken
    let r = s.take_snapshot(&BTreeMap::from([(A, 3), (B, MAX_AHEAD + 5)]));
    assert!(matches!(r, Err(SnapshotRefused::TooFar { .. })), "{r:?}");
    assert_eq!(s, before, "a refused claim changes nothing");
    // the number that overflows the sum is refused too, not wrapped
    assert!(s.take_snapshot(&BTreeMap::from([(A, u64::MAX)])).is_err());
    assert_eq!(s, before);
}

#[test]
fn a_claim_about_another_devices_future_never_drops_its_real_updates() {
    // a writer of snapshots claims B is at 90,000 when B has made 3 updates: within the limit, so taken as claimed
    let mut s = Seen::default();
    s.take_snapshot(&BTreeMap::from([(B, 90_000)])).unwrap();
    // B's real updates 1, 2, 3 arrive later: each is taken (the claim does not make them "seen")
    assert_eq!(s.take(&B, 1), Take::New);
    assert_eq!(s.take(&B, 2), Take::New);
    assert_eq!(s.take(&B, 3), Take::New);
    // and what the snapshot claims but this device never held is named, to be fetched
    assert_eq!(s.to_fetch(), vec![(B, 4, 90_000)]);
    // a second claim cannot reach further than the first plus the limit
    assert!(s.take_snapshot(&BTreeMap::from([(B, 90_000 + MAX_AHEAD + 1)])).is_err());
}

#[test]
fn the_honest_late_joiner_still_works() {
    let mut s = Seen::default();
    s.take_snapshot(&BTreeMap::from([(A, 50), (B, 7)])).unwrap();
    assert!(s.has(&A, 50) && s.has(&B, 7) && !s.has(&A, 51));
    assert_eq!(s.gaps(), vec![]);
    // updates after the snapshot come in order, none missing, none refused
    assert_eq!(s.take(&A, 51), Take::New);
    assert_eq!(s.take(&A, 52), Take::New);
    assert_eq!(s.take(&B, 8), Take::New);
    assert_eq!(s.gaps(), vec![]);
    // one that skips is a gap, as before
    s.take(&A, 55);
    assert_eq!(s.gaps(), vec![(A, 53, 54)]);
    // an honest device far along (200,000 updates) is claimed and then continued
    let mut late = Seen::default();
    late.take_snapshot(&BTreeMap::from([(A, 100_000)])).unwrap();
    late.take_snapshot(&BTreeMap::from([(A, 200_000)])).unwrap();
    assert_eq!(late.take(&A, 200_001), Take::New);
}
