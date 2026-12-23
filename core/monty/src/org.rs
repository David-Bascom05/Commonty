//! Organisation spaces (David 2026-12-21): the member's rules apply, and an
//! org admin can switch Monty off or restrict him in their space.

use crate::types::Registry;

#[derive(Clone, Debug, Default)]
pub struct OrgPolicy {
    pub monty_off: bool,
    /// action id prefixes the admin switched off in this space
    pub restricted_actions: Vec<String>,
    /// no `hand` to bigger models, no actions: places and routines only
    pub navigation_only: bool,
}

impl OrgPolicy {
    /// Monty's registry in this space: restricted actions removed.
    pub fn apply(&self, reg: &Registry) -> Option<Registry> {
        if self.monty_off {
            return None;
        }
        let mut r = reg.clone();
        r.actions.retain(|a| !self.navigation_only && !self.restricted_actions.iter().any(|p| a.id.starts_with(p.as_str())));
        Some(r)
    }
    pub fn hand_off_allowed(&self) -> bool {
        !self.monty_off && !self.navigation_only
    }
}
