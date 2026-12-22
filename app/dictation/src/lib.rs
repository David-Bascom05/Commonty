//! Dictation in the app (docs/design/dictation.md, The app): the window's
//! `dictation` command. Settings, the vocabulary, history, and the library
//! of meetings and notes are sealed files in the member's own storage
//! (`.commonty/dictation/`, `dictation/`); the rules and every check on what
//! the window sends are `commonty_voice::api`, which the tests run.
use commonty_app_device::device::{now, Device};
use commonty_voice::api::{Api, Files};
use serde_json::Value;

struct Own<'a>(&'a Device);

impl Files for Own<'_> {
    fn get(&self, path: &str) -> Option<Vec<u8>> {
        self.0.with_client(|c| c.get(path).map_err(|e| e.to_string())).ok()
    }

    fn put(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.with_client_lent(|c| {
            c.put(path, bytes).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }

    fn remove(&self, path: &str) -> Result<(), String> {
        self.0.with_client_lent(|c| {
            c.delete(path).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }

    fn list(&self, prefix: &str) -> Vec<String> {
        self.0
            .with_client(|c| Ok(c.list().into_iter().filter(|l| l.path.starts_with(prefix) && !l.conflict).map(|l| l.path.clone()).collect()))
            .unwrap_or_default()
    }
}

/// What this crate adds to the device
pub mod prelude {
    pub use crate::DictationExt;
}

pub trait DictationExt {
    fn dictation(&self, action: &Value) -> Result<Value, String>;
}

impl DictationExt for Device {
    /// The window's `dictation` command
    fn dictation(&self, action: &Value) -> Result<Value, String> {
        let id = self
            .with_client(|c| Ok(c.device_key().public()))
            .map(|k| hex::encode(k).chars().take(16).collect::<String>())
            .map_err(|_| "locked".to_string())?;
        let api = Api { files: &Own(self), now: now(), device: &id, phone: cfg!(target_os = "android"), mac: cfg!(target_os = "macos") };
        api.run(action)
    }
}
