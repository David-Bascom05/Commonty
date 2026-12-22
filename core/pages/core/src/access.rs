// Levels and permission boundaries (docs/design/pages.md, Permissions and
// keys). A boundary is one shared-content namespace: the pages under it share
// its keys. Projects uses the same model, so this interface stays stable.

use commonty_accounts_core::access::Rung;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub type Who = [u8; 32];
pub type BoundaryId = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    View,
    Comment,
    Edit,
    Full,
}

pub fn rung(l: Level) -> Rung {
    match l {
        Level::View => Rung::Read,
        Level::Comment => Rung::Comment,
        Level::Edit => Rung::Write,
        Level::Full => Rung::Manage,
    }
}

pub fn from_rung(r: Rung) -> Level {
    match r {
        Rung::Read => Level::View,
        Rung::Comment => Level::Comment,
        Rung::Write => Level::Edit,
        Rung::Manage | Rung::Owner => Level::Full,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Person,
    Guest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    Read,
    Comment,
    Edit,
    // a new page, database row or boundary: never a guest (accounts.md, Access)
    Create,
    Share,
    Restrict,
    Publish,
    Delete,
}

pub fn allows(level: Option<Level>, kind: Kind, act: Action) -> bool {
    let Some(l) = level else { return false };
    let need = match act {
        Action::Read => Level::View,
        Action::Comment => Level::Comment,
        Action::Edit => Level::Edit,
        Action::Create => {
            if kind == Kind::Guest {
                return false;
            }
            Level::Edit
        }
        Action::Share | Action::Restrict | Action::Publish | Action::Delete => {
            if kind == Kind::Guest {
                return false;
            }
            Level::Full
        }
    };
    l >= need
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub who: Who,
    pub kind: Kind,
    pub level: Level,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Boundary {
    pub id: BoundaryId,
    pub parent: Option<BoundaryId>,
    // false once restricted: only its own grants reach it
    pub inherit: bool,
    pub owner: Who,
    pub grants: Vec<Grant>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Boundaries {
    pub all: BTreeMap<BoundaryId, Boundary>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NoSuchBoundary,
    NotFull,
    AboveOwnLevel,
    GuestAboveEdit,
    ParentCycle,
    Owner,
}

impl Boundaries {
    pub fn add(&mut self, b: Boundary) -> Result<(), Refused> {
        let mut cur = b.parent;
        let mut steps = 0;
        while let Some(p) = cur {
            if p == b.id || steps > self.all.len() {
                return Err(Refused::ParentCycle);
            }
            cur = self.all.get(&p).ok_or(Refused::NoSuchBoundary)?.parent;
            steps += 1;
        }
        self.all.insert(b.id, b);
        Ok(())
    }

    // the highest level that reaches `who` at `id`: the owner's Full, the
    // boundary's own grants, and the parent's reach while it inherits
    pub fn reach(&self, id: &BoundaryId, who: &Who) -> Option<Level> {
        let mut best: Option<Level> = None;
        let mut cur = Some(*id);
        let mut steps = 0;
        while let Some(c) = cur {
            let b = self.all.get(&c)?;
            if &b.owner == who {
                return Some(Level::Full);
            }
            for g in &b.grants {
                if &g.who == who && best.is_none_or(|x| g.level > x) {
                    best = Some(g.level);
                }
            }
            if !b.inherit || steps > self.all.len() {
                break;
            }
            cur = b.parent;
            steps += 1;
        }
        best
    }

    pub fn kind_of(&self, id: &BoundaryId, who: &Who) -> Kind {
        let mut cur = Some(*id);
        while let Some(c) = cur {
            let Some(b) = self.all.get(&c) else { break };
            if let Some(g) = b.grants.iter().find(|g| &g.who == who) {
                return g.kind;
            }
            cur = b.parent;
        }
        Kind::Person
    }

    // everyone whose devices get the boundary's keys
    pub fn holders(&self, id: &BoundaryId) -> BTreeSet<Who> {
        let mut cands = BTreeSet::new();
        let mut cur = Some(*id);
        let mut steps = 0;
        while let Some(c) = cur {
            let Some(b) = self.all.get(&c) else { break };
            cands.insert(b.owner);
            cands.extend(b.grants.iter().map(|g| g.who));
            if !b.inherit || steps > self.all.len() {
                break;
            }
            cur = b.parent;
            steps += 1;
        }
        cands.into_iter().filter(|w| self.reach(id, w).is_some()).collect()
    }

    // a boundary whose holders lose anyone moves to an epoch they never get
    pub fn needs_new_epoch(before: &Boundaries, after: &Boundaries, id: &BoundaryId) -> bool {
        let a = after.holders(id);
        before.holders(id).iter().any(|w| !a.contains(w))
    }

    // every boundary whose key set must move after a change at `id`: it and
    // the boundaries below it that inherit through it
    pub fn affected(&self, id: &BoundaryId) -> Vec<BoundaryId> {
        let mut out = vec![*id];
        let mut i = 0;
        while i < out.len() {
            let p = out[i];
            for b in self.all.values() {
                if b.parent == Some(p) && b.inherit && !out.contains(&b.id) {
                    out.push(b.id);
                }
            }
            i += 1;
        }
        out
    }

    // where `who` sees a boundary in the sidebar: under its parent when they
    // can open the parent, else at the top of Shared with me
    pub fn sidebar_parent(&self, id: &BoundaryId, who: &Who) -> Option<BoundaryId> {
        let b = self.all.get(id)?;
        let p = b.parent?;
        self.reach(&p, who).map(|_| p)
    }

    // sharing at `id`: whoever has Full there, never above their own level,
    // a guest at most Edit
    pub fn grant(&mut self, id: &BoundaryId, by: &Who, g: Grant) -> Result<(), Refused> {
        let mine = self.reach(id, by).ok_or(Refused::NotFull)?;
        if !allows(Some(mine), self.kind_of(id, by), Action::Share) {
            return Err(Refused::NotFull);
        }
        check_grant(mine, &g)?;
        let b = self.all.get_mut(id).ok_or(Refused::NoSuchBoundary)?;
        b.grants.retain(|x| x.who != g.who);
        b.grants.push(g);
        Ok(())
    }

    pub fn ungrant(&mut self, id: &BoundaryId, by: &Who, who: &Who) -> Result<(), Refused> {
        let mine = self.reach(id, by);
        let own = by == who;
        if !own && !allows(mine, self.kind_of(id, by), Action::Share) {
            return Err(Refused::NotFull);
        }
        let b = self.all.get_mut(id).ok_or(Refused::NoSuchBoundary)?;
        if &b.owner == who {
            return Err(Refused::Owner);
        }
        b.grants.retain(|x| &x.who != who);
        Ok(())
    }

    // restricting: the boundary stops inheriting; whoever reached it only
    // through its parent loses it unless named in `keep`
    pub fn restrict(&mut self, id: &BoundaryId, by: &Who, keep: &[Grant]) -> Result<(), Refused> {
        let mine = self.reach(id, by);
        if !allows(mine, self.kind_of(id, by), Action::Restrict) {
            return Err(Refused::NotFull);
        }
        // each kept grant meets the same rules as a new one, all before any change
        for g in keep {
            check_grant(mine.unwrap_or(Level::View), g)?;
        }
        let b = self.all.get_mut(id).ok_or(Refused::NoSuchBoundary)?;
        b.inherit = false;
        for g in keep {
            b.grants.retain(|x| x.who != g.who);
            b.grants.push(g.clone());
        }
        if !b.grants.iter().any(|g| &g.who == by) && &b.owner != by {
            b.grants.push(Grant { who: *by, kind: Kind::Person, level: Level::Full });
        }
        Ok(())
    }
}

fn check_grant(mine: Level, g: &Grant) -> Result<(), Refused> {
    if g.level > mine {
        return Err(Refused::AboveOwnLevel);
    }
    if g.kind == Kind::Guest && g.level > Level::Edit {
        return Err(Refused::GuestAboveEdit);
    }
    Ok(())
}
