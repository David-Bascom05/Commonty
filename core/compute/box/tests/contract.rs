//! commonty-compute-box promises: a computer order is taken only when the
//! pinned controller signed it for this box, past the last one taken, with
//! settings, user and keys checked; disks only grow; game files open only in
//! their place; what reaches QEMU and qemu-img is checked first.

use commonty_compute_box::computer::{Computer, Os, Where, GIB, OVERHEAD};
use commonty_compute_box::games::{check_piece, open, seal, PIECE};
use commonty_compute_box::host::{disk_ok, free_uid, Config, Host};
use commonty_compute_box::order::{bare_keys, check_keys, check_user, verify, Order, Pins, OPERATION};
use commonty_compute_box::qemu::nic;
use commonty_compute_box::seed::hostname;
use commonty_control_worker::wire::Envelope;
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::path::Path;

const SSH: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri dana@laptop";

fn pins(key: &SigningKey) -> Pins {
    Pins { fleet: "06".repeat(32), controller_key: hex::encode(key.verifying_key().to_bytes()), controller_epoch: 1, box_id: 7 }
}

fn settings() -> Computer {
    Computer {
        id: "0123456789abcdef".into(),
        name: "Dev Box!".into(),
        os: Os::Debian,
        cpu_millis: 1000,
        memory: GIB,
        root_bytes: 8 * GIB,
        home_bytes: GIB,
        place: Where::Any,
        nested: false,
        networks: vec![],
    }
}

fn envelope(key: &SigningKey, p: &Pins, sequence: u64, payload: String, now: u64) -> Envelope {
    Envelope {
        fleet: p.fleet.clone(),
        audience: p.audience(),
        sender: 0,
        epoch: p.controller_epoch,
        sequence,
        expires: now + 60,
        operation: OPERATION.into(),
        payload,
        signature: String::new(),
    }
    .sign(key)
    .unwrap()
}

fn create(user: &str, keys: &[&str]) -> String {
    serde_json::to_string(&Order::Create { settings: settings(), user: user.into(), ssh_keys: keys.iter().map(|k| k.to_string()).collect() }).unwrap()
}

#[test]
fn an_order_is_taken_only_from_the_pinned_controller_for_this_box_and_past_the_last() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let p = pins(&key);
    let now = 1000;
    let start = serde_json::to_string(&Order::Start { id: "0123456789abcdef".into() }).unwrap();
    let e = envelope(&key, &p, 5, start.clone(), now);
    assert_eq!(verify(&p, &e, 4, now).unwrap(), Order::Start { id: "0123456789abcdef".into() });
    assert!(verify(&p, &e, 5, now).is_err());
    let other = SigningKey::from_bytes(&[2; 32]);
    assert!(verify(&p, &envelope(&other, &p, 5, start.clone(), now), 4, now).is_err());
    let next_box = Pins { box_id: 8, ..p.clone() };
    assert!(verify(&next_box, &e, 4, now).is_err());
    let next_epoch = Pins { controller_epoch: 2, ..p.clone() };
    assert!(verify(&next_epoch, &envelope(&key, &next_epoch, 5, start, now), 4, now).is_ok());
    assert!(verify(&next_epoch, &e, 4, now).is_err());
}

#[test]
fn an_order_with_bad_settings_user_keys_or_unknown_fields_is_refused() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let p = pins(&key);
    let ok = envelope(&key, &p, 1, create("dana", &[SSH]), 1000);
    assert!(verify(&p, &ok, 0, 1000).is_ok());
    let bad_settings = serde_json::to_string(&Order::Create { settings: Computer { memory: 1, ..settings() }, user: "dana".into(), ssh_keys: vec![SSH.into()] }).unwrap();
    for payload in [
        bad_settings,
        create("root", &[SSH]),
        create("dana", &[]),
        create("dana", &["ssh-rsa AAAA nope"]),
        r#"{"do":"start","id":"0123456789abcdef","command":"rm -rf /"}"#.into(),
        r#"{"do":"start","id":"../../etc"}"#.into(),
        r#"{"do":"format-disk","id":"0123456789abcdef"}"#.into(),
        "not json".into(),
    ] {
        assert!(verify(&p, &envelope(&key, &p, 1, payload.clone(), 1000), 0, 1000).is_err(), "{payload}");
    }
}

#[test]
fn a_login_is_a_plain_user_never_a_system_one() {
    assert!(check_user("dana").is_ok());
    assert!(check_user("_svc-1").is_ok());
    for bad in ["", "root", "sudo", "systemd-anything", "Dana", "1dana", "da na", "dana;id", &"a".repeat(33)] {
        assert!(check_user(bad).is_err(), "{bad}");
    }
}

#[test]
fn ssh_keys_are_bare_ed25519_or_ecdsa_lines_and_comments_are_dropped() {
    assert!(check_keys(&[SSH.into()]).is_ok());
    assert!(check_keys(&[format!("command=\"id\" {SSH}")]).is_err());
    assert!(check_keys(&[format!("{SSH}\nssh-ed25519 AAAA")]).is_err());
    assert!(check_keys(&vec![SSH.to_string(); 17]).is_err());
    assert_eq!(bare_keys(&[SSH.into()]), vec![SSH.rsplit_once(' ').unwrap().0.to_string()]);
}

#[test]
fn a_resize_keeps_the_computer_and_its_os_and_disks_only_grow() {
    let c = settings();
    assert!(c.resize(&Computer { home_bytes: 2 * GIB, memory: 2 * GIB, ..settings() }).is_ok());
    assert!(c.resize(&Computer { root_bytes: 8 * GIB - GIB, ..settings() }).is_err());
    assert!(c.resize(&Computer { os: Os::Nixos, ..settings() }).is_err());
    assert!(c.resize(&Computer { id: "fedcba9876543210".into(), ..settings() }).is_err());
    assert_eq!(c.needs().memory, GIB + OVERHEAD);
    assert_eq!(c.needs().cpu_millis, 1000);
}

#[test]
fn a_sealed_game_file_opens_only_with_its_key_in_its_place() {
    let key = [3u8; 32];
    let sealed = seal(&key, b"server-1/game.json", b"{\"world\":1}");
    assert_eq!(open(&key, b"server-1/game.json", &sealed).unwrap(), b"{\"world\":1}");
    assert!(open(&key, b"server-2/game.json", &sealed).is_err());
    assert!(open(&[4u8; 32], b"server-1/game.json", &sealed).is_err());
    assert!(open(&key, b"server-1/game.json", &sealed[..30]).is_err());
}

#[test]
fn a_backup_piece_is_taken_only_whole_and_the_total_never_changes() {
    let b64 = |n: usize| commonty_compute_box::qmp::b64(&vec![7u8; n]);
    let total = PIECE + 10;
    let mut seen = None;
    let (bytes, last) = check_piece(&json!({"total": total, "bytes_b64": b64(PIECE as usize), "end": false}), 0, &mut seen).unwrap();
    assert_eq!((bytes.len() as u64, last), (PIECE, false));
    assert!(check_piece(&json!({"total": total, "bytes_b64": b64(10), "end": true}), PIECE, &mut seen).unwrap().1);
    assert!(check_piece(&json!({"total": total + 1, "bytes_b64": b64(10), "end": true}), PIECE, &mut seen).is_err());
    let mut fresh = None;
    assert!(check_piece(&json!({"total": total, "bytes_b64": b64(5), "end": false}), 0, &mut fresh).is_err());
    assert!(check_piece(&json!({"total": 3u64 << 30, "bytes_b64": b64(1), "end": false}), 0, &mut None).is_err());
}

#[test]
fn a_disk_is_used_only_as_qcow2_with_no_data_file_and_the_backing_the_box_gave_it() {
    let image = Path::new("/var/lib/images/debian.qcow2");
    assert!(disk_ok(&json!({"format": "qcow2"}).to_string(), None).is_ok());
    assert!(disk_ok(&json!({"format": "qcow2", "backing-filename": image}).to_string(), Some(image)).is_ok());
    assert!(disk_ok(&json!({"format": "raw"}).to_string(), None).is_err());
    assert!(disk_ok(&json!({"format": "qcow2", "backing-filename": "/etc/shadow"}).to_string(), Some(image)).is_err());
    assert!(disk_ok(&json!({"format": "qcow2", "backing-filename": image}).to_string(), None).is_err());
    assert!(disk_ok(&json!({"format": "qcow2", "format-specific": {"data": {"data-file": "/dev/sda"}}}).to_string(), None).is_err());
    assert!(disk_ok("garbage", None).is_err());
}

#[test]
fn what_reaches_qemu_is_checked_and_names_are_made_safe() {
    assert_eq!(nic(1, "52:54:00:12:34:56").unwrap().len(), 2);
    assert!(nic(1, "52:54:00:12:34:56\",\"x\":\"").is_err());
    assert!(nic(1, "zz:54:00:12:34:56").is_err());
    assert_eq!(hostname(&settings()), "dev-box");
    assert_eq!(hostname(&Computer { name: "!!!".into(), ..settings() }), "computer-01234567");
    assert_eq!(hostname(&Computer { name: "9lives".into(), ..settings() }), "computer-01234567");
    assert_eq!(free_uid((100, 102), [100, 102].into_iter()), Some(101));
    assert_eq!(free_uid((100, 101), [100, 101].into_iter()), None);
}

/// A box with one computer its record says runs, as it is after it comes back
fn came_back(name: &str, key: &SigningKey, placement: u64) -> (std::path::PathBuf, Host) {
    let p = pins(key);
    let d = std::env::temp_dir().join(format!("compute-one-copy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("state/computers").join(&settings().id)).unwrap();
    std::fs::write(d.join("state/computers").join(&settings().id).join("home.qcow2"), b"the only copy").unwrap();
    let record = json!({ "settings": settings(), "user": "dana", "ssh_keys": [SSH], "uid": 60000, "generation": 1,
        "backing": "/x", "running": true, "saves": 0, "trashed": null, "placement": placement });
    std::fs::write(d.join("state/state.json"), json!({ "epoch": 1, "sequence": 0, "computers": { settings().id: record } }).to_string()).unwrap();
    let config: Config = serde_json::from_value(json!({
        "fleet": p.fleet, "controller_key": p.controller_key, "controller_epoch": 1, "box_id": p.box_id, "uids": [60000, 60001],
        "state": d.join("state"), "run": d.join("run"), "qemu": "false", "qemu_img": "false", "images": d, "nested": false,
        "attach": "/a", "systemd_run": "false", "systemctl": "false", "mkfs_fat": "false", "mcopy": "false", "cpu_millis": 8000, "memory": 16 * GIB,
    }))
    .unwrap();
    (d, Host::open(config).unwrap())
}

/// `order` offered to the box and, when it begins, done
fn offer(h: &mut Host, key: &SigningKey, sequence: u64, order: serde_json::Value) -> Result<(), String> {
    let e = envelope(key, &pins(key), sequence, order.to_string(), 1000);
    let id = settings().id;
    let job = h.take_at(&e, 1000)?;
    let done = job.run();
    h.finish(&id, None, done).map(|_| ())
}

#[test]
fn after_it_comes_back_a_box_starts_only_what_the_controller_confirms() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let id = settings().id;
    let (d, mut h) = came_back("held", &key, 0);
    assert!(h.held(&id) && h.wanted().is_empty() && h.take_due().is_empty());
    assert_eq!(h.status_with(&|_| false)["computers"][0]["held"], true);
    offer(&mut h, &key, 1, json!({ "do": "keep", "id": id })).unwrap();
    assert_eq!((h.wanted(), h.take_due()), (vec![id.clone()], vec![id.clone()]));
    // one the member has stopped since is stopped, never due
    let (d2, mut h) = came_back("stopped", &key, 0);
    offer(&mut h, &key, 1, json!({ "do": "stop", "id": id })).unwrap();
    assert!(h.wanted().is_empty() && h.take_due().is_empty() && !h.held(&id));
    let _ = (std::fs::remove_dir_all(d), std::fs::remove_dir_all(d2));
}

#[test]
fn the_only_copy_of_a_disk_is_cleared_only_for_a_newer_placement() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let id = settings().id;
    let (d, mut h) = came_back("replaced", &key, 2);
    let disk = d.join("state/computers").join(&id).join("home.qcow2");
    let replaced = |n: u64| json!({ "do": "replaced", "id": settings().id, "placement": n });
    // this placement's, an older one's, or none said: nothing is cleared
    for (seq, order) in [(1, replaced(2)), (2, replaced(1)), (3, json!({ "do": "replaced", "id": id }))] {
        assert!(offer(&mut h, &key, seq, order).is_err());
        assert!(disk.exists() && h.held(&id));
    }
    // and no other order of an older placement is taken
    assert!(offer(&mut h, &key, 4, json!({ "do": "keep", "id": id, "placement": 1 })).is_err());
    assert!(h.held(&id));
    offer(&mut h, &key, 5, replaced(3)).unwrap();
    assert!(!disk.exists() && h.state.computers.is_empty() && h.take_due().is_empty());
    let _ = std::fs::remove_dir_all(d);
}

/// The box's record as v0.46 wrote it is read whole: nothing is lost, what it
/// left running waits for the controller, and nothing new is written into it
#[test]
fn a_record_saved_by_the_last_release_is_read_and_held() {
    use commonty_compute_box::host::State;
    let old = include_str!("fixtures/state-v0.46.json");
    let state: State = serde_json::from_str(old).unwrap();
    assert_eq!(serde_json::to_value(&state).unwrap(), serde_json::from_str::<serde_json::Value>(old).unwrap());
    let d = std::env::temp_dir().join(format!("compute-old-state-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("state")).unwrap();
    std::fs::write(d.join("state/state.json"), old).unwrap();
    let config: Config = serde_json::from_value(json!({
        "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 4, "uids": [60000, 60001],
        "state": d.join("state"), "run": d.join("run"), "qemu": "false", "qemu_img": "false", "images": d, "nested": false,
        "attach": "/a", "systemd_run": "false", "systemctl": "false", "mkfs_fat": "false", "mcopy": "false", "cpu_millis": 8000, "memory": 16 * GIB,
    }))
    .unwrap();
    let h = Host::open(config).unwrap();
    assert!(h.held("0123456789abcdef") && !h.held("1123456789abcdef") && h.wanted().is_empty());
    let _ = std::fs::remove_dir_all(d);
}
