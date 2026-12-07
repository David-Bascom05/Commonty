//! Current account admins' orders to the controller (control-plane-protocol.md,
//! Components and authority). An order is an `AdminCommand` signed by one of
//! the admin's devices, checked against the names log the Worker replayed just
//! before: the signer is a current admin, the device still speaks for that
//! account with grant power, the order is fresh, names this exact action, and
//! its sequence is above the admin's last. No role string, no trusted flag,
//! and with the names log unavailable nothing is done.
use crate::{
    authority::key,
    engine::Engine,
    resources,
    scheduler::Lifecycle,
    wire::digest,
};
use commonty_accounts_worker::{
    fleet::{verify_admin, AdminCommand},
    service::State as Accounts,
};
use serde::{Deserialize, Serialize};

/// Admin orders kept for admins to read back, newest last
pub const LOG_MAX: usize = 128;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub enum Action {
    /// no new placement of the contracts a release brought, until resumed
    PauseRollout { counter: u64 },
    ResumeRollout { counter: u64 },
    /// a release no box is placed on again; never undone
    Withdraw { counter: u64 },
    /// a box out of placement for good, its work placed elsewhere at once
    Exclude { box_key: String },
    /// a service's instance bounds, inside what its contract allows
    Scale { service: u64, minimum: u64, maximum: u64 },
    /// named resources, their grants and revocations (resources.rs)
    Resource(resources::Action),
    /// read the orders taken so far
    Log,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub command: AdminCommand,
    pub action: Action,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub admin: String,
    pub sequence: u64,
    pub at: u64,
    pub action: Action,
}

/// What an admin's device signs into `AdminCommand.scope` for `action`
pub fn scope(fleet: &str, action: &Action) -> Result<String, String> {
    let mut bytes = b"commonty-control/admin/v1\0".to_vec();
    bytes.extend_from_slice(fleet.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(&serde_json::to_vec(action).map_err(|e| e.to_string())?);
    Ok(digest(&bytes))
}

impl Engine {
    /// One admin order. `accounts` is the names log replayed just before,
    /// `count` its entries; it never goes back under what was checked.
    pub fn admin(
        &mut self,
        fleet: &str,
        order: &Order,
        accounts: &Accounts,
        count: u64,
        now: u64,
    ) -> Result<serde_json::Value, String> {
        if count < self.accounts_count {
            return Err("the names log is behind what was already checked".into());
        }
        let admin = hex::encode(order.command.account);
        let floor = self.admin_floor.get(&admin).copied().unwrap_or(0);
        verify_admin(
            accounts,
            &order.command,
            &key(fleet)?,
            count,
            &key(&scope(fleet, &order.action)?)?,
            now,
            floor,
        )?;
        self.transaction(|e| {
            e.accounts_count = count;
            e.admin_floor.insert(admin.clone(), order.command.sequence);
            let answer = e.apply_admin(&order.action, now)?;
            if order.action != Action::Log {
                e.admin_log.push(Entry { admin, sequence: order.command.sequence, at: now, action: order.action.clone() });
                let extra = e.admin_log.len().saturating_sub(LOG_MAX);
                e.admin_log.drain(..extra);
            }
            e.reconcile(now)?;
            Ok(answer)
        })
    }

    fn apply_admin(
        &mut self,
        action: &Action,
        now: u64,
    ) -> Result<serde_json::Value, String> {
        match action {
            Action::Log => return serde_json::to_value(&self.admin_log).map_err(|e| e.to_string()),
            Action::PauseRollout { counter } => {
                if *counter == 0 || *counter > self.releases.high_water {
                    return Err("no such release".into());
                }
                self.releases.paused.insert(*counter);
            }
            Action::ResumeRollout { counter } => {
                if !self.releases.paused.remove(counter) {
                    return Err("that release is not paused".into());
                }
            }
            Action::Withdraw { counter } => {
                if *counter == 0 || *counter > self.releases.high_water {
                    return Err("no such release".into());
                }
                self.releases.withdrawn.insert(*counter);
                self.releases.paused.remove(counter);
            }
            Action::Exclude { box_key } => {
                key(box_key)?;
                let nodes: Vec<_> = self
                    .state
                    .nodes
                    .values()
                    .filter(|n| &n.key == box_key && n.lifecycle == Lifecycle::Active)
                    .map(|n| (n.id, n.epoch))
                    .collect();
                let joined = self.fleet.boxes.get_mut(box_key);
                if nodes.is_empty() && joined.is_none() {
                    return Err("no such box".into());
                }
                if let Some(j) = joined {
                    j.lifecycle = crate::fleet::Lifecycle::Removed;
                }
                let revision = self.state.authority_revision.saturating_add(1);
                for (id, epoch) in nodes {
                    self.state.exclude(id, epoch, revision, Lifecycle::Revoked)?;
                }
                self.tombstone();
            }
            Action::Scale { service, minimum, maximum } => {
                let s = self.state.services.get_mut(service).ok_or("no such service")?;
                let c = &s.contract.scaling;
                if *minimum == 0
                    || minimum > maximum
                    || *minimum < c.minimum
                    || *maximum > c.maximum
                    || s.contract.mode != crate::contracts::Mode::Replicated
                {
                    return Err("bounds outside the service's contract".into());
                }
                s.bounds = Some((*minimum, *maximum));
                s.desired = s.desired.clamp(*minimum, *maximum);
            }
            Action::Resource(resource) => {
                self.resources.apply(resource.clone(), now)?;
                self.state.resources = self.resources.resources.clone();
                if let resources::Action::Revoke { grant } = resource {
                    let affected: Vec<_> = self
                        .state
                        .assignments
                        .values()
                        .filter(|a| a.desired && a.resources.named.iter().any(|r| r.grant.as_ref() == Some(grant)))
                        .map(|a| a.id)
                        .collect();
                    for id in affected {
                        self.state.retire(id, "resource grant explicitly revoked")?;
                    }
                }
            }
        }
        Ok(serde_json::json!("applied"))
    }
}
