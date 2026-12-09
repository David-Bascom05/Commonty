// The order of a repository's records (git.md, Public and private): the
// users Worker orders every record of the owner's repositories, and a device
// writes in the clear only when the record the Worker says is current, asked
// for with a fresh nonce, says public and is the newest the device holds
// (commonty_git_core::visibility). The app sets the way to the Worker once
// unlocked (`set`), and the boxes the controller places public Git on.

pub use commonty_git_core::visibility::{self as rule, Head};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

pub trait Order: Send + Sync {
    // the repository's current ordered record, and whether every
    // repository of the account is ordered; asked with a fresh nonce
    fn current(&self, repo: &[u8; 32]) -> Result<(Option<Head>, bool), String>;
    // a record ordered as the repository's next: the new head
    fn order(&self, repo: &[u8; 32], seq: u64, meta: &[u8; 32], public: bool) -> Result<Head, String>;
    // every repository of the account is ordered now
    fn migrated(&self) -> Result<(), String>;
    // the names of the boxes the controller places public Git on now; None
    // when it cannot say
    fn placed(&self) -> Option<Vec<String>> {
        None
    }
}

static ORDER: Mutex<Option<Arc<dyn Order>>> = Mutex::new(None);

pub fn set(o: Option<Arc<dyn Order>>) {
    *ORDER.lock().unwrap_or_else(|e| e.into_inner()) = o;
}

pub fn get() -> Option<Arc<dyn Order>> {
    ORDER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub const REPO_CONTEXT: &[u8] = b"commonty git repository v1\0";

// what the Worker knows a repository by: a hash of its owner and its name
// (in one case), nothing it can read
pub fn repo_hash(owner: &[u8; 32], repo: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(REPO_CONTEXT);
    h.update(owner);
    h.update(commonty_git_core::name::repo_key(repo).as_bytes());
    h.finalize().into()
}

// The boxes public Git is placed on, as the controller says now
pub fn placed() -> Option<Vec<String>> {
    get()?.placed()
}
