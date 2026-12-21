//! Every answer's provenance (docs/design/ai.md, Provenance): where it ran,
//! what the device could prove of it, which model, what it cost, what of
//! the member's data went with it. A box or helper signs the request's,
//! answer's and model's hashes with its key, so a poisoned answer can be
//! reported with proof of which box said it. A community box is named by
//! region only. A provider's answer carries its request id; nothing signs
//! it, and no key ever appears here.
use crate::route::Route;
use crate::attest::Proof;
use commonty_ai_runtime::backend::Usage;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const CONTEXT: &[u8] = b"commonty-ai-answer-v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRef {
    pub id: String,
    pub quant: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signed {
    /// the box's or helper's public key, hex
    pub key: String,
    pub signature: String,
    pub at: u64,
    pub request: String,
    pub answer: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Used {
    pub service: String,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    pub route: Route,
    /// device or box name, family organisation, region, provider's name
    pub name: String,
    pub proof: Proof,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelRef>,
    /// a provider's model name
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed: Option<Signed>,
    pub tokens: Usage,
    #[serde(default)]
    pub units: u64,
    #[serde(default)]
    pub used: Vec<Used>,
    #[serde(default)]
    pub left_out: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fell_back: Option<String>,
}

pub fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn message(request: &str, answer: &str, model: &str, at: u64) -> Vec<u8> {
    let mut m = CONTEXT.to_vec();
    for part in [request, answer, model] {
        m.extend((part.len() as u32).to_be_bytes());
        m.extend(part.as_bytes());
    }
    m.extend(at.to_be_bytes());
    m
}

/// A box or helper signs what it answered
pub fn sign(key: &SigningKey, request: &[u8], answer: &[u8], model_sha: &str, at: u64) -> Signed {
    let (rq, an) = (hash(request), hash(answer));
    let sig = key.sign(&message(&rq, &an, model_sha, at));
    Signed { key: hex::encode(key.verifying_key().as_bytes()), signature: hex::encode(sig.to_bytes()), at, request: rq, answer: an }
}

/// The member's device checks a signature against what it sent and got,
/// and the key it expected for that box
pub fn verify(s: &Signed, expected_key: &[u8; 32], request: &[u8], answer: &[u8], model_sha: &str) -> bool {
    if s.key != hex::encode(expected_key) || s.request != hash(request) || s.answer != hash(answer) {
        return false;
    }
    let (Ok(k), Ok(sig)) = (VerifyingKey::from_bytes(expected_key), hex::decode(&s.signature)) else { return false };
    let Ok(sig) = Signature::from_slice(&sig) else { return false };
    k.verify(&message(&s.request, &s.answer, model_sha, s.at), &sig).is_ok()
}

impl Provenance {
    /// The line under an answer
    pub fn line(&self) -> String {
        let place = match self.route {
            Route::Device => format!("This device ({})", self.name),
            Route::Helpers => format!("Your {}", self.name),
            Route::Own => format!("Your box {}", self.name),
            Route::Family => format!("Family box ({})", self.name),
            Route::Community => format!("Community box, {}", self.name),
            Route::Provider => format!("{} (your key): {} sees this chat", self.name, self.name),
        };
        let model = self.model.as_ref().map(|m| format!("{} {}", m.id, m.quant)).or_else(|| self.provider_model.clone()).unwrap_or_default();
        let mut out = if model.is_empty() { place } else { format!("{place} · {model}") };
        if self.proof == Proof::Promised {
            out.push_str(" · runs the signed Commonty image, not proven yet");
        }
        if !self.left_out.is_empty() {
            out.push_str(&format!(" · {} left out", self.left_out.join(", ")));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signed_answer_checks_and_a_rewritten_one_does_not() {
        let k = SigningKey::from_bytes(&[4u8; 32]);
        let pk = k.verifying_key().to_bytes();
        let s = sign(&k, b"req", b"answer", "abc", 10);
        assert!(verify(&s, &pk, b"req", b"answer", "abc"));
        assert!(!verify(&s, &pk, b"req", b"answer!", "abc"));
        assert!(!verify(&s, &pk, b"req", b"answer", "abd"));
        let other = SigningKey::from_bytes(&[5u8; 32]).verifying_key().to_bytes();
        assert!(!verify(&s, &other, b"req", b"answer", "abc"));
        let mut t = s.clone();
        t.at = 11;
        assert!(!verify(&t, &pk, b"req", b"answer", "abc"));
    }

    #[test]
    fn the_line_says_where_and_what_was_not_proven() {
        let p = Provenance {
            route: Route::Community,
            name: "US-east".into(),
            proof: Proof::Promised,
            model: Some(ModelRef { id: "qwen".into(), quant: "Q4_K_M".into(), sha256: "0".into() }),
            provider_model: None,
            request_id: None,
            signed: None,
            tokens: Usage::default(),
            units: 0,
            used: vec![],
            left_out: vec!["mail".into()],
            fell_back: None,
        };
        let l = p.line();
        assert!(l.contains("Community box, US-east") && l.contains("not proven") && l.contains("mail left out"));
    }
}
