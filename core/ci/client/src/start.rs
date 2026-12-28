//! Fresh execution authority, checked by the box's executor before it takes
//! material or starts a VM. A public job comes with the controller's signed
//! permit; a private one with a permit signed by the box's owner, whose key
//! the box learned when it joined (docs/design/ci.md, Where jobs run).
//! Continued computation does not recheck the clock or need the controller.
use crate::{digest, verify_grant, verify_input, Grant, Input, Signed};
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
    /// start_scope(assignment, input): the whole assignment (box, epoch,
    /// grants, budget) under the permit's signature
    pub scope: String,
    /// owner permits only: the box it is for, its epoch, and a number the
    /// box never takes twice (replay)
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub box_epoch: Option<u64>,
    #[serde(default)]
    pub sequence: Option<u64>,
}

pub(crate) fn key(text: &str) -> Result<[u8; 32], String> {
    hex::decode(text)
        .map_err(|e| e.to_string())?
        .try_into()
        .map_err(|_| "invalid authority key length".into())
}

/// No public constructor: signatures, exact attempt scope and the pinned
/// controller epoch (or the box owner's key) have all been checked.
pub struct Checked {
    pub(crate) input: Input,
    pub(crate) grant: Grant,
    pub(crate) input_digest: String,
    pub(crate) grant_digest: String,
    expires: u64,
    owner_sequence: Option<u64>,
}
impl Checked {
    /// An owner permit's number: the executor refuses one it has taken
    /// before for another attempt.
    pub fn owner_sequence(&self) -> Option<u64> {
        self.owner_sequence
    }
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
    pub fn expires(&self) -> u64 {
        self.expires
    }
}

/// Whose word a start is
enum By {
    Controller,
    Owner,
    /// the box itself, for a job of a run whose warrant allows it; `own`: the
    /// run is its owner's
    Run { own: bool },
}

/// The permit a box writes itself for one attempt of a run it holds the pack
/// of (docs/design/ci.md, Runs on the box), right after the warrant let the
/// job start. It is signed with the attempt's own key, which the box made
/// and keeps, so it counts only where the box's root says so: a delivery is
/// never checked with this
pub const RUN: &str = "box-run";

pub fn verify_run(evidence: &Evidence, assignment: &JobAssignment, pins: &Pins, own: bool, now: u64) -> Result<Checked, String> {
    evidence.permit.verify(&assignment.subject, &pins.fleet, &assignment.subject, now)?;
    let permit: Permit = serde_json::from_str(&evidence.permit.payload).map_err(|e| e.to_string())?;
    if evidence.permit.operation != RUN || !permit.execute || !assignment.grants.is_empty() {
        return Err("not the box's own permit for a run".into());
    }
    bound(evidence, assignment, pins, By::Run { own }, now)
}

pub fn verify(
    evidence: &Evidence,
    assignment: &JobAssignment,
    pins: &Pins,
    owner: Option<&str>,
    now: u64,
) -> Result<Checked, String> {
    let checked = verify_preparation(evidence, assignment, pins, owner, now)?;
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
    owner: Option<&str>,
    now: u64,
) -> Result<Checked, String> {
    // the controller places public jobs; the box's owner sends private ones
    let by = match owner {
        Some(owner_key) if evidence.permit.operation == "owner-direct" => {
            evidence.permit.verify(owner_key, &pins.fleet, &assignment.subject, now)?;
            By::Owner
        }
        _ => {
            evidence.permit.verify(&pins.controller, &pins.fleet, &assignment.subject, now)?;
            if evidence.permit.epoch != pins.controller_epoch || evidence.permit.operation != "client-v2" {
                return Err("CI start permit has wrong controller incarnation".into());
            }
            By::Controller
        }
    };
    bound(evidence, assignment, pins, by, now)
}

/// What every permit must agree with, whoever signed it
fn bound(evidence: &Evidence, assignment: &JobAssignment, pins: &Pins, by: By, now: u64) -> Result<Checked, String> {
    if evidence.permit.sender != 0 || evidence.permit.expires <= now {
        return Err("CI start permit is stale".into());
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
    if permit.scope != start_scope(assignment, &input_digest)? {
        return Err("CI start permit names another assignment".into());
    }
    let owner_sequence = if !matches!(by, By::Controller) {
        if permit.target.as_deref() != Some(pins.target.as_str())
            || permit.box_epoch != Some(assignment.box_epoch)
            || permit.sequence.is_none() != matches!(by, By::Run { .. })
        {
            return Err("owner permit is for another box or epoch".into());
        }
        permit.sequence
    } else {
        // the controller places public jobs on any box: its grant, nothing else
        if assignment.grants != [commonty_control_worker::authority::public_grant()] {
            return Err("controller permit carries a grant other than public CI".into());
        }
        None
    };
    // Private code, deploys and secrets run only on the owner's hardware:
    // only a permit the box's owner signed, or a run of the owner's own,
    // says this box is theirs.
    let placement = commonty_ci_core::Placement {
        visibility: if input.private {
            commonty_ci_core::Visibility::Private
        } else {
            commonty_ci_core::Visibility::Public
        },
        owner_hardware: matches!(by, By::Owner | By::Run { own: true }),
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
    if grant.eligibility_receipt != digest(evidence.permit.payload.as_bytes())
        || grant.expires > evidence.permit.expires
    {
        return Err("the submitter's grant is not bound to this permit".into());
    }
    Ok(Checked {
        input,
        expires: grant.expires,
        grant,
        input_digest,
        grant_digest: digest(&serde_json::to_vec(&evidence.grant).map_err(|e| e.to_string())?),
        owner_sequence,
    })
}
