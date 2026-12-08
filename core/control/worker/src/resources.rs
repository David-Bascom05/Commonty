//! Named capability authority, separate from ownership eligibility. An observed
//! host capability or an arbitrary resource string never creates an entitlement.
use crate::{
    authority::key,
    contracts::NamedResource,
    protocol::{JobAssignment, JobSubmission, reference},
    scheduler::Node,
    wire::digest,
};
use commonty_accounts_worker::{
    fleet::{AdminCommand, verify_admin},
    service::State as Accounts,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub id: String,
    pub resource: String,
    pub box_key: String,
    pub epoch: u64,
    pub units: u64,
    pub job: String,
    pub contract: String,
    pub expires: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub enum Action {
    Resource(NamedResource),
    Grant(Grant),
    Revoke { grant: String },
}
pub fn action_scope(action: &Action) -> Result<String, String> {
    let mut bytes = b"commonty-control/resource-admin/v2\0".to_vec();
    bytes.extend_from_slice(&serde_json::to_vec(action).map_err(|e| e.to_string())?);
    Ok(digest(&bytes))
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub resources: BTreeMap<String, NamedResource>,
    pub grants: BTreeMap<String, Grant>,
    pub revoked: BTreeSet<String>,
    pub admin_sequences: BTreeMap<String, u64>,
}
impl Catalog {
    /// Accounts is the current signature-checked authority log, obtained using
    /// the internal challenge-bound bridge, not supplied by a resource caller.
    pub fn apply_admin(
        &mut self,
        state: &Accounts,
        count: u64,
        command: &AdminCommand,
        fleet: &str,
        action: Action,
        now: u64,
    ) -> Result<(), String> {
        let admin = hex::encode(command.account);
        let floor = self.admin_sequences.get(&admin).copied().unwrap_or(0);
        verify_admin(
            state,
            command,
            &key(fleet)?,
            count,
            &key(&action_scope(&action)?)?,
            now,
            floor,
        )?;
        self.apply(action, now)?;
        self.admin_sequences.insert(admin, command.sequence);
        Ok(())
    }
    /// The action itself, once its admin order has been checked (here, or
    /// by admin.rs against the names log).
    pub fn apply(&mut self, action: Action, now: u64) -> Result<(), String> {
        let mut next = self.clone();
        match action {
            Action::Resource(resource) => {
                if !reference(&resource.id)
                    || resource.units == 0
                    || resource.receiver.as_ref().is_some_and(|r| key(r).is_err())
                    || next.resources.len() >= 256
                {
                    return Err("resource inventory bounds".into());
                }
                if let Some(old) = next.resources.get(&resource.id) {
                    if old != &resource {
                        return Err(
                            "resource identity is immutable; revoke grants before replacement"
                                .into(),
                        );
                    }
                }
                next.resources.insert(resource.id.clone(), resource);
            }
            Action::Grant(grant) => {
                let resource = next
                    .resources
                    .get(&grant.resource)
                    .ok_or("resource has no authenticated inventory")?;
                key(&grant.box_key)?;
                if !reference(&grant.id)
                    || !reference(&grant.job)
                    || !reference(&grant.contract)
                    || grant.epoch == 0
                    || grant.units == 0
                    || grant.units > resource.units
                    || grant.expires <= now
                    || next.grants.len() >= 4096
                    || next.revoked.contains(&grant.id)
                    || next.grants.contains_key(&grant.id)
                {
                    return Err("invalid, duplicate or revoked resource grant".into());
                }
                next.grants.insert(grant.id.clone(), grant);
            }
            Action::Revoke { grant } => {
                if !next.grants.contains_key(&grant) {
                    return Err("unknown resource grant".into());
                }
                next.revoked.insert(grant);
            }
        }
        *self = next;
        Ok(())
    }
    /// Called for every candidate and again by the recipient at actual use.
    /// Returns only opaque refs; plaintext credentials remain outside plans.
    pub fn permits(
        &self,
        submission: &JobSubmission,
        contract: &str,
        node: &Node,
        now: u64,
    ) -> Result<(), String> {
        for requested in &submission.requirements.named {
            let id = requested
                .grant
                .as_ref()
                .ok_or("named resource grant absent")?;
            let grant = self
                .grants
                .get(id)
                .ok_or("named resource grant not admitted")?;
            if !commonty_control_core::grant_live(now,grant.expires,self.revoked.contains(id),grant.job==submission.id&&grant.contract==contract,grant.box_key==node.key&&grant.epoch==node.epoch)
                || grant.resource != requested.id
                || grant.units < requested.units
            {
                return Err(
                    "named resource grant revoked, expired or outside exact execution scope".into(),
                );
            }
        }
        Ok(())
    }
    pub fn permits_assignment(
        &self,
        assignment: &JobAssignment,
        node: &Node,
        now: u64,
    ) -> Result<(), String> {
        self.permits(
            &JobSubmission {
                id: assignment.job.clone(),
                service: crate::protocol::CI_SERVICE,
                manifest: assignment.manifest.clone(),
                architecture: assignment.architecture.clone(),
                capabilities: assignment.capabilities.clone(),
                requirements: assignment.requirements.clone(),
                effect: assignment.effect,
                account: String::new(),
                minutes: assignment.budget_minutes,
                needs: vec![],
            },
            &assignment.contract,
            node,
            now,
        )
    }
}

/// Signed via the recipient's ClientRequest, after its actual destination has
/// durably revoked this exact assignment. A box stop report cannot invoke it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Released {
    pub assignment: u64,
    pub generation: u64,
    pub controller_epoch: u64,
    pub resource: String,
}
