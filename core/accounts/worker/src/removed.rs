// Members an admin removed, for storage (docs/design/storage.md, Removing a
// member): the storage owner key (the root registered at sign-up) of every
// removed account. Boxes, which erase, replay and check the whole log
// themselves and call `removed_roots`; the storage Worker, which only
// refuses and forgets what boxes give it again, takes the table below,
// signed with the names key (NAMES_SEED, as the mail Worker's names table).

use crate::service::{Reply, Service, State};
use commonty_accounts_core::log::{is_removed, Key};
use commonty_accounts_core::signin;
use ed25519_dalek::Signer;
use serde_json::json;

pub const REMOVED_CONTEXT: &str = "commonty users removed v1\n";
pub const ROOTS_CONTEXT: &str = "commonty users roots v1\n";
pub const POLICY_CONTEXT: &str = "commonty users storage policy v1\n";

// Each registered account's root in force, by its storage name (its first
// root): boxes and the storage Worker take a storage chain only when its root
// in force is this one (docs/design/storage.md, Replacing the recovery key).
// A removed account's is all zeros, which no chain has.
pub fn roots_by_storage(st: &State) -> std::collections::BTreeMap<Key, Key> {
    st.signin
        .accounts
        .iter()
        // a removed account's root is no key at all: nothing is taken for it
        .map(|w| (w.storage, if is_removed(&st.names, &w.account) { [0; 32] } else { w.root }))
        .collect()
}

// every removed account's root, sorted: the storage owner key that names its
// space on the boxes. Roots are never shared between accounts (signin: a root
// is a key no other registration uses), so a removal names one account's
// storage alone.
pub fn removed_roots(st: &State) -> Vec<Key> {
    let mut out: Vec<Key> = st
        .names
        .removed
        .iter()
        .filter(|k| is_removed(&st.names, k))
        // the account's name in storage (its first root), which a replaced
        // recovery key leaves as it was: what boxes and the storage Worker
        // know the account's space by
        .filter_map(|k| signin::find(&st.signin, k).map(|i| st.signin.accounts[i].storage))
        .collect();
    out.sort();
    out.dedup();
    out
}

impl Service {
    /// Current serialized policy with a consumer nonce. Workers may use this
    /// for their own metadata; piece-holding servers still replay the client-
    /// signed log before destructive purge decisions.
    pub fn storage_policy(&self, body: &[u8], now: u64) -> Reply {
        #[derive(serde::Deserialize)] struct Ask { nonce: String }
        let Ok(ask) = serde_json::from_slice::<Ask>(body) else { return Reply::error(400, "invalid policy challenge") };
        if ask.nonce.len() != 64 || !ask.nonce.bytes().all(|b| b.is_ascii_hexdigit()) { return Reply::error(400, "invalid policy nonce"); }
        let Some(key) = &self.access.attester else { return Reply::error(503, "no names key") };
        let Some(expires) = now.checked_add(crate::fleet::FRESH_SECONDS) else { return Reply::error(503, "clock overflow") };
        use commonty_accounts_core::policy::{self, Status};
        let mut policies = serde_json::Map::new();
        for account in &self.state().signin.accounts {
            let p = policy::current(&self.state().policies, &account.account);
            let (state, since, deadline) = match p.status {
                Status::Active => (if is_removed(&self.state().names, &account.account) { "legacy-removed" } else { "active" }, 0, 0),
                Status::Export { since, deadline } => ("export", since, deadline),
                Status::Purged { since, deadline } => ("purged", since, deadline),
            };
            policies.insert(hex::encode(account.storage), json!({ "state": state, "revision": p.revision, "since": since, "deadline": deadline }));
        }
        let table = json!({ "policies": policies, "count": self.len(), "issued": now, "expires": expires, "nonce": ask.nonce }).to_string();
        let signature = hex::encode(key.sign(format!("{POLICY_CONTEXT}{table}").as_bytes()).to_bytes());
        Reply::json(json!({ "table": table, "signature": signature }))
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
