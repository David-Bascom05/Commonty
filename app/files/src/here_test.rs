//! "Keep on this device" as Files has it (docs/design/storage.md, Kept on this
//! device): what is kept opens with no box, follows what is put into it and
//! where it goes, and is gone once let go of
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::here::MOBILE;
use commonty_app_device::testing::{again, second, until_whole, with_slow_box, Slow, PIN};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const BIG: usize = 6 << 20;

fn bytes(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed;
    (0..n).map(|_| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (x >> 33) as u8 }).collect()
}

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn here(d: &Device, what: &str, id: &str) -> Value {
    d.here(&json!({ "do": what, "things": [{ "app": "files", "id": id, "title": id.trim_end_matches('/') }] })).unwrap()
}

fn ids(d: &Device) -> Vec<String> {
    here(d, "list", "")["things"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().into()).collect()
}

// `files` of them, and all of each on this device
fn whole(d: &Device, id: &str, files: u64) -> bool {
    // each sync looks at it all again: who syncs before every look asks for
    // the end of that one, not for a moment between two
    let end = Instant::now() + Duration::from_secs(10);
    while here(d, "list", "")["busy"] == true && Instant::now() < end { std::thread::sleep(Duration::from_millis(5)); }
    let l = here(d, "list", "");
    let t = l["things"].as_array().unwrap().iter().find(|t| t["id"] == id).cloned().unwrap_or_default();
    l["busy"] == false && t["files"] == files && t["have"] == t["bytes"] && t["bytes"].as_u64() > Some(0)
}

struct Home {
    d: Device,
    slow: Arc<Slow>,
    tmp: tempfile::TempDir,
}

// a device with a folder and a file beside it, all of it on the box
fn home() -> Home {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("d"));
    // nothing stays only because it was opened
    d.set_setting("cacheMb", &json!(0)).unwrap();
    d.with_client_mut(|c| {
        c.put("Trip/a.bin", &bytes(1, BIG)).unwrap();
        c.put("other.bin", &bytes(2, BIG)).unwrap();
        Ok(())
    }).unwrap();
    until_whole(&d);
    Home { d, slow, tmp }
}

impl Home {
    // the network gone, and with it what an upload had left here
    fn away(&self) {
        self.slow.off(true);
        self.no_uploads_left();
    }
    fn no_uploads_left(&self) {
        let cache = self.d.read_copy().unwrap().dir().join("cache");
        for f in std::fs::read_dir(cache).into_iter().flatten().flatten() {
            std::fs::remove_file(f.path()).unwrap();
        }
    }
    fn back(&self) {
        self.slow.off(false);
        // one that did not answer is asked again a little later
        until("a whole sync", || self.d.sync_whole() == Ok(true));
    }
    fn opens(&self, name: &str) -> bool {
        self.d.get_file(name).is_ok()
    }
}

#[test]
fn what_is_kept_opens_with_no_box_and_after_a_restart() {
    let h = home();
    here(&h.d, "keep", "Trip/");
    until("kept", || whole(&h.d, "Trip/", 1));
    h.away();
    assert!(h.d.get_file("Trip/a.bin").unwrap() == bytes(1, BIG));
    assert!(!h.opens("other.bin"));
    h.d.lock(Why::Asked);
    assert!(h.d.here(&json!({ "do": "list" })).is_err(), "said while locked");
    let dir = h.tmp.path().join("d");
    drop(h.d);
    let d = again(&dir);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(ids(&d), ["Trip/"]);
    assert!(d.get_file("Trip/a.bin").unwrap() == bytes(1, BIG));
}

#[test]
fn what_is_put_into_a_kept_folder_follows() {
    let h = home();
    let mut laptop = second(&h.d, &h.tmp.path().join("laptop"), &h.slow);
    here(&h.d, "keep", "Trip/");
    until("kept", || whole(&h.d, "Trip/", 1));
    // by another device, and here
    laptop.put("Trip/deep/b.bin", &bytes(3, BIG)).unwrap();
    laptop.sync().unwrap();
    h.d.with_client_mut(|c| c.put("Trip/c.bin", &bytes(4, BIG)).map(drop).map_err(|e| e.to_string())).unwrap();
    until("both came", || {
        until_whole(&h.d);
        whole(&h.d, "Trip/", 3)
    });
    h.away();
    assert!(h.d.get_file("Trip/deep/b.bin").unwrap() == bytes(3, BIG));
    assert!(h.d.get_file("Trip/c.bin").unwrap() == bytes(4, BIG));
}

#[test]
fn a_kept_folder_stays_kept_under_another_name() {
    let h = home();
    let files = |a: Value| h.d.files(&serde_json::from_value(a).unwrap()).unwrap();
    commonty_app_device::testing::arranging(&h.d, true);
    here(&h.d, "keep", "Trip/");
    until("kept", || whole(&h.d, "Trip/", 1));
    files(json!({ "do": "rename", "name": "Trip/", "to": "Lake" }));
    assert_eq!(ids(&h.d), ["Lake/"]);
    files(json!({ "do": "newFolder", "name": "Old" }));
    let moved = files(json!({ "do": "move", "names": ["Lake/"], "to": "Old" }));
    assert_eq!(ids(&h.d), ["Old/Lake/"]);
    files(moved["undo"].clone());
    assert_eq!(ids(&h.d), ["Lake/"]);
    // renamed by another device
    until_whole(&h.d);
    until("kept again", || whole(&h.d, "Lake/", 1));
    let mut laptop = second(&h.d, &h.tmp.path().join("laptop"), &h.slow);
    let at = laptop.list().into_iter().find(|l| l.name.ends_with("Lake/a.bin")).unwrap().name;
    laptop.rename_all(&[(at.clone(), at.replace("Lake/", "Sea/"))]).unwrap();
    laptop.sync().unwrap();
    until("followed", || {
        until_whole(&h.d);
        ids(&h.d) == ["Sea/"] && whole(&h.d, "Sea/", 1)
    });
    h.away();
    assert!(h.d.get_file(&at.replace("Lake/", "Sea/")).unwrap() == bytes(1, BIG));
}

fn on_disk(d: &Device) -> usize {
    std::fs::read_dir(d.read_copy().unwrap().dir().join("here")).map_or(0, |l| l.count())
}

#[test]
fn let_go_of_it_leaves_the_device_and_stays_on_the_boxes() {
    let h = home();
    here(&h.d, "keep", "Trip/");
    until("kept", || whole(&h.d, "Trip/", 1));
    assert!(on_disk(&h.d) > 0);
    here(&h.d, "letGo", "Trip/");
    assert_eq!(ids(&h.d), [""; 0]);
    until("gone from the disk", || on_disk(&h.d) == 0);
    assert!(h.d.get_file("Trip/a.bin").unwrap() == bytes(1, BIG));
    h.away();
    assert!(!h.opens("Trip/a.bin"));
}

#[test]
fn it_goes_on_when_the_box_is_back() {
    let h = home();
    h.away();
    here(&h.d, "keep", "Trip/");
    until("it waits", || here(&h.d, "list", "")["waits"]["why"] == "boxes");
    h.back();
    until("it came", || whole(&h.d, "Trip/", 1));
    assert_eq!(here(&h.d, "list", "")["waits"]["why"], "nothing");
    h.away();
    assert!(h.opens("Trip/a.bin"));
}

#[test]
fn nothing_comes_over_mobile_data_unless_allowed() {
    let h = home();
    let dir = h.tmp.path().join("d");
    h.no_uploads_left();
    MOBILE.lock().unwrap().push(dir);
    here(&h.d, "keep", "Trip/");
    until("it waits", || here(&h.d, "list", "")["waits"]["why"] == "mobile");
    assert_eq!(on_disk(&h.d), 0);
    h.d.set_setting("keepMobile", &json!(true)).unwrap();
    until("it came", || whole(&h.d, "Trip/", 1));
}

// a whole list in one call: its size first, then all of it or, where one is
// not there, none
#[test]
fn a_whole_list_is_kept_in_one_call() {
    let h = home();
    h.no_uploads_left();
    let list = |what: &str, l: &[&str]| h.d.here(&json!({ "do": what, "things": l.iter().map(|id| json!({ "app": "files", "id": id, "title": id })).collect::<Vec<_>>() }));
    // the same file twice is counted once; a sealed chunk is a little larger
    let size = list("size", &["Trip/", "Trip/a.bin", "other.bin"]).unwrap();
    assert!((2 * BIG as u64..2 * BIG as u64 * 21 / 20).contains(&size["bytes"].as_u64().unwrap()), "{size}");
    assert!(size["have"] == 0 && size["fits"] == true && size["room"].as_u64() > Some(0), "{size}");
    assert!(list("keep", &["Trip/", "nothing"]).is_err());
    assert_eq!(ids(&h.d), [""; 0]);
    list("keep", &["Trip/", "other.bin"]).unwrap();
    until("all of it", || whole(&h.d, "Trip/", 1) && whole(&h.d, "other.bin", 1));
    let size = list("size", &["Trip/", "other.bin"]).unwrap();
    assert_eq!(size["have"], size["bytes"]);
    list("letGo", &["Trip/", "other.bin"]).unwrap();
    until("gone from the disk", || on_disk(&h.d) == 0);
    // Files opens nothing while locked
    assert!(h.d.here_file("files", "other.bin").is_err());
}

// what was opened stays without asking, within the limit
#[test]
fn what_was_opened_lately_opens_with_no_box() {
    let h = home();
    h.d.set_setting("cacheMb", &json!(200)).unwrap();
    let c = h.d.read_copy().unwrap();
    h.no_uploads_left();
    // the limit is known once the device looked
    until("it stays", || h.opens("other.bin") && c.here_bytes().1 >= BIG as u64);
    h.slow.off(true);
    assert!(h.opens("other.bin"));
    assert!(!h.opens("Trip/a.bin"));
    // the person wants nothing viewed on this device
    h.d.set_setting("cacheMb", &json!(0)).unwrap();
    until("gone", || !h.opens("other.bin"));
}

fn all_files(dir: &Path, at: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for e in std::fs::read_dir(at).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            all_files(dir, &e.path(), out);
        } else {
            out.insert(e.path().strip_prefix(dir).unwrap().to_string_lossy().into(), std::fs::read(e.path()).unwrap_or_default());
        }
    }
}

// app 0.14 opens the same folder and knows none of this: all that is new lies
// beside what it reads, and nothing of that is touched
#[test]
fn an_earlier_version_finds_its_files_as_they_were() {
    let h = home();
    let dir = h.tmp.path().join("d");
    // the uploader and the unlock's work are done with it
    std::thread::sleep(Duration::from_secs(1));
    let look = || {
        let mut out = BTreeMap::new();
        all_files(&dir, &dir, &mut out);
        out
    };
    let before = look();
    here(&h.d, "keep", "Trip/");
    until("kept", || whole(&h.d, "Trip/", 1));
    let mut after = look();
    let new: Vec<_> = after.keys().filter(|k| !before.contains_key(*k)).cloned().collect();
    assert!(new.iter().all(|k| k.contains("/here/") || k.starts_with("kept-here.")), "{new:?}");
    after.retain(|k, _| before.contains_key(k));
    assert!(after == before, "{:?}", before.iter().filter(|(k, v)| after.get(*k) != Some(*v)).map(|(k, _)| k).collect::<Vec<_>>());
}
