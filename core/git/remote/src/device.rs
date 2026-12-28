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

/// Held while a small file of this folder is read, changed and written
pub(crate) fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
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
        Settings::change(dir, |s| {
            let e = s.seen_meta.entry(commonty_git_core::name::repo_key(repo)).or_insert(0);
            let newer = seq > *e;
            *e = seq.max(*e);
            newer
        })
    }

    // Read, changed and written with no other change of this process between:
    // reads beside each other note what they saw. Written when `f` says so
    pub fn change(dir: &Path, f: impl FnOnce(&mut Settings) -> bool) -> Result<(), String> {
        let _one = alone();
        let mut s = Settings::read(dir)?;
        if f(&mut s) { s.write(dir) } else { Ok(()) }
    }

    pub fn write(&self, dir: &Path) -> Result<(), String> {
        let b = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        kept::write_twice(&dir.join("git.json"), &b).map_err(|e| e.to_string())
    }
}
