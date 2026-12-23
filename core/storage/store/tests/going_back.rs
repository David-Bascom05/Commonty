//! Going back to an older app with saves still unsent loses none of them.
//! The older app (0.13, and 0.46's storage command) reads this device's
//! folder by its own rules, written out here as they are at those tags: a
//! bundle is as long as its last whole record says, however many chunks came
//! after, and what the cache file holds beyond that is cut off at opening
//! (client.rs, finish_open there). Red on the code it was written against
//! (2026-12-23): a save into an open bundle logged only its chunks
use commonty_storage::catalog::{read_log_with, BundleState, Catalog, Entry};
use commonty_storage::keys::{DeviceKey, FileDeviceKey, Key, Keys};
use commonty_storage::{crypto, Client, FleetConfig};
use std::path::Path;
use std::sync::Arc;

fn held() -> FileDeviceKey {
    FileDeviceKey::from_secret([7; 32])
}

// the catalog as the older app has it once it has read the folder
fn as_the_older_app_reads(dir: &Path) -> Catalog {
    let read = |n: &str| std::fs::read(dir.join(n)).unwrap();
    let local: Key = held().unseal(read("local-key").strip_prefix(b"CTYLOCL1").unwrap()).unwrap().try_into().unwrap();
    let raw = read("catalog");
    let plain = crypto::open(&local, b"commonty catalog at rest", raw.strip_prefix(b"CTYLOCL1").expect("a form the older app knows")).unwrap();
    assert!(plain.starts_with(b"CTYCATALOG05"), "the older app does not open a catalog in another form");
    let mut cat = Catalog::decode(&plain).unwrap();
    let log = read("log");
    // a log it does not know it takes for none, and writes over. A crash
    // between a catalog written whole and its new log leaves an empty one, or
    // a head cut short: the catalog then has it all
    assert!(b"CTYLOG03".starts_with(&log[..log.len().min(8)]), "the older app drops every save in a log of another form");
    let aad = [&b"commonty log at rest "[..], &cat.snapshot.to_le_bytes()].concat();
    let open = move |p: &[u8]| crypto::open(&local, &aad, p).ok();
    for e in read_log_with(&log, cat.snapshot, Some(&open)).unwrap().records.into_iter().flatten() {
        // a kind added here is one the older app stops at: all after it is lost
        match e {
            Entry::Chunk(id, at) => {
                cat.chunks.insert(id, at);
            }
            Entry::Bundle(b) => {
                cat.bundles.insert(b.id, *b);
            }
            e @ (Entry::Version(_) | Entry::Manifest(..) | Entry::Seq(_)) => cat.apply(e),
        }
    }
    cat
}

fn nothing_cut_off(dir: &Path, when: &str) {
    let cat = as_the_older_app_reads(dir);
    for (id, at) in &cat.chunks {
        let b = &cat.bundles[&at.bundle];
        let end = at.offset + u64::from(at.sealed);
        assert!(b.state == BundleState::Stored || end <= b.len, "{when}: the older app cuts the bundle at {} bytes, and a saved chunk ends at {end}", b.len);
        assert!(b.state == BundleState::Stored || b.chunks.iter().any(|c| c.id == *id), "{when}: the older app's bundle does not list a saved chunk");
    }
}

#[test]
fn unsent_saves_are_whole_for_the_older_app() {
    let t = tempfile::TempDir::new().unwrap();
    let dir = t.path().join("device");
    // sealed on the disk, as the app's is
    let app = || FleetConfig::app(None);
    let mut c = Client::init_keys_with(&dir, "device", &Keys::generate().unwrap(), Arc::new(held()), app()).unwrap();
    c.save().unwrap();
    for i in 0..4 {
        c.put(&format!("file {i}"), format!("save number {i}").as_bytes()).unwrap();
        nothing_cut_off(&dir, &format!("after save {i}"));
    }
    // and after the app was closed and opened between two saves
    drop(c);
    let mut c = Client::open_with(&dir, Arc::new(held()), app()).unwrap();
    c.put("file 4", b"save number 4").unwrap();
    nothing_cut_off(&dir, "after opening again and a save");
}

// The older app's take_inbox, as far as a stop goes: it opens every item of
// `inbox/` in the order of their names, and the first it cannot open or save
// ends the round, so none after it is taken. `bad` are the bytes of the items
// that cannot be. How many it takes
fn the_older_app_takes_the_inbox(dir: &Path, bad: &[u8]) -> Result<usize, String> {
    let inbox = dir.join("inbox");
    let mut names: Vec<String> = std::fs::read_dir(&inbox).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| !n.starts_with('.')).collect();
    names.sort();
    for (n, name) in names.iter().enumerate() {
        let sealed = std::fs::read(inbox.join(name)).map_err(|e| format!("{name}: {e}"))?;
        if sealed == bad {
            return Err(format!("stops at {name}, {} still waiting", names.len() - n));
        }
        std::fs::remove_file(inbox.join(name)).unwrap();
    }
    Ok(names.len())
}

#[test]
fn a_held_save_never_stops_the_older_apps_inbox() {
    use commonty_storage::inbox::{save_locked, unread};
    let t = tempfile::TempDir::new().unwrap();
    let dir = t.path().join("device");
    let app = || FleetConfig::app(None);
    let mut c = Client::init_keys_with(&dir, "device", &Keys::generate().unwrap(), Arc::new(held()), app()).unwrap();
    let bad = b"not an item".to_vec();
    // one an earlier build left held in the inbox itself, and one still to try
    std::fs::create_dir_all(dir.join("inbox")).unwrap();
    std::fs::write(dir.join("inbox/0000000000000001-0000000000000000aa-held"), &bad).unwrap();
    std::fs::write(dir.join("inbox/0000000000000002-0000000000000000bb"), &bad).unwrap();
    save_locked(&dir, "after.txt", b"after", 3).unwrap();
    assert_eq!(c.take_inbox().unwrap(), 1);
    assert_eq!(c.get("after.txt").unwrap(), b"after");
    assert_eq!(unread(&dir), Some((2, 1)), "both are still known to be waiting");

    save_locked(&dir, "later.txt", b"later", 4).unwrap();
    assert_eq!(the_older_app_takes_the_inbox(&dir, &bad), Ok(1));
}

// The same at every step a crash can fall on, across a bundle closing for its
// count of chunks and a catalog written whole
#[test]
fn unsent_saves_are_whole_for_the_older_app_at_every_crash_step() {
    let app = || FleetConfig::app(None);
    let made = tempfile::TempDir::new().unwrap();
    let mut c = Client::init_keys_with(&made.path().join("device"), "device", &Keys::generate().unwrap(), Arc::new(held()), app()).unwrap();
    let save = |c: &mut Client, i: u32| c.put(&format!("file {i}"), format!("save number {i}").as_bytes()).map(|_| ());
    // two short of what a bundle takes
    for i in 0..1022 {
        save(&mut c, i).unwrap();
    }
    drop(c);
    for steps in 0.. {
        assert!(steps < 200, "the saves never finished");
        let t = tempfile::TempDir::new().unwrap();
        let dir = t.path().join("device");
        copy(&made.path().join("device"), &dir);
        let faults = Arc::new(commonty_storage::boxes::Faults::default());
        let mut c = Client::open_with(&dir, Arc::new(held()), app()).unwrap();
        c.faults = Some(faults.clone());
        faults.crash_after(steps);
        let done = (1022..1026).try_for_each(|i| {
            save(&mut c, i)?;
            if i == 1024 { c.save() } else { Ok(()) }
        });
        let crashed = faults.crashed();
        let bundles = c.cat.bundles.len();
        drop(c);
        faults.disarm();
        nothing_cut_off(&dir, &format!("a crash after {steps} steps"));
        if !crashed {
            done.unwrap();
            assert_eq!(bundles, 2, "the saves cross into a second bundle");
            break;
        }
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        match e.file_type().unwrap().is_dir() {
            true => copy(&e.path(), &to.join(e.file_name())),
            false => drop(std::fs::copy(e.path(), to.join(e.file_name())).unwrap()),
        }
    }
}
