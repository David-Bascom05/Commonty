// Members an admin removed, for storage (docs/design/storage.md, Removing a
// member): the storage owner key (the root registered at sign-up) of every
// removed account. Boxes, which erase, replay and check the whole log
// themselves and call `removed_roots`; the storage Worker, which only
// refuses and forgets what boxes give it again, takes the table below,
// signed with the names key (NAMES_SEED, as the mail Worker's names table).

use crate::service::{Reply, Service, State};
use commonty_accounts_core::log::{account_of, is_guest_account, is_removed, Key};
use commonty_accounts_core::signin;
use ed25519_dalek::Signer;
use serde_json::json;

pub const REMOVED_CONTEXT: &str = "commonty users removed v1\n";
pub const ROOTS_CONTEXT: &str = "commonty users roots v1\n";
pub const POLICY_CONTEXT: &str = "commonty users storage policy v1\n";

// Each registered account's root in force, by its storage name (its first
// root): boxes and the storage Worker take a storage chain only when its root
// in force is this one (docs/design/storage.md, Replacing the recovery key).
// A removed account's is all zeros, which no chain has. A guest's is left
// out: a guest has no storage (games.md, Guests), and this table is who is
// served.
pub fn roots_by_storage(st: &State) -> std::collections::BTreeMap<Key, Key> {
    st.signin
        .accounts
        .iter()
        .filter(|w| !is_guest(st, &w.account))
        // a removed account's root is no key at all: nothing is taken for it
        .map(|w| (w.storage, if is_removed(&st.names, &w.account) { [0; 32] } else { w.root }))
        .collect()
}

fn is_guest(st: &State, account: &Key) -> bool {
    account_of(&st.names.accounts, account).is_some_and(|i| is_guest_account(&st.names.accounts[i]))
}

// The same of the guests there are now, apart: the storage Worker's relay
// passes the one ask of a guest's device no box knows yet (games.md, My
// servers) by it, and nothing else reads it.
pub fn guest_roots(st: &State) -> std::collections::BTreeMap<Key, Key> {
    st.signin
        .accounts
        .iter()
        .filter(|w| is_guest(st, &w.account) && !is_removed(&st.names, &w.account))
        .map(|w| (w.storage, w.root))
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
    // {storage hex: root hex}, "guests": the guests' the same, "count": log
    // length} signed under ROOTS_CONTEXT with the names key
    pub fn roots_table(&self) -> Reply {
        let Some(m) = &self.mail else {
            return Reply::error(503, "no names key");
        };
        let hexed = |m: std::collections::BTreeMap<Key, Key>| -> serde_json::Map<String, serde_json::Value> {
            m.iter().map(|(s, r)| (hex::encode(s), json!(hex::encode(r)))).collect()
        };
        let table = json!({ "roots": hexed(roots_by_storage(self.state())), "guests": hexed(guest_roots(self.state())), "count": self.len() }).to_string();
        let sig = m.names.sign(format!("{ROOTS_CONTEXT}{table}").as_bytes());
        Reply::json(json!({ "table": table, "signature": hex::encode(sig.to_bytes()) }))
    }
}
