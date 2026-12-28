//! Seeded histories of the store itself (the simulator drives the core only):
//! devices write, sync, offer checkpoints, leave, join and stay away half a
//! year. Whatever happened, a sync by a listed device succeeds, listed devices
//! end reading the same, and each one's own last write is there.
//! `STORE_SEEDS` and `STORE_FROM` choose more.
use commonty_records::replica::set;
use commonty_records::Kind;
use commonty_records_store::seal::Keys;
use commonty_records_store::{Standing, Store};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, KeySigner, Ring};
use ed25519_dalek::SigningKey;
use std::collections::BTreeSet;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::path::Path;
use std::sync::{Arc, Mutex};

const DAY: u64 = 24 * 3600 * 1000;
const DEVICES: usize = 5;

/// A directory that writes each name once, as a box does
struct Once(DirStore);

impl PieceStore for Once {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        match self.0.get(name) {
            Ok(held) if held == bytes => Ok(()),
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => self.0.put(name, bytes),
        }
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.0.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.0.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.0.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.0.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.0.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        self.0.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        Ok((self.free()?, 0))
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(Vec::new())
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        Ok(true)
    }
    fn takes_records(&self) -> io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        (z ^ (z >> 31)) % n
    }
}

type Gone = Arc<Mutex<BTreeSet<[u8; 32]>>>;

fn key(n: usize) -> SigningKey {
    SigningKey::from_bytes(&[n as u8 + 11; 32])
}

fn public(n: usize) -> [u8; 32] {
    KeySigner::public(&key(n))
}

/// Log ids from the seed, so a history runs the same twice
#[derive(Clone)]
struct Logs(Arc<Mutex<Rng>>);

impl Logs {
    fn next(&mut self) -> [u8; 16] {
        let mut r = self.0.lock().unwrap();
        let mut id = [0; 16];
        id[..8].copy_from_slice(&r.below(u64::MAX).to_le_bytes());
        id[8..].copy_from_slice(&r.below(u64::MAX).to_le_bytes());
        id
    }
}

fn open(dir: &Path, n: usize, gone: &Gone, logs: &Logs) -> Store {
    begin(dir, n, gone, logs, false, None)
}

/// Opens, or recovers when the journal will not open
fn begin(dir: &Path, n: usize, gone: &Gone, logs: &Logs, recover: bool, first: Option<[u8; 16]>) -> Store {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(key(n)), "personal");
    let gone = gone.clone();
    let accepts = move |signer: &[u8; 32]| match () {
        _ if gone.lock().unwrap().contains(signer) => Standing::Before,
        _ if (0..DEVICES).any(|n| public(n) == *signer) => Standing::Now,
        _ => Standing::Never,
    };
    let home = dir.join(n.to_string());
    let mut opened = if let Some(first) = first {
        Store::open_as(&home, keys, Box::new(accepts), first).unwrap()
    } else if recover {
        Store::recover(&home, keys, Box::new(accepts)).unwrap().0
    } else {
        match Store::open(&home, keys.clone(), Box::new(accepts.clone())) {
            Ok(store) => store,
            Err(e) => panic!("open {e}"),
        }
    };
    let mut logs = logs.clone();
    opened.logs = Some(Box::new(move || logs.next()));
    opened
}

fn read(s: &Store, device: usize) -> Option<Vec<u8>> {
    let cells = s.replica.cells();
    let of_it = cells.record("mail", &[device as u8; 16]);
    let shown = of_it.iter().find(|(k, _)| &*k.field == "title").and_then(|(k, v)| commonty_records::state::shown(k.kind, v));
    shown.map(|v| v.bytes.to_vec())
}

/// A folder's files as they were
type Files = Vec<(std::ffi::OsString, Vec<u8>)>;

struct Device {
    store: Option<Store>,
    wrote: Option<Vec<u8>>,
    /// the last of its writes a sync carried off
    synced: Option<Vec<u8>>,
    /// its folder as copied once, and what it had written then
    backup: Option<(Files, Option<Vec<u8>>)>,
}

/// The step a value `device:step` was written at
fn at(value: &Option<Vec<u8>>) -> Option<u64> {
    String::from_utf8_lossy(value.as_deref()?).split(':').nth(1)?.parse().ok()
}

/// Whether `value` is waiting for the person, on a device that could not put
/// it back by itself
fn waits(store: &Store, value: &Option<Vec<u8>>) -> bool {
    store.unsent().iter().any(|u| u.value == *value)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn copy(dir: &Path) -> Files {
    std::fs::read_dir(dir).unwrap().map(|f| f.unwrap()).filter(|f| f.path().is_file()).map(|f| (f.file_name(), std::fs::read(f.path()).unwrap())).collect()
}

/// What the histories did, said at the end: a search that stops reaching
/// these finds nothing
static DID: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

fn did(what: usize, by: u64) {
    DID[what].fetch_add(by, Ordering::Relaxed);
}

fn history(seed: u64) {
    let mut rng = Rng(seed);
    let dir = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let gone: Gone = Arc::default();
    let mut devices: Vec<Device> = (0..DEVICES).map(|_| Device { store: None, wrote: None, synced: None, backup: None }).collect();
    let logs = Logs(Arc::new(Mutex::new(Rng(seed ^ 0x1095))));
    for n in 0..DEVICES {
        std::fs::create_dir_all(dir.path().join(n.to_string())).unwrap();
        // a store begun under a chosen id, so that a history runs the same
        let first = logs.clone().next();
        drop(begin(dir.path(), n, &gone, &logs, false, Some(first)));
    }
    let mut log = Vec::new();
    let mut now = DAY;
    let listed = |gone: &Gone, n: usize| !gone.lock().unwrap().contains(&public(n));
    for step in 0..60u64 {
        let n = rng.below(DEVICES as u64) as usize;
        if !listed(&gone, n) {
            continue;
        }
        let d = &mut devices[n];
        let what = rng.below(100);
        let store = d.store.get_or_insert_with(|| open(dir.path(), n, &gone, &logs));
        log.push((step, n, what));
        did(0, u64::from(what < 35));
        did(1, u64::from((35..70).contains(&what)));
        did(2, u64::from((70..80).contains(&what)));
        did(3, u64::from((80..84).contains(&what)));
        match what {
            0..=34 => {
                let value = format!("{n}:{step}").into_bytes();
                // refused only after removal, which no listed device suffers
                // but for silence
                match store.write(vec![set("mail", [n as u8; 16], "title", Kind::Latest, b"", Some(&value))], step) {
                    Ok(()) => d.wrote = Some(value),
                    Err(e) => assert!(!store.admitted(), "seed {seed}: {e} {log:?}"),
                }
            }
            35..=69 => {
                store.sync_at(&boxes, now).unwrap_or_else(|e| panic!("seed {seed}: sync {e} {log:?}"));
                if !waits(store, &d.wrote) {
                    d.synced = d.wrote.clone();
                }
            }
            70..=79 => {
                store.checkpoint(&boxes).unwrap_or_else(|e| panic!("seed {seed}: checkpoint {e} {log:?}"));
                if !waits(store, &d.wrote) {
                    d.synced = d.wrote.clone();
                }
            }
            80..=83 => d.store = None,
            84 => {
                d.store = None;
                d.backup = Some((copy(&dir.path().join(n.to_string())), d.wrote.clone()));
            }
            // the folder comes back older: what was synced since is on the
            // box, what was not is gone with the folder that held it
            85..=86 => {
                if let Some((files, then)) = d.backup.clone() {
                    did(4, 1);
                    d.store = None;
                    let home = dir.path().join(n.to_string());
                    std::fs::remove_dir_all(&home).unwrap();
                    std::fs::create_dir_all(&home).unwrap();
                    for (name, bytes) in files {
                        std::fs::write(home.join(name), bytes).unwrap();
                    }
                    d.wrote = if at(&then) > at(&d.synced) { then } else { d.synced.clone() };
                }
            }
            87..=91 => {
                let days = rng.below(100);
                did(7, days);
                now += days * DAY;
            }
            // one bit of the journal goes bad: it is said, and recovered from
            92..=93 => {
                d.store = None;
                let home = dir.path().join(n.to_string());
                let journal = std::fs::read_dir(&home).unwrap().map(|f| f.unwrap().path()).find(|p| p.file_name().unwrap().to_string_lossy() == format!("journal-{}", hex(&std::fs::read(home.join("log")).unwrap())));
                let Some(path) = journal else { continue };
                let mut bytes = std::fs::read(&path).unwrap();
                if bytes.is_empty() {
                    continue;
                }
                let at = rng.below(bytes.len() as u64) as usize;
                bytes[at] ^= 1 << rng.below(8);
                did(5, 1);
                std::fs::write(&path, bytes).unwrap();
                let store = begin(dir.path(), n, &gone, &logs, true, None);
                // what it kept, or what a box already has
                let kept = read(&store, n);
                d.wrote = if self::at(&kept) > self::at(&d.synced) { kept } else { d.synced.clone() };
                d.store = Some(store);
            }
            _ => {
                if (0..DEVICES).filter(|m| listed(&gone, *m)).count() > 2 {
                    gone.lock().unwrap().insert(public(n));
                    did(6, 1);
                    d.store = None;
                }
            }
        }
    }
    let left: Vec<usize> = (0..DEVICES).filter(|n| listed(&gone, *n) && devices[*n].wrote.is_some()).collect();
    for round in 0..4 {
        for &n in &left {
            let store = devices[n].store.get_or_insert_with(|| open(dir.path(), n, &gone, &logs));
            let asked = store.unsent().len();
            store.sync_at(&boxes, now).unwrap_or_else(|e| panic!("seed {seed}: last sync {n} {e} {log:?}"));
            // by then all is known: nothing is put to the person over and over
            assert!(round < 3 || store.unsent().len() == asked, "seed {seed}: device {n} asks again; {log:?}");
        }
    }
    for &of in &left {
        let writer = devices[of].store.as_ref().unwrap();
        let waiting = waits(writer, &devices[of].wrote);
        for &n in &left {
            let s = devices[n].store.as_ref().unwrap();
            // each device's last write is read by all, or else its writer
            // holds it for the person and all read the same
            let expected = if waiting { read(writer, of) } else { devices[of].wrote.clone() };
            assert_eq!(read(s, of), expected, "seed {seed}: device {n} on {of}'s write; {log:?}");
        }
    }
}

#[test]
fn what_listed_devices_wrote_is_read_by_all_of_them() {
    let env = |name: &str, or| std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(or);
    let (from, n) = (env("STORE_FROM", 0), env("STORE_SEEDS", if cfg!(debug_assertions) { 20 } else { 200 }));
    // and those that once lost a write: after a recovery, a log closed below
    // what was sent of it (406), a restored folder left out of the box (98), a
    // log found closed in the middle of a sync (8500315), one closed on other
    // batches than a restored folder held (9500978), an older folder recovered (20301687)
    // or put back (30301924), a closed batch lost to damage (30205592), a fork
    // noted lower than it was (30003087), a log closed below what a folder since
    // put back had sent (50003598) and below what had settled (50102211), a list
    // whose last links were by one since removed (170010031)
    for seed in (from..from + n).chain([98, 406, 8500315, 9500978, 20301687, 30003087, 30205592, 30301924, 50003598, 50102211, 110101543, 120010722, 120102563, 120104813, 170010031]) {
        history(seed);
        did(8, 1);
    }
    let d: Vec<u64> = DID.iter().map(|d| d.load(Ordering::Relaxed)).collect();
    println!("histories {} days {} writes {} syncs {} checkpoints offered {} closed {} folders put back {} journals damaged {} left {}", d[8], d[7], d[0], d[1], d[2], d[3], d[4], d[5], d[6]);
}
