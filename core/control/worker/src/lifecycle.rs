//! Current opaque lifecycle feed. Identities are enrolled public keys, never
//! owners. The authority signs a complete nonce-bound snapshot; a host cannot
//! conceal revocation by staying offline or withholding an acknowledgement.
use crate::{
    authority,
    engine::{Config, Engine},
    scheduler::{JobStatus, Lifecycle},
};
use commonty_accounts_worker::{
    admission::{Kind, Lifecycle as Status},
    authorization::{LifecycleSnapshot, Subject, verify_lifecycle},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct View {
    pub names_count: u64,
    pub subjects: BTreeMap<String, Subject>,
}
impl Engine {
    pub fn lifecycle(
        &mut self,
        config: &Config,
        snapshot: &LifecycleSnapshot,
        nonce: &str,
        now: u64,
    ) -> Result<(), String> {
        verify_lifecycle(
            snapshot,
            &authority::key(&config.fleet)?,
            &authority::key(&config.authority)?,
            &authority::key(nonce)?,
            now,
            self.state.authority_revision,
            self.lifecycle.names_count,
        )?;
        self.transaction(|e| {
            e.challenges.consume(&config.controller, nonce, now)?;
            let subjects: BTreeMap<_, _> = snapshot
                .subjects
                .iter()
                .map(|s| (hex::encode(s.key), s.clone()))
                .collect();
            let excluded: Vec<_> = e
                .state
                .nodes
                .values()
                .filter(|n| {
                    match subjects.get(&n.key) {
                        Some(s) => {
                            s.kind != Kind::Box
                                || s.lifecycle != Status::Active
                                || s.revision != n.epoch
                        }
                        // Pinned public transports need not belong to an owner.
                        // Once enrolled, absence from a complete feed fails closed.
                        None => e.lifecycle.subjects.contains_key(&n.key),
                    }
                })
                .map(|n| (n.id, n.epoch))
                .collect();
            for (id, epoch) in excluded {
                e.state
                    .exclude(id, epoch, snapshot.revision, Lifecycle::Revoked)?;
            }
            let canceled: Vec<_> = e
                .state
                .jobs
                .iter()
                .filter(|(_, j)| !matches!(j.status, JobStatus::Accepted | JobStatus::Canceled))
                .filter(|(_, j)| {
                    subjects
                        .get(&j.scope.result_key)
                        .is_none_or(|s| s.kind != Kind::Job || s.lifecycle != Status::Active)
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in canceled {
                let j = &e.state.jobs[&id];
                let hold = crate::quota::hold_id(&id, j.attempt.saturating_add(1));
                if j.status == JobStatus::Queued && e.quota.holds.contains_key(&hold) {
                    e.quota.settle(&hold, None)?;
                }
                e.state.cancel_job(&id)?;
            }
            e.lifecycle = View {
                names_count: snapshot.names_count,
                subjects,
            };
            e.state.authority_revision = snapshot.revision;
            e.state.authority_until = snapshot.expires_at;
            e.reconcile(now)
        })
    }
}
