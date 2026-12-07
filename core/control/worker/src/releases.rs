//! The control plane consumes the same SSH-signed OS release descriptors as the
//! updater. A box report and a controller signature never authorize software.
use crate::{
    contracts::{ServiceContract, validate_graph},
    wire::digest,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedRelease {
    pub message: String,
    pub signature: String,
}
#[derive(Clone, Debug, Deserialize)]
struct Release {
    counter: u64,
    created: u64,
    boxes: BTreeMap<String, System>,
    #[serde(default)]
    rollback: Option<Rollback>,
    #[serde(default)]
    urgent: bool,
}
#[derive(Clone, Debug, Deserialize)]
struct System {
    system: String,
    closure: String,
    service_contracts: Option<String>,
    control_capabilities: Option<Vec<String>>,
    control_architecture: Option<String>,
    update_state_protocol: Option<u32>,
    release_signers: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rollback {
    withdrawn: u64,
    target: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReleaseState {
    pub high_water: u64,
    pub withdrawn: BTreeSet<u64>,
    pub paused: BTreeSet<u64>,
    pub admitted: BTreeMap<String, AdmittedContracts>,
    pub history: BTreeMap<String, AdmittedContracts>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdmittedContracts {
    pub signed: SignedRelease,
    pub capabilities: Option<Vec<String>>,
    pub architecture: Option<String>,
    pub system: String,
    pub counter: u64,
    pub release: String,
    pub trust: String,
    pub digest: String,
    pub contracts: Vec<ServiceContract>,
}
impl ReleaseState {
    pub fn admit(
        &mut self,
        keys: &[String],
        signed: &SignedRelease,
        installed_box: &str,
        contract_bytes: &[u8],
        now: u64,
    ) -> Result<AdmittedContracts, String> {
        if signed.message.len() > 1_000_000
            || signed.signature.len() > 16384
            || contract_bytes.len() > 131072
            || keys.len() > 32
        {
            return Err("release bounds".into());
        }
        let sig = ssh_key::SshSig::from_pem(signed.signature.trim())
            .map_err(|_| "release signature encoding")?;
        if !keys.iter().any(|line| {
            ssh_key::PublicKey::from_openssh(line).is_ok_and(|key| {
                key.verify("commonty-release", signed.message.as_bytes(), &sig)
                    .is_ok()
            })
        }) {
            return Err("not signed by pinned release authority".into());
        }
        let release: Release = serde_json::from_str(&signed.message).map_err(|e| e.to_string())?;
        // each box's own floor: boxes take a release at their own pace, so
        // one box on a newer release never makes another's current one stale
        let floor = self.admitted.get(installed_box).map_or(0, |old| old.counter);
        if release.counter < floor
            || self.withdrawn.contains(&release.counter)
            || release.created > now
        {
            return Err("stale, withdrawn or future release".into());
        }
        let system = release
            .boxes
            .get(installed_box)
            .ok_or("release has no system for this box")?;
        let digest = digest(contract_bytes);
        if system.service_contracts.as_ref() != Some(&digest)
            || system.update_state_protocol != Some(2)
        {
            return Err("contracts not bound to compatible installed release".into());
        }
        let trust = system
            .release_signers
            .clone()
            .ok_or("release signing trust absent")?;
        let contracts: Vec<ServiceContract> =
            serde_json::from_slice(contract_bytes).map_err(|e| e.to_string())?;
        validate_graph(&contracts)?;
        if let Some(rollback) = &release.rollback {
            if !release.urgent
                || !(rollback.target < rollback.withdrawn && rollback.withdrawn < release.counter)
            {
                return Err("invalid signed rollback ordering".into());
            }
            if self
                .admitted
                .get(installed_box)
                .is_some_and(|old| old.trust != trust)
            {
                return Err("rollback would change release signing trust".into());
            }
        }
        if system
            .control_capabilities
            .as_ref()
            .is_some_and(|c| !crate::protocol::capabilities_valid(c))
        {
            return Err("signed capability catalog is noncanonical or oversized".into());
        }
        let admitted = AdmittedContracts {
            capabilities: system.control_capabilities.clone(),
            architecture: system.control_architecture.clone(),
            signed: signed.clone(),
            system: system.system.clone(),
            counter: release.counter,
            release: system.closure.clone(),
            trust,
            digest,
            contracts,
        };
        if self.admitted.get(installed_box).is_some_and(|old| {
                old.counter == release.counter
                    && (old.digest != admitted.digest || old.release != admitted.release)
            })
        {
            return Err("conflicting release authorization".into());
        }
        if let Some(rollback) = release.rollback {
            self.withdrawn.insert(rollback.withdrawn);
        }
        self.high_water = self.high_water.max(release.counter);
        self.history.insert(
            format!(
                "{}/{}",
                crate::wire::digest(signed.message.as_bytes()),
                installed_box
            ),
            admitted.clone(),
        );
        self.admitted.insert(installed_box.into(), admitted.clone());
        Ok(admitted)
    }
}
