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
    for f in [
        "recovery-pending",
        "account",
        "ring",
        "device-key",
        "inbox-key",
    ] {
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
    let mut c = Client::open_with(&dir, device.clone(), commonty_storage::FleetConfig::TOOL).unwrap();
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
    assert!(
        dir.join("key").exists(),
        "the app never deletes it; the owner does"
    );

    // the file is not read any more: another owner's key there changes nothing
    fs::write(dir.join("key"), Keys::generate().unwrap().master()).unwrap();
    let mut c = Client::open_with(&dir, device.clone(), commonty_storage::FleetConfig::TOOL).unwrap();
    attach(&mut c, &box1);
    assert_eq!(c.get("notes.txt").unwrap(), b"before");
    assert_eq!(c.get("after.txt").unwrap(), b"after");
    no_secret_files(&dir);

    // and another key in the store is not this device
    assert!(Client::open_with(&dir, held(8), commonty_storage::FleetConfig::TOOL).is_err());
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
    let mut c = Client::open_with(&dir, device.clone(), commonty_storage::FleetConfig::TOOL).unwrap();
    attach(&mut c, &Arc::new(MemStore::new(1 << 30)));
    c.sync().unwrap();
    assert!(c.account().member(&device.public()).is_some());
    assert_eq!(c.get("a").unwrap(), b"1");
    // left for the owner to remove, never written again
    let before = fs::metadata(dir.join("recovery-pending"))
        .unwrap()
        .modified()
        .unwrap();
    drop(c);
    Client::open_with(&dir, device, commonty_storage::FleetConfig::TOOL).unwrap();
    assert_eq!(
        fs::metadata(dir.join("recovery-pending"))
            .unwrap()
            .modified()
            .unwrap(),
        before
    );
}

#[test]
fn a_device_with_neither_its_key_listed_nor_a_master_key_is_refused() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    Client::init(&dir, "cli").unwrap();
    assert!(Client::open_with(&dir, held(1), commonty_storage::FleetConfig::TOOL).is_err());
}

#[test]
fn saved_while_locked_is_sealed_and_taken_in_at_unlock() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    legacy(&dir, &[]);
    let device = held(9);
    let box1 = Arc::new(MemStore::new(1 << 30));
    let mut c = Client::open_with(&dir, device.clone(), commonty_storage::FleetConfig::TOOL).unwrap();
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

    let mut c = Client::open_with(&dir, device.clone(), commonty_storage::FleetConfig::TOOL).unwrap();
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
    let mut c = Client::open_with(&dir, device, commonty_storage::FleetConfig::TOOL).unwrap();
    assert_eq!(c.take_inbox().unwrap(), 0);
    assert!(c.get("x").is_err());
    assert_eq!(inbox::unread(&dir), Some((1, 12)), "kept, and said");
}

// One save that cannot be read held back every save made after it, at each
// unlock: nothing more left the device
#[test]
fn a_save_that_cannot_be_read_holds_back_none_after_it() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    legacy(&dir, &[]);
    let device = held(9);
    let box1 = Arc::new(MemStore::new(1 << 30));
    let open = |at: u64| {
        let mut c = Client::open_with(&dir, device.clone(), commonty_storage::FleetConfig::TOOL).unwrap();
        attach(&mut c, &box1);
        c.clock = Some(at);
        c
    };
    let mut c = open(5);
    c.sync().unwrap();
    drop(c);
    inbox::save_locked(&dir, "first", b"1", 10).unwrap();
    let broken = inbox::save_locked(&dir, "notes", b"early", 11).unwrap();
    inbox::save_locked(&dir, "last", b"3", 12).unwrap();
    // changed on the disk
    let at = dir.join("inbox").join(&broken);
    let whole = fs::read(&at).unwrap();
    let mut bad = whole.clone();
    *bad.last_mut().unwrap() ^= 1;
    fs::write(&at, bad).unwrap();

    let mut c = open(100);
    assert_eq!(c.take_inbox().unwrap(), 2);
    assert_eq!((c.get("first").unwrap(), c.get("last").unwrap()), (b"1".to_vec(), b"3".to_vec()));
    let kept = inbox::items(&dir).unwrap();
    assert_eq!(kept.len(), 1, "never dropped");
    assert_eq!(inbox::unread(&dir), Some((1, 11)));
    // readable again: not tried again at once, but after a pause
    fs::write(dir.join("inbox").join(&kept[0]), &whole).unwrap();
    c.clock = Some(130);
    assert_eq!(c.take_inbox().unwrap(), 0);
    // the file was saved anew meanwhile: that stays current, the kept one
    // goes in beside it
    c.put("notes", b"later").unwrap();
    c.clock = Some(161);
    assert_eq!(c.take_inbox().unwrap(), 1);
    assert_eq!(c.get("notes").unwrap(), b"later");
    let heads = c.heads_of("notes");
    assert_eq!(heads.iter().map(|v| v.time).collect::<Vec<_>>(), [130, 11], "both kept, the old one beside it with its own date");
    assert!(inbox::items(&dir).unwrap().is_empty());
    assert_eq!(inbox::unread(&dir), None);
    drop(c);

    // held, then a quit: the next unlock tries it at once, and with nothing
    // newer there it is the current one
    let name = inbox::save_locked(&dir, "alone", b"kept", 200).unwrap();
    let at = dir.join("inbox").join(&name);
    let whole = fs::read(&at).unwrap();
    fs::write(&at, b"cut").unwrap();
    let mut c = open(300);
    assert_eq!(c.take_inbox().unwrap(), 0);
    drop(c);
    fs::write(dir.join("inbox").join(&inbox::items(&dir).unwrap()[0]), &whole).unwrap();
    let mut c = open(301);
    assert_eq!(c.take_inbox().unwrap(), 1);
    assert_eq!(c.get("alone").unwrap(), b"kept");
}

// Saves within one second were taken in by a random number, so an older one
// could end up current; a clock set back did the same
#[test]
fn saves_are_taken_in_the_order_they_were_made() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    legacy(&dir, &[]);
    let mut c = Client::open_with(&dir, held(9), commonty_storage::FleetConfig::TOOL).unwrap();
    attach(&mut c, &Arc::new(MemStore::new(1 << 30)));
    c.sync().unwrap();
    // one of app 0.13's waits already, with the highest number it could draw
    let first = inbox::save_locked(&dir, "a", b"from before", 10).unwrap();
    let inbox_dir = dir.join("inbox");
    fs::rename(inbox_dir.join(&first), inbox_dir.join(format!("{:016x}-{}", 10, "f".repeat(16)))).unwrap();
    let mut names = vec![];
    for i in 0..20u8 {
        // the clock goes back half way
        names.push(inbox::save_locked(&dir, "a", &[i], if i < 10 { 10 } else { 7 }).unwrap());
    }
    assert!(names.windows(2).all(|w| w[0] < w[1]), "{names:?}");
    assert_eq!(c.take_inbox().unwrap(), 21);
    assert_eq!(c.get("a").unwrap(), [19]);
    // nothing waits any more: the clock alone counts
    assert_eq!(inbox::saved_at(&inbox::save_locked(&dir, "a", b"x", 8).unwrap()), 8);
}

#[test]
fn locked_saves_wait_when_the_account_moved_on() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    // never unlocked: there is no key to seal to
    legacy(&dir, &[]);
    assert!(inbox::save_locked(&dir, "a", b"b", 1).is_err());
    let device = held(5);
    let mut c = Client::open_with(&dir, device, commonty_storage::FleetConfig::TOOL).unwrap();
    attach(&mut c, &Arc::new(MemStore::new(1 << 30)));
    c.sync().unwrap();
    drop(c);
    inbox::save_locked(&dir, "a", b"b", 1).unwrap();
    // an inbox key for a generation the account is not at
    let (g, public) = inbox::locked_key(&dir).unwrap();
    fs::write(dir.join("inbox-key"), inbox::encode_key(g + 1, &public)).unwrap();
    assert!(inbox::save_locked(&dir, "a", b"b", 2).is_err());
}

// every byte of every file under `dir`
fn all_bytes(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            all_bytes(&p, out);
        } else {
            out.push((p.display().to_string(), fs::read(&p).unwrap()));
        }
    }
}

fn no_names_on_disk(dir: &Path, names: &[&[u8]]) {
    let mut files = vec![];
    all_bytes(dir, &mut files);
    for (f, b) in files {
        for n in names {
            assert!(
                !b.windows(n.len()).any(|w| w == *n),
                "{} in {f}",
                String::from_utf8_lossy(n)
            );
        }
    }
}

#[test]
fn the_catalog_is_sealed_at_rest_and_a_plain_one_is_sealed_at_first_open() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    // a plain catalog naming a file, from before
    legacy(&dir, &[("tax-return-2026.pdf", b"numbers")]);
    assert!(fs::read(dir.join("catalog"))
        .unwrap()
        .windows(10)
        .any(|w| w == b"tax-return"));
    let device = held(4);
    let box1 = Arc::new(MemStore::new(1 << 30));
    let mut c = Client::open_with(&dir, device.clone(), commonty_storage::FleetConfig::TOOL).unwrap();
    attach(&mut c, &box1);
    c.sync().unwrap();
    // saves after the catalog was written whole go to the log, sealed too
    c.put("letters/secret-plans.txt", b"words").unwrap();
    c.sync().unwrap();
    c.put("letters/more-plans.txt", b"words 2").unwrap();
    drop(c);
    no_names_on_disk(
        &dir,
        &[b"tax-return", b"secret-plans", b"more-plans", b"letters"],
    );

    // it all opens again with the device key, and with no other
    let mut c = Client::open_with(&dir, device, commonty_storage::FleetConfig::TOOL).unwrap();
    attach(&mut c, &box1);
    assert_eq!(c.get("tax-return-2026.pdf").unwrap(), b"numbers");
    assert_eq!(c.get("letters/secret-plans.txt").unwrap(), b"words");
    assert_eq!(c.get("letters/more-plans.txt").unwrap(), b"words 2");
    drop(c);
    assert!(Client::open_with(&dir, held(5), commonty_storage::FleetConfig::TOOL).is_err());
}
