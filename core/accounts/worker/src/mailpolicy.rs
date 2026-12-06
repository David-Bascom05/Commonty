//! Fresh, challenge-bound mail admission. The asynchronously published names
//! directory is routing data, never authority for a send or an export read.
use crate::{held, service::{Reply, Service}, wire::hex32};
use commonty_accounts_core::{policy::{self, Purpose, Status}, signin};
use ed25519_dalek::Signer;
use serde::Deserialize;
use serde_json::json;

pub const CONTEXT: &str = "commonty mail policy v1\n";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    account: Option<String>,
    way: Option<String>,
    nonce: String,
    purpose: String,
}

impl Service {
    pub(crate) fn mail_policy(&self, body: &[u8], now: u64) -> Reply {
        if body.len() > 1024 { return Reply::error(413, "mail policy request too large"); }
        let Ok(r) = serde_json::from_slice::<Request>(body) else { return Reply::error(400, "mail policy request"); };
        let purpose = match r.purpose.as_str() {
            "read" => Purpose::ReadExisting,
            "write" => Purpose::ContentWrite,
            "manage" => Purpose::ManageContent,
            _ => return Reply::error(400, "mail policy purpose"),
        };
        if hex32(&r.nonce).is_err() { return Reply::error(400, "mail policy nonce"); }
        let way = match r.way.as_deref().map(hex32).transpose() {
            Ok(w) => w, Err(_) => return Reply::error(400, "mail policy way"),
        };
        let state = self.state();
        let account = match r.account.as_deref().map(hex32).transpose() {
            Ok(Some(a)) => a,
            Ok(None) => {
                let Some(w) = way else { return Reply::error(400, "mail policy identity"); };
                let Some(a) = state.signin.accounts.iter().find(|a| a.ways.iter().any(|v| v.kind == signin::DEVICE && v.key == w)) else {
                    return Reply::error(403, "mail policy device");
                };
                a.account
            }
            Err(_) => return Reply::error(400, "mail policy account"),
        };
        let holds = self.held();
        let devices: Vec<String> = signin::find(&state.signin, &account).map(|i| {
            state.signin.accounts[i].ways.iter().filter(|w| {
                w.kind == signin::DEVICE
                    && signin::speaker_ok(&state.signin, &state.names, &account, &w.key)
                    && held::permits(&state, holds.iter(), &account, &w.key, signin::Power::Use).is_ok()
            }).map(|w| hex::encode(w.key)).collect()
        }).unwrap_or_default();
        let allowed = state.access(&account, purpose, now)
            && way.is_none_or(|w| devices.contains(&hex::encode(w)));
        let p = policy::current(&state.policies, &account);
        let (status, deadline) = match p.status {
            Status::Active => ("active", None),
            Status::Export { deadline, .. } => ("export", Some(deadline)),
            Status::Purged { deadline, .. } => ("purged", Some(deadline)),
        };
        let mail = self.mail_key(&account).map(|m| json!({"gen":m.gen,"key":m.key}));
        let table = json!({"account":hex::encode(account),"way":r.way,"nonce":r.nonce,"purpose":r.purpose,
            "count":self.len(),"issued":now,"expires":now.saturating_add(30),"allowed":allowed,
            "status":status,"revision":p.revision,"deadline":deadline,"devices":devices,"mail":mail}).to_string();
        let Some(signer) = &self.access.attester else { return Reply::error(503, "mail policy attester unavailable"); };
        let sig = signer.sign(format!("{CONTEXT}{table}").as_bytes());
        Reply::json(json!({"table":table,"sig":hex::encode(sig.to_bytes())}))
    }
}
