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
/// How often an unchanged snapshot is written again, to keep its pins'
/// times inside the day they are used for (KV writes are 1,000 a day)
pub const REWRITE_SECONDS: u64 = 12 * 60 * 60;
/// The least time between two writes, however often it changes
pub const GAP_SECONDS: u64 = 60;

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
    /// What routing depends on: the public services, the boxes out, and
    /// which boxes were seen Active (not when: that moves every report)
    pub fn content(&self) -> [u8; 32] {
        use sha2::Digest;
        let keys: Vec<&String> = self.active.keys().collect();
        let bytes = serde_json::to_vec(&(&self.services, &self.excluded, keys)).unwrap_or_default();
        sha2::Sha256::digest(&bytes).into()
    }
    /// Whether this takes anything away that `last` allowed: a box newly
    /// out, a box no longer seen Active, a public service gone, or a
    /// readiness contract changed. Those are written at once.
    pub fn removes_trust(&self, last: &Snapshot) -> bool {
        self.excluded.difference(&last.excluded).next().is_some()
            || last.active.keys().any(|k| !self.active.contains_key(k))
            || last.services.iter().any(|(id, r)| self.services.get(id) != Some(r))
    }
    /// When to write this, given the last one written (kept in the object's
    /// own storage, never read back from KV): at once with nothing written
    /// or trust taken away; an addition or other change once the last
    /// write is a minute old, else at that time; unchanged, every twelve
    /// hours (the pins' times)
    pub fn decide(&self, last: Option<&Snapshot>) -> Write {
        let Some(last) = last else { return Write::Now };
        if last.content() == self.content() {
            return if self.at >= last.at.saturating_add(REWRITE_SECONDS) { Write::Now } else { Write::No };
        }
        if self.removes_trust(last) {
            return Write::Now;
        }
        let gap = last.at.saturating_add(GAP_SECONDS);
        if self.at >= gap { Write::Now } else { Write::At(gap) }
    }    /// In slow mode (glue.rs): only what must not wait, nothing written
    /// before or trust taken away; anything else waits for midnight UTC
    pub fn decide_slow(&self, last: Option<&Snapshot>) -> Write {
        match last {
            None => Write::Now,
            Some(last) if last.content() != self.content() && self.removes_trust(last) => Write::Now,
            Some(_) => Write::No,
        }
    }
}

/// What to do with a snapshot (`Snapshot::decide`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    Now,
    /// a change held by the minute's gap: the alarm comes back at this time
    At(u64),
    No,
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
