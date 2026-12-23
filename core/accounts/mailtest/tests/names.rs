use proptest::prelude::*;

proptest! {
    // the names log's username shape is the mail Worker's: every name the
    // table can carry is one the mail Worker takes, and nothing else is
    #[test]
    fn usernames_are_the_mail_workers(s in prop::collection::vec(prop::sample::select(b"abz09-.A_".to_vec()), 0..42)) {
        prop_assert_eq!(
            commonty_accounts_core::username::well_formed(&s),
            commonty_mail_core::address::username_ok(&s)
        );
    }
}
