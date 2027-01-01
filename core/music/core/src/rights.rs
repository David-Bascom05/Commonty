//! Who may add, edit and delete in a shared library (music.md, Rights in a
//! shared library). Each right is given, per space by its admins, to
//! owners and admins, to every member, or to named members; owners and
//! admins always hold all three. Every right also needs storage's Write on
//! the library, which the box gate checks: the rights narrow Write, never
//! widen it.
//!
//! Every device folds a track's signed versions by the same rule: a
//! version is taken only from a writer who held the right its change needs
//! both at the record position the version names and at the position the
//! record had when storage took the version in, the named position never
//! after that one nor before the last version taken. So a writer whose
//! right was taken away cannot name an old position to be believed: the
//! position storage recorded at ingest is not theirs to pick. Anything else
//! is ignored and named (proofs/model/Music/Rights.lean).
use crate::access::Rung;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "to", content = "people")]
pub enum Holders {
    /// owners and admins only
    Managers,
    /// every member (and owners and admins)
    Everyone,
    /// these members by account (and owners and admins)
    Named(BTreeSet<String>),
}

/// The three rights, as the organisation's signed record holds them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rights {
    pub add: Holders,
    pub edit: Holders,
    pub delete: Holders,
}

/// Most named members one right may list (the record's size stays small).
pub const MAX_NAMED: usize = 256;

impl Default for Rights {
    /// David's default: every member adds; owners and admins edit and delete.
    fn default() -> Rights {
        Rights { add: Holders::Everyone, edit: Holders::Managers, delete: Holders::Managers }
    }
}

impl Rights {
    pub fn valid(&self) -> bool {
        [&self.add, &self.edit, &self.delete].iter().all(|h| match h {
            Holders::Named(s) => s.len() <= MAX_NAMED && s.iter().all(|a| crate::names::ok_id(a)),
            _ => true,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Admin,
    Member,
    Guest,
}

/// One writer as the record stood at a position: their role, their rung
/// on the library, and the rights then.
#[derive(Clone, Debug)]
pub struct Standing {
    pub role: Option<Role>,
    pub rung: Option<Rung>,
    pub rights: Rights,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Add,
    Edit,
    Trash,
    /// back out of Trash: the delete right, as whoever may trash may undo it
    Restore,
}

pub fn holds(h: &Holders, who: &str, role: Role) -> bool {
    match role {
        Role::Owner | Role::Admin => true,
        Role::Guest => false,
        Role::Member => match h {
            Holders::Managers => false,
            Holders::Everyone => true,
            Holders::Named(s) => s.contains(who),
        },
    }
}

/// Whether `who`, standing as `s`, may do `a` in a shared library.
pub fn may(a: Action, who: &str, s: &Standing) -> bool {
    let Some(role) = s.role else { return false };
    if s.rung < Some(Rung::Write) {
        return false;
    }
    let h = match a {
        Action::Add => &s.rights.add,
        Action::Edit => &s.rights.edit,
        Action::Trash | Action::Restore => &s.rights.delete,
    };
    holds(h, who, role)
}

/// The changes a version makes after the one before it.
pub fn actions(prev: Option<bool>, trashed: bool) -> Vec<Action> {
    match (prev, trashed) {
        (None, false) => vec![Action::Add],
        (None, true) => vec![Action::Add, Action::Trash],
        (Some(false), false) | (Some(true), true) => vec![Action::Edit],
        (Some(false), true) => vec![Action::Trash],
        (Some(true), false) => vec![Action::Restore],
    }
}

/// One signed version of an entry: who wrote it, the record position it
/// names, the record position storage had when it took the version in
/// (its ordering receipt, never the writer's claim), whether it puts the
/// entry in Trash, and its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version<T> {
    pub writer: String,
    pub position: u64,
    pub ingested: u64,
    pub trashed: bool,
    pub body: T,
}

/// A version not taken, and the change it tried: for the window to say who
/// tried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ignored {
    pub writer: String,
    pub position: u64,
    pub action: Action,
    /// the named position was after the ingest one, or before the last
    /// version taken
    pub misplaced: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folded<T> {
    pub current: Option<Version<T>>,
    pub ignored: Vec<Ignored>,
}

/// Fold an entry's versions, in the order storage gives them. In a person's
/// own library only the person writes; in a shared one `standing` says
/// where each writer stood at a position.
pub fn fold<T: Clone>(lib: &crate::access::Library, versions: &[Version<T>], standing: impl Fn(&str, u64) -> Standing) -> Folded<T> {
    let mut current: Option<Version<T>> = None;
    let mut ignored = Vec::new();
    for v in versions {
        let acts = actions(current.as_ref().map(|c| c.trashed), v.trashed);
        let refused = match lib {
            crate::access::Library::Personal(owner) => (v.writer != *owner).then(|| acts[0]),
            crate::access::Library::Shared(_) => {
                let floor = current.as_ref().map_or(0, |c| c.position);
                if v.position > v.ingested || v.position < floor {
                    ignored.push(Ignored { writer: v.writer.clone(), position: v.position, action: acts[0], misplaced: true });
                    continue;
                }
                let named = standing(&v.writer, v.position);
                let then = standing(&v.writer, v.ingested);
                acts.iter().copied().find(|a| !may(*a, &v.writer, &named) || !may(*a, &v.writer, &then))
            }
        };
        match refused {
            None => current = Some(v.clone()),
            Some(action) => ignored.push(Ignored { writer: v.writer.clone(), position: v.position, action, misplaced: false }),
        }
    }
    Folded { current, ignored }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::Library;

    fn st(role: Role, rung: Rung, rights: &Rights) -> Standing {
        Standing { role: Some(role), rung: Some(rung), rights: rights.clone() }
    }

    #[test]
    fn defaults() {
        let r = Rights::default();
        let m = st(Role::Member, Rung::Write, &r);
        assert!(may(Action::Add, "m", &m));
        assert!(!may(Action::Edit, "m", &m) && !may(Action::Trash, "m", &m) && !may(Action::Restore, "m", &m));
        let a = st(Role::Admin, Rung::Write, &r);
        assert!([Action::Add, Action::Edit, Action::Trash, Action::Restore].iter().all(|x| may(*x, "a", &a)));
        // a member with only Read writes nothing, whatever the rights
        let open = Rights { add: Holders::Everyone, edit: Holders::Everyone, delete: Holders::Everyone };
        assert!(!may(Action::Add, "m", &st(Role::Member, Rung::Read, &open)));
        assert!(!may(Action::Add, "g", &st(Role::Guest, Rung::Write, &open)));
    }

    #[test]
    fn named() {
        let r = Rights { add: Holders::Named(["ann".to_string()].into()), ..Rights::default() };
        assert!(may(Action::Add, "ann", &st(Role::Member, Rung::Write, &r)));
        assert!(!may(Action::Add, "bo", &st(Role::Member, Rung::Write, &r)));
        assert!(may(Action::Add, "own", &st(Role::Owner, Rung::Owner, &r)));
    }

    #[test]
    fn fold_ignores_and_names() {
        let lib = Library::Shared("fam".into());
        let r = Rights::default();
        let who = |w: &str, _p: u64| match w {
            "admin" => st(Role::Admin, Rung::Write, &r),
            _ => st(Role::Member, Rung::Write, &r),
        };
        let v = |w: &str, p: u64, t: bool, b: &str| Version { writer: w.into(), position: p, ingested: p, trashed: t, body: b.to_string() };
        let f = fold(&lib, &[v("mem", 1, false, "a"), v("mem", 2, false, "b"), v("admin", 3, false, "c"), v("mem", 4, true, "c")], who);
        assert_eq!(f.current.unwrap().body, "c");
        assert_eq!(f.ignored.iter().map(|i| (i.writer.as_str(), i.action)).collect::<Vec<_>>(), vec![("mem", Action::Edit), ("mem", Action::Trash)]);
        let own = Library::Personal("me".into());
        let f = fold(&own, &[v("me", 0, false, "a"), v("you", 0, false, "x")], who);
        assert_eq!(f.current.unwrap().body, "a");
        assert_eq!(f.ignored.len(), 1);
    }

    #[test]
    fn rights_serialise() {
        let r = Rights { add: Holders::Named(["a".to_string()].into()), ..Rights::default() };
        let j = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Rights>(&j).unwrap(), r);
        assert!(r.valid());
    }
}
