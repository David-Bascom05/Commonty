//! Repository release admission and public transport inventory. Pins establish
//! transport identity only; private eligibility still needs scoped authority.
use crate::{
    contracts::{Mode, NamedResource},
    engine::{Config, Engine},
    releases::SignedRelease,
    scheduler::{Lifecycle, Node, Service},
    wire::digest,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pin {
    pub node: Node,
    pub origins: BTreeMap<u64, String>,
    /// the box's name in signed releases; its node's `name` when empty
    #[serde(default)]
    pub release_box: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstalledRelease {
    pub signed: SignedRelease,
    pub contracts: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Deployment {
    pub control: Config,
    #[serde(default)]
    pub box_domain: Option<String>,
    /// people's release keys only: fleet.json's releaseKeys without CI's
    pub release_keys: Vec<String>,
    /// fleet.json's releaseProvenance: CI's keys, and who must have built what
    /// they sign. None: a release CI's key signed is never adopted
    #[serde(default)]
    pub provenance: Option<commonty_provenance::Policy>,
    /// fleet.json's adminKeys: they sign the names log's first invites
    #[serde(default)]
    pub admin_keys: Vec<String>,
    pub pins: Vec<Pin>,
    /// releases published here for boxes that do not send their own; a box
    /// that sends its signed release (box-release) needs nothing here
    #[serde(default)]
    pub installed: BTreeMap<String, InstalledRelease>,
    pub resources: Vec<NamedResource>,
    /// public sites the controller answers for: a host name and the service
    /// whose ready instances serve it (git.<domain> to public Git)
    #[serde(default)]
    pub sites: BTreeMap<String, u64>,
    /// where joined boxes' tunnels are made (box-tunnel): the Cloudflare
    /// account and the zone of `box_domain`; the API token is the Worker's
    /// secret TUNNEL_TOKEN
    #[serde(default)]
    pub tunnels: Option<Tunnels>,
    /// fleet.json's `sites` (doors.rs): the domain, never Commonty's own but
    /// for `owner_only`, and its zone in `tunnels`' account. None: no tunnel for sites is
    /// made, and no box is given a key
    #[serde(default)]
    pub sites_under: Option<crate::doors::Sites>,
    /// fleet.json's `compute` numbers the controller places by
    #[serde(default)]
    pub compute: crate::compute::Policy,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tunnels {
    pub account: String,
    pub zone: String,
}
impl Deployment {
    pub fn initialize(&self, now: u64) -> Result<Engine, String> {
        if self.resources.len() > 256 || self.release_keys.is_empty() {
            return Err("deployment bounds".into());
        }
        let mut engine = Engine::new(self.control.epoch, now)?;
        for resource in &self.resources {
            if !crate::protocol::reference(&resource.id)
                || resource.units == 0
                || engine
                    .state
                    .resources
                    .insert(resource.id.clone(), resource.clone())
                    .is_some()
            {
                return Err("invalid resource inventory".into());
            }
        }
        self.pin(&mut engine, now)?;
        Ok(engine)
    }
    /// Adds the pinned boxes the controller does not have yet: an admin's
    /// deploy is the authority for them, so a pin added later takes effect on
    /// the next request. A pin already there is left as it is (its reports,
    /// sequence and release are its own by then); a pin never moves a key.
    pub fn pin(&self, engine: &mut Engine, now: u64) -> Result<bool, String> {
        if self.pins.len() > 256 {
            return Err("deployment bounds".into());
        }
        let mut added = false;
        engine.pinned = self.pins.iter().map(|p| p.node.key.clone()).collect();
        engine.compute_policy = self.compute.clone();
        engine.sites_under = self.sites_under.clone();
        engine.own_domains = self.box_domain.iter().chain(self.sites.keys()).cloned().collect();
        engine.box_domain = self.box_domain.clone();
        // one the check refuses is a mistake in the file, not a change
        if let Some(s) = self.sites_under.as_ref().filter(|s| s.check(self.box_domain.as_deref()).is_ok()) {
            engine.doors.settle(s, now);
        }
        engine.tombstone();
        // a pin that does not read is passed over: one bad entry in a deploy
        // never stops the controller answering for every other box
        for pin in &self.pins {
            let name = if pin.release_box.is_empty() { &pin.node.name } else { &pin.release_box };
            if crate::authority::key(&pin.node.key).is_err()
                || pin.node.id == 0
                || pin.node.epoch == 0
                || pin.node.capabilities.len() > 64
                || name.is_empty()
                || name.len() > 64
                || pin.origins.len() > 4
                || pin.origins.values().any(|origin| {
                    !origin.starts_with("https://")
                        || origin[8..].contains(['/', '@', '?', '#'])
                        || origin.len() > 256
                })
                || pin.node.capacity.validate().is_err()
                || pin.node.headroom.validate().is_err()
                || commonty_control_core::reserve_resources(
                    scalar(&pin.node.capacity),
                    scalar(&pin.node.headroom),
                )
                .is_none()
            {
                continue;
            }
            // a box taken out (revoked, departed, banned) stays out: a pin
            // never brings one back, under any epoch
            if engine.was_excluded(pin.node.id, &pin.node.key) {
                continue;
            }
            if let Some(old) = engine.state.nodes.get(&pin.node.id) {
                // a pin never moves an id to another key
                if old.key != pin.node.key || old.epoch >= pin.node.epoch {
                    continue;
                }
                // a new incarnation: the old one's work ends first
                let (id, epoch) = (old.id, old.epoch);
                let revision = engine.state.authority_revision.saturating_add(1);
                engine.state.exclude(id, epoch, revision, Lifecycle::Revoked)?;
            } else if engine.state.nodes.values().any(|n| n.key == pin.node.key)
                || engine.state.nodes.len() >= 256
            {
                continue;
            }
            let mut node = pin.node.clone();
            node.name = name.clone();
            node.origins = pin.origins.clone();
            node.endpoint = pin.origins.get(&crate::protocol::CI_SERVICE).cloned();
            node.installed.clear();
            node.release = String::new();
            node.release_counter = 0;
            node.seen = 0;
            node.sequence = 0;
            node.lifecycle = Lifecycle::Active;
            node.admission_backoff = 0;
            engine.state.nodes.insert(node.id, node);
            if let Some(installed) = self.installed.get(name) {
                // a stale or foreign published release: the box sends its own
                let id = pin.node.id;
                let _ = engine.transaction(|e| admit(e, &self.release_keys, self.provenance.as_ref(), installed, id, now));
            }
            added = true;
        }
        engine.state.check_invariants()?;
        Ok(added)
    }
}
/// Takes a box's signed OS release as what it runs: the release keys signed
/// it, it names this box, and the installed contracts are the ones it binds.
/// The box's capabilities, architecture, contracts and release follow it,
/// and services meet a newer contract the way register always took them.
/// What the box claims to run is still only its claim.
pub fn admit(
    engine: &mut Engine,
    release_keys: &[String],
    ci: Option<&commonty_provenance::Policy>,
    installed: &InstalledRelease,
    box_id: u64,
    now: u64,
) -> Result<(), String> {
    let node = engine.state.nodes.get(&box_id).ok_or("unknown box")?.clone();
    let admitted = engine.releases.admit_with(
        release_keys,
        ci,
        &installed.signed,
        &node.name,
        installed.contracts.as_bytes(),
        now,
    )?;
    let mut contracts = BTreeMap::new();
    for contract in admitted.contracts {
        let hash = digest(&serde_json::to_vec(&contract).map_err(|e| e.to_string())?);
        contracts.insert(contract.id, hash.clone());
        if let Some(service) = engine.state.services.get_mut(&contract.id) {
            // the fleet's contract only moves forward: a box on an older
            // release records what it runs, and stays out of placement for
            // that service until it takes the current one
            if service.digest != hash && admitted.counter >= service.release_counter {
                if service.contract.adapter != contract.adapter
                    || (!contract
                        .compatible_state
                        .contains(&service.contract.state_format)
                        && contract.state_format != service.contract.state_format)
                {
                    return Err("signed release requires an explicit drained state migration".into());
                }
                service.contract = contract;
                // an admin's bounds stand only while the new contract allows them
                if service.admin_bounds().is_none() {
                    service.bounds = None;
                }
                let (minimum, maximum) = service.bounds();
                service.desired = service.desired.clamp(minimum, maximum);
                service.digest = hash;
                service.release = admitted.release.clone();
                service.release_counter = admitted.counter;
            }
        } else {
            let desired = if contract.mode == Mode::Replicated {
                2u64.clamp(contract.scaling.minimum, contract.scaling.maximum)
            } else {
                contract.scaling.minimum
            };
            engine.state.services.insert(
                contract.id,
                Service {
                    contract,
                    digest: hash,
                    release: admitted.release.clone(),
                    release_counter: admitted.counter,
                    desired,
                    demand: 0,
                    window_start: now,
                    window_count: 0,
                    low_since: None,
                    paused: false,
                    bounds: None,
                },
            );
        }
    }
    let node = engine.state.nodes.get_mut(&box_id).ok_or("unknown box")?;
    if let Some(capabilities) = admitted.capabilities {
        node.capabilities = capabilities;
    }
    if let Some(architecture) = admitted.architecture {
        node.architecture = architecture;
    }
    node.installed = contracts;
    node.release = admitted.release;
    node.release_counter = admitted.counter;
    Ok(())
}
fn scalar(r: &crate::protocol::ResourceRequest) -> commonty_control_core::Resources {
    commonty_control_core::Resources {
        cpu_millis: r.cpu_millis,
        memory_bytes: r.memory_bytes,
        scratch_bytes: r.scratch_bytes,
    }
}
impl Engine {
    /// A box the controller knows (pinned, or joined and registered) says
    /// which signed release it runs, with the contracts that release binds.
    pub fn box_release(
        &mut self,
        deployment: &Deployment,
        request: &crate::authority::ClientRequest,
        now: u64,
        signer: &ed25519_dalek::SigningKey,
    ) -> Result<crate::wire::Envelope, String> {
        let config = &deployment.control;
        config.validate(signer)?;
        request.verify(&config.fleet, now)?;
        if request.operation != "box-release" {
            return Err("wrong operation".into());
        }
        let installed: InstalledRelease =
            serde_json::from_str(&request.payload).map_err(|_| "release encoding")?;
        if installed.signed.message.len() > 1_000_000 || installed.contracts.len() > 131072 {
            return Err("release bounds".into());
        }
        let node = self
            .state
            .nodes
            .values()
            .find(|n| n.key == request.subject)
            .ok_or("not a box of this fleet")?;
        // only a box in placement now, at its current incarnation
        if node.lifecycle != Lifecycle::Active
            || self.excluded.get(&format!("{}/{}", node.id, node.key)).is_some_and(|e| *e >= node.epoch)
        {
            return Err("this box is out of placement".into());
        }
        let id = node.id;
        self.transaction(|e| {
            e.challenges.consume(&request.subject, &request.nonce, now)?;
            admit(e, &deployment.release_keys, deployment.provenance.as_ref(), &installed, id, now)?;
            e.reconcile(now)?;
            let descriptor = digest(installed.signed.message.as_bytes());
            e.reply(
                config,
                request.subject.clone(),
                "client-v2".into(),
                serde_json::to_string(&serde_json::json!({ "box_id": id, "release_descriptor": descriptor }))
                    .map_err(|e| e.to_string())?,
                now,
                signer,
            )
        })
    }
}
