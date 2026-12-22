//! Keys in a shared space. They are the member's, not the space's: the space
//! only says whether its members may make them, sees those that reach it, and
//! switches them off. Each change is authorised by the access record.

use crate::rules::{Grant, Reach};
use crate::services::{action, service};
use commonty_accounts_core::access::{allows, Access, Rung, Where};
use commonty_accounts_core::log::Key;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What the space sees of a key: who made it, what it may do to the space's
/// things, and nothing of its secret or of what else it reaches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registered {
    pub member: Key,
    pub reach: Vec<Reach>,
    pub actions: Vec<String>,
    pub ends: u64,
    pub off: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceKeys {
    /// Whether members may use keys here. Off until a manager turns it on.
    pub allowed: bool,
    /// By key id.
    pub keys: BTreeMap<String, Registered>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Permission,
    NotAllowed,
    Taken,
    Unknown,
    Malformed,
}

fn place(r: &Reach) -> Option<Where> {
    service(&r.service)?.access.map(|s| Where::Thing(s, r.thing))
}

impl SpaceKeys {
    pub fn set_allowed(&mut self, record: &Access, by: &Key, allowed: bool) -> Result<(), Refused> {
        if !allows(record, by, &Where::Everything, Rung::Manage) {
            return Err(Refused::Permission);
        }
        self.allowed = allowed;
        Ok(())
    }

    /// A member puts their key on the space's list: only with the rungs its
    /// actions need, on everything it reaches here.
    pub fn register(&mut self, record: &Access, member: &Key, id: &str, grant: &Grant) -> Result<(), Refused> {
        if !self.allowed {
            return Err(Refused::NotAllowed);
        }
        if self.keys.contains_key(id) {
            return Err(Refused::Taken);
        }
        for r in &grant.reach {
            let at = place(r).ok_or(Refused::Malformed)?;
            let may = grant
                .actions
                .iter()
                .filter_map(|a| action(a))
                .filter(|(s, _)| s.id == r.service)
                .all(|(_, a)| allows(record, member, &at, a.needs));
            if !may {
                return Err(Refused::Permission);
            }
        }
        let reg = Registered { member: *member, reach: grant.reach.clone(), actions: grant.actions.clone(), ends: grant.ends, off: false };
        self.keys.insert(id.into(), reg);
        Ok(())
    }

    /// A manager of everything the key reaches switches it off, for good.
    pub fn switch_off(&mut self, record: &Access, by: &Key, id: &str) -> Result<(), Refused> {
        let reg = self.keys.get_mut(id).ok_or(Refused::Unknown)?;
        if !reg.reach.iter().all(|r| place(r).is_some_and(|at| allows(record, by, &at, Rung::Manage))) {
            return Err(Refused::Permission);
        }
        reg.off = true;
        Ok(())
    }

    /// Whether the space lets this member's key in.
    pub fn lets(&self, id: &str, member: &Key) -> bool {
        self.allowed && self.keys.get(id).is_some_and(|r| !r.off && r.member == *member)
    }
}
