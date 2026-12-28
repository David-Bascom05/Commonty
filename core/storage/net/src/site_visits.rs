//! How often the pages of a member's sites were opened on a box
//! (docs/design/sites.md, Visits). The box's program for sites writes it
//! beside `doors`; its storage hands each member's device that member's own.
//! A box may lie: they are numbers to look at, and nothing is decided by them.
use crate::wire::{hex, Key};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Asked for in the asker's own space, so that whoever asks has proved whose
/// device it is.
pub const NAME: &str = "site-visits";
/// Days kept and told.
pub const DAYS: u64 = 30;

/// Pages opened, by day since 1970.
pub type ByDay = BTreeMap<u64, u64>;
/// One member's, by site (`name--member`).
pub type Own = BTreeMap<String, ByDay>;
/// Everyone's, by the member's storage name, hex.
pub type All = BTreeMap<String, Own>;

pub fn file(doors: &Path) -> PathBuf {
    doors.with_file_name("visits.json")
}

pub fn kept(at: &Path) -> Option<All> {
    serde_json::from_slice(&commonty_storage::kept::read(at).ok()??).ok()
}

/// What `owner` may have of it: their own sites', none before any is here.
pub fn read(doors: &Path, owner: &Key) -> Own {
    kept(&file(doors)).and_then(|mut all| all.remove(&hex(owner))).unwrap_or_default()
}
