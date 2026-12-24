// Members an admin removed, for storage (docs/design/storage.md, Removing a
// member): the storage owner key (the root registered at sign-up) of every
// removed account. Boxes, which erase, replay and check the whole log
// themselves and call `removed_roots`; the storage Worker, which only
// refuses and forgets what boxes give it again, takes the table below,
// signed with the names key (NAMES_SEED, as the mail Worker's names table).

pub use commonty_accounts_wire::removed::*;

use crate::service::{Reply, Service};
use commonty_accounts_core::log::is_removed;
use ed25519_dalek::Signer;
use serde_json::json;

impl Service {
    // GET /v1/policies: {"table": text, "signature": hex}, the text
    // {"policies": {storage hex: {state, revision, since, deadline}}, "count":
    // log length} signed under POLICY_CONTEXT with the names key, as the
    // roots table is. Readers cache it and check bans locally: a ban is in
    // the signed log, not a live permission asked for each operation.
    pub fn policies_table(&self, now: u64) -> Reply {
        let Some(m) = &self.mail else {
            return Reply::error(503, "no names key");
        };
        use commonty_accounts_core::policy::{self, Status};
        let mut policies = serde_json::Map::new();
        for account in &self.state().signin.accounts {
            let p = policy::current(&self.state().policies, &account.account);
            let closed = self.state().closed(&account.account);
            let (state, since, deadline) = match (p.status, closed) {
                // closed by its owner: downloads until the deadline, as a
                // ban's; expired: purged, so the storage Worker and the mail
                // side drop what they hold (closing.rs)
                (_, crate::closing::Status::Expired { since, .. }) => ("purged", since, closed.until().unwrap_or(0)),
                (Status::Active, crate::closing::Status::Closed { since, .. }) => ("export", since, closed.until().unwrap_or(0)),
                (s, _) => match s {
                Status::Active => (if is_removed(&self.state().names, &account.account) { "legacy-removed" } else { "active" }, 0, 0),
                Status::Export { since, deadline } => ("export", since, deadline),
                Status::Purged { since, deadline } => ("purged", since, deadline),
                },
            };
            policies.insert(hex::encode(account.storage), json!({ "state": state, "revision": p.revision, "since": since, "deadline": deadline }));
        }
        // `issued`: readers refuse writes on a table older than a few minutes
        let table = json!({ "policies": policies, "count": self.len(), "issued": now }).to_string();
        let sig = m.names.sign(format!("{POLICY_CONTEXT}{table}").as_bytes());
        Reply::json(json!({ "table": table, "signature": hex::encode(sig.to_bytes()) }))
    }
    // GET /v1/removed: {"table": text, "signature": hex}, the text
    // {"removed": [root hex...], "count": log length} signed under
    // REMOVED_CONTEXT with the names key. It only grows: the log never
    // takes a removal back.
    pub fn removed_table(&self) -> Reply {
        let Some(m) = &self.mail else {
            return Reply::error(503, "no names key");
        };
        let roots: Vec<String> = removed_roots(self.state()).iter().map(hex::encode).collect();
        let table = json!({ "removed": roots, "count": self.len() }).to_string();
        let sig = m.names.sign(format!("{REMOVED_CONTEXT}{table}").as_bytes());
        Reply::json(json!({ "table": table, "signature": hex::encode(sig.to_bytes()) }))
    }

    // GET /v1/roots: {"table": text, "signature": hex}, the text {"roots":
    // {storage hex: root hex}, "count": log length} signed under
    // ROOTS_CONTEXT with the names key
    pub fn roots_table(&self) -> Reply {
        let Some(m) = &self.mail else {
            return Reply::error(503, "no names key");
        };
        let roots: serde_json::Map<String, serde_json::Value> = roots_by_storage(self.state())
            .iter()
            .map(|(s, r)| (hex::encode(s), json!(hex::encode(r))))
            .collect();
        let table = json!({ "roots": roots, "count": self.len() }).to_string();
        let sig = m.names.sign(format!("{ROOTS_CONTEXT}{table}").as_bytes());
        Reply::json(json!({ "table": table, "signature": hex::encode(sig.to_bytes()) }))
    }
}
