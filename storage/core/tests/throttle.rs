use commonty_storage_core::nearest::{by_distance, nearest};
use commonty_storage_core::throttle::{refill, take, Bucket};
use proptest::prelude::*;

fn any_u64() -> impl Strategy<Value = u64> {
    prop_oneof![Just(0u64), Just(u64::MAX), any::<u64>(), 0u64..1000]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    // repair never moves more than the burst plus the rate times the time
    #[test]
    fn repair_stays_within_its_budget(rate in 1u64..1000, burst in 1u64..5000, steps in prop::collection::vec((0u64..20, 1u64..5000), 1..60)) {
        let mut b = Bucket { tokens: burst, last: 0 };
        let mut now = 0;
        let mut granted: u64 = 0;
        for (dt, want) in steps {
            now += dt;
            let want = want.min(burst);
            let (ok, nb) = take(b, now, rate, burst, want);
            if ok {
                granted += want;
            }
            prop_assert!(nb.tokens <= burst);
            b = nb;
        }
        prop_assert!(granted <= burst + rate * now);
    }

    // and it is never stuck: waiting long enough lets any request through
    #[test]
    fn a_request_goes_through_after_waiting(rate in 1u64..1000, burst in 1u64..5000, want in 1u64..20000, tokens in 0u64..5000) {
        let b = Bucket { tokens: tokens.min(burst), last: 10 };
        let wait = want.min(burst) / rate + 1;
        prop_assert!(take(b, 10 + wait, rate, burst, want).0);
    }

    #[test]
    fn throttle_is_total(t in any_u64(), last in any_u64(), now in any_u64(), rate in any_u64(), burst in any_u64(), want in any_u64()) {
        let b = Bucket { tokens: t, last };
        let r = refill(b, now, rate, burst);
        prop_assert!(r.tokens <= burst || r.tokens == t.min(burst));
        let _ = take(b, now, rate, burst, want);
    }

    #[test]
    fn nearest_pieces_first(distance in prop::collection::vec(prop_oneof![Just(u64::MAX), 0u64..5], 0..12), k in 0u64..12) {
        let order = by_distance(&distance);
        prop_assert_eq!(order.len(), distance.len());
        for w in order.windows(2) {
            let (a, b) = (w[0] as usize, w[1] as usize);
            prop_assert!(distance[a] < distance[b] || (distance[a] == distance[b] && a < b));
        }
        let picked = nearest(&distance, k);
        let held = distance.iter().filter(|d| **d != u64::MAX).count() as u64;
        prop_assert_eq!(picked.len() as u64, k.min(held));
        for p in &picked {
            prop_assert!(distance[*p as usize] != u64::MAX);
            // nothing left out is strictly nearer than something taken
            for (i, d) in distance.iter().enumerate() {
                if !picked.contains(&(i as u64)) && *d != u64::MAX {
                    prop_assert!(*d >= distance[*p as usize]);
                }
            }
        }
    }
}

#[test]
fn ties_go_to_data_pieces() {
    assert_eq!(nearest(&[5, 5, 1, 5], 2), vec![2, 0]);
    assert_eq!(nearest(&[u64::MAX, 3, 3], 2), vec![1, 2]);
    assert_eq!(nearest(&[], 3), Vec::<u64>::new());
}
