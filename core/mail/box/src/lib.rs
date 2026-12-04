//! A box's part in mail (docs/design/email.md, Receiving): take the sealed
//! messages waiting in the mail Worker's hold for the members this box
//! serves, keep each in the member's space in the box's store
//! (`o/<space>/mail/<id>`), where it counts against their storage, and then
//! acknowledge it, so the hold can drop it. The box holds the key to
//! nothing: what it fetches is sealed, and it keeps only what decodes as a
//! sealed message (commonty_mail::sealed::Sealed). The member's app takes
//! these in when it is unlocked, as files of its own, and clears them.

use commonty_mail::member::hex;
use commonty_mail::sealed::Sealed;
use commonty_mail_core::stream::MOST_PIECES;
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::KeySigner;
use serde_json::{json, Value};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CONTEXT: &str = "commonty mail worker v1\n";

pub enum Answer {
    Json(Value),
    Bytes(Vec<u8>),
}

// The mail Worker's hold, as the box sees it: signed requests, answers.
pub trait Hold {
    fn call(&self, op: &str, fields: Value) -> Result<Answer, String>;
}

pub struct HttpHold {
    base: String,
    key: Box<dyn KeySigner>,
    agent: ureq::Agent,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl HttpHold {
    pub fn new(base: &str, key: Box<dyn KeySigner>) -> HttpHold {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .into();
        HttpHold {
            base: base.trim_end_matches('/').to_string(),
            key,
            agent,
        }
    }
}

// the request as the Worker checks it (workers/mail/worker.js, checkSigned)
pub fn signed(key: &dyn KeySigner, op: &str, mut fields: Value) -> Result<String, String> {
    let mut nonce = [0u8; 16];
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    fields["op"] = json!(op);
    fields["at"] = json!(now());
    fields["nonce"] = json!(hex(&nonce));
    let message = fields.to_string();
    let sig = key.sign(format!("{CONTEXT}{message}").as_bytes());
    Ok(json!({ "key": hex(&key.public()), "message": message, "sig": hex(&sig) }).to_string())
}

impl Hold for HttpHold {
    fn call(&self, op: &str, fields: Value) -> Result<Answer, String> {
        let body = signed(self.key.as_ref(), op, fields)?;
        let mut resp = self
            .agent
            .post(&format!("{}/mail/{op}", self.base))
            .header("content-type", "application/json")
            .send(body.as_bytes())
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let binary = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("application/octet-stream"));
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        if status != 200 {
            return Err(format!(
                "{op}: HTTP {status}: {}",
                String::from_utf8_lossy(&bytes)
            ));
        }
        if binary {
            return Ok(Answer::Bytes(bytes));
        }
        serde_json::from_slice(&bytes)
            .map(Answer::Json)
            .map_err(|e| e.to_string())
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Round {
    pub stored: usize,
    pub acked: usize,
    // what the hold offered that is not a sealed message: left there
    pub refused: usize,
}

pub fn blob_name(space: &str, id: &str) -> String {
    format!("o/{space}/mail/{id}")
}

fn json_of(a: Answer) -> Result<Value, String> {
    match a {
        Answer::Json(v) => Ok(v),
        Answer::Bytes(_) => Err("bytes where JSON was expected".into()),
    }
}

fn bytes_of(a: Answer) -> Result<Vec<u8>, String> {
    match a {
        Answer::Bytes(b) => Ok(b),
        Answer::Json(_) => Err("JSON where bytes were expected".into()),
    }
}

fn hex_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// One account's hold into its member's space: every waiting message kept,
// then acknowledged. A message already kept (a crash before the ack) is only
// acknowledged.
pub fn round(
    hold: &dyn Hold,
    account: &str,
    space: &str,
    store: &dyn PieceStore,
) -> Result<Round, String> {
    let mut r = Round::default();
    let list = json_of(hold.call("list", json!({ "account": account }))?)?;
    for m in list.as_array().cloned().unwrap_or_default() {
        let id = m["id"].as_str().unwrap_or_default().to_string();
        let pieces = m["pieces"].as_u64().unwrap_or(0);
        if !hex_id(&id) || pieces == 0 || pieces > MOST_PIECES {
            r.refused += 1;
            continue;
        }
        let name = blob_name(space, &id);
        if !store.exists(&name).map_err(|e| e.to_string())? {
            let head =
                bytes_of(hold.call("get", json!({ "account": account, "id": id, "part": -1 }))?)?;
            let mut parts = Vec::with_capacity(pieces as usize);
            for part in 0..pieces {
                parts.push(bytes_of(hold.call(
                    "get",
                    json!({ "account": account, "id": id, "part": part }),
                )?)?);
            }
            let sealed = match commonty_mail::sealed::Head::decode(&head) {
                Ok(head) if hex(&head.id) == id => Sealed {
                    head,
                    pieces: parts,
                },
                _ => {
                    r.refused += 1;
                    continue;
                }
            };
            let bytes = sealed.encode();
            // only what reads back as a sealed message is kept
            if Sealed::decode(&bytes).is_err() {
                r.refused += 1;
                continue;
            }
            store.put(&name, &bytes).map_err(|e| e.to_string())?;
            r.stored += 1;
        }
        json_of(hold.call("ack", json!({ "account": account, "id": id }))?)?;
        r.acked += 1;
    }
    Ok(r)
}
