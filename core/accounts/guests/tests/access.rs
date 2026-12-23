//! What commonty-accounts-guests::access promises (the page of what each
//! place in a game may do)
use commonty_accounts_guests::access::{may, place, AccountKind, Action, Place};

#[test]
fn a_guest_never_reaches_more_than_joining() {
    for (owner, manages) in [(true, true), (true, false), (false, true)] {
        let p = place(AccountKind::Guest, owner, manages, true);
        assert_eq!(p, Place::Guest);
        assert!(may(p, Action::Join) && !may(p, Action::ChipIn) && !may(p, Action::Console));
    }
    assert_eq!(place(AccountKind::Organisation, true, true, true), Place::Nobody);
}

#[test]
fn only_the_owner_deletes_or_sees_secrets_and_chip_ins() {
    for a in [Action::Delete, Action::Secrets, Action::SeeChipIns] {
        assert!(may(Place::Owner, a));
        assert!(!may(Place::Manager, a));
    }
}
