//! This device: its key store, its storage client while unlocked, the lock
//! and the settings. The device key is only ever read here, into memory that
//! is wiped, and never crosses to the window
use commonty_app_core::commands::{self, Status, Thing, View};
use commonty_app_core::lock::{Lock, Why};
use commonty_app_core::settings::Settings;
use commonty_app_keystore::{self as keystore, KeyStore};
use commonty_storage::client::Client;
use commonty_storage::inbox;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::devkey::HeldKey;
use crate::net::Net;
use crate::signin::{self, SignIn};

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
    net: Net,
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
        Device::with_store(dir, keystore::open(dir))
    }

    pub fn with_store(dir: &Path, store: Box<dyn KeyStore>) -> Device {
        let settings = fs::read(dir.join("settings.json"))
            .map(|b| Settings::parse(&b))
            .unwrap_or_default();
        Device {
            dir: dir.to_path_buf(),
            store,
            sign_in: Box::new(signin::NotYet),
            net: Net::default(),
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
    /// (an account, or a master-key file from before per-device keys)
    pub fn set_up(&self) -> bool {
        let d = self.storage_dir();
        d.join("account").exists() || d.join("key").exists()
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

    /// Open the device key with the system's own check, then the files: the
    /// boxes reached, what was saved while locked taken in, and a sync
    pub fn unlock(&self, pin: Option<&str>) -> Result<(), String> {
        if !self.set_up() {
            return Err("this device is not set up".into());
        }
        let pin = pin.filter(|p| !p.is_empty());
        // a lock that comes during the slow work below wins over this unlock
        let ticket = self.inner().lock.begin_unlock();
        let key = HeldKey::load(self.store.as_ref(), pin)?;
        let mut client =
            Client::open_with(&self.storage_dir(), Arc::new(key)).map_err(|e| e.to_string())?;
        self.net.connect(&mut client);
        self.net.locate(&mut client);
        if let Err(e) = client.take_inbox() {
            eprintln!("saved while locked, not taken in yet: {e}");
        }
        // offline is not an error: the files on this device still open
        if let Err(e) = client.sync() {
            eprintln!("sync: {e}");
        }
        // the account the boxes hold dropped this device: it was revoked
        let me = client.device_key().public();
        let by_recovery = client.access().signer.public() == client.owner();
        if client.account().member(&me).is_none() && !by_recovery {
            return Err("this device was removed from the account".into());
        }
        // boxes another device added, and this device's own key once listed
        self.net.connect(&mut client);
        if client.account().member(&client.device_key().public()).is_some() {
            let left = leftover_keys(&self.storage_dir());
            if !left.is_empty() {
                eprintln!(
                    "no longer used, remove them (app/NOTES.md): {}",
                    left.join(", ")
                );
            }
        }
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
    /// sealed to the account's public key for the current generation, which
    /// needs no secret, and nothing is read until unlocked (storage's
    /// inbox.rs); unlocked, it is saved at once. For synced folders and
    /// photo backup; never a window command
    #[allow(dead_code)]
    pub fn save_locked(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let mut inner = self.inner();
        let why = inner.lock.tick(now());
        inner.locked(why);
        if inner.lock.is_unlocked() {
            if let Some(c) = inner.client.as_mut() {
                c.put(path, bytes).map_err(|e| e.to_string())?;
                return c.save().map_err(|e| e.to_string());
            }
        }
        inbox::save_locked(&self.storage_dir(), path, bytes, now())
            .map(|_| ())
            .map_err(|e| e.to_string())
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

/// Key files of earlier builds and of the time before per-device keys,
/// which nothing reads once the account lists this device's own key
pub fn leftover_keys(storage: &Path) -> Vec<String> {
    ["key", "recovery-pending", "device-key", "ring"]
        .into_iter()
        .filter(|f| storage.join(f).exists())
        .map(|f| storage.join(f).display().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_app_keystore::FileStore;
    use commonty_storage::keys::Keys;

    // an app folder as a device from before per-device keys left it
    fn old_device(dir: &Path) -> Keys {
        old_device_with(dir, None)
    }

    // the same, with a box: a folder here, as the storage command adds one
    fn old_device_with(dir: &Path, box_dir: Option<&Path>) -> Keys {
        let storage = dir.join("storage");
        let keys = Keys::generate().unwrap();
        let mut c = Client::create(&storage, "phone", keys.clone()).unwrap();
        if let Some(b) = box_dir {
            c.add_box(b, "r", "h", "box").unwrap();
        }
        c.put("notes.txt", b"kept").unwrap();
        c.save().unwrap();
        drop(c);
        for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] {
            let _ = fs::remove_file(storage.join(f));
        }
        fs::write(storage.join("key"), keys.master()).unwrap();
        keys
    }

    fn device(dir: &Path) -> Device {
        Device::with_store(dir, Box::new(FileStore::new(dir.join("keys"))))
    }

    #[test]
    fn unlocks_with_the_key_store_and_saves_while_locked() {
        let tmp = tempfile::tempdir().unwrap();
        old_device(tmp.path());
        let d = device(tmp.path());
        assert!(d.set_up());
        assert!(d.things().is_err());
        assert!(d.unlock(None).is_err(), "the file store wants its PIN");
        d.unlock(Some("4321")).unwrap();
        assert_eq!(d.view("notes.txt").unwrap().text.as_deref(), Some("kept"));
        d.lock(Why::Asked);
        assert!(d.things().is_err());

        // locked: sealed to the account's key, opened at the next unlock
        d.save_locked("photos/a.txt", b"taken while locked").unwrap();
        assert!(d.view("photos/a.txt").is_err());
        assert!(d.unlock(Some("0000")).is_err(), "a wrong PIN opens nothing");
        d.unlock(Some("4321")).unwrap();
        assert_eq!(
            d.view("photos/a.txt").unwrap().text.as_deref(),
            Some("taken while locked")
        );
        // unlocked, it is saved at once
        d.save_locked("photos/b.txt", b"b").unwrap();
        assert_eq!(d.view("photos/b.txt").unwrap().text.as_deref(), Some("b"));

        let storage = tmp.path().join("storage");
        for f in ["device-key", "ring", "recovery-pending"] {
            assert!(!storage.join(f).exists(), "{f} written");
        }
    }

    #[test]
    fn a_revoked_device_no_longer_unlocks() {
        let tmp = tempfile::tempdir().unwrap();
        let box_dir = tmp.path().join("box");
        let keys = old_device_with(tmp.path(), Some(&box_dir));
        let d = device(tmp.path());
        // reaching the box adds this device's own key to the account
        d.unlock(Some("4321")).unwrap();
        assert!(!leftover_keys(&tmp.path().join("storage")).is_empty());
        d.lock(Why::Asked);
        // another device of the owner revokes it
        let mut other = Client::create(&tmp.path().join("other"), "laptop", keys).unwrap();
        other.add_box(&box_dir, "r", "h", "box").unwrap();
        other.sync().unwrap();
        other.revoke("phone").unwrap();
        let err = d.unlock(Some("4321")).unwrap_err();
        assert!(err.contains("removed") || err.contains("revoked"), "{err}");
        assert!(d.things().is_err());
    }

    #[test]
    fn a_device_never_set_up_does_not_unlock() {
        let tmp = tempfile::tempdir().unwrap();
        let d = device(tmp.path());
        assert!(!d.set_up());
        assert!(d.unlock(Some("1")).is_err());
        assert!(d.save_locked("a", b"b").is_err());
    }
}
