//! What the box says a computer is doing now: figures that move with what its
//! QEMU uses, a history of them, and no figure (never zero) where it cannot
//! read one
use commonty_compute_box::host::{Config, Host, Record};
use commonty_compute_box::now::{Now, KEPT};
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, sync::Mutex, thread::sleep, time::Duration};

const ID: &str = "0123456789abcdef";

/// A box with one running computer: systemd stood in for by a script, its
/// cgroup by a folder this test writes
fn host(name: &str) -> (PathBuf, PathBuf, Mutex<Host>) {
    let d = std::env::temp_dir().join(format!("compute-now-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    let unit = d.join("cgroups/computer");
    fs::create_dir_all(&unit).unwrap();
    let systemctl = d.join("systemctl");
    fs::write(&systemctl, "#!/bin/sh\n[ \"$1\" = show ] && printf 'ControlGroup=/computer\\nActiveEnterTimestamp=@1797000000\\n'\nexit 0\n").unwrap();
    fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o755)).unwrap();
    let c: Config = serde_json::from_value(json!({
        "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [100, 101],
        "state": d.join("state"), "run": d.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": d, "nested": false,
        "attach": "/a", "systemd_run": "/r", "systemctl": systemctl, "mkfs_fat": "/m", "mcopy": "/m",
        "cpu_millis": 8000, "memory": 64u64 << 30,
    })).unwrap();
    let mut h = Host::open(c).unwrap();
    let r: Record = serde_json::from_value(json!({
        "settings": {"id": ID, "name": "dev", "os": "nixos", "cpuMillis": 1000, "memory": 1u64 << 30, "rootBytes": 8u64 << 30,
            "homeBytes": 1u64 << 30, "where": "myHardwareOnly", "networks": [{"network": "n", "node": "dev.ann"}]},
        "user": "u", "ssh_keys": [], "uid": 100, "generation": 1, "backing": "/x", "running": true, "saves": 0, "trashed": null
    })).unwrap();
    h.state.computers.insert(ID.into(), r);
    (d.clone(), unit, Mutex::new(h))
}

fn used(unit: &std::path::Path, cpu_usec: u64, memory: u64) {
    fs::write(unit.join("cpu.stat"), format!("usage_usec {cpu_usec}\n")).unwrap();
    fs::write(unit.join("memory.current"), format!("{memory}\n")).unwrap();
}

#[test]
fn the_figures_and_their_history_move_with_what_it_uses() {
    let (d, unit, h) = host("moves");
    let now = Now::reading(d.join("cgroups"));
    used(&unit, 0, 200 << 20);
    now.sample(&h, 1000);
    sleep(Duration::from_millis(100));
    // more than a core's time in that while: all of its one core
    used(&unit, 60_000_000, 700 << 20);
    now.sample(&h, 1060);
    let v = now.answer(&h, "dev.ann").unwrap();
    assert_eq!(v["memory"]["used"], 700u64 << 20);
    assert_eq!(v["history"], json!([
        { "at": 1000, "cpu": null, "memory": 200u64 << 20 },
        { "at": 1060, "cpu": 1.0, "memory": 700u64 << 20 },
    ]));
    // no guest agent here: the disks are unknown, and why is said
    assert!(v["root"].is_null() && v["home"].is_null());
    assert!(v["unknown"]["disk"].as_str().unwrap().contains("did not answer"), "{v}");
    // an hour on, the first are gone
    used(&unit, 60_000_000, 300 << 20);
    now.sample(&h, 1000 + KEPT);
    sleep(commonty_compute_box::now::FRESH);
    let v = now.answer(&h, "dev.ann").unwrap();
    let at: Vec<u64> = v["history"].as_array().unwrap().iter().map(|p| p["at"].as_u64().unwrap()).collect();
    assert_eq!(at, [1060, 1000 + KEPT]);
}

#[test]
fn what_cannot_be_read_is_not_zero() {
    let (d, _unit, h) = host("unread");
    let now = Now::reading(d.join("cgroups"));
    let v = now.answer(&h, "dev.ann").unwrap();
    assert_eq!(v["running"], true);
    assert!(v["cpu"].is_null() && v["memory"]["used"].is_null(), "{v}");
    for k in ["cpu", "memory", "disk"] {
        assert!(v["unknown"][k].is_string(), "{k}: {v}");
    }
}
