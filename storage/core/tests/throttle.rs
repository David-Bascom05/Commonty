use commonty_storage_core::nearest::{by_distance, nearest};
use commonty_storage_core::throttle::{refill, take, Bucket};
use proptest::prelude::*;

fn any_u64() -> impl Strategy<Value = u64> {
    prop_oneof![Just(0u64), Just(u64::MAX), any::<u64>(), 0u64..1000]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    // exact budget: over every window of the run, at most the burst plus the
    // rate times the window's seconds goes through, whatever is asked
    #[test]
    fn granted_bytes_in_any_window_stay_within_the_budget(rate in 1u64..1000, burst in 1u64..5000, steps in prop::collection::vec((0u64..20, 1u64..12000), 1..50)) {
        let mut b = Bucket { tokens: burst, last: 0 };
        let mut now = 0;
        let mut grants: Vec<(u64, u64)> = vec![];
        for (dt, want) in steps {
            now += dt;
            let (ok, nb) = take(b, now, rate, burst, want);
            if ok {
                prop_assert!(want <= burst);
                grants.push((now, want));
            }
            prop_assert!(nb.tokens <= burst);
            b = nb;
        }
        for a in 0..grants.len() {
            let mut sum = 0;
            for g in &grants[a..] {
                sum += g.1;
                prop_assert!(sum <= burst + rate * (g.0 - grants[a].0));
            }
        }
    }

    // and never stuck: any request up to the burst goes through after waiting
    #[test]
    fn a_request_goes_through_after_waiting(rate in 1u64..1000, burst in 1u64..5000, want in 1u64..5000, tokens in 0u64..5000) {
        let want = want.min(burst);
        let b = Bucket { tokens: tokens.min(burst), last: 10 };
        let wait = want / rate + 1;
        prop_assert!(take(b, 10 + wait, rate, burst, want).0);
    }

    #[test]
    fn more_than_the_burst_is_refused(rate in 1u64..1000, burst in 1u64..5000, extra in 1u64..5000, wait in 0u64..100_000) {
        let b = Bucket { tokens: burst, last: 0 };
        prop_assert!(!take(b, wait, rate, burst, burst + extra).0);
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
