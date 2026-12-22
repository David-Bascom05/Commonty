//! Pages (docs/design/pages.md): the window's `pages` command. The rules are
//! app-core's `pages.rs` (tested there against a map); this is storage and
//! this device's disk under them.
//!
//! Every edit is made durable on this device before the window's call
//! returns (a sealed journal in `pages/` of the app's folder), then goes to
//! storage in batches: one object for everything typed since the last flush,
//! two idle seconds after the last edit or ten while typing, and at every
//! sync. A save that fails, a lock or a crash loses nothing: the journal and
//! the sealed copy of every document are read back at the next unlock.
//! Each update is signed with this device's key and written as an object of
//! its own, `.commonty/pages/<doc>/u/<device>/<seq>`, so two devices never
//! write one path; every sync reads what the others wrote, checking each
//! before it is taken. Choices (Settings, Pages) are one small file, the
//! later write standing
use commonty_app_core::pages::{Chain, Objects, Pages};
use commonty_app_device::device::Device;
use commonty_storage::keys::{seal_to, Key};
use commonty_storage::Client;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;

const PREFS: &str = ".commonty/pages-prefs";

// the open documents, while unlocked, with where this device keeps its copy
struct Open {
    pages: Pages,
    dir: PathBuf,
    seal: Key,
    device: [u8; 32],
}

static STATE: Mutex<Option<Open>> = Mutex::new(None);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

// a file of this device's own, sealed to its key, on disk (and synced) before this returns
fn keep_file(dir: &std::path::Path, seal: &Key, name: &str, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let sealed = seal_to(seal, bytes).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{name}.tmp"));
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    f.write_all(&sealed).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(name)).map_err(|e| e.to_string())
}

// storage and this device's disk, as Pages asks for them
struct Boxes<'a> {
    client: &'a mut Client,
    dir: &'a std::path::Path,
    seal: Key,
}

impl Objects for Boxes<'_> {
    fn list(&self, prefix: &str) -> Vec<String> {
        self.client.list().into_iter().filter(|l| !l.conflict && l.path.starts_with(prefix)).map(|l| l.path).collect()
    }
    fn age_secs(&self, path: &str) -> Option<u64> {
        let now = self.client.now();
        self.client.list().into_iter().find(|l| l.path == path).map(|l| now.saturating_sub(l.time))
    }
    fn get(&self, path: &str) -> Result<Vec<u8>, String> {
        self.client.get(path).map_err(|e| e.to_string())
    }
    fn put(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.client.put(path, bytes).map(|_| ()).map_err(|e| e.to_string())
    }
    fn delete(&mut self, path: &str) -> Result<(), String> {
        self.client.delete(path).map_err(|e| e.to_string())
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.client.device_key().sign(message)
    }
    fn device(&self) -> [u8; 32] {
        self.client.device_key().public()
    }
    fn chain(&self) -> Chain {
        let a = self.client.account();
        Chain { start: a.start, links: a.links.iter().map(|l| l.devices.iter().map(|d| d.sign).collect()).collect() }
    }
    fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        keep_file(self.dir, &self.seal, name, bytes)
    }
    fn kept(&self, name: &str) -> Option<Vec<u8>> {
        let sealed = std::fs::read(self.dir.join(name)).ok()?;
        self.client.device_key().unseal(&sealed).ok()
    }
}

// this device's disk alone, when there is no client (a lock, a busy client)
struct Disk<'a> {
    dir: &'a std::path::Path,
    seal: Key,
    device: [u8; 32],
}

impl Objects for Disk<'_> {
    fn list(&self, _prefix: &str) -> Vec<String> {
        vec![]
    }
    fn get(&self, _path: &str) -> Result<Vec<u8>, String> {
        Err("not here".into())
    }
    fn put(&mut self, _path: &str, _bytes: &[u8]) -> Result<(), String> {
        Err("no connection to storage".into())
    }
    fn sign(&self, _message: &[u8]) -> [u8; 64] {
        [0; 64]
    }
    fn device(&self) -> [u8; 32] {
        self.device
    }
    fn chain(&self) -> Chain {
        Chain::default()
    }
    fn keep(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        keep_file(self.dir, &self.seal, name, bytes)
    }
    fn kept(&self, _name: &str) -> Option<Vec<u8>> {
        None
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

/// What the window may change in Pages: kept at once, and written to storage within seconds
pub fn writes(action: &Value) -> bool {
    matches!(action["do"].as_str(), Some("edit" | "db_edit" | "comment_add" | "comment_reply" | "comment_resolve" | "add_page" | "duplicate" | "history_restore" | "import_folder" | "import_enex" | "move_page" | "delete_page" | "prefs" | "import"))
}

/// Locked: every document is kept whole on this device, then leaves memory
pub fn forget() {
    let open = STATE.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(mut o) = open {
        let mut disk = Disk { dir: &o.dir, seal: o.seal, device: o.device };
        if let Err(e) = o.pages.save(&mut disk, true) {
            eprintln!("pages: could not keep the documents at the lock: {e}");
        }
    }
}

/// The window's `pages` command
pub trait PagesExt {
    fn pages(&self, action: &Value) -> Result<Value, String>;
}

// How long the window waits for the client (a sync or the unlock's own work has it)
// before it gives up: Pages opens by itself when the client is back
const OPEN_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

// Reads what this device kept, then storage's, into a fresh Pages: with the client
fn open_with(dir: PathBuf, client: &mut Client) -> Open {
    let (me, seal) = (client.device_key().public(), client.device_key().seal_public());
    let mut pages = Pages::new(me);
    let mut b = Boxes { client, dir: &dir, seal };
    if let Err(e) = pages.restore(&b) { eprintln!("pages: what was kept here could not be read: {e}"); }
    read_prefs(&mut pages, b.client);
    if let Err(e) = pages.pull(&b) { eprintln!("pages: read what is stored: {e}"); }
    let _ = &mut b;
    Open { pages, dir, seal, device: me }
}

impl PagesExt for Device {
    fn pages(&self, action: &Value) -> Result<Value, String> {
        let begun = std::time::Instant::now();
        // the first call after an unlock can land while the unlock's sync has the
        // client: wait for it, then open
        loop {
            self.unlocked_here()?;
            let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
            if state.is_some() { break; }
            let dir = self.dir.join("pages");
            match self.with_client_away(|c| open_with(dir, c)) {
                Some(open) => { *state = Some(open); break; }
                None => {
                    drop(state);
                    if begun.elapsed() > OPEN_WAIT { return Err("Pages is busy, try again".into()); }
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
            }
        }
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(o) = state.as_mut() else { return Err("locked".into()) };
        let out = o.pages.handle(action)?;
        if writes(action) {
            // kept on this device before the window hears back: a failed save, a lock or a crash after this loses nothing
            let mut disk = Disk { dir: &o.dir, seal: o.seal, device: o.device };
            o.pages.after_edit(&mut disk, now_ms()).map_err(|e| format!("could not keep the change on this device: {e}"))?;
            let prefs = json!({ "resume": o.pages.prefs.resume, "shortcuts": o.pages.prefs.shortcuts }).to_string();
            let is_prefs = action["do"] == "prefs";
            let (pages, dir, seal) = (&mut o.pages, &o.dir, o.seal);
            let saved = self.with_client_away(|c| {
                let mut b = Boxes { client: c, dir, seal };
                if is_prefs { b.put(PREFS, prefs.as_bytes())?; }
                pages.flush_if_due(&mut b, now_ms(), false)?;
                b.client.save().map_err(|e| e.to_string())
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

/// During a sync: what this device has not written goes out, what the
/// others wrote comes in, and a snapshot goes out where one is due
fn sync_pages(dir: &std::path::Path, client: &mut Client) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    // a sync at unlock reaches what was kept before the page was opened: opened here, no
    // rule that Pages must have been
    if state.is_none() {
        let kept = dir.join("pages");
        if !kept.exists() { return; }
        *state = Some(open_with(kept, client));
    }
    let Some(o) = state.as_mut() else { return };
    let mut b = Boxes { client, dir: &o.dir, seal: o.seal };
    let p = &mut o.pages;
    if let Err(e) = p.push(&mut b).and_then(|_| p.pull(&b)).and_then(|_| p.push(&mut b)).and_then(|_| b.client.save().map_err(|e| e.to_string())) {
        eprintln!("pages: left for the next sync: {e}");
    }
}

struct PagesService;

impl commonty_app_device::hooks::Service for PagesService {
    fn forget(&self, _device: &Device) {
        forget();
    }
    fn after_sync(&self, dir: &std::path::Path, client: &mut Client) {
        sync_pages(dir, client);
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
