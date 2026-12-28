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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub use commonty_accounts::Users;

/// fleet.json as the app was built with it. Read through `fleet`; this text
/// itself is only for the audit of the built configuration (--audit)
pub const BUILT_IN: &str = include_str!("../../../fleet/fleet.json");

/// Every address in it of a live service or box, and what only serves to
/// reach one: users, storage, control, mail, push, alerts, the Git site and
/// where updates are looked for. Its keys and names are not addresses
const PINNED: [&str; 13] = [
    "usersUrl", "storageUrl", "controlUrl", "mailUrl", "alertsUrl", "crashUrl", "unlockUrl", "gitUrl",
    "transportRelays", "fcm", "mailPushVapid", "releaseSources", "releaseCaches",
];

/// A test is given none of them: tests are built refusing, and the app's
/// test modes refuse as they start
static REFUSED: AtomicBool = AtomicBool::new(cfg!(any(test, feature = "testing")));

/// From now on this process is given no pinned address
pub fn refuse_pinned() {
    REFUSED.store(true, Ordering::SeqCst);
}

/// A test that means the built file's addresses says so here, for its whole
/// process
#[cfg(any(test, feature = "testing"))]
pub fn use_pinned() {
    REFUSED.store(false, Ordering::SeqCst);
}

/// The local stand-ins a test names in a pinned address's place
static STAND_INS: std::sync::Mutex<Vec<(&str, &str)>> = std::sync::Mutex::new(Vec::new());

/// For a process given no pinned address: `address` (on this machine) is
/// what `name` says
pub fn stand_in(name: &'static str, address: &'static str) {
    STAND_INS.lock().unwrap_or_else(|e| e.into_inner()).push((name, address));
}

pub fn refused() -> bool {
    REFUSED.load(Ordering::SeqCst)
}

/// fleet.json as this process may use it: the one place it is read
pub fn fleet() -> serde_json::Value {
    let mut fleet: serde_json::Value = serde_json::from_str(BUILT_IN).unwrap_or_default();
    if let (true, Some(map)) = (refused(), fleet.as_object_mut()) {
        PINNED.iter().for_each(|k| {
            map.remove(*k);
        });
        for (name, address) in STAND_INS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            map.insert(name.to_string(), (*address).into());
        }
    }
    fleet
}

/// One text setting of fleet.json
#[cfg(target_os = "android")]
pub fn fleet_str(name: &str) -> Option<String> {
    fleet()[name].as_str().map(str::to_string)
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

// the boxes of the emulator test's fleet: no storage Worker names them there
#[cfg(any(target_os = "android", test))]
fn test_boxes(v: &serde_json::Value) -> Vec<commonty_storage::catalog::BoxRec> {
    let one = |b: &serde_json::Value| {
        let unknown = commonty_storage::locate::UNKNOWN.to_string();
        Some(commonty_storage::catalog::BoxRec { place: b["place"].as_str()?.parse().ok()?, path: b["path"].as_str()?.into(), name: b["name"].as_str()?.into(), region: unknown.clone(), home: unknown })
    };
    v.as_array().map(|a| a.iter().filter_map(one).collect()).unwrap_or_default()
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
            let fleet: serde_json::Value = serde_json::from_str(&test).unwrap_or_default();
            let boxes = test_boxes(&fleet["testBoxes"]);
            return Config { boxes, ..Config::from_json(fleet) };
        }
        Config::from_json(fleet())
    }

    fn from_json(fleet: serde_json::Value) -> Config {
        // none when refused: an empty address is turned down before anything
        // is opened (transport.rs safe_url)
        let url = fleet["usersUrl"].as_str().unwrap_or(if refused() { "" } else { DEFAULT_URL });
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
            users_url: (!url.is_empty()).then(|| url.to_string()),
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
    // a made-up device in a test, with no address set for it: every address
    // fleet.json pins is refused before anything is opened
    #[test]
    fn a_test_reaches_no_pinned_service() {
        let built: serde_json::Value = serde_json::from_str(super::BUILT_IN).unwrap();
        let may = super::fleet();
        // whatever in the file looks like an address is one of PINNED
        for (name, v) in built.as_object().unwrap() {
            if name.ends_with("Url") || v.to_string().contains("://") {
                // releaseProvenance names who must have built a release
                assert!(super::PINNED.contains(&name.as_str()) || name == "releaseProvenance", "{name}");
            }
        }
        for name in super::PINNED {
            assert!(may[name].is_null(), "{name}");
        }
        let c = super::Config::from_fleet();
        assert!(c.users_url.is_none() && c.storage_url.is_none() && c.mail_url.is_none());
        assert!(c.transport_relays.is_empty());
        // users: turned down before a socket
        let said = c.transport.call("GET", "/v1/log", b"").err().unwrap();
        assert_eq!(said, "the users service is reached over https");
        // control: there is nothing to ask with
        assert_eq!(crate::control::Control::from_fleet().err().unwrap(), "fleet.json names no controlUrl");
        // the fleet's keys and names are still those built in
        assert!(c.owner.is_some() && c.names_key.is_some() && c.storage_key.is_some());
    }

    use super::*;

    // as tests/android/after.sh writes commonty-box-local's line into the file
    #[test]
    fn a_test_fleet_names_its_boxes() {
        let fleet = serde_json::json!({ "testBoxes": [{ "place": "18446744073709551615", "path": "net:aa?direct=http://127.0.0.1:7481", "name": "test box" }, { "place": 5 }] });
        let boxes = test_boxes(&fleet["testBoxes"]);
        assert_eq!(boxes.len(), 1, "one that does not read is left out");
        assert_eq!((boxes[0].place, boxes[0].name.as_str()), (u64::MAX, "test box"));
        assert!(test_boxes(&fleet["none"]).is_empty());
    }

    #[test]
    fn the_qr_code_is_square() {
        let rows = qr("ABCDE-FGHJK-MNPQR-STVWX-YZ012-345");
        assert!(rows.len() >= 21);
        assert!(rows.iter().all(|r| r.len() == rows.len()));
    }
}
