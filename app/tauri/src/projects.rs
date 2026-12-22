//! Projects (docs/design/projects.md) in the app: the person's workspace and
//! the window's `projects` command. The store is kept in memory until it is on Pages'
//! engine (Build plan), so nothing here is saved or synced yet,
//! and Projects is not among the apps this build lists (core apps.rs)
use commonty_projects::Workspace;
use serde_json::Value;
use std::sync::Mutex;

static WORKSPACE: Mutex<Option<Workspace>> = Mutex::new(None);

/// 16 random bytes as hex: a new issue's, comment's or team's id
pub fn new_id() -> String {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).expect("the system's random numbers");
    hex::encode(b)
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// One action of the window's, for the account `who` on this device
pub fn handle(who: &str, device: &str, action: &Value) -> Result<Value, String> {
    let mut ws = WORKSPACE.lock().unwrap_or_else(|e| e.into_inner());
    // another account signed in on this device starts from nothing
    if ws.as_ref().is_none_or(|w| w.me != who) {
        *ws = Some(commonty_projects::in_memory(who, who, device, Box::new(new_id)));
    }
    let w = ws.as_mut().expect("made above");
    w.handle(action, now())
}

/// Locking forgets it, as it forgets every other plaintext
pub fn forget() {
    *WORKSPACE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// Projects' part in the device's own work (commonty_app_device::hooks)
struct Hooks;

impl commonty_app_device::hooks::Service for Hooks {
    fn forget(&self, _device: &commonty_app_device::device::Device) {
        forget();
    }
}

/// Projects told what the device does (services.rs)
pub fn register() {
    commonty_app_device::hooks::register("projects", &Hooks);
}
