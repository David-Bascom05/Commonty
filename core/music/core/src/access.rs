//! Who can see a library (music.md, Shape and Rights in a shared library),
//! the rule every device applies and the boxes' gate enforces: a person's
//! own library only they read; an organisation's library, whoever has Read
//! on its Music thing now, and never a guest
//! (proofs/model/Music/Access.lean).
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Library {
    /// a person's own, by their account
    Personal(String),
    /// an organisation's, by its id
    Shared(String),
}

/// The rungs of storage access (accounts.md, Access), lowest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rung {
    Read,
    Write,
    Owner,
}

/// What the signed access record says now of an organisation's library.
#[derive(Clone, Debug, Default)]
pub struct Members {
    /// accounts reaching the library, with their rung
    pub rungs: BTreeMap<String, Rung>,
    /// guest accounts (they join things; they never see a library)
    pub guests: BTreeSet<String>,
}

impl Members {
    pub fn rung(&self, who: &str) -> Option<Rung> {
        if self.guests.contains(who) {
            return None;
        }
        self.rungs.get(who).copied()
    }
}

/// `who`: an account, or (for a box) its owner, which may be the
/// organisation itself.
pub fn can_see(lib: &Library, who: &str, m: &Members) -> bool {
    match lib {
        Library::Personal(owner) => owner == who,
        Library::Shared(org) => org == who || m.rung(who).is_some(),
    }
}

/// Storage's Write, which the box gate checks for any write. Music's own
/// rights (rights.rs) narrow it; they never widen it.
pub fn can_store(lib: &Library, who: &str, m: &Members) -> bool {
    match lib {
        Library::Personal(owner) => owner == who,
        Library::Shared(_) => m.rung(who) >= Some(Rung::Write),
    }
}

/// Emptying Trash and freeing bytes: Owner, as all shared content.
pub fn can_free(lib: &Library, who: &str, m: &Members) -> bool {
    match lib {
        Library::Personal(owner) => owner == who,
        Library::Shared(_) => m.rung(who) == Some(Rung::Owner),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        let mut m = Members::default();
        m.rungs.insert("ann".into(), Rung::Write);
        m.rungs.insert("bo".into(), Rung::Read);
        m.rungs.insert("gus".into(), Rung::Write);
        m.guests.insert("gus".into());
        let fam = Library::Shared("fam".into());
        assert!(can_see(&fam, "ann", &m) && can_see(&fam, "bo", &m) && !can_see(&fam, "gus", &m) && !can_see(&fam, "eve", &m));
        assert!(can_store(&fam, "ann", &m) && !can_store(&fam, "bo", &m) && !can_store(&fam, "gus", &m));
        assert!(!can_free(&fam, "ann", &m));
        let own = Library::Personal("ann".into());
        assert!(can_see(&own, "ann", &m) && !can_see(&own, "bo", &m));
    }
}
