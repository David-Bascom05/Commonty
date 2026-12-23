// Members an admin removed, for storage (docs/design/storage.md, Removing a
// member): the storage owner key (the root registered at sign-up) of every
// removed account. Boxes, which erase, replay and check the whole log
// themselves and call `removed_roots`; the storage Worker, which only
// refuses and forgets what boxes give it again, takes the table below,
// signed with the names key (NAMES_SEED, as the mail Worker's names table).

use crate::state::{State};
use commonty_accounts_core::log::{account_of, is_guest_account, is_removed, Key};
use commonty_accounts_core::signin;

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
        .filter(|w| !account_of(&st.names.accounts, &w.account).is_some_and(|i| is_guest_account(&st.names.accounts[i])))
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
