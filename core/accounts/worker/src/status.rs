// What this service says of signing in (docs/design/uptime.md), and the
// signed table of admins' ways, which the Workers that show box health and
// the error history check an asking device against (workers/status/admin.js).

use crate::service::{Reply, Service};
use commonty_accounts_core::signin;
use commonty_status::{sign_in, Beat, ErrorOf, Error};
use ed25519_dalek::{Signer, Verifier};
use serde_json::json;

pub const ADMINS_CONTEXT: &str = "commonty admins v1\0";
/// slower than this, a request counts as slow
pub const SLOW_MS: u64 = 5000;
const CHECK: &[u8] = b"commonty status check";

/// The operation a request is one of, or none: signing in, and changes to an
/// account
pub fn op_of(method: &str, path: &str) -> Option<sign_in::Op> {
    match (method, path) {
        ("POST", "/v1/password/login") => Some(sign_in::Op::SignIn),
        ("POST", "/v1/batch" | "/v1/password/register" | "/v1/password/finish" | "/v1/email") => Some(sign_in::Op::AccountChanges),
        _ => None,
    }
}

impl Service {
    /// One request answered, counted in memory: a fault of ours is a 5xx. A
    /// refusal is not counted at all, so a flood of them cannot hide faults
    pub fn note_request(&mut self, method: &str, path: &str, status: u16, millis: u64, now: u64) {
        if (400..500).contains(&status) {
            return;
        }
        if let Some(op) = op_of(method, path) {
            self.book.note(op, status >= 500, millis > SLOW_MS, now);
        }
    }

    /// The beat now. `stored`: a row of nobody's was written, read back and
    /// removed; the signing is checked here
    pub fn status_beat(&mut self, stored: bool, now: u64) -> Beat<ErrorOf<sign_in::Svc>> {
        let signs = self.mail.as_ref().is_some_and(|m| m.names.verifying_key().verify(CHECK, &m.names.sign(CHECK)).is_ok());
        let mut found = Vec::new();
        if !stored {
            found.push(Error::Own(sign_in::Own::DatabaseUnreachable));
        }
        if !signs {
            found.push(Error::Own(sign_in::Own::SigningFailed));
        }
        self.book.beat(&found, now)
    }

    /// GET /v1/admins, over a service binding only: {"table": text,
    /// "signature": hex}, the text {"at": seconds, "devices": [hex...]} signed under ADMINS_CONTEXT with the names key:
    /// every way an admin may use now
    pub fn admins_table(&self, now: u64) -> Reply {
        let Some(m) = &self.mail else {
            return Reply::error(503, "no names key");
        };
        let state = self.state();
        let mut devices: Vec<String> = state
            .signin
            .accounts
            .iter()
            .filter(|a| state.current_admin(&a.account))
            .flat_map(|a| a.ways.iter().filter(|w| self.permits(state, &a.account, &w.key, signin::Power::Use).is_ok()))
            .map(|w| hex::encode(w.key))
            .collect();
        devices.sort();
        devices.dedup();
        let table = json!({ "at": now, "devices": devices }).to_string();
        let sig = m.names.sign(format!("{ADMINS_CONTEXT}{table}").as_bytes());
        Reply::json(json!({ "table": table, "signature": hex::encode(sig.to_bytes()) }))
    }
}
