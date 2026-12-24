//! End-to-end job delivery. The relay sees ciphertext and per-job subjects;
//! transport identity is pinned to the current assigned box, epoch and release.
use crate::{start::Evidence, Signed, MAX_MANIFEST};
pub use commonty_control_jobs::{verify_signature, TransportInfo, CHUNK};
use commonty_control_worker::protocol::{reference, JobAssignment};
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

pub const MAX_DELIVERY: usize = 4 * MAX_MANIFEST;
const DELIVERY: &[u8] = b"commonty-ci/delivery/v1\0";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub reference: String,
    pub name: String,
    pub value: String,
}
impl Drop for Material {
    fn drop(&mut self) {
        self.value.zeroize();
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    #[serde(with = "crate::b64")]
    pub manifest: Vec<u8>,
    pub manifest_key: [u8; 32],
    pub evidence: Evidence,
    pub source_length: u64,
    pub source_key: [u8; 32],
    pub output_key: [u8; 32],
    pub secrets: Vec<Material>,
}
impl Drop for Stage {
    fn drop(&mut self) {
        self.manifest_key.zeroize();
        self.source_key.zeroize();
        self.output_key.zeroize();
    }
}
impl Stage {
    /// The submitted ciphertext commitment is immutable across every attempt.
    /// A fresh signature/grant cannot silently replace its execution input.
    pub fn verify_manifest(&self, assignment: &JobAssignment) -> Result<(), String> {
        if self.manifest.len() > MAX_MANIFEST
            || crate::digest(&self.manifest) != assignment.manifest
        {
            return Err("CI manifest differs from submitted commitment".into());
        }
        let plain = Zeroizing::new(crate::open_input(
            &self.manifest,
            &self.manifest_key,
            &assignment.job,
        )?);
        let expected =
            Zeroizing::new(serde_json::to_vec(&self.evidence.input).map_err(|e| e.to_string())?);
        if *plain != *expected {
            return Err("CI execution input differs from committed manifest".into());
        }
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub assignment: JobAssignment,
    pub stage: Stage,
}

pub fn seal(
    delivery: &Delivery,
    subject: &dyn crate::subject::Subject,
    info: &TransportInfo,
    pins: &crate::start::Pins,
    owner: Option<&str>,
    now: u64,
) -> Result<Vec<u8>, String> {
    delivery.stage.verify_manifest(&delivery.assignment)?;
    crate::start::verify_preparation(&delivery.stage.evidence, &delivery.assignment, pins, owner, now)?;
    if hex::encode(subject.public()) != delivery.assignment.subject {
        return Err("wrong delivery signer".into());
    }
    let public = info.verify(&pins.fleet, &pins.target, &delivery.assignment)?;
    // the signed input is the manifest's; it is not sent twice (open puts it back)
    let mut carried = serde_json::to_value(delivery).map_err(|e| e.to_string())?;
    carried["stage"]["evidence"]["input"] = serde_json::to_value(Signed { payload: vec![], signature: vec![] }).map_err(|e| e.to_string())?;
    let signed = Zeroizing::new(crate::sign(DELIVERY, &carried, subject)?);
    let plain = Zeroizing::new(serde_json::to_vec(&*signed).map_err(|e| e.to_string())?);
    crypto_box::PublicKey::from_bytes(public)
        .seal(&mut crypto_box::aead::OsRng, &plain)
        .map_err(|_| "cannot seal CI delivery".into())
}
pub fn open(ciphertext: &[u8], key: &crypto_box::SecretKey) -> Result<Delivery, String> {
    if ciphertext.len() > MAX_DELIVERY {
        return Err("oversized CI delivery".into());
    }
    let plain = Zeroizing::new(
        key.unseal(ciphertext)
            .map_err(|_| "CI delivery authentication failed")?,
    );
    let signed =
        Zeroizing::new(serde_json::from_slice::<Signed>(&plain).map_err(|e| e.to_string())?);
    let untrusted: Delivery = serde_json::from_slice(&signed.payload).map_err(|e| e.to_string())?;
    let subject = VerifyingKey::from_bytes(&crate::start::key(&untrusted.assignment.subject)?)
        .map_err(|e| e.to_string())?;
    let mut delivery: Delivery = crate::verify(DELIVERY, &signed, &subject)?;
    // the signed input, from the manifest it was committed in (its digest is
    // the assignment's: verify_manifest checks it again)
    if delivery.stage.evidence.input.payload.is_empty() {
        if delivery.stage.manifest.len() > MAX_MANIFEST || crate::digest(&delivery.stage.manifest) != delivery.assignment.manifest {
            return Err("CI manifest differs from submitted commitment".into());
        }
        let plain = Zeroizing::new(crate::open_input(&delivery.stage.manifest, &delivery.stage.manifest_key, &delivery.assignment.job)?);
        delivery.stage.evidence.input = serde_json::from_slice(&plain).map_err(|e| e.to_string())?;
    }
    Ok(delivery)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chunk {
    pub attempt: String,
    pub offset: u64,
    pub bytes: String,
    pub expires: u64,
    pub signature: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub attempt: String,
    pub digest: String,
    pub offset: u64,
    pub limit: u32,
    pub expires: u64,
    pub signature: String,
}
macro_rules! signed_request {
    ($ty:ty,$domain:expr) => {
        impl $ty {
            pub fn bytes(&self) -> Result<Vec<u8>, String> {
                let mut u = self.clone();
                u.signature.clear();
                let mut b = $domain.to_vec();
                b.extend(serde_json::to_vec(&u).map_err(|e| e.to_string())?);
                Ok(b)
            }
            pub fn sign(&mut self, key: &SigningKey) -> Result<(), String> {
                self.signature = hex::encode(key.sign(&self.bytes()?).to_bytes());
                Ok(())
            }
            pub fn verify(&self, subject: &str, now: u64) -> Result<(), String> {
                if !reference(&self.attempt)
                    || self.expires <= now
                    || self.expires.saturating_sub(now) > 30
                {
                    return Err("expired or invalid CI blob request".into());
                }
                verify_signature(&self.bytes()?, &self.signature, subject)
            }
        }
    };
}
signed_request!(Chunk, b"commonty-ci/chunk/v1\0");
signed_request!(Read, b"commonty-ci/read/v1\0");
