// A device key held outside the device's folder (the app's key store):
// nothing secret on disk, the master-key file of an older device used only
// until the account lists the device, and saving while locked.
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use commonty_storage::inbox;
use commonty_storage::keys::{DeviceKey, FileDeviceKey, Keys};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

fn held(seed: u8) -> Arc<dyn DeviceKey> {
    Arc::new(FileDeviceKey::from_secret([seed; 32]))
}

fn attach(c: &mut Client, b: &Arc<MemStore>) {
    c.attach(1, "r", "h", "b", b.clone());
}

// a folder as a device from before per-device keys left it: the master key
// in `key`, a catalog, nothing else that holds keys
fn legacy(dir: &Path, files: &[(&str, &[u8])]) -> Keys {
    let keys = Keys::generate().unwrap();
    let mut c = Client::create(dir, "old laptop", keys.clone()).unwrap();
    for (p, d) in files {
        c.put(p, d).unwrap();
    }
    c.save().unwrap();
    drop(c);
    for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] {
        let _ = fs::remove_file(dir.join(f));
    }
    fs::write(dir.join("key"), keys.master()).unwrap();
    keys
}

fn no_secret_files(dir: &Path) {
    for f in ["ring", "device-key", "recovery-pending"] {
        assert!(!dir.join(f).exists(), "{f} written");
    }
}

#[test]
fn an_old_device_adds_its_held_key_and_stops_reading_the_master_key() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    let keys = legacy(&dir, &[("notes.txt", b"before")]);
    let device = held(7);
    let box1 = Arc::new(MemStore::new(1 << 30));

    // before a box is reached the master key opens the files, from memory
    let mut c = Client::open_with(&dir, device.clone()).unwrap();
    assert_eq!(c.get("notes.txt").unwrap(), b"before");
    assert!(c.account().links.is_empty());
    attach(&mut c, &box1);
    c.sync().unwrap();
    // the recovery key signed the link that lists the held key
    let a = c.account().clone();
    assert_eq!(a.links.len(), 1);
    assert_eq!(a.links[0].signer, keys.owner());
    assert!(a.member(&device.public()).is_some());
    c.put("after.txt", b"after").unwrap();
    c.sync().unwrap();
    drop(c);
    no_secret_files(&dir);
    assert!(dir.join("key").exists(), "the app never deletes it; the owner does");

    // the file is not read any more: another owner's key there changes nothing
    fs::write(dir.join("key"), Keys::generate().unwrap().master()).unwrap();
    let mut c = Client::open_with(&dir, device.clone()).unwrap();
    attach(&mut c, &box1);
    assert_eq!(c.get("notes.txt").unwrap(), b"before");
    assert_eq!(c.get("after.txt").unwrap(), b"after");
    no_secret_files(&dir);

    // and another key in the store is not this device
    assert!(Client::open_with(&dir, held(8)).is_err());
}

#[test]
fn a_recovery_pending_file_is_taken_the_same_way() {
    // what the app made of an old folder before: `key` moved to recovery-pending
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    legacy(&dir, &[("a", b"1")]);
    Client::open(&dir).unwrap();
    assert!(dir.join("recovery-pending").exists());
    let device = held(3);
    let mut c = Client::open_with(&dir, device.clone()).unwrap();
    attach(&mut c, &Arc::new(MemStore::new(1 << 30)));
    c.sync().unwrap();
    assert!(c.account().member(&device.public()).is_some());
    assert_eq!(c.get("a").unwrap(), b"1");
    // left for the owner to remove, never written again
    let before = fs::metadata(dir.join("recovery-pending")).unwrap().modified().unwrap();
    drop(c);
    Client::open_with(&dir, device).unwrap();
    assert_eq!(
        fs::metadata(dir.join("recovery-pending")).unwrap().modified().unwrap(),
        before
    );
}

#[test]
fn a_device_with_neither_its_key_listed_nor_a_master_key_is_refused() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    Client::init(&dir, "cli").unwrap();
    assert!(Client::open_with(&dir, held(1)).is_err());
}

#[test]
fn saved_while_locked_is_sealed_and_taken_in_at_unlock() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    legacy(&dir, &[]);
    let device = held(9);
    let box1 = Arc::new(MemStore::new(1 << 30));
    let mut c = Client::open_with(&dir, device.clone()).unwrap();
    attach(&mut c, &box1);
    c.sync().unwrap();
    drop(c);

    // locked: no client, no secret
    let secret = b"a photo taken while locked".to_vec();
    inbox::save_locked(&dir, "camera/1.jpg", &secret, 10).unwrap();
    inbox::save_locked(&dir, "camera/1.jpg", b"edited", 11).unwrap();
    let names = inbox::items(&dir).unwrap();
    assert_eq!(names.len(), 2);
    for n in &names {
        let bytes = fs::read(dir.join("inbox").join(n)).unwrap();
        assert!(!bytes.windows(6).any(|w| w == b"camera" || w == b"edited"));
    }

    let mut c = Client::open_with(&dir, device.clone()).unwrap();
    attach(&mut c, &box1);
    assert_eq!(c.take_inbox().unwrap(), 2);
    // in the order saved: the later save is current
    assert_eq!(c.get("camera/1.jpg").unwrap(), b"edited");
    assert!(inbox::items(&dir).unwrap().is_empty());
    c.sync().unwrap();
    drop(c);

    // a damaged item is refused, never taken as another file
    inbox::save_locked(&dir, "x", b"y", 12).unwrap();
    let n = &inbox::items(&dir).unwrap()[0];
    let p = dir.join("inbox").join(n);
    let mut b = fs::read(&p).unwrap();
    let last = b.len() - 1;
    b[last] ^= 1;
    fs::write(&p, b).unwrap();
    let mut c = Client::open_with(&dir, device).unwrap();
    assert!(c.take_inbox().is_err());
    assert!(c.get("x").is_err());
}

#[test]
fn locked_saves_wait_when_the_account_moved_on() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    // never unlocked: there is no key to seal to
    legacy(&dir, &[]);
    assert!(inbox::save_locked(&dir, "a", b"b", 1).is_err());
    let device = held(5);
    let mut c = Client::open_with(&dir, device).unwrap();
    attach(&mut c, &Arc::new(MemStore::new(1 << 30)));
    c.sync().unwrap();
    drop(c);
    inbox::save_locked(&dir, "a", b"b", 1).unwrap();
    // an inbox key for a generation the account is not at
    let (g, public) = inbox::locked_key(&dir).unwrap();
    fs::write(dir.join("inbox-key"), inbox::encode_key(g + 1, &public)).unwrap();
    assert!(inbox::save_locked(&dir, "a", b"b", 2).is_err());
}
