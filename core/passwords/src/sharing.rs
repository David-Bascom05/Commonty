//! Shared folders (passwords.md, Sharing, organisations and other people's keys):
//! Commonty decides, Bitwarden displays. A folder shared with the member is
//! another person's (or a team's, family's, organisation's) folder, in that
//! account's `vault` namespace, whose keys reach the member only through the
//! grant. This is how it shows in the apps: one Bitwarden organisation per
//! sharing account, one collection per shared folder, read-only below Write, the
//! member always a plain User. The grant, the namespace and its keys are the
//! app's (`Shared`): what is here is only what the apps are shown and what they
//! may change

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rung {
    Read,
    Write,
}

/// One folder shared with the member, with its items as plain records
#[derive(Debug, Clone)]
pub struct Folder {
    pub id: String,
    pub name: String,
    /// the account whose namespace holds it, and how it is named to the member
    pub account: String,
    pub account_name: String,
    pub rung: Rung,
    pub items: Vec<Value>,
}

/// The app around: the folders the grants reach (a removed member's are no longer
/// listed, so their devices drop the collection at the next sync) and writes to
/// those at Write. Every write is checked again at the storage edge and on every device
pub trait Shared: Send + Sync {
    fn folders(&self) -> Vec<Folder>;
    fn put(&self, folder: &str, record: &Value) -> Result<(), String>;
    fn delete(&self, folder: &str, item: &str) -> Result<(), String>;
}
