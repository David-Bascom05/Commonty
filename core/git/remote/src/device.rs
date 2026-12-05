// This device's storage, as the storage command has it: the same folder,
// key and boxes (COMMONTY_STORAGE_DIR, or the storage command's default).

use commonty_storage::boxes::{PieceStore, Scoped};
use commonty_storage::client::{Access, Client};
use commonty_storage::Error;
use commonty_storage_net::arbiter::Worker;
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{parse_spec, RemoteStore, Route};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

static TOLD: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

pub fn storage_dir() -> PathBuf {
    std::env::var_os("COMMONTY_STORAGE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(commonty_storage::cli::default_dir)
}

type Opened = Result<(u64, Arc<dyn PieceStore>), Error>;

// boxes on the network, as the storage command reaches them; directories
// are the client's own
fn open_box(spec: &str, access: Access, _adding: Option<&Path>) -> Option<Opened> {
    let (key, routes) = parse_spec(spec)?;
    if let Some(account) = &access.account {
        for r in &routes {
            if let Route::Relay(base) = r {
                let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
                if told.insert(base.clone()) {
                    if let Err(e) = Worker::new(base, access.signer.clone()).account(account) {
                        eprintln!("commonty: the storage Worker did not take the account: {e}");
                    }
                }
            }
        }
    }
    let store: Arc<dyn PieceStore> = Arc::new(RemoteStore::new(key, access.signer, routes));
    let store: Arc<dyn PieceStore> = match access.owner {
        Some(owner) => Arc::new(Scoped::new(store, &owner)),
        None => store,
    };
    Some(Ok((place_id(&key), store)))
}

pub fn open(dir: &Path) -> Result<Client, String> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    commonty_storage::cli::open_connected(dir, &open_box).map_err(|e| e.to_string())
}

// what this device knows of git: whose it is
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Settings {
    pub username: Option<String>,
    // per repository, the newest repository record's number seen here
    #[serde(default)]
    pub seen_meta: std::collections::BTreeMap<String, u64>,
}

impl Settings {
    pub fn read(dir: &Path) -> Settings {
        std::fs::read(dir.join("git.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn seen(dir: &Path, repo: &str) -> u64 {
        Settings::read(dir).seen_meta.get(repo).copied().unwrap_or(0)
    }

    // the repository record's number this device has now seen, never lowered
    pub fn remember(dir: &Path, repo: &str, seq: u64) -> Result<(), String> {
        let mut s = Settings::read(dir);
        let e = s.seen_meta.entry(repo.to_string()).or_insert(0);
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
