use commonty_storage_core::inbox::*;
use proptest::prelude::*;

proptest! {
    #[test]
    fn seals_only_to_the_accounts_own_generation(inbox in 0u64..8, account in 0u64..8) {
        match seal_gen(inbox, account) {
            Some(g) => prop_assert!(g == inbox && g == account),
            None => prop_assert!(inbox != account),
        }
    }

    #[test]
    fn an_item_opens_on_a_device_at_or_past_its_generation(held in 0u64..8, item in 0u64..8) {
        prop_assert_eq!(takes(held, item), item <= held);
    }
}
