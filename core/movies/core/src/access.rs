//! Who can see a library (movies.md, Shared libraries), the rule every
//! device applies and the boxes' gate enforces: a person's own library only
//! they read; an organisation's library, whoever has Read on its Movies
//! thing now, and never a guest (proofs/model/Movies/Access.lean).
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Library {
    /// a person's own, by their account
    Personal(String),
    /// an organisation's, by its id
    Shared(String),
}

/// The rungs of access (accounts.md, Access), lowest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rung { Read, Write, Owner }

/// What the signed access record says now of an organisation's library.
#[derive(Clone, Debug, Default)]
pub struct Members {
    /// accounts reaching the library, with their rung
    pub rungs: BTreeMap<String, Rung>,
    /// guest accounts (they join things; they never see a library)
    pub guests: BTreeSet<String>,
}

impl Members {
    fn rung(&self, who: &str) -> Option<Rung> {
        if self.guests.contains(who) { return None; }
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

/// Adding, fixing matches, removing to Trash.
pub fn can_write(lib: &Library, who: &str, m: &Members) -> bool {
    match lib {
        Library::Personal(owner) => owner == who,
        Library::Shared(_) => m.rung(who) >= Some(Rung::Write),
    }
}

/// Emptying Trash: deleting for good.
pub fn can_delete(lib: &Library, who: &str, m: &Members) -> bool {
    match lib {
        Library::Personal(owner) => owner == who,
        Library::Shared(_) => m.rung(who) == Some(Rung::Owner),
    }
}
