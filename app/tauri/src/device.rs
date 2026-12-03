//! This device: its key store, its storage client while unlocked, the lock
//! and the settings. The device key is only ever read here, into memory that
//! is wiped, and never crosses to the window
use commonty_app_core::commands::{self, Status, Thing, View};
use commonty_app_core::lock::{Lock, Why};
use commonty_app_core::settings::Settings;
use commonty_app_keystore::{self as keystore, KeyStore};
use commonty_storage::client::Client;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

use crate::signin::{self, SignIn};

const DEVICE_KEY: &str = "device-key";

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct Inner {
    lock: Lock,
    client: Option<Client>,
    settings: Settings,
}

pub struct Device {
    dir: PathBuf,
    store: Box<dyn KeyStore>,
    sign_in: Box<dyn SignIn>,
    inner: Mutex<Inner>,
}

impl Inner {
    fn locked(&mut self, why: Option<Why>) {
        if why.is_some() {
            // the files' keys go with the client
            self.client = None;
        }
    }
}

impl Device {
    pub fn open(dir: &Path) -> Device {
        let settings = fs::read(dir.join("settings.json"))
            .map(|b| Settings::parse(&b))
            .unwrap_or_default();
        Device {
            dir: dir.to_path_buf(),
            store: keystore::open(dir),
            sign_in: Box::new(signin::NotYet),
            inner: Mutex::new(Inner {
                lock: Lock::new(settings.idle_minutes),
                client: None,
                settings,
            }),
        }
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        // a panic elsewhere leaves the state as it was; keep going
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn storage_dir(&self) -> PathBuf {
        self.dir.join("storage")
    }

    /// This device belongs to an account. TODO(sign-in): set by approval
    /// from a device already in; until then a storage client set up here
    pub fn set_up(&self) -> bool {
        self.storage_dir().join("key").exists()
    }

    pub fn settings(&self) -> Settings {
        self.inner().settings.clone()
    }

    pub fn status(&self) -> Status {
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        inner.locked(why);
        Status {
            set_up: self.set_up(),
            unlocked: inner.lock.is_unlocked(),
            needs_pin: self.store.needs_pin(),
            key_store: self.store.kind().to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            sign_in: self.sign_in.ways(),
            settings: inner.settings.clone(),
        }
    }

    /// Open the device key with the system's own check, then the files
    pub fn unlock(&self, pin: Option<&str>) -> Result<(), String> {
        if !self.set_up() {
            return Err("this device is not set up".into());
        }
        let pin = pin.filter(|p| !p.is_empty());
        // a lock that comes during the slow work below wins over this unlock
        let ticket = self.inner().lock.begin_unlock();
        let key = match self.store.get(DEVICE_KEY, pin).map_err(|e| e.to_string())? {
            Some(k) => k,
            None => {
                // the first unlock here makes the device's key
                let k = Zeroizing::new(random32()?.to_vec());
                self.store
                    .put(DEVICE_KEY, &k, pin)
                    .map_err(|e| e.to_string())?;
                k
            }
        };
        if key.len() != 32 {
            return Err("the device key is damaged".into());
        }
        // TODO(storage-keys): the client takes this key as its DeviceKey
        // (storage-keys' keys::DeviceKey, backed by the key store) instead of
        // reading its own key file, as main's client does
        drop(key);
        let client = Client::open(&self.storage_dir()).map_err(|e| e.to_string())?;
        let mut inner = self.inner();
        if !inner.lock.finish_unlock(ticket, now()) {
            // the client and its keys are dropped here
            return Err("locked again while unlocking".into());
        }
        inner.client = Some(client);
        Ok(())
    }

    pub fn lock(&self, why: Why) {
        let mut inner = self.inner();
        let why = inner.lock.lock(why);
        inner.locked(why);
    }

    pub fn activity(&self) {
        let mut inner = self.inner();
        let why = inner.lock.activity(now());
        inner.locked(why);
    }

    /// Lock if idle too long; true when this locked it
    pub fn tick(&self) -> bool {
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        inner.locked(why);
        why.is_some()
    }

    fn with_client<T>(&self, f: impl FnOnce(&Client) -> Result<T, String>) -> Result<T, String> {
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        inner.locked(why);
        match &inner.client {
            Some(c) if inner.lock.is_unlocked() => f(c),
            _ => Err("locked".into()),
        }
    }

    pub fn things(&self) -> Result<Vec<Thing>, String> {
        self.with_client(|c| {
            Ok(c.list()
                .into_iter()
                .map(|l| Thing {
                    name: l.name,
                    size: l.size,
                    time: l.time,
                })
                .collect())
        })
    }

    pub fn view(&self, name: &str) -> Result<View, String> {
        self.with_client(|c| {
            let bytes = c.get(name).map_err(|e| e.to_string())?;
            Ok(commands::view(name, &bytes))
        })
    }

    /// Saving while locked (docs/design/app.md, Using it): a new file is
    /// sealed to the account's public key, which needs no secret, and
    /// nothing is read until unlocked. For synced folders and photo backup;
    /// never a window command. TODO(storage-keys): its account chain gives
    /// the public key, and its client the sealing
    #[allow(dead_code)]
    pub fn save_locked(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let _ = (path, bytes);
        Err("saving while locked waits on per-device keys (storage-keys)".into())
    }

    pub fn sign_in(&self, way: &commands::SignIn) -> Result<(), String> {
        signin::run(self.sign_in.as_ref(), way)
    }

    pub fn set_setting(&self, name: &str, value: &serde_json::Value) -> Result<Settings, String> {
        let mut inner = self.inner();
        let mut next = inner.settings.clone();
        next.set(name, value)?;
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        fs::write(self.dir.join("settings.json"), bytes).map_err(|e| e.to_string())?;
        inner.lock.set_idle_minutes(next.idle_minutes);
        inner.settings = next.clone();
        Ok(next)
    }
}

fn random32() -> Result<[u8; 32], String> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|e| format!("no randomness: {e}"))?;
    Ok(b)
}
