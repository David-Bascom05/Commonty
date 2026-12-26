//! What a box says of members' sites on it, for the fleet's admins
//! (docs/design/sites.md, All sites). The box's program for sites writes it
//! beside `doors`; its storage hands it only to a device of an admin, whom
//! that program read from the checked names log. A box may lie: it is a list
//! to look at, and nothing is decided by it.
use crate::wire::{hex, Key};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Asked for in the asker's own space, so that whoever asks has proved whose
/// device it is.
pub const NAME: &str = "sites-here";
/// Days of visits kept and told.
pub const DAYS: u64 = 30;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Here {
    /// The admins' storage names, hex.
    pub readers: Vec<String>,
    pub sites: Vec<Site>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    /// `name--member`.
    pub label: String,
    /// The live version: its bytes, its files, and when it was built.
    pub bytes: u64,
    pub files: u64,
    pub built: u64,
    /// Pages browsers opened here, by day since 1970.
    pub visits: BTreeMap<u64, u64>,
}

pub fn file(doors: &Path) -> PathBuf {
    doors.with_file_name("sites.json")
}

/// The list as `owner` may have it: none for who is no admin.
pub fn read(doors: &Path, owner: &Key) -> Option<Vec<u8>> {
    let mut here: Here = serde_json::from_slice(&commonty_storage::kept::read(&file(doors)).ok()??).ok()?;
    if !here.readers.contains(&hex(owner)) {
        return None;
    }
    here.readers.clear();
    serde_json::to_vec(&here).ok()
}
