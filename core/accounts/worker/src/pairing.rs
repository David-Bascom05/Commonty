//! Canonical physical box-pairing wire types shared by the installed client
//! and the box. Secret seeds are never Debug-formatted or sent to the endpoint.
use crate::{
    admission::{self, Submission},
    ownership,
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
fn key(value: &str) -> Result<[u8; 32], String> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("noncanonical key encoding".into());
    }
    hex::decode(value)
        .map_err(|_| "key encoding")?
        .try_into()
        .map_err(|_| "key size".into())
}
// Deliberately no Debug: logging a PairCode would disclose the physical secret.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairCode {
    pub version: u32,
    pub endpoint: String,
    pub fleet: String,
    pub box_key: String,
    pub box_epoch: u64,
    pub expires: u64,
    pub secret: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairRequest {
    pub submission: Submission,
    pub response: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairResponse {
    pub signature: String,
}
impl PairCode {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1
            || self.box_epoch != 1
            || !self.endpoint.starts_with("https://")
            || !self.endpoint.ends_with("/v1/enroll")
            || self.endpoint.len() > 512
            || self.endpoint.contains(['@', '?', '#', '\\', '\r', '\n'])
        {
            return Err("invalid physical pairing code".into());
        }
        key(&self.fleet)?;
        key(&self.box_key)?;
        key(&self.secret)?;
        Ok(())
    }
    pub fn request(&self, submission: Submission) -> Result<PairRequest, String> {
        self.validate()?;
        let bytes = response_bytes(self, &submission)?;
        let response = hex::encode(
            SigningKey::from_bytes(&key(&self.secret)?)
                .sign(&bytes)
                .to_bytes(),
        );
        Ok(PairRequest {
            submission,
            response,
        })
    }
}
pub fn response_bytes(code: &PairCode, submission: &Submission) -> Result<Vec<u8>, String> {
    response_for(
        &code.endpoint,
        &code.fleet,
        &code.box_key,
        code.box_epoch,
        code.expires,
        submission,
    )
}
pub fn response_for(
    endpoint: &str,
    fleet: &str,
    box_key: &str,
    epoch: u64,
    expires: u64,
    submission: &Submission,
) -> Result<Vec<u8>, String> {
    let proof = decode_proof(&submission.proof)?;
    let mut bytes = b"commonty physical enrollment consent v1\0".to_vec();
    for value in [endpoint, fleet, box_key] {
        bytes.extend_from_slice(&(value.len() as u64).to_be_bytes());
        bytes.extend_from_slice(value.as_bytes());
    }
    bytes.extend_from_slice(&epoch.to_be_bytes());
    bytes.extend_from_slice(&expires.to_be_bytes());
    bytes.extend_from_slice(&admission::participation_bytes(
        &submission.challenge.context,
        &proof,
    ));
    Ok(bytes)
}
pub fn decode_proof(encoded: &str) -> Result<Vec<u8>, String> {
    if encoded.len() > admission::REQUEST_MAX {
        return Err("ownership proof bounds".into());
    }
    let bytes = B64
        .decode(encoded)
        .map_err(|_| "ownership proof encoding")?;
    if bytes.len() < 160 || (bytes.len() - 64) % 96 != 0 {
        return Err("ownership proof shape".into());
    }
    let count = (bytes.len() - 64) / 96;
    if count > ownership::MAX_ROSTER {
        return Err("ownership roster bounds".into());
    }
    ownership::Proof::from_bytes(&bytes, count).map_err(|_| "noncanonical ownership proof")?;
    if B64.encode(&bytes) != encoded {
        return Err("noncanonical ownership encoding".into());
    }
    Ok(bytes)
}
