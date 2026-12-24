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
