//! Projects (docs/design/projects.md) in the app: the person's workspace and
//! the window's `projects` command. The store is kept in memory until it is on Pages'
//! engine (Build plan), so nothing here is saved or synced yet,
//! and Projects is not among the apps this build lists (core apps.rs).
//! Saving a CSV or an export goes through the system's own dialog; an API
//! import fetches from the service named, with the pasted token, here in
//! Rust, never from the window, and forgets the token when it ends
use commonty_projects::import::{self, Format};
use commonty_projects::Workspace;
use serde_json::{json, Value};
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

fn with<T>(who: &str, device: &str, f: impl FnOnce(&mut Workspace) -> T) -> T {
    let mut ws = WORKSPACE.lock().unwrap_or_else(|e| e.into_inner());
    // another account signed in on this device starts from nothing
    if ws.as_ref().is_none_or(|w| w.me != who) {
        *ws = Some(commonty_projects::in_memory(who, who, device, Box::new(new_id)));
    }
    f(ws.as_mut().expect("made above"))
}

/// One action of the window's, for the account `who` on this device
pub fn handle(who: &str, device: &str, action: &Value) -> Result<Value, String> {
    with(who, device, |w| w.handle(action, now()))
}

/// A file an action made (a CSV's text, or an export's base64): its name
/// and bytes
pub fn file_of(ans: &Value) -> Result<(String, Vec<u8>), String> {
    let name = ans["name"].as_str().ok_or("nothing to save")?;
    let name: String = name.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '-' } else { c }).collect();
    if let Some(t) = ans["text"].as_str() {
        return Ok((name, t.as_bytes().to_vec()));
    }
    let b = ans["base64"].as_str().and_then(commonty_projects::zip::unb64).ok_or("nothing to save")?;
    Ok((name, b))
}

/// Saved where the person picks, in the system's dialog
pub fn save(app: &tauri::AppHandle, who: &str, device: &str, inner: &Value) -> Result<Value, String> {
    let ans = handle(who, device, inner)?;
    let (name, bytes) = file_of(&ans)?;
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_dialog::DialogExt;
        let Some(place) = app.dialog().file().set_title("Save").set_file_name(&name).blocking_save_file() else {
            return Ok(json!({ "saved": false }));
        };
        let path = place.into_path().map_err(|e| format!("saving here is not built on this system: {e}"))?;
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "android")]
    {
        let _ = app;
        let mime = if name.ends_with(".zip") { "application/zip" } else { "text/csv" };
        match crate::android::save(&name, mime, &bytes) {
            Ok(()) => {}
            Err(e) if e == "not saved" => return Ok(json!({ "saved": false })),
            Err(e) => return Err(e),
        }
    }
    Ok(json!({ "saved": true, "name": name }))
}

/// GitHub's or GitLab's issues read with the token the person pasted:
/// each request built by the importer (to its own service only), the token
/// dropped when this returns
pub fn import_api(who: &str, device: &str, a: &Value) -> Result<Value, String> {
    let format = Format::parse(a["format"].as_str().unwrap_or("")).ok_or("not a format this app imports")?;
    let repo = a["repo"].as_str().unwrap_or("").trim().to_string();
    let token = zeroize_on_drop(a["token"].as_str().unwrap_or("").trim().to_string());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .user_agent(concat!("commonty-app/", env!("CARGO_PKG_VERSION")))
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .build()
        .into();
    let mut all: Vec<Value> = vec![];
    for page in 1..=50u32 {
        let r = import::api_request(format, &repo, &token.0, page)?;
        let mut resp = agent.get(&r.url).header(&r.header.0, &r.header.1).call().map_err(|e| format!("{}: {e}", r.host))?;
        let body = resp.body_mut().with_config().limit(import::MAX_BYTES as u64).read_to_vec().map_err(|e| e.to_string())?;
        let list: Vec<Value> = serde_json::from_slice(&body).map_err(|_| format!("{} did not answer with issues", r.host))?;
        let done = list.len() < 100;
        all.extend(list);
        if done || all.len() >= import::MAX_ISSUES {
            break;
        }
    }
    drop(token);
    let bytes = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
    let team = a["team"].as_str().unwrap_or("").to_string();
    with(who, device, |w| w.import_bytes(&team, format, &bytes, None))
}

/// A token's text, written over when it is dropped
struct Secret(String);

impl Drop for Secret {
    fn drop(&mut self) {
        let mut b = std::mem::take(&mut self.0).into_bytes();
        b.fill(0);
        std::hint::black_box(&b);
    }
}

fn zeroize_on_drop(s: String) -> Secret {
    Secret(s)
}

/// Locking forgets it, as it forgets every other plaintext
pub fn forget() {
    *WORKSPACE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// Projects' part in the device's own work (commonty_app_device::hooks)
struct Hooks;

impl commonty_app_device::hooks::Service for Hooks {
    fn forget(&self, _device: &commonty_app_device::device::Device, _ended: u64) {
        forget();
    }
}

/// Projects told what the device does (services.rs)
pub fn register() {
    commonty_app_device::hooks::register("projects", &Hooks);
}
