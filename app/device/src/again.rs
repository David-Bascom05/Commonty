//! A device set up again keeps what its earlier storage never sent
//! (accounts.md, Losing things). The earlier storage gets a folder of its own
//! (`storage-before-<n>`), and that folder goes only once nothing in it is on
//! this device alone: files saved while locked, texts and files waiting for
//! storage are sealed to the account and move over as they are; saves in its
//! catalog are taken into the new storage after a sync, when the device's
//! earlier key could still be opened. If not, the folder stays and Home says
//! so.
//!
//! The change of storages is written down before it begins (`READY`), and
//! gone on with at the next unlock from wherever it was stopped.
use crate::devkey::{HeldKey, DEVICE_KEY, DEVICE_KEY_AGAIN};
use crate::device::{AGAIN, STORAGE};
use commonty_app_keystore::KeyStore;
use commonty_storage::client::{Client, FleetConfig};
use commonty_storage::keys::{seal_to, DeviceKey, FileDeviceKey};
use commonty_storage::kept;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const READY: &str = "ready";
// the device's earlier key, sealed to its new one, beside the storage it opens
const OLD_KEY: &str = "earlier-key.sealed";
const BEFORE: &str = "storage-before-";
/// What waits in a storage folder sealed to the account, not to the device
const SEALED: [&str; 3] = [commonty_storage::inbox::INBOX, "saves", "staging"];

/// The earlier storages still here, the oldest first
pub fn before(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        if let Some(n) = e.file_name().to_str().and_then(|n| n.strip_prefix(BEFORE)?.parse::<u32>().ok()) {
            found.push((n, e.path()));
        }
    }
    found.sort();
    Ok(found.into_iter().map(|f| f.1).collect())
}

fn next_before(dir: &Path) -> io::Result<PathBuf> {
    let last = before(dir)?.last().and_then(|p| p.file_name()?.to_str()?.strip_prefix(BEFORE)?.parse::<u32>().ok());
    Ok(dir.join(format!("{BEFORE}{}", last.unwrap_or(0) + 1)))
}

/// Whether a change of storages was begun and not finished
pub fn begun(dir: &Path) -> bool {
    dir.join(AGAIN).join(READY).exists()
}

/// A new try begins: what an earlier one left goes, but never a storage
pub fn clear(dir: &Path) -> io::Result<()> {
    let staged = dir.join(AGAIN);
    // app 0.13 put the earlier storage in here
    let old = staged.join("old");
    if old.exists() {
        std::fs::rename(&old, next_before(dir)?)?;
    }
    match std::fs::remove_dir_all(&staged) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The person has signed in on a new key and storage (`AGAIN`): the change is
/// written down, with the earlier key if `pin` still opens it
pub fn begin(dir: &Path, store: &dyn KeyStore, pin: Option<&str>) -> Result<(), String> {
    let staged = dir.join(AGAIN);
    let new = HeldKey::load_named(store, DEVICE_KEY_AGAIN, pin)?;
    // any other answer (another PIN, a cleared TPM) is a key that is gone
    if let Ok(Some(secret)) = store.get(DEVICE_KEY, pin) {
        let sealed = seal_to(&new.seal_public(), &secret).map_err(|e| e.to_string())?;
        kept::write(&staged.join(OLD_KEY), &sealed).map_err(|e| e.to_string())?;
    }
    kept::write(&staged.join(READY), b"1").map_err(|e| e.to_string())
}

/// The new key and storage take the earlier ones' place. Each step may have
/// been done before a stop
pub fn finish(dir: &Path, store: &dyn KeyStore, pin: Option<&str>) -> Result<(), String> {
    let text = |e: io::Error| format!("setting this device up again did not finish: {e}");
    crate::devkey::promote(store, pin)?;
    let (staged, live) = (dir.join(AGAIN), dir.join(STORAGE));
    let new = staged.join(STORAGE);
    if new.exists() {
        if live.exists() {
            std::fs::rename(&live, next_before(dir).map_err(text)?).map_err(text)?;
        }
        std::fs::rename(&new, &live).map_err(text)?;
    }
    if let (Some(at), true) = (before(dir).map_err(text)?.last(), staged.join(OLD_KEY).exists()) {
        std::fs::rename(staged.join(OLD_KEY), at.join(OLD_KEY)).map_err(text)?;
    }
    std::fs::remove_dir_all(&staged).map_err(text)
}

/// What waits sealed in the earlier storages moved into this one: before the
/// client takes its inbox in. One that cannot be moved stays, and its folder
pub fn move_sealed(dir: &Path) {
    for old in before(dir).unwrap_or_default() {
        for kind in SEALED {
            if let Err(e) = move_all(&old.join(kind), &dir.join(STORAGE).join(kind)) {
                eprintln!("{kind} of the earlier storage stays in {}: {e}", old.display());
            }
        }
    }
}

// every file of `from` moved into `to`, none over another; the first error,
// after trying all
fn move_all(from: &Path, to: &Path) -> io::Result<()> {
    let items = match std::fs::read_dir(from) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    std::fs::create_dir_all(to)?;
    let mut all = Ok(());
    for item in items {
        let moved = item.and_then(|i| {
            let at = to.join(i.file_name());
            if at.exists() {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} is there already", at.display())));
            }
            std::fs::rename(i.path(), at)
        });
        all = all.and(moved);
    }
    all
}

/// Once `client` has been synced with the boxes: what the earlier storages
/// never sent is taken in, and each whose last word is here goes. Whether one
/// stays
pub fn take_in(dir: &Path, client: &mut Client) -> bool {
    for old in before(dir).unwrap_or_default() {
        match take_one(&old, client) {
            Ok(true) => {
                if let Err(e) = std::fs::remove_dir_all(&old) {
                    eprintln!("{}: {e}", old.display());
                }
            }
            Ok(false) => eprintln!("unsent changes stay in {}", old.display()),
            Err(e) => eprintln!("unsent changes stay in {}: {e}", old.display()),
        }
    }
    waits(dir)
}

// whether nothing in `old` is on this device alone any more
fn take_one(old: &Path, client: &mut Client) -> Result<bool, String> {
    for kind in SEALED {
        match std::fs::read_dir(old.join(kind)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
            Ok(mut items) => {
                if items.next().is_some() {
                    return Ok(false);
                }
            }
        }
    }
    // the storage's own note that something was not sent (Client::unsent)
    if kept::read(&old.join("unsent")).map_err(|e| e.to_string())?.is_none() {
        return Ok(true);
    }
    let Some(sealed) = kept::read(&old.join(OLD_KEY)).map_err(|e| e.to_string())? else { return Ok(false) };
    let device = client.device_key();
    let secret = zeroize::Zeroizing::new(device.unseal(&sealed).map_err(|e| e.to_string())?);
    let key: [u8; 32] = secret.as_slice().try_into().map_err(|_| "the earlier key is damaged")?;
    let there = Client::open_with(old, Arc::new(FileDeviceKey::from_secret(key)), FleetConfig::app(None)).map_err(|e| e.to_string())?;
    let taken = client.take_unsent(&there).map_err(|e| e.to_string())?;
    if taken.taken > 0 {
        eprintln!("{} files not sent before this device was set up again were taken in", taken.taken);
    }
    Ok(taken.unread.is_empty())
}

/// Whether an earlier storage has unsent changes and no key to open it with:
/// known at an unlock, before any sync
pub fn closed(dir: &Path) -> bool {
    before(dir).unwrap_or_default().iter().any(|old| old.join("unsent").exists() && !old.join(OLD_KEY).exists())
}

/// Whether an earlier storage is still here
pub fn waits(dir: &Path) -> bool {
    before(dir).is_ok_and(|b| !b.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_app_keystore::FileStore;
    use commonty_storage::inbox;
    use commonty_storage::keys::Keys;

    const OLD: &str = "135790";
    const NEW: &str = "246801";

    fn tree(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            if e.path().is_dir() { tree(&e.path(), &to.join(e.file_name())) } else { std::fs::copy(e.path(), to.join(e.file_name())).unwrap(); }
        }
    }

    // a device with a locked save, a waiting text and an unsent save, signed
    // in again on a new key and storage, up to the change of the two
    fn world(dir: &Path, new_pin: &str) -> (FileStore, Keys) {
        let keys = Keys::generate().unwrap();
        let store = FileStore::with_cost(dir.join("keys"), 8 * 1024, 1);
        let live = dir.join(STORAGE);
        let old = HeldKey::make(&store, DEVICE_KEY, Some(OLD)).unwrap();
        let mut c = Client::init_keys_with(&live, "phone", &keys, Arc::new(old), FleetConfig::app(None)).unwrap();
        c.put("unsent", b"never sent").unwrap();
        drop(c);
        inbox::save_locked(&live, "locked", b"saved while locked", 5).unwrap();
        kept::write(&live.join("saves/a1"), b"a draft").unwrap();
        clear(dir).unwrap();
        let new = HeldKey::make(&store, DEVICE_KEY_AGAIN, Some(new_pin)).unwrap();
        let staged = dir.join(AGAIN).join(STORAGE);
        std::fs::create_dir_all(dir.join(AGAIN)).unwrap();
        Client::init_keys_with(&staged, "phone", &keys, Arc::new(new), FleetConfig::app(None)).unwrap().save().unwrap();
        (store, keys)
    }

    fn unlocked(dir: &Path, store: &FileStore, pin: &str) -> Client {
        if begun(dir) {
            finish(dir, store, Some(pin)).unwrap();
        }
        move_sealed(dir);
        let key = HeldKey::load(store, Some(pin)).unwrap();
        let mut c = Client::open_with(&dir.join(STORAGE), Arc::new(key), FleetConfig::app(None)).unwrap();
        c.take_inbox().unwrap();
        take_in(dir, &mut c);
        c
    }

    #[test]
    fn what_was_not_sent_outlives_setting_the_device_up_again() {
        for same_pin in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let pin = if same_pin { OLD } else { NEW };
            let (store, _) = world(tmp.path(), pin);
            begin(tmp.path(), &store, Some(pin)).unwrap();
            let c = unlocked(tmp.path(), &store, pin);
            assert_eq!(c.get("locked").unwrap(), b"saved while locked");
            assert_eq!(std::fs::read(tmp.path().join(STORAGE).join("saves/a1")).unwrap(), b"a draft");
            assert_eq!(c.get("unsent").is_ok(), same_pin);
            assert_eq!(waits(tmp.path()), !same_pin, "kept while something in it is nowhere else");
            drop(c);
            // set up a second time, while the first folder still waits
            clear(tmp.path()).unwrap();
            assert_eq!(waits(tmp.path()), !same_pin);
        }
    }

    // stopped after every step of the change, and unlocked again
    #[test]
    fn stopped_anywhere_the_change_is_finished_and_nothing_lost() {
        let first = tempfile::tempdir().unwrap();
        let (store, _) = world(first.path(), OLD);
        begin(first.path(), &store, Some(OLD)).unwrap();
        let stop = |n: usize, dir: &Path| {
            let (staged, live) = (dir.join(AGAIN), dir.join(STORAGE));
            let store = FileStore::with_cost(dir.join("keys"), 8 * 1024, 1);
            let steps: [&dyn Fn(); 5] = [
                &|| crate::devkey::promote(&store, Some(OLD)).unwrap(),
                &|| std::fs::rename(&live, next_before(dir).unwrap()).unwrap(),
                &|| std::fs::rename(staged.join(STORAGE), &live).unwrap(),
                &|| std::fs::rename(staged.join(OLD_KEY), before(dir).unwrap()[0].join(OLD_KEY)).unwrap(),
                &|| std::fs::remove_dir_all(&staged).unwrap(),
            ];
            steps.iter().take(n).for_each(|s| s());
        };
        for n in 0..=5 {
            let tmp = tempfile::tempdir().unwrap();
            tree(first.path(), tmp.path());
            stop(n, tmp.path());
            assert_eq!(begun(tmp.path()), n < 5);
            let store = FileStore::with_cost(tmp.path().join("keys"), 8 * 1024, 1);
            let c = unlocked(tmp.path(), &store, OLD);
            for (name, text) in [("locked", &b"saved while locked"[..]), ("unsent", b"never sent")] {
                assert_eq!(c.get(name).unwrap(), text, "stopped after {n} steps");
            }
            assert!(!waits(tmp.path()) && !begun(tmp.path()));
        }
    }

    // app 0.13 stopped in the middle left the earlier storage where the next
    // try deleted it
    #[test]
    fn a_new_try_never_takes_an_earlier_storage_with_it() {
        let tmp = tempfile::tempdir().unwrap();
        world(tmp.path(), OLD);
        std::fs::rename(tmp.path().join(STORAGE), tmp.path().join(AGAIN).join("old")).unwrap();
        clear(tmp.path()).unwrap();
        assert!(before(tmp.path()).unwrap()[0].join("catalog").exists() && !tmp.path().join(AGAIN).exists());
    }
}
