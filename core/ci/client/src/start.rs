//! Fresh execution authority. Both installed owner clients and box executors
//! check this before releasing material or starting a VM. Continued computation
//! does not recheck the clock or depend on controller connectivity.
use crate::{digest, verify_grant, verify_input, Grant, Input, Signed};
use commonty_accounts_worker::fleet::{verify_authorization, Authorization};
use commonty_control_worker::{
    protocol::{start_scope, JobAssignment},
    wire::Envelope,
};
use ed25519_dalek::VerifyingKey;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pins {
    pub fleet: String,
    pub controller: String,
    pub controller_epoch: u64,
    pub authority: String,
    pub minimum_policy_revision: u64,
    pub target: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub permit: Envelope,
    pub input: Signed,
    pub grant: Signed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permit {
    pub assignment: u64,
    pub execute: bool,
    pub input: String,
    pub authorization: Authorization,
}

fn key(text: &str) -> Result<[u8; 32], String> {
    hex::decode(text)
        .map_err(|e| e.to_string())?
        .try_into()
        .map_err(|_| "invalid authority key length".into())
}

/// No public constructor: signatures, exact attempt scope, the pinned controller
/// epoch and the current owner eligibility receipt have all been checked.
pub struct Checked {
    pub(crate) input: Input,
    pub(crate) grant: Grant,
    pub(crate) input_digest: String,
    pub(crate) grant_digest: String,
    revision: u64,
    expires: u64,
}
impl Checked {
    pub fn input(&self) -> &Input {
        &self.input
    }
    pub fn grant(&self) -> &Grant {
        &self.grant
    }
    pub fn input_digest(&self) -> &str {
        &self.input_digest
    }
    pub fn grant_digest(&self) -> &str {
        &self.grant_digest
    }
    pub fn policy_revision(&self) -> u64 {
        self.revision
    }
    pub fn expires(&self) -> u64 {
        self.expires
    }
}

pub fn verify(
    evidence: &Evidence,
    assignment: &JobAssignment,
    pins: &Pins,
    now: u64,
) -> Result<Checked, String> {
    let checked = verify_preparation(evidence, assignment, pins, now)?;
    let permit: Permit =
        serde_json::from_str(&evidence.permit.payload).map_err(|e| e.to_string())?;
    if !permit.execute {
        return Err("preparation authority cannot start a CI VM".into());
    }
    Ok(checked)
}

/// Preparation grants authorize only ciphertext delivery. A second fresh
/// execution permit is required after upload, immediately before first start.
pub fn verify_preparation(
    evidence: &Evidence,
    assignment: &JobAssignment,
    pins: &Pins,
    now: u64,
) -> Result<Checked, String> {
    evidence
        .permit
        .verify(&pins.controller, &pins.fleet, &assignment.subject, now)?;
    if evidence.permit.epoch != pins.controller_epoch
        || evidence.permit.sender != 0
        || evidence.permit.operation != "client-v2"
        || evidence.permit.expires <= now
    {
        return Err("CI start permit has wrong controller incarnation".into());
    }
    let permit: Permit =
        serde_json::from_str(&evidence.permit.payload).map_err(|e| e.to_string())?;
    let subject =
        VerifyingKey::from_bytes(&key(&assignment.subject)?).map_err(|e| e.to_string())?;
    let input = verify_input(&evidence.input, &subject)?;
    let bytes = serde_json::to_vec(&evidence.input).map_err(|e| e.to_string())?;
    let input_digest = digest(&bytes);
    if permit.assignment != assignment.id
        || permit.input != input_digest
        || input.job != assignment.job
        || input.requirements != assignment.requirements
        || input.effect != assignment.effect
        || assignment.architecture.as_ref() != Some(&input.architecture())
        || assignment.capabilities != input.capabilities()
    {
        return Err("CI start permit input or assignment mismatch".into());
    }
    let scope = start_scope(assignment, &input_digest)?;
    let receipt = &permit.authorization;
    // The controller consumed this nonce in the ordered start transaction;
    // its signed permit binds the same complete inner authorization envelope.
    let targets = verify_authorization(
        receipt,
        &key(&pins.authority)?,
        &key(&pins.fleet)?,
        &key(&assignment.subject)?,
        &key(&scope)?,
        &receipt.nonce,
        now,
        pins.minimum_policy_revision,
    )?;
    let target = targets
        .iter()
        .find(|t| hex::encode(t.box_key) == pins.target && t.epoch == assignment.box_epoch)
        .ok_or("this box is absent from the fresh eligibility receipt")?;
    if !assignment
        .grants
        .contains(&hex::encode(target.grant_digest))
    {
        return Err("target eligibility does not match the admitted grant".into());
    }
    // No general controller or worker assertion can override private/deploy
    // confinement. Until an explicit no-restrictions setting is introduced,
    // plaintext secret material is likewise owner-hardware only.
    let owner = receipt.quota.as_ref().is_some_and(|q| q.owner_only);
    let placement = commonty_ci_core::Placement {
        visibility: if input.private {
            commonty_ci_core::Visibility::Private
        } else {
            commonty_ci_core::Visibility::Public
        },
        owner_hardware: owner,
        deployment: input.deployment,
        fork: input.fork,
        material: if input.secrets.is_empty() {
            commonty_ci_core::Material::None
        } else {
            commonty_ci_core::Material::OwnerOnly
        },
        explicit_unrestricted: false,
    };
    if !commonty_ci_core::allowed(placement) {
        return Err("CI input is not authorized for this hardware".into());
    }
    let grant = verify_grant(
        &evidence.grant,
        &subject,
        assignment,
        &pins.target,
        &bytes,
        now,
    )?;
    if grant.eligibility_receipt != digest(&serde_json::to_vec(receipt).map_err(|e| e.to_string())?)
        || grant.expires > receipt.expires_at
        || grant.expires > evidence.permit.expires
    {
        return Err("owner grant is not bound to the current eligibility receipt".into());
    }
    Ok(Checked {
        input,
        expires: grant.expires,
        grant,
        input_digest,
        grant_digest: digest(&serde_json::to_vec(&evidence.grant).map_err(|e| e.to_string())?),
        revision: receipt.policy_revision,
    })
}
