//! A device set up again keeps what its earlier storage never sent
//! (accounts.md, Losing things). The earlier storage gets a folder of its own
//! (`storage-before-<n>`), and that folder goes only when it is known that
//! nothing in it is on this device alone: files saved while locked, texts and
//! files waiting for storage are sealed to the account and move over as they
//! are; its catalog is taken into the new storage after a sync, when the
//! device's earlier key could still be opened, or says itself that all was
//! sent. If neither, the folder stays and Home says so.
//!
//! The earlier key: `begin` tries the PIN typed on it once, and only when the
//! device is still in the account and the account is the same. It is kept
//! sealed to the new key until its storage is taken in, and goes unused
//! unless the account's chain says this device itself took the earlier one
//! off. That is asked for until it went through: the earlier key's public
//! half is written down before the change begins (`EARLIER`), and tried at
//! each unlock. The storage of another account is never opened, moved or
//! spoken of; its folder stays, sealed.
//!
//! The change of storages is written down before it begins (`READY`), and
//! gone on with at the next unlock from wherever it was stopped.
use crate::devkey::{HeldKey, DEVICE_KEY, DEVICE_KEY_AGAIN};
use crate::device::{AGAIN, STORAGE};
use commonty_app_keystore::KeyStore;
use commonty_storage::client::{Client, FleetConfig, ALL_SENT};
use commonty_storage::account::Account;
use commonty_storage::keys::{seal_to, DeviceKey, FileDeviceKey, Key, KeySigner};
use commonty_storage::kept;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const READY: &str = "ready";
// the device's earlier key, sealed to its new one, beside the storage it opens
const OLD_KEY: &str = "earlier-key.sealed";
const BEFORE: &str = "storage-before-";
// earlier public keys of this device still to be taken off the account, one
// a line, in hex
const EARLIER: &str = "earlier-keys";
// beside an earlier storage whose account file does not read: the account
// whose device it was, as that account's own chain said
const WHOSE: &str = "whose";
/// What waits in a storage folder sealed to the account, not to the device
const SEALED: [&str; 4] = [commonty_storage::inbox::INBOX, commonty_storage::inbox::INBOX_HELD, crate::saves::FOLDER, "staging"];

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

// the account a storage folder is of
fn account_of(storage: &Path) -> Option<Account> {
    kept::read(&storage.join("account")).ok().flatten().and_then(|b| Account::decode(&b).ok())
}

// whether an earlier storage is this same account's: only then is it touched
fn ours(dir: &Path, old: &Path) -> bool {
    matches!((account_of(old), account_of(&dir.join(STORAGE))), (Some(a), Some(b)) if a.owner == b.owner)
}

// whether an earlier storage that does not say whose it is was this
// account's: it is not opened, and it is said that it is there
fn told_ours(dir: &Path, old: &Path) -> bool {
    account_of(old).is_none()
        && account_of(&dir.join(STORAGE)).is_some_and(|a| kept::read(&old.join(WHOSE)).is_ok_and(|w| w.is_some_and(|w| w == hex::encode(a.owner).as_bytes())))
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
/// written down, with the earlier key if `pin` still opens it. `earlier`: the
/// earlier key's public half
pub fn begin(dir: &Path, store: &dyn KeyStore, pin: Option<&str>, earlier: Option<&Key>) -> Result<(), String> {
    let staged = dir.join(AGAIN);
    let new = HeldKey::load_named(store, DEVICE_KEY_AGAIN, pin)?;
    let (was, now) = (account_of(&dir.join(STORAGE)), account_of(&staged.join(STORAGE)));
    // two questions. To use what the earlier storage holds, its account must
    // be known to be this one. To take its key off, it is enough that the
    // account now set up lists it, whatever is left of the earlier storage
    let listed = now.as_ref().zip(earlier).is_some_and(|(now, k)| now.member(k).is_some());
    let same = was.as_ref().zip(now.as_ref()).map(|(a, b)| a.owner == b.owner);
    let wanted = listed && same == Some(true);
    if let (Some(now), None, true) = (&now, same, listed) {
        kept::write(&staged.join(WHOSE), hex::encode(now.owner).as_bytes()).map_err(|e| e.to_string())?;
    }
    if let (Some(k), true) = (earlier, same == Some(true) || (same.is_none() && listed)) {
        // before anything changes: if it cannot be written nothing has. A
        // damaged list is given up here, or this device could never be set
        // up again; what it named stays in Settings, Devices
        kept::give_up_damaged(&dir.join(EARLIER), earlier_keys).map_err(|e| e.to_string())?;
        let mut all = to_take_off(dir).map_err(|e| e.to_string())?;
        if !all.contains(k) {
            all.push(*k);
            keep_earlier(dir, &all).map_err(|e| e.to_string())?;
        }
    }
    if wanted {
        // tried once: any other answer (another PIN, a cleared TPM) is a key
        // that is gone, and nothing more is said of it
        if let Ok(Some(secret)) = store.get(DEVICE_KEY, pin) {
            let sealed = seal_to(&new.seal_public(), &secret).map_err(|e| e.to_string())?;
            kept::write(&staged.join(OLD_KEY), &sealed).map_err(|e| e.to_string())?;
        }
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
    for file in [OLD_KEY, WHOSE] {
        if let (Some(at), true) = (before(dir).map_err(text)?.last(), staged.join(file).exists()) {
            std::fs::rename(staged.join(file), at.join(file)).map_err(text)?;
        }
    }
    std::fs::remove_dir_all(&staged).map_err(text)
}

/// What waits sealed in the earlier storages moved into this one: before the
/// client takes its inbox in. One that cannot be moved stays, and its folder
pub fn move_sealed(dir: &Path) {
    for old in before(dir).unwrap_or_default().into_iter().filter(|o| ours(dir, o)) {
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
    for old in before(dir).unwrap_or_default().into_iter().filter(|o| ours(dir, o)) {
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
    waits(dir) || closed(dir)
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
    if all_sent(old).map_err(|e| e.to_string())? {
        return Ok(true);
    }
    let Some(sealed) = kept::read(&old.join(OLD_KEY)).map_err(|e| e.to_string())? else { return Ok(false) };
    let device = client.device_key();
    let secret = zeroize::Zeroizing::new(device.unseal(&sealed).map_err(|e| e.to_string())?);
    let key: [u8; 32] = secret.as_slice().try_into().map_err(|_| "the earlier key is damaged")?;
    let key_file = FileDeviceKey::from_secret(key);
    let was = key_file.public();
    if client.account().member(&was).is_none() && client.account().removed_by(&was) != Some(device.public()) {
        std::fs::remove_file(old.join(OLD_KEY)).map_err(|e| e.to_string())?;
        return Ok(false);
    }
    let there = Client::open_with(old, Arc::new(key_file), FleetConfig::app(None)).map_err(|e| e.to_string())?;
    let taken = client.take_unsent(&there).map_err(|e| e.to_string())?;
    if taken.taken > 0 {
        eprintln!("{} files of the storage before this device was set up again were taken in", taken.taken);
    }
    // a log that was damaged may have held more than was read
    Ok(taken.unread.is_empty() && there.damaged_at().is_none())
}

// Whether a storage says that all in it is on the boxes. Only its own word
// says so: a storage of an earlier version has none, and is not known
fn all_sent(old: &Path) -> io::Result<bool> {
    Ok(kept::read(&old.join(ALL_SENT))?.is_some() && kept::read(&old.join("unsent"))?.is_none())
}

/// The earlier keys of this device still to be taken off the account
pub fn to_take_off(dir: &Path) -> io::Result<Vec<Key>> {
    Ok(kept::read_twice(&dir.join(EARLIER), earlier_keys)?.unwrap_or_default())
}

fn earlier_keys(b: &[u8]) -> Option<Vec<Key>> {
    std::str::from_utf8(b).ok()?.lines().map(|l| crate::account::hex_key(l).ok()).collect()
}

fn keep_earlier(dir: &Path, all: &[Key]) -> io::Result<()> {
    kept::write_twice(&dir.join(EARLIER), all.iter().map(hex::encode).collect::<Vec<_>>().join("\n").as_bytes())
}

/// Each earlier key taken off with `off`, all tried; it is asked again at the
/// next unlock until it answers Ok. `me`: the key in use, never taken off (a
/// change that was written down and never begun)
pub fn take_off(dir: &Path, me: &Key, mut off: impl FnMut(&Key) -> Result<(), String>) -> Result<(), String> {
    let all = to_take_off(dir).map_err(|e| e.to_string())?;
    let mut failed = Ok(());
    let mut left = all.clone();
    left.retain(|k| {
        let r = if k == me { Ok(()) } else { off(k) };
        let stays = r.is_err();
        failed = std::mem::replace(&mut failed, Ok(())).and(r);
        stays
    });
    if left != all {
        keep_earlier(dir, &left).map_err(|e| e.to_string())?;
    }
    failed
}

/// Whether an earlier storage may have unsent changes and there is no key to
/// open it with: known at an unlock, before any sync
pub fn closed(dir: &Path) -> bool {
    before(dir).unwrap_or_default().iter().any(|old| {
        (ours(dir, old) && !old.join(OLD_KEY).exists() && !all_sent(old).unwrap_or(false)) || told_ours(dir, old)
    })
}

/// Whether an earlier storage of this account is still here
pub fn waits(dir: &Path) -> bool {
    before(dir).is_ok_and(|b| b.iter().any(|o| ours(dir, o)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_app_keystore::FileStore;
    use commonty_storage::boxes::MemStore;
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

    struct World {
        tmp: tempfile::TempDir,
        store: FileStore,
        boxes: Arc<MemStore>,
        earlier: Key,
    }

    // a device with a locked save, a waiting text and an unsent save, signed
    // in again on a new key and storage, up to the change of the two.
    // `other`: signed in to another account
    fn world(new_pin: &str, other: bool) -> World {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, keys, boxes) = (tmp.path(), Keys::generate().unwrap(), Arc::new(MemStore::new(1 << 30)));
        let store = FileStore::with_cost(dir.join("keys"), 8 * 1024, 1);
        let live = dir.join(STORAGE);
        let client = |at: &Path, key: HeldKey, keys: &Keys, boxes: &Arc<MemStore>| {
            let mut c = Client::create_with_for(at, "phone", keys.clone(), Arc::new(key), keys.owner(), FleetConfig::app(None)).unwrap();
            c.attach(1, "r", "h", "b", boxes.clone());
            c.sync().unwrap();
            c
        };
        let old = HeldKey::make(&store, DEVICE_KEY, Some(OLD)).unwrap();
        let earlier = old.public();
        let mut c = client(&live, old, &keys, &boxes);
        c.put("unsent", b"never sent").unwrap();
        drop(c);
        // one that could not be taken in when it was its turn, and one waiting
        inbox::save_locked(&live, "held", b"held back", 4).unwrap();
        let name = inbox::items(&live).unwrap().remove(0);
        std::fs::create_dir_all(live.join(inbox::INBOX_HELD)).unwrap();
        std::fs::rename(live.join(inbox::INBOX).join(&name), live.join(inbox::INBOX_HELD).join(format!("{name}-held"))).unwrap();
        inbox::save_locked(&live, "locked", b"saved while locked", 5).unwrap();
        kept::write(&live.join("saves/a1"), b"a draft").unwrap();
        clear(dir).unwrap();
        let new = HeldKey::make(&store, DEVICE_KEY_AGAIN, Some(new_pin)).unwrap();
        let staged = dir.join(AGAIN).join(STORAGE);
        std::fs::create_dir_all(dir.join(AGAIN)).unwrap();
        if other {
            client(&staged, new, &Keys::generate().unwrap(), &Arc::new(MemStore::new(1 << 30)));
        } else {
            client(&staged, new, &keys, &boxes);
            client(&dir.join("another device"), HeldKey::make(&store, "another", Some(OLD)).unwrap(), &keys, &boxes);
        }
        World { store, boxes, earlier, tmp }
    }

    // what an unlock and the sync behind it do
    fn unlocked(dir: &Path, store: &dyn KeyStore, pin: &str, boxes: &Arc<MemStore>) -> Client {
        if begun(dir) {
            finish(dir, store, Some(pin)).unwrap();
        }
        move_sealed(dir);
        let key = HeldKey::load(store, Some(pin)).unwrap();
        let mut c = Client::open_with(&dir.join(STORAGE), Arc::new(key), FleetConfig::app(None)).unwrap();
        c.take_inbox().unwrap();
        c.attach(1, "r", "h", "b", boxes.clone());
        c.sync().unwrap();
        take_in(dir, &mut c);
        c
    }

    #[test]
    fn what_was_not_sent_outlives_setting_the_device_up_again() {
        for same_pin in [true, false] {
            let pin = if same_pin { OLD } else { NEW };
            let World { tmp, store, boxes, earlier } = world(pin, false);
            begin(tmp.path(), &store, Some(pin), Some(&earlier)).unwrap();
            let c = unlocked(tmp.path(), &store, pin, &boxes);
            assert_eq!(c.get("locked").unwrap(), b"saved while locked");
            assert_eq!(c.get("held").unwrap(), b"held back");
            assert_eq!(std::fs::read(tmp.path().join(STORAGE).join("saves/a1")).unwrap(), b"a draft");
            assert_eq!(c.get("unsent").is_ok(), same_pin);
            assert_eq!((waits(tmp.path()), closed(tmp.path())), (!same_pin, !same_pin), "kept while something in it is nowhere else");
            drop(c);
            // set up a second time, while the first folder still waits
            clear(tmp.path()).unwrap();
            assert_eq!(waits(tmp.path()), !same_pin);
        }
    }

    // stopped after every step of the change, and unlocked again
    #[test]
    fn stopped_anywhere_the_change_is_finished_and_nothing_lost() {
        let World { tmp: first, store, boxes, earlier } = world(OLD, false);
        begin(first.path(), &store, Some(OLD), Some(&earlier)).unwrap();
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
            let c = unlocked(tmp.path(), &store, OLD, &boxes);
            for (name, text) in [("locked", &b"saved while locked"[..]), ("held", b"held back"), ("unsent", b"never sent")] {
                assert_eq!(c.get(name).unwrap(), text, "stopped after {n} steps");
            }
            assert!(!waits(tmp.path()) && !begun(tmp.path()));
        }
    }

    // app 0.13 stopped in the middle left the earlier storage where the next
    // try deleted it
    #[test]
    fn a_new_try_never_takes_an_earlier_storage_with_it() {
        let World { tmp, .. } = world(OLD, false);
        std::fs::rename(tmp.path().join(STORAGE), tmp.path().join(AGAIN).join("old")).unwrap();
        clear(tmp.path()).unwrap();
        assert!(before(tmp.path()).unwrap()[0].join("catalog").exists() && !tmp.path().join(AGAIN).exists());
    }

    // sold, or given to a child: another account on this device
    #[test]
    fn another_accounts_storage_is_never_opened_moved_or_spoken_of() {
        let World { tmp, store, earlier, .. } = world(OLD, true);
        let dir = tmp.path();
        // also with the PIN that opens the earlier key
        begin(dir, &store, Some(OLD), Some(&earlier)).unwrap();
        assert!(!dir.join(AGAIN).join(OLD_KEY).exists(), "its key is not kept");
        assert!(to_take_off(dir).unwrap().is_empty(), "nor taken off the account here now");
        let c = unlocked(dir, &store, OLD, &Arc::new(MemStore::new(1 << 30)));
        assert!(c.list().is_empty());
        assert!(!waits(dir) && !closed(dir), "nothing is said of it");
        let old = &before(dir).unwrap()[0];
        assert!(old.join("saves/a1").exists() && old.join("inbox").read_dir().unwrap().next().is_some() && old.join("catalog").exists(), "all of it stays");
        assert!(!dir.join(STORAGE).join("saves").exists());
    }

    // the earlier key is kept for its storage alone, and not at all for a
    // device taken off the account by anybody else
    #[test]
    fn the_earlier_key_goes_when_it_has_done_its_work_or_may_not() {
        for case in ["done", "removed before", "removed meanwhile", "cut here"] {
            let World { tmp, store, boxes, earlier } = world(OLD, false);
            let dir = tmp.path();
            let remove = |storage: &Path, name: &str| {
                let key = HeldKey::load_named(&store, name, Some(OLD)).unwrap();
                let mut c = Client::open_with(storage, Arc::new(key), FleetConfig::app(None)).unwrap();
                c.attach(1, "r", "h", "b", boxes.clone());
                let id = c.account().devices().iter().find(|d| d.sign == earlier).map(|d| format!("{:x}", d.id)).unwrap();
                c.revoke(&id).unwrap();
            };
            if case == "removed before" {
                remove(&dir.join(AGAIN).join(STORAGE), DEVICE_KEY_AGAIN);
            }
            begin(dir, &store, Some(OLD), Some(&earlier)).unwrap();
            assert_eq!(dir.join(AGAIN).join(OLD_KEY).exists(), case != "removed before");
            finish(dir, &store, Some(OLD)).unwrap();
            let old = before(dir).unwrap()[0].clone();
            match case {
                "cut here" => remove(&dir.join(STORAGE), DEVICE_KEY),
                "removed meanwhile" => remove(&dir.join("another device"), "another"),
                _ => {}
            }
            let c = unlocked(dir, &store, OLD, &boxes);
            let taken = matches!(case, "done" | "cut here");
            assert_eq!(c.get("unsent").is_ok(), taken, "{case}");
            assert_eq!((old.exists(), closed(dir)), (!taken, !taken), "{case}: said when it stays");
            assert!(!old.join(OLD_KEY).exists(), "{case}: no key is left");
        }
    }

    // no way to try PINs on the earlier key past the key store's own limit
    #[test]
    fn the_pin_is_tried_on_the_earlier_key_once() {
        struct Counted(FileStore, std::sync::atomic::AtomicUsize);
        impl KeyStore for Counted {
            fn id(&self) -> &'static str { self.0.id() }
            fn kind(&self) -> &'static str { self.0.kind() }
            fn needs_pin(&self) -> bool { self.0.needs_pin() }
            fn put(&self, name: &str, secret: &[u8], pin: Option<&str>) -> commonty_app_keystore::Result<()> { self.0.put(name, secret, pin) }
            fn get(&self, name: &str, pin: Option<&str>) -> commonty_app_keystore::Result<Option<commonty_app_keystore::Secret>> {
                if name == DEVICE_KEY {
                    self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                self.0.get(name, pin)
            }
        }
        let World { tmp, store, earlier, .. } = world(NEW, false);
        let store = Counted(store, Default::default());
        assert!(begin(tmp.path(), &store, Some(NEW), Some(&earlier)).is_ok(), "a PIN that does not open it is no error");
        assert_eq!(store.1.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn an_earlier_key_is_taken_off_until_it_is_off() {
        let World { tmp, store, earlier, .. } = world(OLD, false);
        let dir = tmp.path();
        begin(dir, &store, Some(OLD), Some(&earlier)).unwrap();
        begin(dir, &store, Some(OLD), Some(&earlier)).unwrap();
        assert_eq!(to_take_off(dir).unwrap(), [earlier], "written down before the change, once");
        // a list damaged for good does not keep the device from being set up
        for copy in [".twin", ".kept"] {
            std::fs::write(dir.join(format!("{EARLIER}{copy}")), b"no list").unwrap();
        }
        assert!(to_take_off(dir).is_err());
        begin(dir, &store, Some(OLD), Some(&earlier)).unwrap();
        assert_eq!(to_take_off(dir).unwrap(), [earlier]);
        // stopped there, and unlocked with the key as it was: it stays
        let mut asked = 0;
        keep_earlier(dir, &[earlier, [7; 32]]).unwrap();
        take_off(dir, &earlier, |k| {
            asked += 1;
            assert_eq!(*k, [7; 32]);
            Err("no box answers".into())
        })
        .unwrap_err();
        assert_eq!((asked, to_take_off(dir).unwrap()), (1, vec![[7; 32]]));
        // one that fails keeps no other from being tried
        keep_earlier(dir, &[[7; 32], [8; 32]]).unwrap();
        assert!(take_off(dir, &earlier, |k| if *k == [7; 32] { Err("no box answers".into()) } else { Ok(()) }).is_err());
        assert_eq!(to_take_off(dir).unwrap(), [[7; 32]]);
        take_off(dir, &earlier, |_| Ok(())).unwrap();
        assert!(to_take_off(dir).unwrap().is_empty());
    }

    // the earlier storage does not say whose it was, but the account lists
    // the device it was of: its key goes, the rest stays and is said
    #[test]
    fn a_damaged_account_file_keeps_no_key_on_the_account() {
        let World { tmp, store, boxes, earlier } = world(OLD, false);
        let dir = tmp.path();
        std::fs::write(dir.join(STORAGE).join("account"), b"damaged").unwrap();
        begin(dir, &store, Some(OLD), Some(&earlier)).unwrap();
        assert!(!dir.join(AGAIN).join(OLD_KEY).exists(), "the secret key is not kept");
        assert_eq!(to_take_off(dir).unwrap(), [earlier], "the public one is to be taken off");
        let c = unlocked(dir, &store, OLD, &boxes);
        assert!(c.list().is_empty(), "nothing of it is opened or moved");
        let old = &before(dir).unwrap()[0];
        assert!(old.join("catalog").exists() && old.join("saves/a1").exists() && old.join("unsent").exists());
        assert!(closed(dir), "Home says so");
        // the same folder under another account says nothing
        std::fs::write(old.join(WHOSE), hex::encode([1; 32])).unwrap();
        assert!(!closed(dir));
    }

    // An earlier version's storage says nothing of what it sent: with no key
    // that opens it, it stays and is said; one that says all was sent goes
    #[test]
    fn a_storage_goes_only_on_its_own_word_or_once_opened() {
        for says in [false, true] {
            let World { tmp, store, boxes, earlier } = world(NEW, false);
            let dir = tmp.path();
            let live = dir.join(STORAGE);
            std::fs::rename(live.join("unsent"), dir.join("note")).unwrap();
            if says {
                kept::write(&live.join(ALL_SENT), b"1").unwrap();
            }
            begin(dir, &store, Some(NEW), Some(&earlier)).unwrap();
            finish(dir, &store, Some(NEW)).unwrap();
            assert_eq!(closed(dir), !says);
            unlocked(dir, &store, NEW, &boxes);
            assert_eq!((waits(dir), closed(dir)), (!says, !says));
        }
    }
}
