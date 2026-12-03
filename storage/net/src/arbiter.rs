use crate::wire::Key;
use crate::wire::{hex, now};
use commonty_storage::keys::KeySigner;
use commonty_storage::repair::{Arbiter, Lease, Receipt, Report};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub const WORKER_CONTEXT: &str = "commonty storage worker v1\n";

// The storage Worker, spoken to by one key: a box's for leases and reports,
// the owner's for status. Each message is signed JSON with a time and a nonce.
pub struct Worker {
    base: String,
    key: Arc<dyn KeySigner>,
    // the Worker's own key, which signs repair receipts
    pub receipts: Option<Key>,
    // whose space the leases asked for are in (a box repairs each owner's on
    // its own): the Worker keeps each owner's leases apart
    pub owner: Option<Key>,
    agent: ureq::Agent,
}

pub fn lease_name(l: &Lease) -> String {
    format!("{}.{}-{}.{}", hex(&l.bundle), l.k, l.m, l.piece)
}

impl Worker {
    pub fn new(base: &str, key: Arc<dyn KeySigner>) -> Worker {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        Worker {
            base: base.trim_end_matches('/').to_string(),
            key,
            receipts: None,
            owner: None,
            agent,
        }
    }

    pub fn call(&self, op: &str, mut fields: Value) -> Result<Value, String> {
        let mut nonce = [0u8; 16];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        fields["op"] = json!(op);
        fields["at"] = json!(now());
        fields["nonce"] = json!(hex(&nonce));
        let message = fields.to_string();
        let sig = self
            .key
            .sign(format!("{WORKER_CONTEXT}{message}").as_bytes());
        let body = json!({
            "key": hex(&self.key.public()),
            "message": message,
            "sig": hex(&sig),
        })
        .to_string();
        let mut resp = self
            .agent
            .post(&format!("{}/storage/{op}", self.base))
            .header("content-type", "application/json")
            .send(body.as_bytes())
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        if status != 200 {
            return Err(format!("{op}: HTTP {status}: {text}"));
        }
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    // The owner's account (store/src/account.rs), so the Worker knows which
    // devices sign: it proves itself and needs no signature of its own. A
    // conflict (409) means the Worker already has a newer one.
    pub fn account(&self, account: &[u8]) -> Result<(), String> {
        let body = json!({ "account": hex(account) }).to_string();
        let mut resp = self
            .agent
            .post(&format!("{}/storage/account", self.base))
            .header("content-type", "application/json")
            .send(body.as_bytes())
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        match status {
            200 | 409 => Ok(()),
            _ => Err(format!("account: HTTP {status}: {text}")),
        }
    }

    // this box's network key, vouched for by its TPM key (tpm.rs)
    pub fn bind(&self, name: &str, at: u64, tpm_sig: &str) -> Result<Value, String> {
        self.call(
            "bind",
            json!({ "name": name, "tpm_at": at, "tpm_sig": tpm_sig }),
        )
    }

    pub fn report(&self, r: &Report) -> Result<Value, String> {
        self.call(
            "report",
            json!({ "report": {
                "stripes": r.stripes, "rebuilt": r.rebuilt, "removed": r.removed,
                "bad_pieces": r.bad_pieces, "waiting": r.waiting, "stuck": r.stuck,
                "no_room": r.no_room, "lease_refused": r.lease_refused,
            }}),
        )
    }
}

// Leases from the Worker. `by` and `now` are the Worker's to know: it names
// the box by the key that signed, and keeps its own clock. When the Worker
// cannot be reached nothing is granted: a rebuild waits rather than risk two.
impl Arbiter for Worker {
    fn claim(&self, lease: &Lease, _by: u64, target: u64, seen_gen: u64, _now: u64) -> bool {
        self.call(
            "claim",
            json!({ "lease": lease_name(lease), "target": target.to_string(), "seen_gen": seen_gen,
                    "owner": self.owner.map(|o| hex(&o)) }),
        )
        .map(|v| v["granted"] == json!(true))
        .unwrap_or(false)
    }

    fn commit(&self, lease: &Lease, _by: u64, _now: u64) -> Option<Receipt> {
        let v = self
            .call(
                "commit",
                json!({ "lease": lease_name(lease), "owner": self.owner.map(|o| hex(&o)) }),
            )
            .ok()?;
        let bytes = unhex(v["receipt"].as_str()?)?;
        let r = Receipt::decode(&bytes).ok()?;
        (r.lease == *lease && self.trusts(&r)).then_some(r)
    }

    fn trusts(&self, r: &Receipt) -> bool {
        self.receipts.is_some_and(|k| r.signed_by(&k))
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}
