//! Passwords (docs/design/passwords.md): the Bitwarden-compatible server
//! inside the Commonty app, answering only this device's Bitwarden apps on
//! loopback, behind a secret of its own and the device's certificate
//! (commonty-loopback). Items and folders are records in the member's
//! storage; the Bitwarden encryption the apps expect is made here, with
//! keys that never leave the device

pub mod api;
pub mod cipher;
pub mod draft;
pub mod crypto;
pub mod emergency;
pub mod endings;
pub mod codes;
pub mod details;
pub mod fit;
pub mod made;
pub mod rush;
pub mod hub;
pub mod icons;
pub mod import;
pub mod sends;
pub mod sharing;
pub mod keys;
pub mod leaks;
pub mod passkey;
pub mod qr;
pub mod recent;
pub mod sso;
pub mod tokens;
pub mod versions;
pub mod vault;

use api::{Api, Host};
use commonty_loopback::http::{Request, Response};
use commonty_loopback::server::{Ctx, Handler, Server, Service, State, EXTENSION_ORIGINS};
use commonty_loopback::{kept, owner, Certificate, StoreView};
use keys::DeviceKeys;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use commonty_loopback::SUPPORTED;

/// The service's name among the device's loopback services
pub const SERVICE: &str = "passwords";
/// The key store's name for the device's Bitwarden keys
pub const KEY_NAME: &str = "passwords-keys";
/// "Stay open for", in minutes (0: until Commonty locks); the default is an
/// hour (David, 2026-12-20)
pub const STAY_OPEN: &[u32] = &[15, 60, 240, 0];
pub const DEFAULT_STAY_OPEN: u32 = 60;

/// What Settings, Passwords shows
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub supported: bool,
    pub set_up: bool,
    pub running: bool,
    /// the address to paste into each Bitwarden app
    pub address: Option<String>,
    /// why the server is not running, when it should be
    pub problem: Option<String>,
    pub stores: Vec<StoreView>,
    /// the other end's user is checked here (not on Android)
    pub owner_checked: bool,
    /// the PIN step was done and Passwords is open now
    pub open: bool,
    /// Bitwarden apps waiting for the PIN step: (id, the app in words)
    pub waiting: Vec<(String, String)>,
    /// Bitwarden apps signed in: (session, app, device name)
    pub signed_in: Vec<(String, String, String)>,
    /// apps connected to the notifications hub now
    pub connected: usize,
}

struct Shared(Arc<Api>);

impl Handler for Shared {
    fn handle(&self, req: &Request, ctx: &Ctx) -> Response {
        self.0.handle(req, ctx)
    }

    fn most_body(&self) -> usize {
        self.0.most_body()
    }

    // every method of the handler is forwarded: one left out would fall back to its default
    fn spool(&self, req: &Request, ctx: &Ctx) -> Option<commonty_loopback::server::Spooling> {
        self.0.spool(req, ctx)
    }

    fn handle_spooled(&self, req: &Request, ctx: &Ctx, body: commonty_loopback::http::Spool) -> Response {
        self.0.handle_spooled(req, ctx, body)
    }
}

/// Passwords on this device: its address, its running server, its API
pub struct Passwords {
    dir: PathBuf,
    cert: Arc<Certificate>,
    api: OnceLock<Arc<Api>>,
    server: Mutex<Option<Server>>,
    problem: Mutex<Option<String>>,
    unlocked: Mutex<bool>,
}

impl Passwords {
    /// `dir` is the app's data folder; `cert` the device's certificate,
    /// shared with the other loopback services
    pub fn new(dir: &Path, cert: Arc<Certificate>) -> Passwords {
        Passwords { dir: dir.to_path_buf(), cert, api: OnceLock::new(), server: Mutex::new(None), problem: Mutex::new(None), unlocked: Mutex::new(false) }
    }

    /// The device's own data folder, which this server was made with
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The app around the server, once it is there (before `start_if_set_up`)
    pub fn attach(&self, host: Arc<dyn Host>) {
        let _ = self.api.set(Arc::new(Api::new(host)));
    }

    pub fn api(&self) -> Option<&Arc<Api>> {
        self.api.get()
    }

    fn lock_server(&self) -> std::sync::MutexGuard<'_, Option<Server>> {
        self.server.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_problem(&self, p: Option<String>) {
        *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = p;
    }

    fn state(&self) -> State {
        if *self.unlocked.lock().unwrap_or_else(|e| e.into_inner()) {
            State::Closed
        } else {
            State::Locked
        }
    }

    fn start(&self, service: Service) {
        let mut s = self.lock_server();
        *s = None;
        let Some(api) = self.api.get().cloned() else {
            self.set_problem(Some("the app is still starting".into()));
            return;
        };
        let Some(made) = self.cert.get() else {
            self.set_problem(Some("the device's certificate is missing: set Passwords up again".into()));
            return;
        };
        match Server::start(service, &made, EXTENSION_ORIGINS, Box::new(Shared(api))) {
            Ok(server) => {
                server.set_state(self.state());
                *s = Some(server);
                self.set_problem(None);
            }
            Err(e) => self.set_problem(Some(e)),
        }
    }

    /// At the app's start: the server runs if Passwords was set up here
    pub fn start_if_set_up(&self) {
        if !SUPPORTED {
            return;
        }
        if let Some(service) = kept::read_service(&self.dir, SERVICE) {
            self.start(service);
        }
    }

    /// Settings, Passwords, Set up: the device's certificate (made if no
    /// service has one yet), a new port and secret, and the authority put
    /// in every store found (the person's press is the OK)
    pub fn set_up(&self) -> Result<Status, String> {
        if !SUPPORTED {
            return Err("Passwords is not on this system yet".into());
        }
        self.cert.ensure()?;
        let service = Service::new()?;
        kept::write_service(&self.dir, SERVICE, &service)?;
        self.start(service);
        self.cert.trust()?;
        Ok(self.status())
    }

    /// The authority into every store found that lacks it
    pub fn trust(&self) -> Result<Status, String> {
        if kept::read_service(&self.dir, SERVICE).is_none() {
            return Err("Passwords is not set up on this device".into());
        }
        self.cert.trust()?;
        Ok(self.status())
    }

    /// The authority, as a PEM file for the command line client
    /// (NODE_EXTRA_CA_CERTS)
    pub fn authority_pem(&self) -> Option<String> {
        use base64::{engine::general_purpose::STANDARD as B64, Engine};
        let ca = self.cert.get()?.ca;
        let b = B64.encode(ca);
        let lines: Vec<&str> = b.as_bytes().chunks(64).map(|c| std::str::from_utf8(c).unwrap_or("")).collect();
        Some(format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", lines.join("\n")))
    }

    /// Turned off: the server stops; the setup is kept for turning it on again
    pub fn stop(&self) {
        self.close();
        *self.lock_server() = None;
    }

    /// Removing Passwords from this device: the server stops and its address
    /// is forgotten; the certificate too, out of every store, when no other
    /// loopback service uses it
    pub fn remove(&self) -> Result<(), String> {
        self.stop();
        kept::forget_service(&self.dir, SERVICE)?;
        self.cert.forget_if_unused()
    }

    /// The PIN step done: the device's Bitwarden keys (made now when the key
    /// store had none: the bytes to keep come back), open for `minutes`
    /// (0: until Commonty locks), measured from now on the monotonic clock
    pub fn open(&self, kept_keys: Option<&[u8]>, minutes: u32) -> Result<Option<Vec<u8>>, String> {
        let api = self.api.get().ok_or("the app is still starting")?;
        if !*self.unlocked.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err("Commonty is locked".into());
        }
        let (keys, made) = match kept_keys {
            Some(b) => (DeviceKeys::from_bytes(b).map_err(|e| e.to_string())?, None),
            None => {
                let k = DeviceKeys::new().map_err(|e| e.to_string())?;
                let b = k.to_bytes().to_vec();
                (k, Some(b))
            }
        };
        let until = (minutes > 0).then(|| Instant::now() + Duration::from_secs(u64::from(minutes) * 60));
        api.set_minutes(minutes);
        api.open(keys, until)?;
        Ok(made)
    }

    /// A Bitwarden app's sign-in approved: the PIN step's check (`check`, the
    /// key store's own, giving the kept keys if there are any) runs every
    /// time, Passwords open or not; only opening the keys again is skipped
    /// when it is open. Keys made now are handed to `keep`; so are those it is
    /// open with, where none could be read. True where they were made now
    pub fn approve(
        &self,
        id: &str,
        minutes: u32,
        check: impl FnOnce() -> Result<Option<Vec<u8>>, String>,
        keep: impl FnOnce(&[u8]) -> Result<(), String>,
    ) -> Result<bool, String> {
        let made = self.unlock(minutes, check, keep)?;
        self.api.get().ok_or("the app is still starting")?.approve(id)?;
        Ok(made)
    }

    /// The Passwords screen's own unlock (no Bitwarden app asking): the key
    /// store's check, then the keys opened for the member's time. As `approve`
    pub fn unlock(
        &self,
        minutes: u32,
        check: impl FnOnce() -> Result<Option<Vec<u8>>, String>,
        keep: impl FnOnce(&[u8]) -> Result<(), String>,
    ) -> Result<bool, String> {
        let api = self.api.get().ok_or("the app is still starting")?.clone();
        let kept = check()?;
        if let Some(now) = api.key_bytes() {
            if kept.is_none() {
                keep(&now).map_err(|e| format!("the keys could not be kept: {e}"))?;
            }
            return Ok(false);
        }
        let Some(made) = self.open(kept.as_deref(), minutes)? else { return Ok(false) };
        if let Err(e) = keep(&made) {
            self.close();
            return Err(format!("the keys could not be kept: {e}"));
        }
        Ok(true)
    }

    /// Passwords closed (its time, or by hand): tokens refused, apps logged out
    pub fn close(&self) {
        if let Some(api) = self.api.get() {
            api.close();
        }
    }

    pub fn status(&self) -> Status {
        let service = kept::read_service(&self.dir, SERVICE);
        let running = self.lock_server().is_some();
        let api = self.api.get();
        Status {
            supported: SUPPORTED,
            set_up: service.is_some(),
            running,
            address: service.as_ref().map(Service::address),
            problem: if running { None } else { self.problem.lock().unwrap_or_else(|e| e.into_inner()).clone() },
            stores: if service.is_some() { self.cert.status() } else { vec![] },
            owner_checked: owner::checked_here(),
            open: api.is_some_and(|a| a.is_open()),
            waiting: api.map(|a| a.waiting().into_iter().map(|(i, w)| (i, w.to_string())).collect()).unwrap_or_default(),
            signed_in: api.map(|a| a.signed_in().into_iter().map(|(i, w, d)| (i, w.to_string(), d)).collect()).unwrap_or_default(),
            connected: api.map(|a| a.hub.connected()).unwrap_or(0),
        }
    }

    /// Commonty locked: Passwords closes, every call 401 until it unlocks
    pub fn locked(&self) {
        *self.unlocked.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.close();
        if let Some(s) = self.lock_server().as_ref() {
            s.set_state(State::Locked);
        }
    }

    /// Commonty unlocked: Passwords is closed until its PIN step
    pub fn unlocked(&self) {
        *self.unlocked.lock().unwrap_or_else(|e| e.into_inner()) = true;
        if let Some(s) = self.lock_server().as_ref() {
            if s.state() == State::Locked {
                s.set_state(State::Closed);
            }
        }
    }

    /// Storage synced: the open index reads the records again
    pub fn synced(&self) {
        if let Some(api) = self.api.get() {
            api.synced();
        }
    }
}
