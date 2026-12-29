//! Version-two control messages. These are data, never executable commands or
//! plaintext ownership/credential records. Exact envelope bytes are signed.
use serde::{Deserialize, Serialize};

pub const SCHEMA: u32 = 2;
pub const GIT_SERVICE: u64 = 1;
pub const STORAGE_SERVICE: u64 = 2;
pub const MAIL_SERVICE: u64 = 3;
pub const CI_SERVICE: u64 = 4;
pub const MAX_ITEMS: usize = 64;
pub const MAX_PROOF: usize = 16 * 1024;

/// What a service or a job needs of a box beyond CPU, memory and disk
/// (control-plane.md, Requirement model). Capabilities and attached devices
/// may be observed on the box; entitlements and credentials are references
/// to grants made elsewhere, never the secret, and a box claiming a label
/// never makes one.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub enum Requirement {
    /// the box has it: "kvm", "gpu", "gpu:<vendor>", "windows-licence"
    /// (observed), or software its signed release names (its catalog)
    Capability(String),
    /// an attached device, reserved whole while the work runs
    Device(DeviceKind),
    /// an entitlement of the submitting account (entitlement.rs), by its
    /// reference; for Windows also the box's licence and its one slot
    Entitlement(String),
    /// a credential, by the named resource whose grant (resources.rs) must
    /// name this job and the target box; it is also in `named`, with its grant
    Credential(String),
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeviceKind {
    /// a phone over USB debugging (adb)
    AndroidPhone,
}
/// Windows editions in licence order: a member licensed for one may use a
/// box licensed for the same or a lower one (ci.md, Where jobs run).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Edition {
    Home,
    Pro,
    Education,
    Enterprise,
}
pub const GPU_VENDORS: &[&str] = &["amd", "intel", "nvidia", "other"];
/// What a box reports seeing on itself. Untrusted: it can only make the box
/// a candidate for work it then has to do; it never grants anything.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Observed {
    #[serde(default)]
    pub kvm: bool,
    /// GPU vendors present, sorted, from GPU_VENDORS
    #[serde(default)]
    pub gpus: Vec<String>,
    /// a Windows OEM licence in the firmware (ACPI MSDM); never the key
    #[serde(default)]
    pub msdm: bool,
    /// its edition, once a Windows guest activated with it; unknown until then
    #[serde(default)]
    pub windows_edition: Option<Edition>,
    /// attached phones, each as digest(box key, serial): no serial leaves the box
    #[serde(default)]
    pub android: Vec<String>,
    /// the OS images it has built for remote computers, sorted
    /// (os/services/compute/images.nix)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compute_images: Vec<String>,
    /// how its builds of the library's images stand (docs/design/images.md,
    /// Building), sorted by image and use
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub image_builds: Vec<ImageBuild>,
    /// its running computers whose image has a newer version on it, sorted
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compute_behind: Vec<String>,
    /// it has a battery and no mains, for its owner's app. Said only then, so
    /// a controller that does not know the fields takes every other report
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_battery: bool,
    /// what the battery has left then, where the kernel says
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery_percent: Option<u8>,
    /// GiB free on the disk its computers' disks are on, rounded down
    /// (`free_said`). Said only by a box that hosts computers
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute_free: Option<u64>,
}

/// Free space as a box reports it, in GiB: its first two digits, since each
/// change is a write at the controller
pub fn free_said(bytes: u64) -> u64 {
    let gib = bytes >> 30;
    let step = 10u64.pow(gib.checked_ilog10().unwrap_or(0).saturating_sub(1));
    gib / step * step
}

/// One image's build on a box, as the box says: shown to its owner, and
/// counted (ready ones) for the fleet's public images
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct ImageBuild {
    /// the library's id, `owner/name`
    pub image: String,
    /// `ci` or `computers`
    #[serde(rename = "use")]
    pub use_: String,
    /// BUILD_STATES
    pub state: String,
    /// why it waits, failed or cannot be built here, in the box's words
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// when the state was last written
    pub at: u64,
}

pub const BUILD_STATES: &[&str] = &["waiting", "building", "ready", "failed", "cannot"];
pub const MOST_IMAGE_BUILDS: usize = 32;

impl ImageBuild {
    pub fn ok(&self) -> bool {
        let id = |s: &str| {
            s.split_once('/').is_some_and(|(o, n)| {
                let part = |p: &str| !p.is_empty() && p.len() <= 64 && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
                part(o) && part(n)
            })
        };
        id(&self.image)
            && matches!(self.use_.as_str(), "ci" | "computers")
            && BUILD_STATES.contains(&self.state.as_str())
            && self.reason.len() <= 200
            && !self.reason.chars().any(char::is_control)
    }
}
impl Observed {
    pub fn is_empty(&self) -> bool {
        self == &Observed::default()
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.gpus.len() > GPU_VENDORS.len()
            || self.gpus.windows(2).any(|w| w[0] >= w[1])
            || self.gpus.iter().any(|g| !GPU_VENDORS.contains(&g.as_str()))
            || self.android.len() > 8
            || self.android.windows(2).any(|w| w[0] >= w[1])
            || self.android.iter().any(|a| !reference(a))
            || (self.windows_edition.is_some() && !self.msdm)
            || self.compute_images.windows(2).any(|w| w[0] >= w[1])
            || self.compute_images.iter().any(|i| !crate::compute::OSES.contains(&i.as_str()))
            || self.image_builds.len() > MOST_IMAGE_BUILDS
            || self.image_builds.windows(2).any(|w| (&w[0].image, &w[0].use_) >= (&w[1].image, &w[1].use_))
            || self.image_builds.iter().any(|b| !b.ok())
            || self.compute_behind.len() > 64
            || self.compute_behind.windows(2).any(|w| w[0] >= w[1])
            || self.compute_behind.iter().any(|i| i.len() != 16 || !i.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        {
            return Err("invalid observations".into());
        }
        Ok(())
    }
    /// The capability names these observations give: only these fixed ones,
    /// so no observation can name software or a grant
    pub fn capabilities(&self) -> Vec<String> {
        let mut c = Vec::new();
        if self.kvm {
            c.push("kvm".to_string());
        }
        if !self.gpus.is_empty() {
            c.push("gpu".into());
            c.extend(self.gpus.iter().map(|g| format!("gpu:{g}")));
        }
        if self.msdm {
            c.push("windows-licence".into());
        }
        c
    }
}
/// The named resource of an attached device, tied to its box
pub fn device_resource(box_key: &str, device: &str) -> String {
    crate::wire::digest(format!("commonty-control/device/v1\0{box_key}\0{device}").as_bytes())
}
/// The named resource of a box's one Windows slot ("one instance ... on one
/// device"), tied to its box
pub fn windows_slot(box_key: &str) -> String {
    crate::wire::digest(format!("commonty-control/windows-slot/v1\0{box_key}").as_bytes())
}
pub fn requirements_valid(needs: &[Requirement], services: bool) -> bool {
    needs.len() <= 16
        && needs.windows(2).all(|w| w[0] < w[1])
        && needs.iter().all(|n| match n {
            Requirement::Capability(c) => capabilities_valid(std::slice::from_ref(c)),
            Requirement::Device(_) => true,
            // a service is never placed by a grant: placement gives no secret
            Requirement::Entitlement(r) | Requirement::Credential(r) => !services && reference(r),
        })
}

pub fn reference(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ResourceRequest {
    pub cpu_millis: u64,
    pub memory_bytes: u64,
    pub scratch_bytes: u64,
    pub named: Vec<ResourceUse>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ResourceUse {
    /// Opaque resource identity, not a device/product-key/owner name.
    pub id: String,
    pub units: u64,
    pub grant: Option<String>,
}
impl ResourceRequest {
    pub fn validate(&self) -> Result<(), String> {
        if self.cpu_millis == 0 || self.memory_bytes == 0 || self.named.len() > MAX_ITEMS {
            return Err("invalid resource request".into());
        }
        for (i, resource) in self.named.iter().enumerate() {
            if !reference(&resource.id)
                || resource.units == 0
                || resource.grant.as_ref().is_some_and(|g| !reference(g))
                || self.named[..i].iter().any(|r| r.id == resource.id)
            {
                return Err("invalid or duplicate named resource".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum EffectClass {
    /// Only an executor-enforced, verified sandbox manifest may request this.
    Pure,
    /// Only with a recipient enforcing the authenticated operation key.
    Idempotent,
    /// Only with a recipient enforcing the authenticated assignment fence.
    Fenced,
    #[default]
    Unknown,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum EffectOutcome {
    NotStarted,
    KnownSucceeded,
    /// Proven no commit, not merely a nonzero process exit or lost connection.
    KnownFailed,
    #[default]
    Unknown,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JobSubmission {
    pub id: String,
    pub service: u64,
    /// Encrypted manifest/artifact reference; no source or secret in the plan.
    pub manifest: String,
    pub architecture: Option<String>,
    pub capabilities: Vec<String>,
    pub requirements: ResourceRequest,
    pub effect: EffectClass,
    /// The submitting account (hex): its device signs the request, and the
    /// controller checks it against the names log and counts its minutes.
    /// Public CI only; private CI never passes through the controller.
    pub account: String,
    /// Minutes reserved from the account's month on other people's boxes.
    pub minutes: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Requirement>,
}
impl JobSubmission {
    pub fn scope_digest(&self) -> Result<String, String> {
        Ok(crate::wire::digest(
            &serde_json::to_vec(self).map_err(|e| e.to_string())?,
        ))
    }
    pub fn validate(&self) -> Result<(), String> {
        if !reference(&self.id)
            || !reference(&self.manifest)
            || self.service != CI_SERVICE
            || self.architecture.as_ref().is_some_and(|a| {
                a.is_empty()
                    || a.len() > 32
                    || !a
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
            || !capabilities_valid(&self.capabilities)
            || !reference(&self.account)
            || self.minutes == 0
            || self.minutes > crate::quota::MAX_RUNTIME
            || !requirements_valid(&self.needs, false)
            // a credential is a granted named resource: named, with its grant
            || self.needs.iter().any(|n| matches!(n, Requirement::Credential(r)
                if !self.requirements.named.iter().any(|u| &u.id == r && u.grant.is_some())))
        {
            return Err("invalid job submission".into());
        }
        self.requirements.validate()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JobAssignment {
    pub id: u64,
    pub job: String,
    /// Per-job verifier key from the verified authority receipt, never a box claim.
    pub subject: String,
    pub attempt: u64,
    pub generation: u64,
    pub box_id: u64,
    pub box_epoch: u64,
    pub contract: String,
    pub release: String,
    pub manifest: String,
    pub architecture: Option<String>,
    pub capabilities: Vec<String>,
    pub requirements: ResourceRequest,
    pub grants: Vec<String>,
    pub effect: EffectClass,
    /// Only a verifier-approved checkpoint bound to this exact manifest.
    pub checkpoint: Option<String>,
    /// Enforced execution ceiling from the signed quota hold.
    pub budget_minutes: u64,
}

/// Dedicated target encryption key authenticated by the already enrolled box
/// signing identity. Neither a controller signature nor a TLS certificate may
/// replace this attestation when the client releases private job material.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BoxTransport {
    pub fleet: String,
    pub box_key: String,
    pub box_epoch: u64,
    pub release: String,
    pub encryption_key: String,
    pub protocol: u32,
    pub signature: String,
}
impl BoxTransport {
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let mut transport = self.clone();
        transport.signature.clear();
        let mut bytes = b"commonty-ci/transport/v1\0".to_vec();
        bytes.extend_from_slice(&serde_json::to_vec(&transport).map_err(|e| e.to_string())?);
        Ok(bytes)
    }
    pub fn verify(
        &self,
        fleet: &str,
        box_key: &str,
        epoch: u64,
        release: &str,
    ) -> Result<(), String> {
        if self.protocol != 1
            || self.fleet != fleet
            || self.box_key != box_key
            || self.box_epoch != epoch
            || self.release != release
            || !reference(&self.encryption_key)
            || self.encryption_key == "0".repeat(64)
        {
            return Err("invalid or wrong target encryption attestation".into());
        }
        let sig = ed25519_dalek::Signature::from_slice(
            &hex::decode(&self.signature).map_err(|_| "transport signature encoding")?,
        )
        .map_err(|_| "transport signature size")?;
        ed25519_dalek::VerifyingKey::from_bytes(&crate::authority::key(box_key)?)
            .map_err(|_| "transport identity key")?
            .verify_strict(&self.bytes()?, &sig)
            .map_err(|_| "transport signature invalid".into())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AttemptResult {
    pub job: String,
    pub assignment: u64,
    pub attempt: u64,
    pub generation: u64,
    pub result: String,
    pub artifacts: String,
    pub verification: Vec<u8>,
    pub effect_outcome: EffectOutcome,
}
impl AttemptResult {
    /// Owner/client result approval. The worker's report signature is separate.
    /// Use these exact bytes; the signature itself is excluded from the body.
    pub fn verification_bytes(&self) -> Result<Vec<u8>, String> {
        let mut result = self.clone();
        result.verification.clear();
        let mut bytes = b"commonty-control/result-approval/v2\0".to_vec();
        bytes.extend_from_slice(&serde_json::to_vec(&result).map_err(|e| e.to_string())?);
        Ok(bytes)
    }
    pub fn validate(&self) -> Result<(), String> {
        if !reference(&self.job)
            || !reference(&self.result)
            || !reference(&self.artifacts)
            || self.assignment == 0
            || self.attempt == 0
            || self.generation == 0
            || self.verification.len() > MAX_PROOF
        {
            Err("invalid bounded attempt result".into())
        } else {
            Ok(())
        }
    }
}

/// Fresh execution receipt scope: exact attempt, resources, subject and input.
pub fn start_scope(assignment: &JobAssignment, input_digest: &str) -> Result<String, String> {
    if !reference(input_digest) {
        return Err("invalid input digest".into());
    }
    let mut bytes = b"commonty-control/start/v2\0".to_vec();
    bytes.extend_from_slice(&serde_json::to_vec(assignment).map_err(|e| e.to_string())?);
    bytes.extend_from_slice(input_digest.as_bytes());
    Ok(crate::wire::digest(&bytes))
}

pub fn capabilities_valid(values: &[String]) -> bool {
    values.len() <= 64
        && values.windows(2).all(|w| w[0] < w[1])
        && values.iter().all(|v| {
            !v.is_empty()
                && v.len() <= 96
                && v.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b':' || b == b'.'
                })
        })
}
