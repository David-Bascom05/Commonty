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
    /// read each service's instances, homes and what it waits for
    Status,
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

/// A refused order, as the Worker answers it: an HTTP status and a short
/// reason code before the words ("refused 403 not-admin: ..."), so a 500
/// only ever means a fault. `refusal` reads one back.
pub fn refuse(status: u16, code: &str, words: &str) -> String {
    format!("refused {status} {code}: {words}")
}
pub fn refusal(error: &str) -> Option<(u16, &str)> {
    let rest = error.strip_prefix("refused ")?;
    let (status, rest) = rest.split_once(' ')?;
    let status: u16 = status.parse().ok().filter(|s| (400..500).contains(s) || *s == 503)?;
    Some((status, rest))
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
            return Err(refuse(503, "names-log-behind", "the names log is behind what was already checked; try again"));
        }
        let c = &order.command;
        let admin = hex::encode(c.account);
        let floor = self.admin_floor.get(&admin).copied().unwrap_or(0);
        let scope = key(&scope(fleet, &order.action)?)?;
        // the proved gate decides (ControlCore.admin_gate); the reason told
        // apart for the asker is the first check that failed
        let scope_ok = c.fleet == key(fleet)? && c.scope == scope && c.names_count <= count;
        let fresh = commonty_accounts_core::admission::fresh(c.issued_at, c.expires_at, now, commonty_accounts_worker::fleet::FRESH_SECONDS);
        let current = accounts.current_admin(&c.account);
        let speaks = commonty_accounts_core::signin::speaker_ok(&accounts.signin, &accounts.names, &c.account, &c.by)
            && commonty_accounts_core::signin::may_in(&accounts.signin, &c.account, &[], &c.by, commonty_accounts_core::signin::Power::Grant).is_ok();
        if !commonty_control_core::admin_admits(true, current, speaks, fresh, scope_ok, floor, c.sequence) {
            return Err(if c.fleet != key(fleet)? || c.scope != scope {
                refuse(400, "wrong-action", "the order was signed for another fleet or action")
            } else if c.names_count > count {
                refuse(409, "names-log-ahead", "the order names more of the names log than the controller has read; try again")
            } else if c.sequence <= floor {
                refuse(409, "stale-sequence", "an order with this number or a later one was already taken")
            } else if !fresh {
                refuse(409, "expired", "the order is not current; sign it again")
            } else if !current {
                refuse(403, "not-admin", "the signer is not a current admin")
            } else {
                refuse(403, "not-speaker", "the signing device does not speak for this admin")
            });
        }
        verify_admin(accounts, c, &key(fleet)?, count, &scope, now, floor)
            .map_err(|e| refuse(403, "refused", &e))?;
        self.transaction(|e| {
            e.accounts_count = count;
            e.admin_floor.insert(admin.clone(), order.command.sequence);
            let answer = e.apply_admin(&order.action, now)?;
            if !matches!(order.action, Action::Log | Action::Status) {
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
            Action::Status => return Ok(self.status()),
            Action::PauseRollout { counter } => {
                if *counter == 0 || *counter > self.releases.high_water {
                    return Err(refuse(404, "no-such-release", "no such release"));
                }
                self.releases.paused.insert(*counter);
            }
            Action::ResumeRollout { counter } => {
                if !self.releases.paused.remove(counter) {
                    return Err(refuse(409, "not-paused", "that release is not paused"));
                }
            }
            Action::Withdraw { counter } => {
                if *counter == 0 || *counter > self.releases.high_water {
                    return Err(refuse(404, "no-such-release", "no such release"));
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
                    return Err(refuse(404, "no-such-box", "no such box"));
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
                let s = self.state.services.get_mut(service).ok_or_else(|| refuse(404, "no-such-service", "no such service"))?;
                let c = &s.contract.scaling;
                if *minimum == 0
                    || minimum > maximum
                    || *minimum < c.minimum
                    || *maximum > c.maximum
                    || s.contract.mode != crate::contracts::Mode::Replicated
                {
                    return Err(refuse(422, "outside-contract", "bounds outside the service's contract"));
                }
                s.bounds = Some((*minimum, *maximum));
                s.desired = s.desired.clamp(*minimum, *maximum);
            }
            Action::Resource(resource) => {
                self.resources.apply(resource.clone(), now).map_err(|e| refuse(422, "resource", &e))?;
                self.sync_resources();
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

impl Engine {
    /// Each service as placed now: instances wanted and placed, how many
    /// homes they are in, and what it waits for or lacks. Boxes appear by
    /// number only.
    pub fn status(&self) -> serde_json::Value {
        let services: Vec<_> = self
            .state
            .services
            .values()
            .map(|s| {
                let on: Vec<_> = self
                    .state
                    .assignments
                    .values()
                    .filter(|a| a.service == s.contract.id && a.desired)
                    .collect();
                let homes: std::collections::BTreeSet<_> = on
                    .iter()
                    .filter_map(|a| self.state.nodes.get(&a.box_id).map(|n| n.home.clone()))
                    .collect();
                serde_json::json!({
                    "service": s.contract.id,
                    "mode": s.contract.mode,
                    "desired": s.desired,
                    "placed": on.iter().map(|a| a.box_id).collect::<Vec<_>>(),
                    "ready": on.iter().filter(|a| a.ready).count(),
                    "homes": homes.len(),
                    "waiting": self.state.queued.get(&s.contract.id),
                    "paused": s.paused,
                })
            })
            .collect();
        serde_json::json!({ "services": services, "boxes": self.state.nodes.len() })
    }
}
