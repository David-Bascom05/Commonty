//! Passwords in the app (docs/design/passwords.md): the Bitwarden server's
//! host. Its records are files under `.commonty/passwords/` in the member's
//! own storage, sealed like any other; its PIN step is the key store's own
//! check of the device's Bitwarden keys; its questions reach the window as
//! events
use crate::device::Device;
use commonty_passwords::api::Host;
use commonty_passwords::sso::App;
use commonty_passwords::vault::{Store, Stored};
use std::sync::Arc;
use tauri::{AppHandle, Manager};

/// Where the records live in the member's storage
pub const FOLDER: &str = ".commonty/passwords/";

fn tell(app: &AppHandle, js: &str) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval(js);
    }
}

/// The window brought forward with the PIN step for a Bitwarden app
fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        #[cfg(desktop)]
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub struct PwHost(pub AppHandle);

impl Host for PwHost {
    fn store(&self) -> Option<Arc<dyn Store>> {
        let d = self.0.state::<Device>();
        d.session()?;
        Some(Arc::new(DeviceStore(self.0.clone())))
    }

    fn member(&self) -> Option<(String, String)> {
        let b = self.0.state::<Device>().bound()?;
        Some((b.username.clone(), b.username))
    }

    fn asked(&self, id: &str, app: App) {
        show(&self.0);
        let detail = serde_json::json!({ "id": id, "app": app.words() });
        tell(&self.0, &format!("window.dispatchEvent(new CustomEvent('commonty-passwords-ask', {{ detail: {detail} }}));"));
    }

    fn code(&self, code: &str) {
        show(&self.0);
        let detail = serde_json::json!({ "code": code });
        tell(&self.0, &format!("window.dispatchEvent(new CustomEvent('commonty-passwords-code', {{ detail: {detail} }}));"));
    }

    fn closed(&self) {
        tell(&self.0, "window.dispatchEvent(new CustomEvent('commonty-passwords-closed'));");
    }

    fn icons_on(&self) -> bool {
        self.0.state::<Device>().settings().passwords_icons
    }

    fn icon_fetcher(&self) -> Option<Arc<dyn commonty_passwords::icons::Fetch>> {
        Some(Arc::new(crate::passwords_icons::Web))
    }

    fn data_dir(&self) -> Option<std::path::PathBuf> {
        Some(self.0.state::<Device>().dir.clone())
    }
}

/// The member's storage, as the server's records see it
pub struct DeviceStore(AppHandle);

fn path(name: &str) -> Result<String, String> {
    let ok = !name.is_empty() && name.len() <= 200 && !name.contains("..") && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_./".contains(&c));
    ok.then(|| format!("{FOLDER}{name}")).ok_or_else(|| format!("not a Passwords file: {name:?}"))
}

impl Store for DeviceStore {
    fn load(&self) -> Result<Vec<Stored>, String> {
        let d = self.0.state::<Device>();
        d.with_client(|c| {
            let mut out = Vec::new();
            for l in c.list() {
                let Some(rest) = l.path.strip_prefix(FOLDER) else { continue };
                // attachments are fetched when one is asked for
                if rest.starts_with("files/") {
                    continue;
                }
                let bytes = c.get(&l.name).map_err(|e| e.to_string())?;
                // a conflict copy is listed under its own name beside the path
                let conflict = l.conflict.then(|| l.name.rsplit('/').next().unwrap_or(&l.name).to_string());
                out.push(Stored { name: rest.to_string(), bytes, conflict });
            }
            Ok(out)
        })
    }

    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let p = path(name)?;
        self.0.state::<Device>().with_client_lent(|c| {
            c.put(&p, bytes).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }

    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        let p = path(name)?;
        self.0.state::<Device>().with_client(|c| {
            let l = c.list().into_iter().find(|l| l.path == p && !l.conflict).ok_or("no such file")?;
            c.get(&l.name).map_err(|e| e.to_string())
        })
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        // a conflict copy is deleted by its listed name
        let target = match name.split_once("#conflict:") {
            Some((of, copy)) => {
                let dir = path(of)?;
                let dir = dir.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
                format!("{dir}/{copy}")
            }
            None => path(name)?,
        };
        self.0.state::<Device>().with_client_lent(|c| {
            c.delete(&target).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }
}

impl Device {
    /// The PIN step's check (passwords.md, Keys and unlock): the key store's
    /// own, fresh, every time it is asked, with the device's Bitwarden keys
    /// read under the PIN (None the first time, before any were made)
    fn passwords_check(&self, pin: Option<&str>) -> Result<Option<Vec<u8>>, String> {
        check_in(self.store.as_ref(), crate::devkey::DEVICE_KEY, pin)
    }

    /// The Passwords screen opened with the PIN (the lock card over the page)
    pub(crate) fn passwords_unlock(&self, pin: Option<&str>) -> Result<(), String> {
        let pin = pin.filter(|p| !p.is_empty());
        let minutes = self.settings().passwords_minutes;
        self.passwords.unlock(
            minutes,
            || self.passwords_check(pin),
            |made| self.store.put(commonty_passwords::KEY_NAME, made, pin).map_err(|e| e.to_string()),
        )
    }

    /// A Bitwarden app's sign-in approved in the window: the check runs
    /// every time, whether or not Passwords is already open
    pub(crate) fn passwords_approve(&self, id: &str, pin: Option<&str>) -> Result<(), String> {
        let pin = pin.filter(|p| !p.is_empty());
        let minutes = self.settings().passwords_minutes;
        self.passwords.approve(
            id,
            minutes,
            || self.passwords_check(pin),
            |made| self.store.put(commonty_passwords::KEY_NAME, made, pin).map_err(|e| e.to_string()),
        )
    }
}

/// The PIN step's check against a key store: the PIN proven on the device's
/// own key first (the key store's check, under its lockout), so the first
/// use, before any Passwords keys exist, never takes a PIN unchecked; a
/// store whose key wants no PIN asks the system for the person. Then the
/// device's Bitwarden keys, if any were made
pub(crate) fn check_in(store: &dyn commonty_app_keystore::KeyStore, device_key: &str, pin: Option<&str>) -> Result<Option<Vec<u8>>, String> {
    if store.needs_pin() {
        let pin = pin.ok_or("enter your PIN")?;
        match store.get(device_key, Some(pin)) {
            Ok(Some(_)) => {}
            Ok(None) => return Err("this device's key is missing: sign in again".into()),
            Err(e) => return Err(e.to_string()),
        }
    } else {
        store.presence("Open your passwords").map_err(|e| e.to_string())?;
    }
    let kept = store.get(commonty_passwords::KEY_NAME, pin).map_err(|e| e.to_string())?;
    Ok(kept.map(|k| k.to_vec()))
}

#[cfg(test)]
mod tests {
    use commonty_app_keystore::{FileStore, KeyStore};

    // security review, 2026-12-20: on first use (no Passwords keys yet) a
    // wrong PIN is refused, checked on the device's own key; the right one
    // passes, and finds no Passwords keys yet
    #[test]
    fn first_use_checks_the_pin() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::new(dir.path().join("keys"));
        assert!(store.needs_pin());
        store.put(crate::devkey::DEVICE_KEY, &[7u8; 32], Some("123456")).unwrap();
        assert!(super::check_in(&store, crate::devkey::DEVICE_KEY, Some("654321")).is_err(), "a wrong PIN");
        assert!(super::check_in(&store, crate::devkey::DEVICE_KEY, None).is_err(), "no PIN");
        assert_eq!(super::check_in(&store, crate::devkey::DEVICE_KEY, Some("123456")).unwrap(), None);
        store.put(commonty_passwords::KEY_NAME, b"keys", Some("123456")).unwrap();
        assert_eq!(super::check_in(&store, crate::devkey::DEVICE_KEY, Some("123456")).unwrap().as_deref(), Some(&b"keys"[..]));
        // a device whose own key is gone is never taken as a first use
        let empty = FileStore::new(dir.path().join("none"));
        assert!(super::check_in(&empty, crate::devkey::DEVICE_KEY, Some("123456")).is_err());
    }

    #[test]
    fn paths_stay_inside() {
        assert_eq!(super::path("items/a.json").unwrap(), ".commonty/passwords/items/a.json");
        for bad in ["", "../x", "items/../../x", "a b", "items/a.json\n"] {
            assert!(super::path(bad).is_err(), "{bad:?}");
        }
    }
}
