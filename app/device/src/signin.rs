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

/// One text setting of fleet.json
#[cfg(target_os = "android")]
pub fn fleet_str(name: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(FLEET).ok()?;
    v[name].as_str().map(str::to_string)
}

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
    /// the users Worker's names key (fleet.json `usersNamesKey`): access
    /// changes are taken only with its signature on their place
    pub names_key: Option<Key>,
    /// the users Worker and the storage Worker (fleet.json `storageUrl`),
    /// asked only whether they answer (online.rs)
    pub users_url: Option<String>,
    pub storage_url: Option<String>,
    /// the storage Worker's key (fleet.json `storageWorkerKey`): the fleet's
    /// boxes are taken only as it signed them
    pub storage_key: Option<Key>,
    /// the mail domain (fleet.json `sshDomain`)
    pub domain: String,
    /// relays on our boxes for the transport (fleet.json `transportRelays`)
    pub transport_relays: Vec<String>,
}

impl Config {
    /// what every storage client this app makes is told of the fleet
    pub fn fleet(&self) -> commonty_storage::FleetConfig {
        commonty_storage::FleetConfig::app(self.storage_key)
    }

    pub fn from_fleet() -> Config {
        // the emulator test's made-up fleet, a debuggable build alone
        #[cfg(target_os = "android")]
        if let Some(test) = crate::android::test_fleet() {
            let mut cfg = Config::from_json(&test);
            cfg.boxes = test_boxes(&test);
            return cfg;
        }
        Config::from_json(FLEET)
    }

    pub(crate) fn from_json(fleet: &str) -> Config {
        let fleet: serde_json::Value = serde_json::from_str(fleet).unwrap_or_default();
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
            names_key: fleet["usersNamesKey"].as_str().and_then(|h| commonty_accounts::users::hex32(h).ok()),
            users_url: Some(url.to_string()),
            storage_url: fleet["storageUrl"].as_str().map(String::from),
            storage_key: fleet["storageWorkerKey"]
                .as_str()
                .and_then(|h| commonty_accounts::users::hex32(h).ok()),
            domain: fleet["sshDomain"].as_str().unwrap_or("commonty.org").to_string(),
            transport_relays: fleet["transportRelays"]
                .as_array()
                .map(|a| a.iter().filter_map(|u| u.as_str().map(String::from)).collect())
                .unwrap_or_default(),
        }
    }
}

/// The test's own boxes (`testBoxes`: a key and an address each), which only
/// its file names: a release's boxes are the ones the storage service signs
#[cfg(any(target_os = "android", test))]
fn test_boxes(fleet: &str) -> Vec<commonty_storage::catalog::BoxRec> {
    use commonty_storage_net::remote::{spec, Route};
    let fleet: serde_json::Value = serde_json::from_str(fleet).unwrap_or_default();
    let one = |b: &serde_json::Value| {
        let key = commonty_accounts::users::hex32(b["key"].as_str()?).ok()?;
        Some(commonty_storage::catalog::BoxRec {
            place: commonty_storage_net::config::place_id(&key),
            path: spec(&key, &[Route::Direct(b["url"].as_str()?.to_string())]),
            region: "test".into(),
            home: "test".into(),
            name: "test box".into(),
        })
    };
    fleet["testBoxes"].as_array().map(|a| a.iter().filter_map(one).collect()).unwrap_or_default()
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
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

/// The join mailbox with the users Worker out of reach (accounts.md, Names:
/// copies): the Worker's mailbox first, and the fleet's boxes, which keep a
/// join's request, way, answer and boxes the same way, when it cannot be
/// reached or does not hold the name
pub struct FallbackMailbox {
    pub worker: Mailbox,
    pub boxes: Vec<Arc<dyn PieceStore>>,
}

fn unreachable(e: &io::Error) -> bool {
    commonty_accounts::Users::unreachable(&e.to_string())
}

impl PieceStore for FallbackMailbox {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        match self.worker.put(name, bytes) {
            Err(e) if unreachable(&e) => {
                let mut last = e;
                for b in &self.boxes {
                    match b.put(name, bytes) {
                        Ok(()) => return Ok(()),
                        Err(e) => last = e,
                    }
                }
                Err(last)
            }
            r => r,
        }
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        let first = match self.worker.get(name) {
            Ok(b) => return Ok(b),
            Err(e) => e,
        };
        self.boxes.iter().find_map(|b| b.get(name).ok()).ok_or(first)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let b = self.get(name)?;
        let start = (offset as usize).min(b.len());
        let end = start.saturating_add(len as usize).min(b.len());
        Ok(b[start..end].to_vec())
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        Ok(self.get(name).is_ok())
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        let r = self.worker.delete(name);
        for b in &self.boxes {
            let _ = b.delete(name);
        }
        match r {
            Err(e) if unreachable(&e) => Ok(()),
            r => r,
        }
    }
    fn list(&self, _prefix: &str) -> io::Result<Vec<String>> {
        Ok(Vec::new())
    }
    fn free(&self) -> io::Result<u64> {
        Ok(u64::MAX)
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

/// The account this device belongs to, or is joining: public, in the app's
/// data folder (`account.json`)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Bound {
    pub username: String,
    pub account: String,
    #[serde(default)]
    pub joining: bool,
    /// a guest's account (docs/design/games.md, Guests)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guest: bool,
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

/// What this device is, to tell the person approving it
pub fn device_kind() -> commonty_storage::adding::Kind {
    use commonty_storage::adding::Kind;
    if cfg!(target_os = "android") {
        Kind::Phone
    } else if cfg!(target_os = "macos") {
        Kind::Mac
    } else if cfg!(windows) {
        Kind::Windows
    } else {
        Kind::Linux
    }
}

/// What this computer is called on the account's device list
pub fn device_name() -> String {
    #[cfg(target_os = "android")]
    if let Ok(model) = crate::android::model() {
        return model.chars().take(40).collect();
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_qr_code_is_square() {
        let rows = qr("ABCDE-FGHJK-MNPQR-STVWX-YZ012-345");
        assert!(rows.len() >= 21);
        assert!(rows.iter().all(|r| r.len() == rows.len()));
    }
}

#[cfg(test)]
mod test_fleet_tests {
    #[test]
    fn a_test_file_names_its_boxes_and_a_release_fleet_none() {
        let key = "11".repeat(32);
        let named = format!(r#"{{"testBoxes":[{{"key":"{key}","url":"http://127.0.0.1:7480"}},{{"key":"no"}}]}}"#);
        let boxes = super::test_boxes(&named);
        assert_eq!(boxes.len(), 1);
        assert!(boxes[0].path.contains(&key) && boxes[0].path.ends_with("direct=http://127.0.0.1:7480"), "{}", boxes[0].path);
        assert!(super::test_boxes(super::FLEET).is_empty());
    }
}
