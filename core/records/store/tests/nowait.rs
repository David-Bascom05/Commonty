//! A sync lets the store go around every call to a box: the app writes in the
//! middle of any of them, and none of what it wrote is lost.
mod once;

use commonty_records_store::app::{Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use once::Once;

const T: Table = Table::new("notes", 1);
const A: Text = Text::new("a");

fn open(dir: &Path, who: u8) -> Db {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal");
    Db::open(dir, keys, Box::new(|_| Standing::Now), Indexes::default()).unwrap()
}

fn add(db: &mut Db, s: String) {
    db.edit(&T, |e| {
        let id = e.new_record();
        e.put(id, A, s)
    })
    .unwrap();
}

fn all(db: &Db) -> BTreeSet<String> {
    db.list(&T, usize::MAX).into_iter().filter_map(|i| db.text(&T, i, A)).collect()
}

/// The app writing while a box is being called: before every `every`th call
struct Meanwhile<'a> {
    inner: &'a Once,
    app: Arc<Mutex<App>>,
}

struct App {
    db: Db,
    every: u64,
    calls: u64,
    wrote: BTreeSet<String>,
    name: &'static str,
}

impl Meanwhile<'_> {
    /// The app's thread writes while this call to a box is under way. It must
    /// be done before the call is: the sync does not hold the store here
    fn write(&self) {
        let app = self.app.clone();
        let (done, is_done) = mpsc::channel();
        std::thread::spawn(move || {
            let mut app = app.lock().unwrap();
            app.calls += 1;
            if app.every > 0 && app.calls % app.every == 0 && app.wrote.len() < 120 {
                let title = format!("{}{}", app.name, app.calls);
                app.wrote.insert(title.clone());
                add(&mut app.db, title);
            }
            let _ = done.send(());
        });
        if let Err(e) = is_done.recv_timeout(Duration::from_secs(10)) {
            eprintln!("the app waited on a box call, or could not write ({e}):\n{}", std::backtrace::Backtrace::force_capture());
            std::process::abort();
        }
    }
}

impl PieceStore for Meanwhile<'_> {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        self.write();
        self.inner.put(n, b)
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> {
        self.write();
        self.inner.get(n)
    }
    fn get_range(&self, n: &str, a: u64, l: u64) -> io::Result<Vec<u8>> {
        self.inner.get_range(n, a, l)
    }
    fn exists(&self, n: &str) -> io::Result<bool> {
        self.write();
        self.inner.exists(n)
    }
    fn delete(&self, n: &str) -> io::Result<()> {
        self.write();
        self.inner.delete(n)
    }
    fn list(&self, d: &str) -> io::Result<Vec<String>> {
        self.write();
        self.inner.list(d)
    }
    fn free(&self) -> io::Result<u64> {
        self.inner.free()
    }
    fn list_page(&self, d: &str, a: &str, l: usize) -> io::Result<Vec<String>> {
        self.inner.list_page(d, a, l)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.inner.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.inner.disks()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.inner.takes_checkpoints()
    }
    fn takes_records(&self) -> io::Result<bool> {
        self.write();
        self.inner.takes_records()
    }
    commonty_storage::no_retention!();
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for f in std::fs::read_dir(from).unwrap() {
        let f = f.unwrap();
        match f.file_type().unwrap().is_dir() {
            true => copy(&f.path(), &to.join(f.file_name())),
            false => drop(std::fs::copy(f.path(), to.join(f.file_name())).unwrap()),
        }
    }
}

#[test]
fn what_is_written_during_any_box_call_is_kept() {
    let mut checked = 0;
    for every in 1..=7 {
        let dir = tempfile::TempDir::new().unwrap();
        let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
        let device = |who: u8, name: &'static str| Meanwhile { inner: &place, app: Arc::new(Mutex::new(App { db: open(&dir.path().join(name), who), every, calls: 0, wrote: BTreeSet::new(), name })) };
        let (one, two) = (device(11, "a"), device(12, "b"));
        let mut wrote = BTreeSet::new();
        let mut third = None;
        for round in 0..8 {
            for (i, d) in [&one, &two].into_iter().chain(third.as_ref()).enumerate() {
                let syncer = {
                    let mut app = d.app.lock().unwrap();
                    let title = format!("{}-round {round}", app.name);
                    add(&mut app.db, title.clone());
                    app.wrote.insert(title);
                    app.db.syncer().unwrap()
                };
                // the app is not held: its box calls write through it
                let done = match (round + i) % 3 {
                    0 => syncer.checkpoint(&[d]),
                    _ => syncer.sync(&[d]),
                };
                done.unwrap_or_else(|e| panic!("every {every}, round {round}, device {i}: {e}"));
                let mut app = d.app.lock().unwrap();
                app.db.refresh().unwrap();
                // what it says is on the boxes is there: a new device reads it
                // from a copy of them
                if app.db.not_on_boxes() == 0 {
                    let at = dir.path().join(format!("check-{round}-{i}"));
                    copy(&dir.path().join("box"), &at.join("box"));
                    let mut new = open(&at.join("new"), 14);
                    new.sync(&[&Once(DirStore::create_local(&at.join("box")).unwrap())]).unwrap();
                    let missing: Vec<_> = app.wrote.difference(&all(&new)).cloned().collect();
                    assert!(missing.is_empty(), "every {every}, round {round}, {}: said to be on a box: {missing:?}", app.name);
                    checked += 1;
                }
            }
            // one joins late, writing while it does
            if round == 3 {
                third = Some(device(13, "c"));
            }
        }
        let devices = [&one, &two, third.as_ref().unwrap()];
        for d in devices {
            let mut app = d.app.lock().unwrap();
            app.every = 0;
            wrote.extend(app.wrote.clone());
        }
        for _ in 0..3 {
            for d in devices {
                let mut app = d.app.lock().unwrap();
                app.db.sync(&[&place]).unwrap();
            }
        }
        for d in devices {
            let app = d.app.lock().unwrap();
            assert_eq!(app.db.not_on_boxes(), 0, "every {every}");
            let has = all(&app.db);
            let lost: Vec<_> = wrote.difference(&has).collect();
            assert!(lost.is_empty(), "every {every}, {}: lost {lost:?} of {}", app.name, wrote.len());
            assert_eq!(has.len(), wrote.len(), "every {every}");
            assert!(app.db.unsent().is_empty(), "every {every}");
        }
        // and the copy shown is the one a fresh start builds
        drop(one.app);
        assert_eq!(all(&open(&dir.path().join("a"), 11)), wrote, "every {every}");
    }
    assert!(checked > 0, "no device ever had all it wrote on the box");
}

/// A device goes on writing while it moves to a new log: one set aside for its
/// silence, and one whose folder was copied. No write waits or is refused
#[test]
fn a_device_joining_again_never_stops_the_app() {
    const LONG: u64 = 1000 * 24 * 60 * 60 * 1000;
    for every in 1..=5 {
        for copied in [false, true] {
            let case = format!("every {every}, copied {copied}");
            let dir = tempfile::TempDir::new().unwrap();
            let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
            let quiet = |name: &str, who: u8| open(&dir.path().join(name), who);
            let (mut a, mut b) = (quiet("a", 11), quiet("b", 12));
            a.sync(&[&place]).unwrap();
            b.sync(&[&place]).unwrap();
            a.sync(&[&place]).unwrap();
            add(&mut b, "sent before".into());
            b.sync(&[&place]).unwrap();
            let old = b.store().unwrap().log();
            add(&mut b, "not sent".into());
            let mut wrote: BTreeSet<String> = ["sent before".into(), "not sent".into()].into();
            if copied {
                drop(b);
                copy_files(&dir.path().join("b"), &dir.path().join("older"));
                let mut first = quiet("b", 12);
                add(&mut first, "the first copy".into());
                first.sync(&[&place]).unwrap();
                wrote.insert("the first copy".into());
                b = quiet("older", 12);
                add(&mut b, "the older copy".into());
                wrote.insert("the older copy".into());
            } else {
                for now in [1, LONG, 2 * LONG] {
                    a.syncer().unwrap().sync_at(&[&place], now).unwrap();
                }
            }
            let syncing = Meanwhile { inner: &place, app: Arc::new(Mutex::new(App { db: b, every, calls: 0, wrote: BTreeSet::new(), name: "meanwhile" })) };
            for _ in 0..3 {
                let syncer = syncing.app.lock().unwrap().db.syncer().unwrap();
                syncer.sync(&[&syncing]).unwrap_or_else(|e| panic!("{case}: {e}"));
                let mut app = syncing.app.lock().unwrap();
                app.db.refresh().unwrap();
                // all it wrote is in sight the whole time
                let has = all(&app.db);
                let lost: Vec<_> = wrote.iter().chain(&app.wrote).filter(|w| !has.contains(*w)).cloned().collect();
                assert!(lost.is_empty(), "{case}: out of sight {lost:?}");
            }
            let mut app = syncing.app.lock().unwrap();
            app.every = 0;
            wrote.extend(app.wrote.clone());
            assert_ne!(app.db.store().unwrap().log(), old, "{case}: did not join again");
            for _ in 0..3 {
                app.db.sync(&[&place]).unwrap();
                a.sync(&[&place]).unwrap();
            }
            let lost: Vec<_> = wrote.difference(&all(&a)).cloned().collect();
            assert!(lost.is_empty(), "{case}: lost {lost:?}");
            assert!(app.db.unsent().is_empty() && app.db.not_on_boxes() == 0, "{case}");
        }
    }
}

fn copy_files(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for f in std::fs::read_dir(from).unwrap().map(Result::unwrap).filter(|f| f.path().is_file()) {
        std::fs::copy(f.path(), to.join(f.file_name())).unwrap();
    }
}
