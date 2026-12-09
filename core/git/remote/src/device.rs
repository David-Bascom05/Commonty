// What the app keeps of git beside its copies (`git.json` in its git
// folder): the newest repository record seen of each repository, so a box
// that answers with an older one is not believed.

use serde::{Deserialize, Serialize};
use std::path::Path;

// what this device knows of git: whose it is
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Settings {
    pub username: Option<String>,
    // per repository, the newest repository record's number seen here
    #[serde(default)]
    pub seen_meta: std::collections::BTreeMap<String, u64>,
    // every repository's record ordered by the users service (repo::migrate)
    #[serde(default)]
    pub migrated: bool,
}

impl Settings {
    pub fn read(dir: &Path) -> Settings {
        std::fs::read(dir.join("git.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn seen(dir: &Path, repo: &str) -> u64 {
        Settings::read(dir).seen_meta.get(&commonty_git_core::name::repo_key(repo)).copied().unwrap_or(0)
    }

    // the repository record's number this device has now seen, never lowered
    pub fn remember(dir: &Path, repo: &str, seq: u64) -> Result<(), String> {
        let mut s = Settings::read(dir);
        let e = s.seen_meta.entry(commonty_git_core::name::repo_key(repo)).or_insert(0);
        if seq <= *e {
            return Ok(());
        }
        *e = seq;
        s.write(dir)
    }

    pub fn write(&self, dir: &Path) -> Result<(), String> {
        let b = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        commonty_storage::boxes::atomic_write(dir, "git.json", &b, None).map_err(|e| e.to_string())
    }
}
