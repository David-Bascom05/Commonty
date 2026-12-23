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
    // a log it does not know it takes for none, and writes over
    assert!(log.starts_with(b"CTYLOG03"), "the older app drops every save in a log of another form");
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
