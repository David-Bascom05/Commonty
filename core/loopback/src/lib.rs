//! The app's loopback servers (passwords.md, The in-app server and Local
//! HTTPS): one certificate authority made on the device, name-constrained
//! to 127.0.0.1 and ::1, trusted by the device's browsers and apps; one
//! certificate from it that every loopback service serves; and the walls
//! each service's server stands behind (its own port and secret, the other
//! end's user, `Host` and `Origin`). Passwords' Bitwarden server is the
//! first service; Music's OpenSubsonic server shares the certificate

pub mod http;
pub mod kept;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod md5;
pub mod owner;
pub mod server;
pub mod tls;
pub mod trust;

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Whether this build sets loopback services up on this system: Linux
/// first (trust stores and the owner check); Windows, macOS and Android follow
pub const SUPPORTED: bool = cfg!(target_os = "linux");

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoreView {
    pub name: String,
    pub kind: trust::Kind,
    pub trust: trust::Trust,
}

/// The device's certificate, shared by every loopback service
pub struct Certificate {
    dir: PathBuf,
    home: Option<PathBuf>,
    // one change at a time: two services setting up together make one authority
    one: Mutex<()>,
}

impl Certificate {
    /// `dir` is the app's data folder; `home` the person's home folder,
    /// where the trust stores are
    pub fn new(dir: &Path, home: Option<PathBuf>) -> Certificate {
        Certificate { dir: dir.to_path_buf(), home, one: Mutex::new(()) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.one.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The kept certificate, if made
    pub fn get(&self) -> Option<tls::Made> {
        kept::read_cert(&self.dir).map(|(m, _)| m)
    }

    /// The certificate, made (with a new authority, its key then dropped)
    /// if there is none yet
    pub fn ensure(&self) -> Result<tls::Made, String> {
        let _one = self.lock();
        if let Some((m, _)) = kept::read_cert(&self.dir) {
            return Ok(m);
        }
        let m = tls::make()?;
        kept::write_cert(&self.dir, &m, &[])?;
        Ok(m)
    }

    fn stores(&self) -> Vec<trust::Store> {
        self.home.as_deref().map(trust::stores).unwrap_or_default()
    }

    /// Puts the authority in every store found that lacks it (the person's
    /// press in Settings is the OK); a store that cannot be written (Firefox
    /// open) says so in `status`
    pub fn trust(&self) -> Result<(), String> {
        let _one = self.lock();
        let (made, mut done) = kept::read_cert(&self.dir).ok_or("no certificate on this device yet")?;
        for store in self.stores() {
            if trust::status(&store, &made.ca) == trust::Trust::Trusted {
                if !done.contains(&store.dir) {
                    done.push(store.dir.clone());
                }
                continue;
            }
            if trust::install(&store, &made.ca).is_ok() && !done.contains(&store.dir) {
                done.push(store.dir.clone());
            }
        }
        kept::write_cert(&self.dir, &made, &done)
    }

    /// Each store found, and whether it trusts the authority
    pub fn status(&self) -> Vec<StoreView> {
        let Some((made, _)) = kept::read_cert(&self.dir) else { return vec![] };
        self.stores()
            .into_iter()
            .map(|s| StoreView { trust: trust::status(&s, &made.ca), name: s.name, kind: s.kind })
            .collect()
    }

    /// Once no service is set up any more: the authority out of every store
    /// it was put in, and the certificate forgotten. Stores it could not be
    /// taken from (Firefox open) are named, and kept for the next try
    pub fn forget_if_unused(&self) -> Result<(), String> {
        let _one = self.lock();
        if !kept::services(&self.dir).is_empty() {
            return Ok(());
        }
        let Some((made, done)) = kept::read_cert(&self.dir) else { return Ok(()) };
        let known = self.stores();
        let mut left = Vec::new();
        let mut problems = Vec::new();
        for dir in done {
            let store = known.iter().find(|s| s.dir == dir).cloned().unwrap_or(trust::Store {
                kind: if dir.ends_with("nssdb") { trust::Kind::Nss } else { trust::Kind::Firefox },
                dir: dir.clone(),
                name: dir.display().to_string(),
            });
            if let Err(e) = trust::remove(&store, &made.ca) {
                problems.push(format!("{}: {e}", store.name));
                left.push(dir);
            }
        }
        if problems.is_empty() {
            kept::forget_cert(&self.dir)
        } else {
            kept::write_cert(&self.dir, &made, &left)?;
            Err(format!("still trusted by {}", problems.join("; ")))
        }
    }
}
