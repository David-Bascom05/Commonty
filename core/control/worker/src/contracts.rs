//! Repository-defined service contracts. Plans select a compiled adapter; they
//! never name an executable, shell, plugin URL, or plaintext secret.
use crate::protocol::{reference, EffectClass, ResourceRequest, MAX_ITEMS, SCHEMA};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Adapter {
    PublicGit,
    Storage,
    SealedMail,
    Ci,
    /// looks at how the services are and says so (docs/design/uptime.md)
    Status,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Mode {
    PerBox,
    Replicated,
    Job,
    /// as many as its scaling says, placed by the controller, one a box
    Fixed,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum DataClass {
    PublicVerified,
    Sealed,
    OwnerHardware,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum OutputVerifier {
    ContentDigest,
    OwnerSignature,
    DurableMailReceipt,
    CiManifest,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ResourceKind {
    AttachedDevice,
    Entitlement,
    Credential,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NamedResource {
    pub id: String,
    pub kind: ResourceKind,
    pub units: u64,
    /// A resource tied to one device cannot silently migrate to another host.
    pub box_id: Option<u64>,
    /// An externally revocable resource is released only after its recipient
    /// durably fences it. Physical devices otherwise remain uncertain on loss.
    pub receiver: Option<String>,
    /// made from what the box reports (an attached phone, its Windows
    /// slot), not by an admin: it comes and goes with the observation
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub observed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Scaling {
    pub minimum: u64,
    pub maximum: u64,
    pub demand_per_instance: u64,
    pub trusted_ingress: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Readiness {
    /// Fixed relative probe path, admitted with the installed contract.
    pub path: String,
    /// Expected public data/checkpoint digest when the service needs data.
    pub digest: Option<String>,
    pub needs_data: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServiceContract {
    pub schema: u32,
    pub id: u64,
    pub adapter: Adapter,
    pub mode: Mode,
    pub resources: ResourceRequest,
    pub architectures: Vec<String>,
    pub capabilities: Vec<String>,
    pub dependencies: Vec<u64>,
    pub data: DataClass,
    pub verifier: OutputVerifier,
    pub scaling: Scaling,
    pub readiness: Readiness,
    pub effect: EffectClass,
    pub safe_overlap: bool,
    pub checkpoint_format: Option<String>,
    pub state_format: u64,
    pub compatible_state: Vec<u64>,
    pub required_features: Vec<String>,
    /// what the service needs of a box beyond CPU, memory and disk:
    /// capabilities and devices only (placement never grants a secret)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<crate::protocol::Requirement>,
}
impl ServiceContract {
    pub fn validate(&self) -> Result<(), String> {
        self.resources.validate()?;
        let registry_id = match self.adapter {
            Adapter::PublicGit => 1,
            Adapter::Storage => 2,
            Adapter::SealedMail => 3,
            Adapter::Ci => 4,
            Adapter::Status => 5,
        };
        if self.schema != SCHEMA
            || self.id != registry_id
            || self.state_format == 0
            || self.architectures.is_empty()
            || self.architectures.len() > 8
            || self
                .architectures
                .iter()
                .any(|a| !matches!(a.as_str(), "x86_64" | "aarch64"))
            || !crate::protocol::requirements_valid(&self.requirements, true)
            || self.capabilities.len() > MAX_ITEMS
            || self.dependencies.len() > MAX_ITEMS
            || self.compatible_state.len() > MAX_ITEMS
            || self.required_features.len() > MAX_ITEMS
            || self.required_features.iter().any(|f| {
                !matches!(
                    f.as_str(),
                    "resources-v2"
                        | "fencing-v2"
                        | "jobs-v2"
                        | "readiness-v2"
                        | "sandbox-no-network-v1"
                        | "artifact-receiver-v1"
                )
            })
            || self.capabilities.iter().any(|c| {
                c.is_empty()
                    || c.len() > 64
                    || !c
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
            })
            || self.scaling.minimum == 0
            || self.scaling.maximum < self.scaling.minimum
            || self.scaling.maximum > 64
            || (self.scaling.trusted_ingress && self.scaling.demand_per_instance == 0)
            || !self.readiness.path.starts_with('/')
            || self.readiness.path.starts_with("//")
            || self.readiness.path.contains(['\r', '\n', '\\', '#'])
            || self.readiness.path.len() > 256
            || self
                .readiness
                .digest
                .as_ref()
                .is_some_and(|d| !reference(d))
            || self
                .checkpoint_format
                .as_ref()
                .is_some_and(|f| !reference(f))
            // the controller places public CI only: private CI goes from the
            // owner's app to the owner's own boxes (docs/design/ci.md)
            || (self.adapter == Adapter::Ci
                && (self.mode != Mode::Job || self.data != DataClass::PublicVerified))
            || (self.adapter == Adapter::Storage && self.mode != Mode::PerBox)
            || (self.adapter == Adapter::Status && self.mode != Mode::Fixed)
            || (self.adapter == Adapter::SealedMail && self.data != DataClass::Sealed)
            || (self.adapter == Adapter::PublicGit
                && self.verifier != OutputVerifier::ContentDigest)
        {
            return Err("unsupported or invalid installed service contract".into());
        }
        Ok(())
    }
}

pub fn validate_graph(contracts: &[ServiceContract]) -> Result<(), String> {
    if contracts.len() > MAX_ITEMS {
        return Err("too many contracts".into());
    }
    for (i, c) in contracts.iter().enumerate() {
        c.validate()?;
        if contracts[..i].iter().any(|old| old.id == c.id) {
            return Err("duplicate service".into());
        }
        if c.dependencies
            .iter()
            .any(|d| !contracts.iter().any(|other| other.id == *d))
        {
            return Err("unknown dependency".into());
        }
    }
    let mut finished = Vec::new();
    while finished.len() < contracts.len() {
        let next = contracts.iter().find(|c| {
            !finished.contains(&c.id) && c.dependencies.iter().all(|id| finished.contains(id))
        });
        match next {
            Some(c) => finished.push(c.id),
            None => return Err("service dependency cycle".into()),
        }
    }
    Ok(())
}
