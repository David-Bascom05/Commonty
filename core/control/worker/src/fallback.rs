//! Public sites with the controller's Durable Object unreachable
//! (docs/internal/control-plane.md, Budget): the Worker routes from what it
//! kept for at most ten minutes past its time, then from the snapshot the
//! Durable Object keeps in the Worker's KV: which services are public, their
//! readiness contracts, which pinned boxes were Active and when, and every
//! box excluded, removed or banned. Only boxes the deploy pinned, never one
//! excluded, only ones seen Active in the last day, only for a public
//! service, each probed at its real readiness path before use.
use crate::{
    contracts::{DataClass, Mode, Readiness},
    deployment::Deployment,
    engine::Engine,
    scheduler::Lifecycle,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The KV key the snapshot is kept under
pub const KEY: &str = "routes-snapshot";
/// How recently a pin must have been seen Active to be used
pub const ACTIVE_SECONDS: u64 = 24 * 60 * 60;
/// How often an unchanged snapshot is written again (KV writes are few)
pub const REWRITE_SECONDS: u64 = 60 * 60;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    pub at: u64,
    /// public services and their readiness contracts
    pub services: BTreeMap<u64, Readiness>,
    /// box key: when last seen Active
    pub active: BTreeMap<String, u64>,
    /// boxes out of placement (excluded, removed, banned, departed)
    pub excluded: BTreeSet<String>,
}

impl Snapshot {
    pub fn of(engine: &Engine, now: u64) -> Snapshot {
        let services = engine
            .state
            .services
            .values()
            .filter(|s| s.contract.mode != Mode::Job && s.contract.data == DataClass::PublicVerified)
            .map(|s| (s.contract.id, s.contract.readiness.clone()))
            .collect();
        let active = engine
            .state
            .nodes
            .values()
            .filter(|n| n.lifecycle == Lifecycle::Active && n.seen > 0)
            .map(|n| (n.key.clone(), n.seen))
            .collect();
        let mut excluded: BTreeSet<String> = engine
            .excluded
            .keys()
            .filter_map(|k| k.split_once('/').map(|(_, key)| key.to_string()))
            .collect();
        excluded.extend(engine.state.nodes.values().filter(|n| n.lifecycle != Lifecycle::Active).map(|n| n.key.clone()));
        excluded.extend(engine.fleet.boxes.iter().filter(|(k, _)| !engine.fleet.participating(k)).map(|(k, _)| k.clone()));
        Snapshot { at: now, services, active, excluded }
    }
    /// Worth writing: changed, or not written for an hour
    pub fn worth_writing(&self, kept: Option<&Snapshot>) -> bool {
        match kept {
            None => true,
            Some(k) => {
                k.services != self.services
                    || k.excluded != self.excluded
                    || k.active.keys().ne(self.active.keys())
                    || self.at >= k.at.saturating_add(REWRITE_SECONDS)
            }
        }
    }
}

fn origin_ok(origin: &str) -> bool {
    origin.starts_with("https://") && !origin[8..].contains(['/', '@', '?', '#']) && origin.len() <= 256
}

/// The pinned origins the site may use without the controller, and the
/// service's readiness contract; or why none
pub fn origins(snap: &Snapshot, deployment: &Deployment, service: u64, now: u64) -> Result<(Vec<String>, Readiness), &'static str> {
    let readiness = snap.services.get(&service).ok_or("no public route for that service")?;
    let list: Vec<String> = deployment
        .pins
        .iter()
        .filter(|p| !snap.excluded.contains(&p.node.key))
        .filter(|p| snap.active.get(&p.node.key).is_some_and(|seen| seen.saturating_add(ACTIVE_SECONDS) > now))
        .filter_map(|p| p.origins.get(&service).filter(|o| origin_ok(o)).cloned())
        .collect();
    if list.is_empty() {
        return Err("no pinned box seen active in the last day");
    }
    Ok((list, readiness.clone()))
}
