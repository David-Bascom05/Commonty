//! The pieces signing in is made of (docs/design/accounts.md, Signing in):
//! where the users service is, the join mailbox on it, the codes shown, and
//! the account this device belongs to. The flows are in account.rs.
//!
//! No passkey or security-key step ever runs in the window or a web page:
//! commonty-app-authn talks to the key or the system itself.
use commonty_accounts::transport::{Http, Transport};
use commonty_accounts::Speaker;
use commonty_accounts_core::log::Key;
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::KeySigner;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

pub use commonty_accounts::Users;

/// fleet.json as the app was built with it: the users service's address
/// (`usersUrl`), the fleet's key once known (`usersOwner`), and the admin
/// keys whose SSH signatures (the first invite) the log may carry
pub const FLEET: &str = include_str!("../../../fleet/fleet.json");

pub const DEFAULT_URL: &str = "https://users.commonty.org";

pub struct Config {
    pub transport: Arc<dyn Transport>,
    pub owner: Option<Key>,
    pub admins: Vec<String>,
    /// boxes a device signing in with a way that is not a device starts
    /// from, besides those the storage service names (tests set them)
    pub boxes: Vec<commonty_storage::catalog::BoxRec>,
    /// the mail Worker (fleet.json `mailUrl`) and its keys (`mailWorkerKey`):
    /// mail from outside is believed only under them
    pub mail_url: Option<String>,
    pub mail_keys: Vec<Key>,
    /// the mail domain (fleet.json `sshDomain`)
    pub domain: String,
}

impl Config {
    pub fn from_fleet() -> Config {
        let fleet: serde_json::Value = serde_json::from_str(FLEET).unwrap_or_default();
        let url = fleet["usersUrl"].as_str().unwrap_or(DEFAULT_URL);
        let owner = fleet["usersOwner"]
            .as_str()
            .and_then(|h| commonty_accounts::users::hex32(h).ok());
        let admins = fleet["adminKeys"]
            .as_array()
            .map(|a| a.iter().filter_map(|k| k.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let mail_keys = match &fleet["mailWorkerKey"] {
            serde_json::Value::String(k) => vec![k.clone()],
            serde_json::Value::Array(a) => a.iter().filter_map(|k| k.as_str().map(String::from)).collect(),
            _ => vec![],
        }
        .iter()
        .filter_map(|k| commonty_accounts::users::hex32(k).ok())
        .collect();
        Config {
            transport: Arc::new(Http::new(url)),
            owner,
            admins,
            boxes: Vec::new(),
            mail_url: fleet["mailUrl"].as_str().map(String::from),
            mail_keys,
            domain: fleet["sshDomain"].as_str().unwrap_or("commonty.org").to_string(),
        }
    }
}

/// A key the device holds, as the users service's signer
pub struct Speak<'a>(pub &'a dyn KeySigner);

impl Speaker for Speak<'_> {
    fn public(&self) -> Key {
        self.0.public()
    }
    fn sign(&self, msg: &[u8]) -> [u8; 64] {
        self.0.sign(msg)
    }
}

/// The users service's join mailbox, as storage's join sees a box: each
/// name kept under 32 hex digits of its hash, written once, gone after 15
/// minutes (or when the new device has joined)
pub struct Mailbox(pub Arc<Users>);

fn id(name: &str) -> String {
    hex::encode(&Sha256::digest(name.as_bytes())[..16])
}

fn other(e: String) -> io::Error {
    io::Error::other(e)
}

impl PieceStore for Mailbox {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.0.mailbox_put(&id(name), bytes).map_err(other)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.0
            .mailbox_get(&id(name))
            .map_err(other)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not in the mailbox"))
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let b = self.get(name)?;
        let start = (offset as usize).min(b.len());
        let end = start.saturating_add(len as usize).min(b.len());
        Ok(b[start..end].to_vec())
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        Ok(self.0.mailbox_get(&id(name)).map_err(other)?.is_some())
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.0.mailbox_delete(&id(name)).map_err(other)
    }
    fn list(&self, _prefix: &str) -> io::Result<Vec<String>> {
        Ok(Vec::new())
    }
    fn free(&self) -> io::Result<u64> {
        Ok(u64::MAX)
    }
}

/// The account this device belongs to, or is joining: public, in the app's
/// data folder (`account.json`)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Bound {
    pub username: String,
    pub account: String,
    #[serde(default)]
    pub joining: bool,
}

impl Bound {
    pub fn key(&self) -> Option<Key> {
        commonty_accounts::users::hex32(&self.account).ok()
    }
}

pub const BOUND: &str = "account.json";

pub fn read_bound(dir: &Path) -> Option<Bound> {
    serde_json::from_slice(&fs::read(dir.join(BOUND)).ok()?).ok()
}

pub fn write_bound(dir: &Path, b: &Bound) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(b).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{BOUND}.new"));
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, dir.join(BOUND)).map_err(|e| e.to_string())
}

/// The users service's fleet key: fleet.json's `usersOwner`, as the app was
/// built (`commonty account first-invite` writes it), never the service's
/// own word. Without it there is no signing in yet
pub fn owner_key(cfg: &Config) -> Result<Key, String> {
    cfg.owner
        .ok_or_else(|| "this build of the app does not know the fleet's accounts yet: update it".into())
}

/// The code as a QR code: rows of '1' (dark) and '0' (light), for the
/// window to draw; the typed code is the same text
pub fn qr(code: &str) -> Vec<String> {
    match qrcode::QrCode::new(code.as_bytes()) {
        Ok(q) => q
            .render::<char>()
            .dark_color('1')
            .light_color('0')
            .quiet_zone(false)
            .module_dimensions(1, 1)
            .build()
            .lines()
            .map(String::from)
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// What this computer is called on the account's device list
pub fn device_name() -> String {
    let host = std::env::var("HOSTNAME")
        .ok()
        .or_else(|| fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty() && h.len() <= 40 && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    host.unwrap_or_else(|| {
        if cfg!(target_os = "android") {
            "phone".into()
        } else if cfg!(target_os = "macos") {
            "Mac".into()
        } else if cfg!(windows) {
            "Windows computer".into()
        } else {
            "computer".into()
        }
    })
}

/// Groups of the recovery key to type back, counting from 1: two of the
/// middle ones, picked at random
pub fn pick_groups(recovery: &str) -> Vec<usize> {
    let n = recovery.split('-').count();
    let mut r = [0u8; 2];
    let _ = getrandom::getrandom(&mut r);
    let a = 2 + (r[0] as usize) % (n - 2).max(1);
    let mut b = 2 + (r[1] as usize) % (n - 2).max(1);
    if b == a {
        b = if a + 1 < n { a + 1 } else { 2 };
    }
    let mut g = vec![a.min(n), b.min(n)];
    g.sort();
    g.dedup();
    g
}

pub fn groups_match(recovery: &str, asked: &[usize], typed: &[String]) -> bool {
    let parts: Vec<&str> = recovery.split('-').collect();
    asked.len() == typed.len()
        && asked.iter().zip(typed).all(|(i, t)| {
            parts
                .get(i - 1)
                .is_some_and(|p| p.eq_ignore_ascii_case(t.trim()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_groups_are_asked_and_checked() {
        let key = "CRK1-ABCDE-FGHJK-MNPQR-STVWX-YZ012-34567-89ABC";
        for _ in 0..50 {
            let g = pick_groups(key);
            assert!(!g.is_empty() && g.iter().all(|i| *i >= 2 && *i <= 8), "{g:?}");
            let parts: Vec<&str> = key.split('-').collect();
            let typed: Vec<String> = g.iter().map(|i| parts[i - 1].to_lowercase()).collect();
            assert!(groups_match(key, &g, &typed));
            let wrong: Vec<String> = g.iter().map(|_| "XXXXX".into()).collect();
            assert!(!groups_match(key, &g, &wrong));
        }
    }

    #[test]
    fn the_qr_code_is_square() {
        let rows = qr("ABCDE-FGHJK-MNPQR-STVWX-YZ012-345");
        assert!(rows.len() >= 21);
        assert!(rows.iter().all(|r| r.len() == rows.len()));
    }
}
