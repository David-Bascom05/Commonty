//! The person's records on a device (docs/design/records.md, The way in), in a
//! binary of its own, as its app is registered for the whole of it.
//!
//!     cargo test -p commonty-app-device --features testing --test records
#![cfg(feature = "testing")]
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::testing::{again, alone, second, until_whole, with_slow_box, Slow, PIN, PLACE};
use commonty_records_store::app::{Indexes, Table, Text};
use commonty_records_store::home::Home;
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const APP: &str = "garden";
const PLANTS: Table = Table::new("garden.plants", 1);
const NAME: Text = Text::new("name");
type Id = [u8; 16];

// which devices, by folder, were told that the garden changed
static TOLD: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

struct Garden;
impl Service for Garden {
    fn forget(&self, _: &Device, _ended: u64) {}
    fn records(&self) -> Option<hooks::Indexing> {
        Some(|indexes| indexes.by_value(&PLANTS, NAME))
    }
    fn synced(&self, device: &Device, services: &BTreeSet<&'static str>) {
        if services.contains(APP) {
            TOLD.lock().unwrap().push(device.dir.clone());
        }
    }
}

fn plant(d: &Device, name: &str) -> Result<Id, String> {
    let new = |e: &mut commonty_records_store::app::Edit| {
        let id = e.new_record();
        e.put(id, NAME, name);
        id
    };
    d.records(APP)?.edit(&PLANTS, new).map_err(|e| e.to_string())
}

fn name(d: &Device, id: Id) -> Option<String> {
    d.records(APP).unwrap().read(|db| db.text(&PLANTS, id, NAME)).unwrap()
}

/// The account's other device: its storage, and its records as it opens them
struct Other {
    home: Home,
    slow: Arc<Slow>,
}

impl Other {
    fn of(d: &Device, dir: &Path, slow: &Arc<Slow>) -> Other {
        let client = second(d, &dir.join("storage"), slow);
        let keys = Keys::new(Arc::new(client.ring().clone()), client.device_key(), "personal");
        let home = Home::open(&dir.join("records"), keys, Box::new(|_| Standing::Now), Indexes::default()).unwrap();
        Other { home, slow: slow.clone() }
    }
    fn sync(&self) {
        self.home.sync(&[self.slow.as_ref()]).unwrap().ended.unwrap();
    }
    fn plant(&self, name: &str) -> Id {
        self.home
            .app(APP)
            .edit(&PLANTS, |e| {
                let id = e.new_record();
                e.put(id, NAME, name);
                id
            })
            .unwrap()
    }
    fn name(&self, id: Id) -> Option<String> {
        self.home.app(APP).read(|db| db.text(&PLANTS, id, NAME)).unwrap()
    }
}

fn wait(what: &str, so: impl Fn() -> bool) {
    let began = Instant::now();
    while !so() {
        assert!(began.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn attach(d: &Device, slow: &Arc<Slow>) {
    let reach = Arc::new(commonty_app_device::net::Reach::new(slow.clone()));
    d.with_client_mut(|c| {
        c.attach(PLACE, "r", "h", "box", reach);
        Ok(())
    })
    .unwrap();
}

/// A change goes up by itself, and the other's comes with the next sync, of
/// which the app is told; a sync that brought nothing of it tells it nothing
#[test]
fn a_change_reaches_the_other_device_and_its_app_is_told() {
    hooks::register(APP, &Garden);
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("phone"));
    let other = Other::of(&d, &tmp.path().join("laptop"), &slow);
    let rose = plant(&d, "rose").unwrap();
    wait("not sent by itself", || d.records_shown().unwrap().care.not_on_boxes == 0);
    other.sync();
    assert_eq!(other.name(rose).as_deref(), Some("rose"));

    let told = || TOLD.lock().unwrap().iter().filter(|at| **at == d.dir).count();
    let before = told();
    let fern = other.plant("fern");
    other.sync();
    until_whole(&d);
    wait("not brought by a sync", || name(&d, fern).as_deref() == Some("fern"));
    wait("the app is not told", || told() > before);
    d.records_sync().unwrap();
    let before = told();
    d.records_sync().unwrap();
    assert_eq!(told(), before, "told of nothing new");
}

/// With the box away a change is made, kept over a start of the app, said to
/// be on this device alone, and sent once the box is back
#[test]
fn a_change_with_the_box_away_is_kept_and_goes_later() {
    hooks::register(APP, &Garden);
    let tmp = tempfile::tempdir().unwrap();
    let at = tmp.path().join("phone");
    let (d, slow) = with_slow_box(&at);
    let other = Other::of(&d, &tmp.path().join("laptop"), &slow);
    d.records_sync().unwrap();
    slow.off(true);
    let rose = plant(&d, "rose").unwrap();
    d.records_sync().unwrap();
    assert_eq!(d.records_shown().unwrap().care.not_on_boxes, 1);
    assert!(!d.heard_all(), "all heard with the box away");
    d.lock(Why::Asked);
    drop(d);

    let d = again(&at);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(name(&d, rose).as_deref(), Some("rose"));
    slow.off(false);
    attach(&d, &slow);
    until_whole(&d);
    wait("not sent", || d.records_shown().unwrap().care.not_on_boxes == 0);
    other.sync();
    assert_eq!(other.name(rose).as_deref(), Some("rose"));
}

/// After a lock nothing answers, whoever holds a handle, and a sync under way
/// ends; the next sitting has all of it
#[test]
fn a_lock_closes_the_records() {
    hooks::register(APP, &Garden);
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("phone"));
    let held = d.records(APP).unwrap();
    let rose = plant(&d, "rose").unwrap();
    d.records_sync().unwrap();
    slow.hold();
    let (at, sync) = (d.clone(), std::sync::mpsc::channel());
    std::thread::spawn(move || sync.0.send(at.records_sync()).unwrap());
    wait("no sync waits", || slow.waiting() > 0);
    d.lock(Why::Asked);
    assert!(held.read(|_| ()).is_err() && d.records(APP).is_err() && plant(&d, "fern").is_err());
    slow.release();
    let _ = sync.1.recv_timeout(Duration::from_secs(20)).expect("the sync goes on after the lock");
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(name(&d, rose).as_deref(), Some("rose"));
    assert!(held.read(|_| ()).is_err(), "a handle of the last sitting reads");
}

/// What an app asks before anything goes for good
#[test]
fn all_is_heard_only_when_it_was() {
    hooks::register(APP, &Garden);
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("phone"));
    let other = Other::of(&d, &tmp.path().join("laptop"), &slow);
    other.sync();
    d.records_sync().unwrap();
    assert!(d.heard_all());
    other.plant("fern");
    other.sync();
    assert!(!d.records_heard(), "the other sent more since");
    assert!(d.heard_all());
}

/// A box of before Records is said to be the reason, and not one that is away
#[test]
fn a_box_that_keeps_no_records_is_said() {
    hooks::register(APP, &Garden);
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("phone"));
    slow.keeps_no_records(true);
    plant(&d, "rose").unwrap();
    d.records_sync().unwrap();
    assert!(d.records_shown().unwrap().no_box);
    slow.keeps_no_records(false);
    d.records_sync().unwrap();
    let shown = d.records_shown().unwrap();
    assert!(!shown.no_box && shown.care.not_on_boxes == 0, "{shown:?}");
    slow.off(true);
    plant(&d, "fern").unwrap();
    d.records_sync().unwrap();
    assert!(!d.records_shown().unwrap().no_box);
}

/// With no box yet the records are kept on this device, and go to the first one
#[test]
fn without_a_box_they_are_here() {
    hooks::register(APP, &Garden);
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(&tmp.path().join("phone"));
    d.unlock(Some(PIN)).unwrap();
    let rose = plant(&d, "rose").unwrap();
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(name(&d, rose).as_deref(), Some("rose"));
    let slow = Arc::new(Slow::default());
    attach(&d, &slow);
    until_whole(&d);
    let other = Other::of(&d, &tmp.path().join("laptop"), &slow);
    d.records_sync().unwrap();
    assert_eq!(name(&d, rose).as_deref(), Some("rose"));
    wait("not sent", || d.records_shown().unwrap().care.not_on_boxes == 0);
    other.sync();
    assert_eq!(other.name(rose).as_deref(), Some("rose"));
}

/// What the page of the settings is told, and its way back into a store whose
/// journal went bad: what the box has comes again, nothing is erased
#[test]
fn a_damaged_store_is_said_and_repaired_from_the_page() {
    hooks::register(APP, &Garden);
    let tmp = tempfile::tempdir().unwrap();
    let at = tmp.path().join("phone");
    let (d, slow) = with_slow_box(&at);
    let page = |d: &Device, what: &str| d.records_page(&serde_json::json!({ "do": what }));
    let rose = plant(&d, "rose").unwrap();
    d.records_sync().unwrap();
    let well = page(&d, "shown").unwrap();
    assert_eq!(well, serde_json::json!({ "closed": null, "withheld": null, "unsent": [], "here": 0, "noBox": false, "lost": false }));
    assert!(page(&d, "erase").is_err() && page(&d, "").is_err());
    d.lock(Why::Asked);
    assert!(page(&d, "shown").is_err(), "answers while locked");
    drop(d);

    let journal = walk(&at).into_iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("journal"))).unwrap();
    let mut bytes = std::fs::read(&journal).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    std::fs::write(&journal, &bytes).unwrap();
    let d = again(&at);
    d.unlock(Some(PIN)).unwrap();
    assert!(page(&d, "shown").unwrap()["closed"].is_string(), "the damage is not said");
    assert!(plant(&d, "fern").is_err());
    let after = page(&d, "recover").unwrap();
    assert!(after["closed"].is_null() && after["lost"] == true, "{after}");
    assert!(walk(&at).iter().any(|p| std::fs::read(p).is_ok_and(|b| b == bytes)), "the damaged journal is gone");
    attach(&d, &slow);
    until_whole(&d);
    d.records_sync().unwrap();
    assert_eq!(name(&d, rose).as_deref(), Some("rose"));
    plant(&d, "fern").unwrap();
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir).unwrap().flatten().flat_map(|e| if e.path().is_dir() { walk(&e.path()) } else { vec![e.path()] }).collect()
}
