// What the app keeps of git beside its copies (`git.json` in its git
// folder): the newest repository record seen of each repository, so a box
// that answers with an older one is not believed.

use commonty_storage::kept;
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
    // kept twice: the numbers in it are how an old answer is known
    pub fn read(dir: &Path) -> Result<Settings, String> {
        let file = dir.join("git.json");
        let kept = kept::read_twice(&file, |b| serde_json::from_slice(b).ok());
        kept.map(Option::unwrap_or_default).map_err(|e| crate::repo::kept_error("what this device saw of its repositories", &file, &e))
    }
    pub fn seen(dir: &Path, repo: &str) -> Result<u64, String> {
        Ok(Settings::read(dir)?.seen_meta.get(&commonty_git_core::name::repo_key(repo)).copied().unwrap_or(0))
    }

    // the repository record's number this device has now seen, never lowered
    pub fn remember(dir: &Path, repo: &str, seq: u64) -> Result<(), String> {
        let mut s = Settings::read(dir)?;
        let e = s.seen_meta.entry(commonty_git_core::name::repo_key(repo)).or_insert(0);
        if seq <= *e {
            return Ok(());
        }
        *e = seq;
        s.write(dir)
    }

    pub fn write(&self, dir: &Path) -> Result<(), String> {
        let b = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        kept::write_twice(&dir.join("git.json"), &b).map_err(|e| e.to_string())
    }
}
