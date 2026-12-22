//! Passwords in the app (docs/design/passwords.md): the Bitwarden server's
//! host. Its records are files under `.commonty/passwords/` in the member's
//! own storage, sealed like any other; its PIN step is the key store's own
//! check of the device's Bitwarden keys; its questions reach the window as
//! events, through the `Shell` the window gives it
use commonty_app_device::device::Device;
use commonty_app_device::devkey::DEVICE_KEY;
use commonty_passwords::api::Host;
use commonty_passwords::sso::App;
use commonty_passwords::vault::{Store, Stored};
use commonty_passwords::Passwords;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Where the records live in the member's storage
pub const FOLDER: &str = ".commonty/passwords/";

/// The window around the server: the device (the server's threads reach it
/// when they need the member's storage), events to the page, and the window
/// brought forward with a PIN step
pub trait Shell: Send + Sync {
    fn device(&self, f: &mut dyn FnMut(&Device));
    /// A script run in the window
    fn tell(&self, js: &str);
    fn show(&self);
}

/// The platform's fingerprint reader (Windows Hello, Touch ID, Android's biometric prompt), given
/// by the window's shell where the platform has one
pub trait Biometric: Send + Sync {
    /// Whether this device has a reader with a fingerprint enrolled
    fn available(&self) -> bool;
    /// Asks for the fingerprint; Ok only when it was recognised
    fn verify(&self, reason: &str) -> Result<(), String>;
}

static BIOMETRIC: OnceLock<Arc<dyn Biometric>> = OnceLock::new();

/// The window's shell tells Passwords it has a reader
pub fn set_biometric(b: Arc<dyn Biometric>) {
    let _ = BIOMETRIC.set(b);
}

/// "Fingerprint, then PIN": with it on, the fingerprint is asked for first and the PIN
/// step runs after it as ever, so it is a second thing asked for, never a way around the first.
/// A setting that is on where the reader has gone (removed, none enrolled) refuses, so Passwords
/// is not opened by the PIN alone against the member's own choice
pub fn fingerprint_first(on: bool, reader: Option<&dyn Biometric>, reason: &str) -> Result<(), String> {
    if !on {
        return Ok(());
    }
    let r = reader.filter(|r| r.available()).ok_or("the fingerprint reader is not there: turn off Unlock with fingerprint in Settings, Passwords")?;
    r.verify(reason).map_err(|_| "the fingerprint was not recognised".to_string())
}

/// This device's server, made once from the app's data folder
static SERVER: OnceLock<Passwords> = OnceLock::new();

fn server(dir: &Path) -> &'static Passwords {
    SERVER.get_or_init(|| Passwords::new(dir, Arc::new(commonty_loopback::Certificate::new(dir, std::env::var_os("HOME").map(std::path::PathBuf::from)))))
}

// the device's hooks (lib.rs): the sitting opened, ended, a sync done
pub(crate) fn unlocked(dir: &Path) {
    server(dir).unlocked();
}

pub(crate) fn locked(dir: &Path) {
    server(dir).locked();
}

pub(crate) fn synced(dir: &Path) {
    server(dir).synced();
}

/// The server's host: the window's events and the member's storage
pub struct PwHost(pub Arc<dyn Shell>);

impl PwHost {
    fn with<R>(&self, f: impl FnOnce(&Device) -> R) -> Option<R> {
        let mut f = Some(f);
        let mut out = None;
        self.0.device(&mut |d| {
            if let Some(f) = f.take() {
                out = Some(f(d));
            }
        });
        out
    }
}

impl Host for PwHost {
    fn store(&self) -> Option<Arc<dyn Store>> {
        let unlocked = self.with(|d| d.session().is_some())?;
        unlocked.then(|| Arc::new(DeviceStore(self.0.clone())) as Arc<dyn Store>)
    }

    fn member(&self) -> Option<(String, String)> {
        let b = self.with(|d| d.bound())??;
        Some((b.username.clone(), b.username))
    }

    fn asked(&self, id: &str, app: App) {
        self.0.show();
        let detail = serde_json::json!({ "id": id, "app": app.words() });
        self.0.tell(&format!("window.dispatchEvent(new CustomEvent('commonty-passwords-ask', {{ detail: {detail} }}));"));
    }

    fn code(&self, code: &str) {
        self.0.show();
        let detail = serde_json::json!({ "code": code });
        self.0.tell(&format!("window.dispatchEvent(new CustomEvent('commonty-passwords-code', {{ detail: {detail} }}));"));
    }

    fn closed(&self) {
        self.0.tell("window.dispatchEvent(new CustomEvent('commonty-passwords-closed'));");
    }

    fn icons_on(&self) -> bool {
        self.with(|d| d.settings().passwords_icons).unwrap_or(true)
    }

    fn icon_fetcher(&self) -> Option<Arc<dyn commonty_passwords::icons::Fetch>> {
        Some(Arc::new(crate::icons::Web))
    }

    fn data_dir(&self) -> Option<std::path::PathBuf> {
        self.with(|d| d.dir.clone())
    }
}

/// The member's storage, as the server's records see it
pub struct DeviceStore(Arc<dyn Shell>);

impl DeviceStore {
    fn with<R>(&self, f: impl FnOnce(&Device) -> Result<R, String>) -> Result<R, String> {
        let mut f = Some(f);
        let mut out = Err("the device is not there".to_string());
        self.0.device(&mut |d| {
            if let Some(f) = f.take() {
                out = f(d);
            }
        });
        out
    }
}

impl DeviceStore {
    /// Where a file is: a conflict copy is deleted by its listed name
    fn target(&self, name: &str) -> Result<String, String> {
        match name.split_once("#conflict:") {
            Some((of, copy)) => {
                let dir = path(of)?;
                let dir = dir.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
                Ok(format!("{dir}/{copy}"))
            }
            None => path(name),
        }
    }
}

fn path(name: &str) -> Result<String, String> {
    let ok = !name.is_empty() && name.len() <= 200 && !name.contains("..") && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_./".contains(&c));
    ok.then(|| format!("{FOLDER}{name}")).ok_or_else(|| format!("not a Passwords file: {name:?}"))
}

impl Store for DeviceStore {
    fn load(&self) -> Result<Vec<Stored>, String> {
        self.with(|d| {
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
        })
    }

    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let p = path(name)?;
        self.with(|d| {
            d.with_client_lent(|c| {
                c.put(&p, bytes).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            })
        })
    }

    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        let p = path(name)?;
        self.with(|d| {
            d.with_client(|c| {
                let l = c.list().into_iter().find(|l| l.path == p && !l.conflict).ok_or("no such file")?;
                c.get(&l.name).map_err(|e| e.to_string())
            })
        })
    }

    // an import's every file at once: one save of the member's storage
    fn apply(&self, changes: &[(String, Option<Vec<u8>>)]) -> Result<(), String> {
        let mut todo = Vec::new();
        for (name, bytes) in changes {
            todo.push((self.target(name)?, bytes.as_deref()));
        }
        self.with(|d| {
            d.with_client_lent(|c| {
                for (path, bytes) in &todo {
                    match bytes {
                        Some(b) => {
                            c.put(path, b).map_err(|e| e.to_string())?;
                        }
                        None => {
                            c.delete(path).map_err(|e| e.to_string())?;
                        }
                    }
                }
                c.save().map_err(|e| e.to_string())
            })
        })
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        let target = self.target(name)?;
        self.with(|d| {
            d.with_client_lent(|c| {
                c.delete(&target).map_err(|e| e.to_string())?;
                c.save().map_err(|e| e.to_string())
            })
        })
    }
}

/// The server on this device, started with the window (when it was set up and turned on)
pub fn start(device: &Device, shell: Arc<dyn Shell>) {
    let p = server(&device.dir);
    p.attach(Arc::new(PwHost(shell)));
    if device.settings().passwords {
        p.start_if_set_up();
    }
}

/// What Passwords adds to the device: its settings and screen actions, its unlock
pub trait PasswordsExt {
    /// Settings, Passwords (docs/design/passwords.md): what this device's
    /// Bitwarden server is doing, and setting it up, trusting its
    /// authority, turning it on and off, removing it; and the screen's reads and writes
    fn passwords(&self, action: &serde_json::Value) -> Result<serde_json::Value, String>;
    /// The PIN step's check (passwords.md, Keys and unlock): the key store's
    /// own, fresh, every time it is asked, with the device's Bitwarden keys
    /// read under the PIN (None the first time, before any were made)
    fn passwords_check(&self, pin: Option<&str>) -> Result<Option<Vec<u8>>, String>;
    /// The Passwords screen opened with the PIN (the lock card over the page)
    fn passwords_unlock(&self, pin: Option<&str>) -> Result<(), String>;
    /// A Bitwarden app's sign-in approved in the window: the check runs
    /// every time, whether or not Passwords is already open
    fn passwords_approve(&self, id: &str, pin: Option<&str>) -> Result<(), String>;
}

impl PasswordsExt for Device {
    fn passwords_check(&self, pin: Option<&str>) -> Result<Option<Vec<u8>>, String> {
        check_in(self.store.as_ref(), DEVICE_KEY, pin)
    }

    fn passwords_unlock(&self, pin: Option<&str>) -> Result<(), String> {
        fingerprint_first(self.settings().passwords_fingerprint, BIOMETRIC.get().map(|b| b.as_ref()), "Open your passwords")?;
        let pin = pin.filter(|p| !p.is_empty());
        let minutes = self.settings().passwords_minutes;
        server(&self.dir).unlock(
            minutes,
            || self.passwords_check(pin),
            |made| self.store.put(commonty_passwords::KEY_NAME, made, pin).map_err(|e| e.to_string()),
        )
    }

    fn passwords_approve(&self, id: &str, pin: Option<&str>) -> Result<(), String> {
        fingerprint_first(self.settings().passwords_fingerprint, BIOMETRIC.get().map(|b| b.as_ref()), "Let a Bitwarden app sign in")?;
        let pin = pin.filter(|p| !p.is_empty());
        let minutes = self.settings().passwords_minutes;
        server(&self.dir).approve(
            id,
            minutes,
            || self.passwords_check(pin),
            |made| self.store.put(commonty_passwords::KEY_NAME, made, pin).map_err(|e| e.to_string()),
        )
    }

    fn passwords(&self, action: &serde_json::Value) -> Result<serde_json::Value, String> {
        let p = server(&self.dir);
        let minutes = self.settings().passwords_minutes;
        let view = |p: &Passwords, on: bool| -> Result<serde_json::Value, String> {
            let mut v = serde_json::to_value(p.status()).map_err(|e| e.to_string())?;
            v["on"] = serde_json::json!(on);
            v["minutes"] = serde_json::json!(minutes);
            v["icons"] = serde_json::json!(self.settings().passwords_icons);
            v["fingerprintAvailable"] = serde_json::json!(BIOMETRIC.get().is_some_and(|b| b.available()));
            v["fingerprint"] = serde_json::json!(self.settings().passwords_fingerprint);
            Ok(v)
        };
        let follow = |p: &Passwords| if self.session().is_some() { p.unlocked() } else { p.locked() };
        match action["do"].as_str() {
            Some("status") => view(p, self.settings().passwords),
            Some("turn") => {
                let on = action["on"].as_bool().ok_or("on or off")?;
                if on && !commonty_passwords::SUPPORTED {
                    return Err("Passwords is not on this system yet".into());
                }
                self.change_settings(|s| s.passwords = on)?;
                if on {
                    p.start_if_set_up();
                } else {
                    p.stop();
                }
                follow(p);
                view(p, on)
            }
            Some("setUp" | "trust" | "remove" | "approve" | "authorityFile" | "unlock") if !self.settings().passwords => Err("turn Passwords on first".into()),
            Some("setUp") => {
                p.set_up()?;
                follow(p);
                view(p, true)
            }
            // "Unlock with: Fingerprint, then PIN": turned on only with the fingerprint proven now, so
            // a reader that does not work never locks the member out; off asks for it too
            Some("fingerprint") => {
                let on = action["on"].as_bool().ok_or("on or off")?;
                let reader = BIOMETRIC.get().map(|b| b.as_ref());
                if on && !reader.is_some_and(|r| r.available()) {
                    return Err("this device has no fingerprint reader set up".into());
                }
                fingerprint_first(true, reader, if on { "Turn on unlocking with your fingerprint" } else { "Turn off unlocking with your fingerprint" })?;
                self.change_settings(|s| s.passwords_fingerprint = on)?;
                view(p, self.settings().passwords)
            }
            Some("trust") => {
                p.trust()?;
                view(p, true)
            }
            // the Passwords screen: its unlock, then its reads and writes
            Some("unlock") => {
                self.passwords_unlock(action["pin"].as_str())?;
                view(p, true)
            }
            // the PIN step for a Bitwarden app's sign-in, asked in the window
            Some("approve") => {
                let id = action["id"].as_str().ok_or("which sign-in")?;
                self.passwords_approve(id, action["pin"].as_str())?;
                view(p, true)
            }
            Some("refuse") => {
                let api = p.api().ok_or("the app is still starting")?;
                api.refuse(action["id"].as_str().ok_or("which sign-in")?);
                view(p, true)
            }
            Some("signOut") => {
                let api = p.api().ok_or("the app is still starting")?;
                api.sign_out(action["session"].as_str().ok_or("which app")?);
                view(p, true)
            }
            Some("close") => {
                p.close();
                view(p, true)
            }
            // the authority as a file, for the command line client
            // (NODE_EXTRA_CA_CERTS): where it was saved
            Some("authorityFile") => {
                let pem = p.authority_pem().ok_or("Passwords is not set up on this device")?;
                let file = self.dir.join("loopback").join("authority.pem");
                std::fs::write(&file, pem).map_err(|e| e.to_string())?;
                let mut v = view(p, true)?;
                v["file"] = file.display().to_string().into();
                Ok(v)
            }
            Some("remove") => {
                p.remove()?;
                view(p, true)
            }
            // the screen's own reads and writes (items, folders, import, export, ...): the server
            // answers them while it is open, and refuses any it does not know
            _ => p.api().ok_or("the app is still starting")?.screen(action),
        }
    }
}

/// The PIN step's check against a key store: the PIN proven on the device's
/// own key first (the key store's check, under its lockout), so the first
/// use, before any Passwords keys exist, never takes a PIN unchecked; a
/// store whose key wants no PIN asks the system for the person. Then the
/// device's Bitwarden keys, if any were made
pub fn check_in(store: &dyn commonty_app_keystore::KeyStore, device_key: &str, pin: Option<&str>) -> Result<Option<Vec<u8>>, String> {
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
    use commonty_app_device::devkey::DEVICE_KEY;

    // security review, 2026-12-20: on first use (no Passwords keys yet) a
    // wrong PIN is refused, checked on the device's own key; the right one
    // passes, and finds no Passwords keys yet
    #[test]
    fn first_use_checks_the_pin() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::new(dir.path().join("keys"));
        assert!(store.needs_pin());
        store.put(DEVICE_KEY, &[7u8; 32], Some("123456")).unwrap();
        assert!(super::check_in(&store, DEVICE_KEY, Some("654321")).is_err(), "a wrong PIN");
        assert!(super::check_in(&store, DEVICE_KEY, None).is_err(), "no PIN");
        assert_eq!(super::check_in(&store, DEVICE_KEY, Some("123456")).unwrap(), None);
        store.put(commonty_passwords::KEY_NAME, b"keys", Some("123456")).unwrap();
        assert_eq!(super::check_in(&store, DEVICE_KEY, Some("123456")).unwrap().as_deref(), Some(&b"keys"[..]));
        // a device whose own key is gone is never taken as a first use
        let empty = FileStore::new(dir.path().join("none"));
        assert!(super::check_in(&empty, DEVICE_KEY, Some("123456")).is_err());
    }

    struct Reader { works: bool, there: bool, asked: std::sync::atomic::AtomicUsize }
    impl super::Biometric for Reader {
        fn available(&self) -> bool { self.there }
        fn verify(&self, _: &str) -> Result<(), String> {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.works { Ok(()) } else { Err("no".into()) }
        }
    }

    // "Fingerprint, then PIN": off asks nothing; on asks first, and a fingerprint that fails, or a
    // reader that has gone, refuses (the PIN alone never opens it against the member's choice)
    #[test]
    fn fingerprint_comes_first_and_never_replaces_the_pin() {
        let ok = Reader { works: true, there: true, asked: Default::default() };
        let bad = Reader { works: false, there: true, asked: Default::default() };
        let gone = Reader { works: true, there: false, asked: Default::default() };
        assert!(super::fingerprint_first(false, Some(&bad), "x").is_ok(), "off: not asked");
        assert_eq!(bad.asked.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(super::fingerprint_first(true, Some(&ok), "x").is_ok());
        assert_eq!(ok.asked.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(super::fingerprint_first(true, Some(&bad), "x").unwrap_err().contains("not recognised"));
        assert!(super::fingerprint_first(true, Some(&gone), "x").unwrap_err().contains("not there"));
        assert!(super::fingerprint_first(true, None, "x").unwrap_err().contains("not there"), "no reader at all");
        assert_eq!(gone.asked.load(std::sync::atomic::Ordering::SeqCst), 0, "a reader that is not there is not asked");
    }

    #[test]
    fn paths_stay_inside() {
        assert_eq!(super::path("items/a.json").unwrap(), ".commonty/passwords/items/a.json");
        for bad in ["", "../x", "items/../../x", "a b", "items/a.json\n"] {
            assert!(super::path(bad).is_err(), "{bad:?}");
        }
    }
}
