//! Who may do what to a game server (games.md, Guests and Running a server).
//! A person's place is worked out from the server's record and the access
//! ladder (accounts.md, Access) before it reaches here; this says what each
//! place allows, once, for the app's buttons and every edge that checks.

/// A person's place at one server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Nobody,
    // a guest account the server's invite list names
    Guest,
    // a member the invite list names, or one whose rung reaches it as Read
    Player,
    // Manage over the server: an organisation's admin, a grant
    Manager,
    Owner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    // reach it over the network, see its address, state, players and mods
    Join,
    // start a stopped server by joining it
    Wake,
    ChipIn,
    StartStop,
    Settings,
    Console,
    Logs,
    KickBan,
    Invite,
    Mods,
    Worlds,
    Delete,
    // see who chipped in and how much, not just the total
    SeeChipIns,
    // the server's passwords (settings::secrets)
    Secrets,
}

pub fn may(place: Place, action: Action) -> bool {
    use Action::*;
    use Place::*;
    match action {
        Join | Wake => place >= Guest,
        // guests have no allowance to give
        ChipIn => place >= Player,
        StartStop | Settings | Console | Logs | KickBan | Invite | Mods | Worlds => place >= Manager,
        Delete | SeeChipIns | Secrets => place == Owner,
    }
}

/// An account's kind, as the names log records it (accounts.md, Access).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountKind {
    Person,
    Organisation,
    Guest,
}

/// A person's place from the server's record: owner, managers, the invite list.
pub fn place(kind: AccountKind, is_owner: bool, manages: bool, invited: bool) -> Place {
    match kind {
        // a guest is never more than a guest, whatever a record says
        AccountKind::Guest if invited => Place::Guest,
        AccountKind::Guest => Place::Nobody,
        AccountKind::Organisation => Place::Nobody,
        AccountKind::Person if is_owner => Place::Owner,
        AccountKind::Person if manages => Place::Manager,
        AccountKind::Person if invited => Place::Player,
        AccountKind::Person => Place::Nobody,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const ALL: [Action; 14] = [
        Action::Join,
        Action::Wake,
        Action::ChipIn,
        Action::StartStop,
        Action::Settings,
        Action::Console,
        Action::Logs,
        Action::KickBan,
        Action::Invite,
        Action::Mods,
        Action::Worlds,
        Action::Delete,
        Action::SeeChipIns,
        Action::Secrets,
    ];

    #[test]
    fn a_guest_joins_and_nothing_more() {
        for a in ALL {
            assert_eq!(may(Place::Guest, a), matches!(a, Action::Join | Action::Wake), "{a:?}");
        }
        for a in ALL {
            assert!(!may(Place::Nobody, a), "{a:?}");
        }
    }

    #[test]
    fn players_join_and_chip_in() {
        assert!(may(Place::Player, Action::ChipIn) && !may(Place::Player, Action::Console) && !may(Place::Player, Action::Logs));
        assert!(may(Place::Manager, Action::Console) && !may(Place::Manager, Action::Delete) && !may(Place::Manager, Action::SeeChipIns));
        assert!(ALL.iter().all(|&a| may(Place::Owner, a)));
    }

    // An organisation's server (decided 2026-12-19, David): its Read is a
    // place to join, as an invited member's (core/network's records); its
    // Manage is a manager's: settings, console, start and stop
    #[test]
    fn org_read_joins_and_org_manage_runs_the_server() {
        let read = place(AccountKind::Person, false, false, true);
        assert_eq!(read, Place::Player);
        assert!(may(read, Action::Join) && may(read, Action::Wake));
        for a in [Action::StartStop, Action::Settings, Action::Console, Action::Logs, Action::Invite, Action::Delete, Action::Secrets] {
            assert!(!may(read, a), "{a:?}");
        }
        let manage = place(AccountKind::Person, false, true, true);
        assert_eq!(manage, Place::Manager);
        for a in [Action::Join, Action::StartStop, Action::Settings, Action::Console] {
            assert!(may(manage, a), "{a:?}");
        }
        assert!(!may(manage, Action::Delete) && !may(manage, Action::Secrets));
    }

    proptest! {
        #[test]
        fn a_guest_account_is_never_more_than_a_guest(owner: bool, manages: bool, invited: bool) {
            let p = place(AccountKind::Guest, owner, manages, invited);
            prop_assert!(p <= Place::Guest);
            prop_assert_eq!(p == Place::Guest, invited);
        }

        #[test]
        fn rungs_only_add(i in 0usize..5, j in 0usize..5, a in 0usize..14) {
            let places = [Place::Nobody, Place::Guest, Place::Player, Place::Manager, Place::Owner];
            if i <= j && may(places[i], ALL[a]) {
                prop_assert!(may(places[j], ALL[a]));
            }
        }
    }
}
