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

/// A box whose programs keep count: each call adds one, and the one numbered
/// in `cut` takes the power (the process that called it is gone at once).
/// qemu-img writes the image's name into a disk and reads it back; QEMU itself
/// only ever fails, saying which image its system disk is of.
fn counted(name: &str) -> (PathBuf, Config) {
    let (d, h) = host(name, None);
    let on = |file: &str, what: &str| {
        let at = d.join(file);
        let count = format!("n=$(($(cat {0}/calls 2>/dev/null || echo 0) + 1)); echo $n > {0}/calls\n[ \"$n\" != \"$(cat {0}/cut 2>/dev/null)\" ] || {{ kill -9 $PPID; exit 1; }}\n", d.display());
        fs::write(&at, format!("#!{}\nPATH={}\n{count}{what}", found("sh"), std::env::var("PATH").unwrap())).unwrap();
        fs::set_permissions(&at, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        at
    };
    let mut c = h.lock().unwrap().config.clone();
    c.systemctl = on("systemctl", "exit 1\n");
    c.mkfs_fat = on("mkfs", "for a; do case $a in *.img) : > $a;; esac; done\n");
    c.systemd_run = on("systemd-run", &format!(r#"
while [ "$1" != -- ]; do shift; done
root={0}/state/computers/{ID}/root.qcow2
case "$*" in
*" create "*" -b "*) [ ! -e {0}/full ] || {{ printf ha > $root; echo "No space left on device" >&2; exit 1; }}
  while [ "$1" != -b ]; do shift; done; printf %s "$2" > $root;;
*" info "*root.qcow2*) echo '{{"format":"qcow2","full-backing-filename":"'$(cat $root)'"}}';;
*" info "*) echo '{{"format":"qcow2"}}';;
*) echo "launched on $(cat $root)" | tee -a {0}/launched >&2; exit 1;;
esac
"#, d.display()));
    let old = d.join("state/images/nixos-old.qcow2");
    fs::write(&old, b"the image before").unwrap();
    let at = disks(&d, "computers");
    fs::write(at.join("root.qcow2"), old.to_str().unwrap()).unwrap();
    let mut h = h.into_inner().unwrap();
    let r = h.state.computers.get_mut(ID).unwrap();
    (r.backing, r.running) = (old, true);
    fs::write(d.join("state/state.json"), serde_json::to_vec(&h.state).unwrap()).unwrap();
    fs::write(d.join("config.json"), serde_json::to_vec(&c).unwrap()).unwrap();
    (d, c)
}

/// It starts, as far as QEMU, on the image the record names, /home untouched
fn starts(d: &std::path::Path, c: &Config, when: &str) -> String {
    let h = Mutex::new(Host::open(c.clone()).unwrap());
    let e = work_as(&h, None, |h| h.begin(Order::Start { id: ID.into() })).unwrap_err();
    let r = h.lock().unwrap().state.computers[ID].clone();
    assert!(e.contains(&format!("launched on {}", r.backing.display())), "{when}: {e}");
    assert_eq!(fs::read(d.join("state/computers").join(ID).join("home.qcow2")).unwrap(), b"files", "{when}");
    r.backing.file_name().unwrap().to_str().unwrap().to_string()
}

fn rebuild(c: &Config) -> Result<serde_json::Value, String> {
    let h = Mutex::new(Host::open(c.clone()).unwrap());
    work_as(&h, None, |h| h.begin(Order::Rebuild { id: ID.into(), os: None, wipe: false }))
}

// the rebuild below, in a process of its own
#[test]
fn cut_short() {
    let Some(c) = std::env::var_os("COMMONTY_CUT") else { return };
    let _ = rebuild(&serde_json::from_slice(&fs::read(c).unwrap()).unwrap());
}

/// The power gone at each program the rebuild runs, of a computer that ran and
/// of one that was stopped
#[test]
fn whatever_step_the_power_goes_at_it_starts_again() {
    for running in [true, false] {
        let mut seen = std::collections::BTreeSet::new();
        for cut in 1.. {
            assert!(cut < 60, "it never ends");
            let (d, c) = counted(if running { "cut-running" } else { "cut-stopped" });
            let state = d.join("state/state.json");
            fs::write(&state, fs::read_to_string(&state).unwrap().replace("\"running\":true", &format!("\"running\":{running}"))).unwrap();
            fs::write(d.join("cut"), cut.to_string()).unwrap();
            let done = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "cut_short"]).env("COMMONTY_CUT", d.join("config.json")).output().unwrap();
            fs::remove_file(d.join("cut")).unwrap();
            seen.insert(starts(&d, &c, &format!("cut at {cut}, running {running}")) == "nixos-old.qcow2");
            if done.status.success() {
                assert!(cut > 6, "only {cut} steps");
                break;
            }
        }
        // stopped, it ends on the new one; running, QEMU fails on that, and it has the old one back
        assert_eq!(seen.contains(&false), !running);
    }
}

// written down, but the disk it replaced still there
#[test]
fn a_disk_replaced_and_not_yet_removed_is_never_put_back() {
    let (d, c) = counted("replaced");
    let state = d.join("state/state.json");
    fs::write(&state, fs::read_to_string(&state).unwrap().replace("\"running\":true", "\"running\":false")).unwrap();
    rebuild(&c).unwrap();
    let old = d.join("state/computers").join(ID).join("root.qcow2.old-2");
    assert!(!old.exists());
    fs::write(&old, "the one before").unwrap();
    assert_ne!(starts(&d, &c, "replaced"), "nixos-old.qcow2");
    rebuild(&c).unwrap();
    assert!(!old.exists(), "gone with the next order done");
}

// the new system does not start: the computer has the old one again, and is
// started on it at once
#[test]
fn a_new_system_that_does_not_start_leaves_the_old_one_running() {
    let (d, c) = counted("nostart");
    assert!(rebuild(&c).unwrap_err().contains("launched on"));
    let launched = fs::read_to_string(d.join("launched")).unwrap();
    let on: Vec<bool> = launched.lines().map(|l| l.ends_with("nixos-old.qcow2")).collect();
    assert_eq!(on, [false, true]);
    assert_eq!(starts(&d, &c, "after"), "nixos-old.qcow2");
}

// the disk fills as the new system disk is made, or has no room for the image
#[test]
fn a_full_disk_leaves_the_old_system_running() {
    let (d, c) = counted("full");
    fs::write(d.join("full"), "").unwrap();
    assert!(rebuild(&c).unwrap_err().contains("No space left"));
    assert_eq!(fs::read_to_string(d.join("launched")).unwrap().lines().count(), 1);
    assert_eq!(starts(&d, &c, "full"), "nixos-old.qcow2");

    // an image larger than any disk: refused before anything is stopped
    let (d, c) = counted("no-room");
    fs::File::options().write(true).open(d.join("offered/nixos.qcow2")).unwrap().set_len(8 << 40).unwrap();
    assert!(rebuild(&c).unwrap_err().contains("no room for the nixos image"));
    assert!(!d.join("calls").exists(), "it was not touched");
    let parts = fs::read_dir(d.join("state/images")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains("part")).count();
    assert_eq!(parts, 0);
}
