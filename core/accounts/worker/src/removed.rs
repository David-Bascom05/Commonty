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
        .filter_map(|k| signin::find(&st.signin, k).map(|i| st.signin.accounts[i].root))
        .collect();
    out.sort();
    out.dedup();
    out
}

impl Service {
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
}
