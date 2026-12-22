//! Projects' rungs and Pages' levels are one ladder (docs/design/projects.md,
//! Build plan; pages.md, Permissions): this maps one onto the other and the
//! tests hold the two judgements together, so the store can move onto Pages'
//! boundaries without a person's rights changing
use crate::model::Rung;
use commonty_accounts_core::access::Rung as Shared;
use commonty_pages_core::access::{self, Level};

/// The Pages level a Projects rung holds; None for no access
pub fn level(r: Rung) -> Option<Level> {
    match r {
        Rung::None => None,
        Rung::Read => Some(Level::View),
        Rung::Comment => Some(Level::Comment),
        Rung::Write => Some(Level::Edit),
        Rung::Manage | Rung::Owner => Some(Level::Full),
    }
}

/// The rung a Pages level holds (Full is Manage: ownership is the account's)
pub fn rung(l: Option<Level>) -> Rung {
    match l.map(access::rung) {
        None => Rung::None,
        Some(Shared::Read) => Rung::Read,
        Some(Shared::Comment) => Rung::Comment,
        Some(Shared::Write) => Rung::Write,
        Some(Shared::Manage | Shared::Owner) => Rung::Manage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_pages_core::access::{allows, Action, Kind};

    const ALL: [Rung; 6] = [Rung::None, Rung::Read, Rung::Comment, Rung::Write, Rung::Manage, Rung::Owner];

    #[test]
    fn a_rung_keeps_its_place_on_pages_ladder() {
        for r in ALL {
            let back = rung(level(r));
            assert_eq!(back, if r == Rung::Owner { Rung::Manage } else { r });
        }
        // a higher rung never holds a lower level (Owner and Manage are both Full)
        for a in ALL {
            for b in ALL {
                if a <= b {
                    assert!(level(a) <= level(b), "{a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn pages_judges_each_rung_as_projects_does() {
        for r in ALL {
            let l = level(r);
            for kind in [Kind::Person, Kind::Guest] {
                assert_eq!(allows(l, kind, Action::Read), r >= Rung::Read);
                assert_eq!(allows(l, kind, Action::Comment), r >= Rung::Comment);
                assert_eq!(allows(l, kind, Action::Edit), r >= Rung::Write);
                // a guest never creates or shares, whatever its level
                assert_eq!(allows(l, kind, Action::Create), kind == Kind::Person && r >= Rung::Write);
                assert_eq!(allows(l, kind, Action::Share), kind == Kind::Person && r >= Rung::Manage);
            }
        }
    }
}
