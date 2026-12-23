//! Box enrollment authenticates an opaque key and current incarnation. Resource
//! estimates are scheduling hints, never a claim that the physical host is safe.
use crate::{
    authority::ClientRequest,
    deployment::Deployment,
    engine::Engine,
    protocol::ResourceRequest,
    scheduler::{Lifecycle, Node},
    wire::{Envelope, digest},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    pub id: u64,
    pub key: String,
    pub epoch: u64,
    pub box_name: String,
    pub endpoint: String,
    pub architecture: String,
    pub capabilities: Vec<String>,
    pub capacity: ResourceRequest,
    pub headroom: ResourceRequest,
    pub release_descriptor: String,
}
impl Metadata {
    pub fn scope(&self) -> Result<String, String> {
        let mut b = b"commonty admitted box metadata v1\0".to_vec();
        b.extend(serde_json::to_vec(self).map_err(|e| e.to_string())?);
        Ok(digest(&b))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub metadata: Metadata,
    /// the box's own signed release and the contracts it binds; without it
    /// the release published in the deployment for the box's name counts
    #[serde(default)]
    pub release: Option<crate::deployment::InstalledRelease>,
}
/// Where a joined box's tunnel goes on the box: its front door for public
/// sites (commonty_storage_net::front) once its release has one, its public
/// Git port before (os/services/git)
pub fn tunnel_port(engine: &Engine, box_key: &str) -> u16 {
    if engine.state.nodes.values().any(|n| n.key == box_key && n.places_copies()) { 7495 } else { 7490 }
}

impl Engine {
    pub fn register(
        &mut self,
        deployment: &Deployment,
        request: &ClientRequest,
        now: u64,
        signer: &ed25519_dalek::SigningKey,
    ) -> Result<Envelope, String> {
        let config = &deployment.control;
        config.validate(signer)?;
        request.verify(&config.fleet, now)?;
        let replay_key = format!("registration/{}/{}", request.subject, request.nonce);
        let fingerprint = digest(&request.bytes(&config.fleet)?);
        if let Some(old) = self.replay.get(&replay_key) {
            return if old.request == fingerprint {
                Ok(old.reply.clone())
            } else {
                Err("registration nonce reused".into())
            };
        }
        let registration: Registration =
            serde_json::from_str(&request.payload).map_err(|_| "registration encoding")?;
        let m = registration.metadata.clone();
        if request.operation != "box-register"
            || m.key != request.subject
            || m.id == 0
            || m.epoch == 0
            || m.capabilities.len() > 64
            || m.architecture.len() > 32
            || !m.capacity.named.is_empty()
            || !m.headroom.named.is_empty()
        {
            return Err("registration scope or bounds".into());
        }
        // a pinned box keeps the origins its pin names; any other box serves
        // at its own one-label name under the fleet's domain (box_host)
        let pin = deployment.pins.iter().find(|p| p.node.key == m.key);
        if pin.is_none() {
            let domain = deployment
                .box_domain
                .as_ref()
                .ok_or("per-box transport domain is not configured")?;
            if m.endpoint != format!("https://{}", box_host(&m.key, domain)?) {
                return Err("box transport must use its dedicated fleet origin".into());
            }
        }
        m.capacity.validate()?;
        m.headroom.validate()?;
        if commonty_control_core::reserve_resources(scalar(&m.capacity), scalar(&m.headroom))
            .is_none()
        {
            return Err("box headroom exceeds capacity".into());
        }
        // a member's box joins by its code (fleet.rs); it then describes itself
        if !self.fleet.participating(&m.key) {
            return Err("this box has not joined, or is paused, retired or removed".into());
        }
        self.transaction(|e| {
            e.challenges
                .consume(&request.subject, &request.nonce, now)?;
            if e.state.nodes.len() >= 256 && !e.state.nodes.contains_key(&m.id) {
                return Err("fleet node capacity".into());
            }
            if e.state
                .nodes
                .values()
                .any(|n| (n.id == m.id && n.key != m.key) || (n.id != m.id && n.key == m.key))
            {
                return Err("box identity collision".into());
            }
            if let Some(old) = e.state.nodes.get(&m.id) {
                if old.epoch > m.epoch {
                    return Err("old box incarnation".into());
                }
                if old.epoch != m.epoch {
                    e.state.exclude(
                        old.id,
                        old.epoch,
                        e.state.authority_revision.saturating_add(1),
                        Lifecycle::Revoked,
                    )?;
                }
            }
            let installed = registration
                .release
                .as_ref()
                .or_else(|| deployment.installed.get(&m.box_name))
                .ok_or("box has no published signed OS release")?;
            if digest(installed.signed.message.as_bytes()) != m.release_descriptor {
                return Err("box descriptor differs from published release".into());
            }
            let sequence = e
                .state
                .nodes
                .get(&m.id)
                .filter(|n| n.epoch == m.epoch)
                .map_or(0, |n| n.sequence);
            let previous = e.state.nodes.get(&m.id).filter(|n| n.epoch == m.epoch).cloned();
            e.state.nodes.insert(
                m.id,
                Node {
                    id: m.id,
                    epoch: m.epoch,
                    key: m.key.clone(),
                    name: m.box_name.clone(),
                    endpoint: Some(m.endpoint.clone()),
                    origins: BTreeMap::new(),
                    legacy_home: Default::default(),
                    architecture: m.architecture.clone(),
                    capabilities: m.capabilities.clone(),
                    capacity: m.capacity,
                    headroom: m.headroom,
                    installed: BTreeMap::new(),
                    release: previous.as_ref().map(|n| n.release.clone()).unwrap_or_default(),
                    release_counter: previous.as_ref().map_or(0, |n| n.release_counter),
                    lifecycle: Lifecycle::Active,
                    sequence,
                    seen: now,
                    admission_backoff: 0,
                    observed: previous.as_ref().map(|n| n.observed.clone()).unwrap_or_default(),
                    // registering again never resets the report budget
                    report_minute: previous.as_ref().map_or(0, |n| n.report_minute),
                    reports: previous.as_ref().map_or(0, |n| n.reports),
                },
            );
            crate::deployment::admit(e, &deployment.release_keys, deployment.provenance.as_ref(), installed, m.id, now)?;
            let node = e.state.nodes.get_mut(&m.id).ok_or("box missing")?;
            if node.capabilities != m.capabilities || node.architecture != m.architecture {
                return Err(
                    "box capability/architecture claim differs from signed installed metadata"
                        .into(),
                );
            }
            // a joined box's tunnel is a front door for every public site,
            // whether it holds a copy or not (docs/design/addresses.md)
            let public: Vec<u64> = e.state.services.values()
                .filter(|s| s.contract.mode != crate::contracts::Mode::Job && s.contract.data == crate::contracts::DataClass::PublicVerified)
                .map(|s| s.contract.id)
                .collect();
            let node = e.state.nodes.get_mut(&m.id).ok_or("box missing")?;
            node.origins = match pin {
                Some(p) => p.origins.clone(),
                None => node.installed.keys().chain(public.iter()).map(|id| (*id, m.endpoint.clone())).collect(),
            };
            e.reconcile(now)?;
            let reply = e.reply(
                config,
                request.subject.clone(),
                "client-v2".into(),
                serde_json::to_string(&serde_json::json!({"box_id":m.id,"box_epoch":m.epoch}))
                    .map_err(|e| e.to_string())?,
                now,
                signer,
            )?;
            e.record(replay_key, fingerprint, reply, now)
        })
    }
}
fn scalar(r: &ResourceRequest) -> commonty_control_core::Resources {
    commonty_control_core::Resources {
        cpu_millis: r.cpu_millis,
        memory_bytes: r.memory_bytes,
        scratch_bytes: r.scratch_bytes,
    }
}

/// A joined box's own name for its services: one label under the fleet's
/// domain (`box-<first 20 hex digits of its key>.<domain>`), which the
/// domain's certificate covers, its tunnel made by the controller (box-tunnel)
pub fn box_host(key: &str, domain: &str) -> Result<String, String> {
    crate::authority::key(key)?;
    if domain.len() > 192
        || domain.is_empty()
        || !domain.contains('.')
        || !domain
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return Err("per-box transport domain is not a domain".into());
    }
    Ok(format!("box-{}.{domain}", &key[..20]))
}

/// The joined boxes' tunnels and DNS names that no longer belong to a box in
/// the fleet (retired, removed, banned, or never known): declared state
/// wins. `tunnels` and `records` are (id, name) as Cloudflare lists them;
/// `keep` the key prefixes (20 hex) of the boxes taking part now. Only names
/// of the controller's own making are ever touched.
pub fn stale_box_resources(
    tunnels: &[(String, String)],
    records: &[(String, String)],
    keep: &std::collections::BTreeSet<String>,
    domain: &str,
) -> (Vec<String>, Vec<String>) {
    let ours = |p: &str| p.len() == 20 && p.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let suffix = format!(".{domain}");
    let tunnels = tunnels
        .iter()
        .filter_map(|(id, name)| {
            let p = name.strip_prefix("commonty-box-")?;
            (ours(p) && !keep.contains(p)).then(|| id.clone())
        })
        .collect();
    let records = records
        .iter()
        .filter_map(|(id, name)| {
            let p = name.strip_prefix("box-")?.strip_suffix(&suffix)?;
            (ours(p) && !keep.contains(p)).then(|| id.clone())
        })
        .collect();
    (tunnels, records)
}

/// The key prefixes of the joined boxes taking part now, not pinned: those
/// whose tunnels stay
pub fn tunnel_keep(engine: &Engine) -> std::collections::BTreeSet<String> {
    engine
        .fleet
        .boxes
        .keys()
        .filter(|k| engine.fleet.participating(k) && !engine.pinned.contains(*k) && k.len() == 64)
        .map(|k| k[..20].to_string())
        .collect()
}

/// Which of Cloudflare's lists a sweep reads
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listing {
    Tunnels,
    Records,
}

/// What the sweep needs of Cloudflare's API: one page of a list (the
/// (id, name) on it and how many pages there are), and deleting one
pub trait Cloudflare {
    fn page(&mut self, what: Listing, page: u64) -> impl std::future::Future<Output = Result<(Vec<(String, String)>, u64), String>>;
    fn delete(&mut self, what: Listing, id: &str) -> impl std::future::Future<Output = Result<(), String>>;
}

/// What a sweep did: what it deleted, and what it could not (read or delete),
/// each said and passed over so the rest still goes
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub deleted: Vec<String>,
    pub failed: Vec<String>,
}

/// Pages read at most per list in one sweep (PER_PAGE each)
pub const MOST_PAGES: u64 = 200;
pub const PER_PAGE: u64 = 50;

/// The sweep: every page of both lists read first, each page judged on its
/// own (stale_box_resources), then the stale ones deleted, DNS names before
/// tunnels; a failure is noted and the sweep goes on.
pub async fn sweep(api: &mut impl Cloudflare, keep: &std::collections::BTreeSet<String>, domain: &str) -> Swept {
    let mut out = Swept::default();
    for what in [Listing::Records, Listing::Tunnels] {
        let mut stale = Vec::new();
        let mut page = 1;
        loop {
            match api.page(what, page).await {
                Ok((items, total)) => {
                    let (t, r) = match what {
                        Listing::Tunnels => stale_box_resources(&items, &[], keep, domain),
                        Listing::Records => stale_box_resources(&[], &items, keep, domain),
                    };
                    stale.extend(t);
                    stale.extend(r);
                    if page >= total || page >= MOST_PAGES {
                        break;
                    }
                    page += 1;
                }
                Err(e) => {
                    out.failed.push(format!("{what:?} page {page}: {e}"));
                    break;
                }
            }
        }
        for id in stale {
            match api.delete(what, &id).await {
                Ok(()) => out.deleted.push(id),
                Err(e) => out.failed.push(format!("{what:?} {id}: {e}")),
            }
        }
    }
    out
}
