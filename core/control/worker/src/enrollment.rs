//! Box enrollment authenticates an opaque key and current incarnation. Resource
//! estimates are scheduling hints, never a claim that the physical host is safe.
use crate::{
    authority::{self, ClientRequest},
    deployment::Deployment,
    engine::Engine,
    protocol::ResourceRequest,
    scheduler::{Lifecycle, Node, Service},
    wire::{Envelope, digest},
};
use commonty_accounts_worker::{
    authorization::BoxRequest,
    fleet::{Authorization, verify_authorization},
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
    pub authority: BoxRequest,
}
impl Engine {
    pub fn register(
        &mut self,
        deployment: &Deployment,
        request: &ClientRequest,
        receipt: &Authorization,
        home: &str,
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
        let m = registration.metadata;
        if request.operation != "box-register"
            || m.key != request.subject
            || m.id == 0
            || m.epoch == 0
            || m.capabilities.len() > 64
            || home.len() > 64
            || m.architecture.len() > 32
            || !m.capacity.named.is_empty()
            || !m.headroom.named.is_empty()
        {
            return Err("registration scope or bounds".into());
        }
        let domain = deployment
            .box_domain
            .as_ref()
            .ok_or("per-box transport domain is not configured")?;
        if domain.len() > 192
            || domain.is_empty()
            || !domain
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
            || m.endpoint != format!("https://{}.{}.{}", &m.key[..32], &m.key[32..], domain)
        {
            return Err("box transport must use its dedicated fleet origin".into());
        }
        m.capacity.validate()?;
        m.headroom.validate()?;
        if commonty_control_core::reserve_resources(scalar(&m.capacity), scalar(&m.headroom))
            .is_none()
        {
            return Err("box headroom exceeds capacity".into());
        }
        let targets = verify_authorization(
            receipt,
            &authority::key(&config.authority)?,
            &authority::key(&config.fleet)?,
            &authority::key(&m.key)?,
            &authority::key(&m.scope()?)?,
            &authority::key(&request.nonce)?,
            now,
            self.state.authority_revision,
        )?;
        if receipt.quota.is_some()
            || targets.len() != 1
            || targets[0].box_key != authority::key(&m.key)?
            || targets[0].epoch != m.epoch
        {
            return Err("not exact current box authority".into());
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
                        receipt.policy_revision,
                        Lifecycle::Revoked,
                    )?;
                }
            }
            let installed = deployment
                .installed
                .get(&m.box_name)
                .ok_or("box has no published signed OS release")?;
            if digest(installed.signed.message.as_bytes()) != m.release_descriptor {
                return Err("box descriptor differs from published release".into());
            }
            let admitted = e.releases.admit(
                &deployment.release_keys,
                &installed.signed,
                &m.box_name,
                installed.contracts.as_bytes(),
                now,
            )?;
            if admitted.capabilities.as_ref() != Some(&m.capabilities)
                || admitted.architecture.as_ref() != Some(&m.architecture)
            {
                return Err(
                    "box capability/architecture claim differs from signed installed metadata"
                        .into(),
                );
            }
            let mut installed = BTreeMap::new();
            let mut origins = BTreeMap::new();
            for contract in admitted.contracts {
                let hash = digest(&serde_json::to_vec(&contract).map_err(|e| e.to_string())?);
                installed.insert(contract.id, hash.clone());
                origins.insert(contract.id, m.endpoint.clone());
                if let Some(service) = e.state.services.get_mut(&contract.id) {
                    if service.digest != hash {
                        if service.contract.adapter != contract.adapter
                            || (!contract
                                .compatible_state
                                .contains(&service.contract.state_format)
                                && contract.state_format != service.contract.state_format)
                        {
                            return Err(
                                "signed release requires an explicit drained state migration"
                                    .into(),
                            );
                        }
                        service.contract = contract;
                        service.digest = hash;
                        service.release = admitted.release.clone();
                        service.release_counter = admitted.counter;
                    }
                } else {
                    let desired = if contract.mode == crate::contracts::Mode::Replicated {
                        2u64.clamp(contract.scaling.minimum, contract.scaling.maximum)
                    } else {
                        contract.scaling.minimum
                    };
                    e.state.services.insert(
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
                        },
                    );
                }
            }
            let sequence = e
                .state
                .nodes
                .get(&m.id)
                .filter(|n| n.epoch == m.epoch)
                .map_or(0, |n| n.sequence);
            e.state.nodes.insert(
                m.id,
                Node {
                    id: m.id,
                    epoch: m.epoch,
                    key: m.key.clone(),
                    endpoint: Some(m.endpoint),
                    origins,
                    home: home.into(),
                    architecture: m.architecture,
                    capabilities: m.capabilities,
                    capacity: m.capacity,
                    headroom: m.headroom,
                    installed,
                    release: admitted.release,
                    release_counter: admitted.counter,
                    lifecycle: Lifecycle::Active,
                    sequence,
                    seen: now,
                    admission_backoff: 0,
                },
            );
            e.state.authority_revision = e.state.authority_revision.max(receipt.policy_revision);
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
