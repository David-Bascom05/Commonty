use commonty_storage_core::pad::{bit_len, padme};
use proptest::prelude::*;

#[test]
fn small_and_known_lengths() {
    assert_eq!(
        (0..9).map(padme).collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4, 5, 6, 7, 8]
    );
    assert_eq!(padme(9), 10);
    assert_eq!(padme(1000), 1024);
    assert_eq!(padme(1_000_005), 1_015_808);
    assert_eq!(padme(u64::MAX), u64::MAX);
}

proptest! {
    #[test]
    fn padme_rounds_up_by_at_most_an_eighth_and_keeps_few_bits(len in 2u64..(1 << 50)) {
        let p = padme(len);
        prop_assert!(p >= len);
        prop_assert!(p - len <= len / 8 + 1);
        let e = bit_len(len) - 1;
        let s = bit_len(e);
        prop_assert_eq!(p % (1u64 << (e - s)), 0);
        prop_assert_eq!(padme(p), p);
    }
}
