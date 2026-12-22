//! Pages (docs/design/pages.md): the window's `pages` command. The rules are
//! app-core's `pages.rs` (tested there against a map); this is storage under
//! them. Each update is signed with this device's key and written as an
//! object of its own, `.commonty/pages/<doc>/u/<device>/<seq>`, so two
//! devices never write one path; every sync reads what the others wrote,
//! checking each before it is taken. Choices (Settings, Pages) are one small
//! file, the later write standing
use commonty_app_core::pages::{Objects, Pages};
use commonty_app_device::device::Device;
use commonty_storage::Client;
use serde_json::{json, Value};
use std::sync::Mutex;

const PREFS: &str = ".commonty/pages-prefs";

// the open documents, while unlocked
static STATE: Mutex<Option<Pages>> = Mutex::new(None);

struct Boxes<'a>(&'a mut Client);

impl Objects for Boxes<'_> {
    fn list(&self, prefix: &str) -> Vec<String> {
        self.0.list().into_iter().filter(|l| !l.conflict && l.path.starts_with(prefix)).map(|l| l.path).collect()
    }
    fn get(&self, path: &str) -> Result<Vec<u8>, String> {
        self.0.get(path).map_err(|e| e.to_string())
    }
    fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.put(path, bytes).map(|_| ()).map_err(|e| e.to_string())
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.0.device_key().sign(message)
    }
    fn device(&self) -> [u8; 32] {
        self.0.device_key().public()
    }
    fn member(&self, device: &[u8; 32]) -> bool {
        self.0.account().member(device).is_some()
    }
}

fn read_prefs(p: &mut Pages, c: &Client) {
    if let Ok(bytes) = c.get(PREFS) {
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
            p.prefs.resume = v["resume"].as_bool();
            p.prefs.shortcuts = v["shortcuts"].as_bool();
        }
    }
}

// what the window may change in Pages and so must be written behind
fn writes(action: &Value) -> bool {
    matches!(action["do"].as_str(), Some("edit" | "db_edit" | "comment_add" | "comment_reply" | "comment_resolve" | "add_page" | "duplicate" | "history_restore" | "import_folder" | "import_enex" | "move_page" | "delete_page" | "prefs" | "import"))
}

/// Locked: the documents leave memory
pub fn forget() {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The window's `pages` command
pub trait PagesExt {
    fn pages(&self, action: &Value) -> Result<Value, String>;
}

impl PagesExt for Device {
    fn pages(&self, action: &Value) -> Result<Value, String> {
        self.unlocked_here()?;
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if state.is_none() {
            let me = self.with_client(|c| Ok(c.device_key().public()))?;
            let mut p = Pages::new(me);
            let read = self.with_client_away(|c| {
                read_prefs(&mut p, c);
                p.pull(&Boxes(c))
            });
            if let Some(Err(e)) = read {
                eprintln!("pages: read what is stored: {e}");
            }
            *state = Some(p);
        }
        let p = state.as_mut().expect("just opened");
        let out = p.handle(action)?;
        if writes(action) {
            let prefs = json!({ "resume": p.prefs.resume, "shortcuts": p.prefs.shortcuts }).to_string();
            let saved = self.with_client_away(|c| {
                let mut b = Boxes(c);
                p.push(&mut b)?;
                if action["do"] == "prefs" {
                    b.put(PREFS, prefs.as_bytes())?;
                }
                b.0.save().map_err(|e| e.to_string())
            });
            match saved {
                Some(Err(e)) => eprintln!("pages: kept here, saved at the next sync: {e}"),
                None => eprintln!("pages: kept here, saved at the next sync"),
                Some(Ok(())) => {}
            }
        }
        Ok(out)
    }
}

/// During a sync: what this device has not written goes out, and what the
/// others wrote comes in
fn sync_pages(client: &mut Client) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(p) = state.as_mut() else { return };
    let mut b = Boxes(client);
    if let Err(e) = p.push(&mut b).and_then(|_| p.pull(&b)).and_then(|_| b.0.save().map_err(|e| e.to_string())) {
        eprintln!("pages: left for the next sync: {e}");
    }
}

struct PagesService;

impl commonty_app_device::hooks::Service for PagesService {
    fn forget(&self, _device: &Device) {
        forget();
    }
    fn after_sync(&self, client: &mut Client) {
        sync_pages(client);
    }
}

/// Tell the device what Pages keeps and what it must hear of
pub fn register() {
    commonty_app_device::hooks::register("pages", &PagesService);
}

/// What this crate adds to the device
pub mod prelude {
    pub use crate::PagesExt;
}
