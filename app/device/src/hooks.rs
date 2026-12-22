//! The services built on the device (Photos, Movies, Git, ...): the device
//! is built before them and names none, so each tells it here what it keeps
//! and what it must hear of. The app registers every one before the window
//! starts (commonty-app's services.rs); a service's own tests register it
use crate::device::Device;
use commonty_accounts_worker::content::Namespace;
use commonty_storage::client::Client;
use std::path::Path;
use std::sync::RwLock;

/// One service's part in the device's own work. Each part does nothing
/// unless the service says otherwise
pub trait Service: Sync + Send {
    /// Unlocked (or signed in): what reads that never wait need from the
    /// client, kept by the service under `dir` for this sitting (`epoch`)
    fn keep_keys(&self, _dir: &Path, _client: &Client, _epoch: u64) {}
    /// An idle lock: what `keep_keys` kept, gone
    fn forget_keys(&self, _dir: &Path) {}
    /// Locked: everything the service holds of the sitting, gone
    fn forget(&self, _device: &Device) {}
    /// What its copies take of the recently viewed budget (Settings,
    /// cacheMb), in bytes
    fn held(&self, _device: &Device) -> u64 {
        0
    }
    /// The unlock's sync, with the users service asked: what the service
    /// needs of it while unlocked (Git: its records' order)
    fn users_ready(&self, _device: &Device) {}
    /// After the unlock's sync, behind Home: the service's own passes
    fn after_unlock(&self, _device: &Device) {}
    /// A shared space of the service's changed (a feed signal); None when
    /// the space is not the service's
    fn shared_changed(&self, _device: &Device, _ns: &Namespace) -> Option<Result<(), String>> {
        None
    }
    /// The account's boxes changed (one added, removed or settled)
    fn boxes_changed(&self) {}
    /// Whether the fleet offers the service's app yet: one it does not is
    /// not listed (Home, search, Settings, Apps)
    fn offered(&self, _device: &Device) -> bool {
        true
    }
    /// What the service has running for the person, which turning its app off
    /// may stop: each an id and a name
    fn running(&self, _device: &Device) -> Vec<serde_json::Value> {
        Vec::new()
    }
    /// Stops those of `ids` it has running
    fn stop(&self, _device: &Device, _ids: &[String]) -> Result<(), String> {
        Err("nothing of it is running".into())
    }
    /// A newer version of the app ready to install, by its number
    fn update_ready(&self) -> Option<String> {
        None
    }
}

static SERVICES: RwLock<Vec<(&'static str, &'static dyn Service)>> = RwLock::new(Vec::new());

/// The service named `name`, once: a second registration of a name is
/// ignored. The device calls services in the order they were registered
pub fn register(name: &'static str, service: &'static dyn Service) {
    let mut all = SERVICES.write().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|(n, _)| *n == name) {
        all.push((name, service));
    }
}

/// Every registered service, in order (none held while they are called)
pub fn services() -> Vec<(&'static str, &'static dyn Service)> {
    SERVICES.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What the recently viewed copies of every service but those named hold
pub fn held_except(device: &Device, except: &[&str]) -> u64 {
    services().into_iter().filter(|(n, _)| !except.contains(n)).map(|(_, s)| s.held(device)).fold(0, u64::saturating_add)
}

pub fn keep_keys(dir: &Path, client: &Client, epoch: u64) {
    services().into_iter().for_each(|(_, s)| s.keep_keys(dir, client, epoch));
}

pub fn forget_keys(dir: &Path) {
    services().into_iter().for_each(|(_, s)| s.forget_keys(dir));
}

pub fn forget(device: &Device) {
    services().into_iter().for_each(|(_, s)| s.forget(device));
}

pub fn users_ready(device: &Device) {
    services().into_iter().for_each(|(_, s)| s.users_ready(device));
}

pub fn after_unlock(device: &Device) {
    services().into_iter().for_each(|(_, s)| s.after_unlock(device));
}

pub fn shared_changed(device: &Device, ns: &Namespace) -> Result<(), String> {
    services().into_iter().filter_map(|(_, s)| s.shared_changed(device, ns)).collect::<Result<Vec<()>, String>>().map(|_| ())
}

/// Whether app `name` is offered, by the service of that name
pub fn offered(device: &Device, name: &str) -> bool {
    services().into_iter().filter(|(n, _)| *n == name).all(|(_, s)| s.offered(device))
}

/// What each app's service has running, by app
pub fn running(device: &Device) -> serde_json::Map<String, serde_json::Value> {
    services().into_iter().map(|(n, s)| (n.to_string(), s.running(device))).filter(|(_, r)| !r.is_empty()).map(|(n, r)| (n, r.into())).collect()
}

pub fn stop_running(device: &Device, name: &str, ids: &[String]) -> Result<(), String> {
    services().into_iter().find(|(n, _)| *n == name).map_or_else(|| Err(format!("nothing of {name} is running")), |(_, s)| s.stop(device, ids))
}

pub fn boxes_changed() {
    services().into_iter().for_each(|(_, s)| s.boxes_changed());
}

pub fn update_ready() -> Option<String> {
    services().into_iter().find_map(|(_, s)| s.update_ready())
}

/// Whether the app is ending (a UI test's end, commonty-app's testexit.rs):
/// background loops stop taking new work
static STOPPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn stopping() -> bool {
    STOPPING.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn stop() {
    STOPPING.store(true, std::sync::atomic::Ordering::SeqCst);
}
