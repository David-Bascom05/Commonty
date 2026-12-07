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
    pub release_keys: Vec<String>,
    /// fleet.json's adminKeys: they sign the names log's first invites
    #[serde(default)]
    pub admin_keys: Vec<String>,
    pub pins: Vec<Pin>,
    pub installed: BTreeMap<String, InstalledRelease>,
    pub resources: Vec<NamedResource>,
}
impl Deployment {
    pub fn initialize(&self, now: u64) -> Result<Engine, String> {
        if self.pins.len() > 256 || self.resources.len() > 256 || self.release_keys.is_empty() {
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
        for pin in &self.pins {
            crate::authority::key(&pin.node.key)?;
            if pin.node.id == 0
                || pin.node.epoch == 0
                || pin.node.home.len() > 64
                || pin.node.capabilities.len() > 64
                || pin.origins.len() > 4
                || pin.origins.values().any(|origin| {
                    !origin.starts_with("https://")
                        || origin[8..].contains(['/', '@', '?', '#'])
                        || origin.len() > 256
                })
                || engine.state.nodes.values().any(|n| n.key == pin.node.key)
            {
                return Err("invalid or duplicated transport pin".into());
            }
            let installed = self
                .installed
                .get(&pin.release_box)
                .ok_or("installed release absent")?;
            let admitted = engine.releases.admit(
                &self.release_keys,
                &installed.signed,
                &pin.release_box,
                installed.contracts.as_bytes(),
                now,
            )?;
            let mut node = pin.node.clone();
            if let Some(capabilities) = &admitted.capabilities {
                node.capabilities = capabilities.clone();
            }
            if let Some(architecture) = &admitted.architecture {
                node.architecture = architecture.clone();
            }
            node.origins = pin.origins.clone();
            node.endpoint = pin.origins.get(&crate::protocol::CI_SERVICE).cloned();
            node.release = admitted.release.clone();
            node.release_counter = admitted.counter;
            node.installed.clear();
            node.seen = 0;
            node.sequence = 0;
            node.lifecycle = Lifecycle::Active;
            node.admission_backoff = 0;
            for contract in admitted.contracts {
                let digest = digest(&serde_json::to_vec(&contract).map_err(|e| e.to_string())?);
                node.installed.insert(contract.id, digest.clone());
                let service = Service {
                    desired: if contract.mode == Mode::Replicated {
                        2_u64.clamp(contract.scaling.minimum, contract.scaling.maximum)
                    } else {
                        contract.scaling.minimum
                    },
                    contract,
                    digest,
                    release: admitted.release.clone(),
                    release_counter: admitted.counter,
                    demand: 0,
                    window_start: now,
                    window_count: 0,
                    low_since: None,
                    paused: false,
                };
                if let Some(old) = engine.state.services.get(&service.contract.id) {
                    if old.digest != service.digest {
                        return Err("initial deployment has mixed service contracts; use admitted rollout transition".into());
                    }
                } else {
                    engine.state.services.insert(service.contract.id, service);
                }
            }
            if engine.state.nodes.insert(node.id, node).is_some() {
                return Err("duplicate box id".into());
            }
        }
        engine.state.check_invariants()?;
        Ok(engine)
    }
}
