//! An order asked again after it was cut short: it ends as it would have
use commonty_compute_box::host::{work_as, Config, Host, Record};
use commonty_compute_box::order::Order;
use serde_json::json;
use std::{fs, os::unix::fs::MetadataExt, path::PathBuf, sync::Mutex};

const ID: &str = "0123456789abcdef";

/// A stand-in program, wherever this system keeps it (a build sandbox has no
/// /bin/true)
fn found(name: &str) -> String {
    let path = std::env::var_os("PATH").unwrap();
    let at = std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file()).unwrap();
    at.into_os_string().into_string().unwrap()
}

fn host(name: &str, trashed: Option<u64>) -> (PathBuf, Mutex<Host>) {
    host_with(name, trashed, &found("true"))
}
fn host_with(name: &str, trashed: Option<u64>, systemd_run: &str) -> (PathBuf, Mutex<Host>) {
    let d = std::env::temp_dir().join(format!("compute-again-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("offered")).unwrap();
    fs::write(d.join("offered/nixos.qcow2"), b"image").unwrap();
    // the computer's user is the one running the test: a build sandbox maps
    // no other to hand a disk to
    // (root has none of its own in the computers' range, and may hand to any)
    let uid = match fs::metadata(&d).unwrap().uid() {
        0 => 100,
        own => own,
    };
    let c: Config = serde_json::from_value(json!({
        "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [uid, uid + 1],
        "state": d.join("state"), "run": d.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": d.join("offered"), "nested": false,
        "attach": "/a", "systemd_run": systemd_run, "systemctl": found("false"), "mkfs_fat": found("true"), "mcopy": found("true"),
        "cpu_millis": 8000, "memory": 64u64 << 30,
    })).unwrap();
    let mut h = Host::open(c).unwrap();
    let r: Record = serde_json::from_value(json!({
        "settings": {"id": ID, "name": "dev", "os": "nixos", "cpuMillis": 1000, "memory": 1u64 << 30, "rootBytes": 8u64 << 30, "homeBytes": 1u64 << 30, "where": "myHardwareOnly"},
        "user": "u", "ssh_keys": [], "uid": uid, "generation": 1, "backing": "/x", "running": false, "saves": 0, "trashed": trashed
    })).unwrap();
    h.state.computers.insert(ID.into(), r);
    fs::write(d.join("state/keys").join(ID), b"k").unwrap();
    (d, Mutex::new(h))
}
fn twice(h: &Mutex<Host>, o: impl Fn() -> Order) -> Vec<Result<serde_json::Value, String>> {
    (0..2).map(|_| work_as(h, None, |h| h.begin(o()))).collect()
}

// the box lost power after the disks moved, before the record was written
#[test]
fn a_delete_cut_short_ends_when_asked_again() {
    let (d, h) = host("delete", None);
    fs::create_dir_all(d.join("state/trash").join(ID)).unwrap();
    let r = twice(&h, || Order::Delete { id: ID.into(), closing: false });
    assert!(r.iter().any(|r| r.is_ok()), "{r:?}");
}
#[test]
fn a_restore_cut_short_ends_when_asked_again() {
    let (d, h) = host("restore", Some(5));
    fs::create_dir_all(d.join("state/computers").join(ID)).unwrap();
    let r = twice(&h, || Order::Restore { id: ID.into() });
    assert!(r.iter().any(|r| r.is_ok()), "{r:?}");
}
#[test]
fn a_purge_cut_short_ends_when_asked_again() {
    let (_d, h) = host("purge", Some(5));
    let r = twice(&h, || Order::Purge { id: ID.into(), closed: false });
    assert!(r.iter().any(|r| r.is_ok()), "{r:?}");
}
// after the old system disk was set aside, before the new one was made
#[test]
fn a_rebuild_cut_short_ends_when_asked_again() {
    let (d, h) = host("rebuild", None);
    let disks = d.join("state/computers").join(ID);
    fs::create_dir_all(&disks).unwrap();
    fs::write(disks.join("root.qcow2.old"), b"old").unwrap();
    fs::write(disks.join("home.qcow2"), b"files").unwrap();
    let r = twice(&h, || Order::Rebuild { id: ID.into(), os: None, wipe: false });
    assert!(r[1].is_ok(), "{r:?}; the old disk is there: {}", disks.join("root.qcow2.old").exists());
}
#[test]
fn a_rebuild_works_each_time_it_is_asked() {
    let (d, h) = host("whole", None);
    let disks = d.join("state/computers").join(ID);
    fs::create_dir_all(&disks).unwrap();
    fs::write(disks.join("root.qcow2"), b"old").unwrap();
    fs::write(disks.join("home.qcow2"), b"files").unwrap();
    let r = twice(&h, || Order::Rebuild { id: ID.into(), os: None, wipe: false });
    assert!(r.iter().all(|r| r.is_ok()), "{r:?}");
}

// while the new system disk was being written: both are there
#[test]
fn a_disk_set_aside_outlives_a_half_written_one() {
    for order in [Order::Rebuild { id: ID.into(), os: None, wipe: false }, Order::Start { id: ID.into() }] {
        // no disk can be made and nothing starts
        let (d, h) = host_with("half", None, &found("false"));
        let disks = d.join("state/computers").join(ID);
        fs::create_dir_all(&disks).unwrap();
        fs::write(disks.join("root.qcow2.old"), b"old").unwrap();
        fs::write(disks.join("root.qcow2"), b"ha").unwrap();
        fs::write(disks.join("home.qcow2"), b"files").unwrap();
        assert!(work_as(&h, None, |h| h.begin(order.clone())).is_err());
        assert_eq!(fs::read(disks.join("root.qcow2")).unwrap(), b"old", "{order:?}");
        assert!(!disks.join("root.qcow2.old").exists());
    }
}

/// Every file and folder under `d` that is the computer's
fn left(d: &std::path::Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for e in fs::read_dir(d).into_iter().flatten().flatten() {
        if e.file_name() == ID {
            found.push(e.path());
        } else if e.file_type().is_ok_and(|t| t.is_dir()) {
            found.extend(left(&e.path()));
        }
    }
    found
}

/// Its disks, where `place` says a move left them
fn disks(d: &std::path::Path, place: &str) -> PathBuf {
    let at = d.join("state").join(place).join(ID);
    fs::create_dir_all(&at).unwrap();
    fs::write(at.join("root.qcow2"), b"system").unwrap();
    fs::write(at.join("home.qcow2"), b"files").unwrap();
    at
}

// a restore cut short leaves the disks back among the computers while the
// record still says Trash: a purge takes them there too
#[test]
fn a_purge_after_a_restore_cut_short_leaves_nothing() {
    let (d, h) = host("purge-restored", Some(5));
    disks(&d, "computers");
    work_as(&h, None, |h| h.begin(Order::Purge { id: ID.into(), closed: false })).unwrap();
    assert_eq!(left(&d), Vec::<PathBuf>::new());
    assert!(h.lock().unwrap().state.computers.is_empty());
}
#[test]
fn a_restore_asked_again_after_it_was_cut_short_brings_the_computer_back() {
    let (d, h) = host("restore-again", Some(5));
    let at = disks(&d, "computers");
    work_as(&h, None, |h| h.begin(Order::Restore { id: ID.into() })).unwrap();
    assert_eq!(fs::read(at.join("home.qcow2")).unwrap(), b"files");
    assert_eq!(h.lock().unwrap().state.computers[ID].trashed, None);
}
// a delete cut short leaves the disks in Trash while the record says not:
// nothing makes new ones in their place, and asked again it ends
#[test]
fn after_a_delete_cut_short_nothing_replaces_the_disks_and_a_purge_leaves_nothing() {
    let (d, h) = host("delete-cut", None);
    let at = disks(&d, "trash");
    for order in [Order::Start { id: ID.into() }, Order::Rebuild { id: ID.into(), os: None, wipe: true }, Order::Purge { id: ID.into(), closed: false }] {
        assert!(work_as(&h, None, |h| h.begin(order.clone())).is_err(), "{order:?}");
        assert!(!d.join("state/computers").join(ID).exists(), "{order:?}");
        assert_eq!(fs::read(at.join("home.qcow2")).unwrap(), b"files", "{order:?}");
    }
    work_as(&h, None, |h| h.begin(Order::Delete { id: ID.into(), closing: false })).unwrap();
    work_as(&h, None, |h| h.begin(Order::Purge { id: ID.into(), closed: false })).unwrap();
    assert_eq!(left(&d), Vec::<PathBuf>::new());
}
#[test]
fn a_purge_removes_nothing_of_a_computer_still_running() {
    let (d, h) = host("purge-running", Some(5));
    let at = disks(&d, "computers");
    h.lock().unwrap().config.systemctl = found("true").into();
    assert!(work_as(&h, None, |h| h.begin(Order::Purge { id: ID.into(), closed: false })).is_err());
    assert!(at.join("home.qcow2").exists());
    assert!(h.lock().unwrap().state.computers.contains_key(ID));
}
#[test]
fn a_purge_that_cannot_remove_the_key_says_so_and_keeps_the_record() {
    let (d, h) = host("purge-key", Some(5));
    let key = d.join("state/keys").join(ID);
    fs::remove_file(&key).unwrap();
    fs::create_dir(&key).unwrap();
    assert!(work_as(&h, None, |h| h.begin(Order::Purge { id: ID.into(), closed: false })).is_err());
    assert!(h.lock().unwrap().state.computers.contains_key(ID));
}
