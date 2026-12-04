use commonty_accounts_core::usage::{
    capacity, ceil_div, charge, charge_shared, limit, release, stored,
};
use proptest::prelude::*;

const TB: u64 = 1_000_000_000_000;
const GB: u64 = 1_000_000_000;

#[test]
fn design_examples() {
    // at 2+1 a 1 GB file uses 1.5 GB
    assert_eq!(stored(GB, 2, 1), Some(GB + GB / 2));
    // a member who gives 4 TB can keep about 2.7 TB of files
    let l = limit(0, 4 * TB);
    let c = capacity(l, 2, 1).unwrap();
    assert!(c > 2_666 * GB && c < 2_667 * GB);
    assert!(stored(c, 2, 1).unwrap() <= l);
    assert_eq!(stored(1, 0, 1), None);
    assert_eq!(charge(5, 10, 6), None);
    assert_eq!(charge(5, 10, 5), Some(10));
    assert_eq!(release(5, 7), 0);
    assert_eq!(charge_shared(&[0, 0, 9], &[10, 10, 10], 4), None);
    assert_eq!(
        charge_shared(&[0, 0, 9], &[10, 10, 10], 3),
        Some(vec![1, 1, 10])
    );
    assert_eq!(charge_shared(&[], &[], 2), None);
}

fn big() -> impl Strategy<Value = u64> {
    prop_oneof![Just(0u64), Just(u64::MAX), any::<u64>(), 0u64..10_000]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(5000))]

    #[test]
    fn never_above_the_limit(steps in prop::collection::vec((any::<bool>(), big()), 1..40), granted in big(), contributed in big()) {
        let l = limit(granted, contributed);
        prop_assert!(l >= contributed && l >= granted);
        let mut used = 0u64;
        for (store, n) in steps {
            if store {
                if let Some(u) = charge(used, l, n) {
                    prop_assert_eq!(u, used + n);
                    used = u;
                } else {
                    prop_assert!(used as u128 + n as u128 > l as u128);
                }
            } else {
                used = release(used, n);
            }
            prop_assert!(used <= l);
        }
    }

    #[test]
    fn stored_counts_spares(len in big(), k in 0u64..20, m in 0u64..20) {
        match stored(len, k, m) {
            Some(s) => {
                prop_assert!(k > 0);
                let piece = len.div_ceil(k) as u128;
                prop_assert_eq!(s as u128, piece * (k + m) as u128);
                prop_assert!(s as u128 >= len as u128);
            }
            None => prop_assert!(k == 0 || (len.div_ceil(k) as u128) * ((k + m) as u128) > u64::MAX as u128),
        }
    }

    #[test]
    fn capacity_fits(l in big(), k in 1u64..20, m in 0u64..20) {
        let c = capacity(l, k, m).unwrap();
        prop_assert!(stored(c, k, m).unwrap() <= l);
        // and it is the most that fits in whole stripes: one more would not
        prop_assert_eq!(c % k, 0);
        prop_assert!((c / k) as u128 * (k + m) as u128 <= l as u128);
        prop_assert!(((c / k) as u128 + 1) * (k + m) as u128 > l as u128);
    }

    #[test]
    fn shared_fits_everyone(members in prop::collection::vec((0u64..1000, 0u64..1000), 1..8), add in 0u64..5000) {
        let used: Vec<u64> = members.iter().map(|m| m.0).collect();
        let limits: Vec<u64> = members.iter().map(|m| m.1).collect();
        let share = ceil_div(add, used.len() as u64).unwrap();
        match charge_shared(&used, &limits, add) {
            Some(after) => {
                let mut total = 0;
                for i in 0..used.len() {
                    prop_assert!(after[i] <= limits[i]);
                    prop_assert_eq!(after[i], used[i] + share);
                    total += after[i] - used[i];
                }
                prop_assert!(total >= add);
            }
            None => prop_assert!((0..used.len()).any(|i| used[i] + share > limits[i])),
        }
    }
}
