//! What finished jobs leave in the box's work folder, and when it goes.
#![cfg(unix)]
use commonty_ci_client::{start::Pins, Architecture, Os};
use commonty_ci_executor::{
    adapter::{self, Config},
    clear::{clear, Ask, Cleared, Most, KEPT_SECONDS},
    host, transport, vm,
};
use commonty_control_worker::protocol::{EffectClass, JobAssignment, ResourceRequest};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, SystemTime},
};

const ALL: Most = Most { jobs: 1000, bytes: 1 << 40 };

struct Box_ {
    dir: tempfile::TempDir,
    config: Config,
    now: u64,
}

impl Box_ {
    fn new() -> Box_ {
        let dir = tempfile::tempdir().unwrap();
        Box_::at(dir)
    }
    fn at(dir: tempfile::TempDir) -> Box_ {
        let at = dir.path();
        for d in ["units", "private/transfers", "spool/inputs", "spool/outputs", "spool/desired"] {
            fs::create_dir_all(at.join(d)).unwrap();
        }
        // systemd: a unit is a file. Written by a child process, so that no
        // other test's spawn holds it open for writing while it is run
        let body = format!("#!/bin/sh\nfor a in \"$@\"; do u=$a; done\nif [ -e {}/units/$u ]; then echo active; else echo inactive; fi\n", at.display());
        let mut sh = Command::new("/bin/sh").args(["-c", "cat >\"$1\" && chmod 700 \"$1\"", "sh"]).arg(at.join("systemctl")).stdin(Stdio::piped()).spawn().unwrap();
        std::io::Write::write_all(&mut sh.stdin.take().unwrap(), body.as_bytes()).unwrap();
        assert!(sh.wait().unwrap().success());
        let config = Config {
            spool: at.join("spool"),
            private_dir: at.join("private"),
            runtime: at.join("runtime"),
            target_key: "09".repeat(32),
            start_pins: Pins { fleet: "66".repeat(32), controller: "05".repeat(32), controller_epoch: 1, target: "09".repeat(32) },
            installed: vm::Installed {
                qemu: "/nonexistent".into(),
                qemu_img: "/nonexistent".into(),
                images: Default::default(),
                host_os: Os::Linux,
                host_architecture: Architecture::X86_64,
                apple_hardware: false,
                nested_virtualization: true,
                maximum_cpu_millis: 1000,
                maximum_memory_bytes: 1 << 30,
                maximum_scratch_bytes: 1 << 30,
                windows: None,
                cloud_hypervisor: None,
                engines: Default::default(),
            },
            systemd_run: "/nonexistent".into(),
            systemctl: at.join("systemctl"),
            executable: "/nonexistent".into(),
            user: "ci".into(),
            installed_dir: None,
            zfs: None,
            disks: None,
            caches: None,
            jobs_at_once: None,
        };
        Box_ { dir, config, now: host::now().unwrap() }
    }

    fn assignment(n: u8, attempt: u64) -> JobAssignment {
        JobAssignment {
            id: 1, job: format!("{n:02x}").repeat(32), subject: "33".repeat(32), attempt, generation: 1, box_id: 1, box_epoch: 1,
            contract: "44".repeat(32), release: "55".repeat(32), manifest: "66".repeat(32), architecture: None, capabilities: vec![],
            requirements: ResourceRequest { cpu_millis: 1000, memory_bytes: 1 << 30, scratch_bytes: 1 << 30, named: vec![] },
            grants: vec![], effect: EffectClass::Unknown, checkpoint: None, budget_minutes: 1,
        }
    }

    // a job that is over, `days` ago, with 100 KB of source and of results
    fn job(&self, n: u8, attempt: u64, days: u64) -> String {
        let a = Box_::assignment(n, attempt);
        let id = adapter::id(&a);
        let source = format!("{n:02x}").repeat(32);
        let results = self.config.spool.join("outputs").join(&id);
        fs::create_dir(&results).unwrap();
        fs::write(results.join("ab".repeat(32)), vec![1u8; 100_000]).unwrap();
        fs::write(self.config.spool.join("inputs").join(&source), vec![2u8; 100_000]).unwrap();
        let record = serde_json::json!({ "assignment": a, "input_digest": "00", "source": source, "length": 100_000, "upload_until": self.now - 1, "owner_key": null });
        let at = self.config.private_dir.join("transfers").join(format!("{id}.json"));
        fs::write(&at, record.to_string()).unwrap();
        fs::write(self.config.spool.join("desired").join(format!("{id}.json")), serde_json::to_vec(&a).unwrap()).unwrap();
        self.dated(&at, days);
        id
    }
    fn dated(&self, at: &std::path::Path, days: u64) {
        let then = SystemTime::now() - Duration::from_secs(days * 86_400);
        fs::File::open(at).unwrap().set_modified(then).unwrap();
    }
    fn has(&self, id: &str) -> bool {
        self.config.spool.join("outputs").join(id).exists()
    }
    fn source(&self, n: u8) -> PathBuf {
        self.config.spool.join("inputs").join(format!("{n:02x}").repeat(32))
    }
    fn clear(&self, taken: &[&String], using: &[&String], most: &Most) -> Cleared {
        let ask = Ask { taken: taken.iter().map(|s| s.to_string()).collect(), using: using.iter().map(|s| s.to_string()).collect() };
        clear(&self.config, &ask, most, self.now).unwrap()
    }
}

fn why(c: &Cleared) -> (u64, u64, u64) {
    (c.taken, c.old, c.room)
}

#[test]
fn a_finished_job_goes_once_it_was_taken_or_is_old() {
    let b = Box_::new();
    let (taken, new, old) = (b.job(1, 1, 0), b.job(2, 1, 13), b.job(3, 1, 14));
    let c = b.clear(&[&taken], &[], &ALL);
    assert_eq!(why(&c), (1, 1, 0));
    assert!(c.bytes >= 400_000 && c.bytes < 600_000, "{}", c.bytes);
    assert!(!b.has(&taken) && !b.source(1).exists() && !b.has(&old) && !b.source(3).exists());
    assert!(b.has(&new) && b.source(2).exists());
    // what keeps it from running twice stays, and it is counted once
    assert!(b.config.spool.join("desired").join(format!("{taken}.json")).exists());
    assert_eq!(b.clear(&[&taken], &[], &ALL), Cleared::default());
    // public ones have a bundle in place of a sealed source
    let public = b.job(4, 1, 0);
    fs::write(transport::bundle_path(&b.config, &public), b"bundle").unwrap();
    b.clear(&[&public], &[], &ALL);
    assert!(!transport::bundle_path(&b.config, &public).exists());
}

#[test]
fn nothing_goes_while_it_is_used() {
    let b = Box_::new();
    let ids: Vec<String> = (1..=3).map(|n| b.job(n, 1, 20)).collect();
    let none = Most { jobs: 0, bytes: 0 };
    // the agent still asks for the first, the second's unit runs, and the
    // third's material may still come
    let unit = b.dir.path().join("units").join(format!("commonty-ci-{}.service", ids[1]));
    fs::write(&unit, b"").unwrap();
    let record = b.config.private_dir.join("transfers").join(format!("{}.json", ids[2]));
    let whole = fs::read_to_string(&record).unwrap();
    fs::write(&record, whole.replace(&format!("\"upload_until\":{}", b.now - 1), &format!("\"upload_until\":{}", b.now + 9))).unwrap();
    let all: Vec<&String> = ids.iter().collect();
    assert_eq!(b.clear(&all, &all[..1], &none), Cleared::default());
    assert!(ids.iter().all(|id| b.has(id)));
    // a record that cannot be read keeps its own, and what no record names
    let stray = b.config.spool.join("inputs").join(format!("{}.run.partial", "cd".repeat(32)));
    fs::write(&stray, b"x").unwrap();
    b.dated(&stray, 20);
    fs::write(&record, b"{").unwrap();
    fs::remove_file(&unit).unwrap();
    assert_eq!(why(&b.clear(&all, &[], &none)), (2, 0, 0));
    assert!(b.has(&ids[2]) && stray.exists());
    fs::write(&record, whole).unwrap();
    assert_eq!(why(&b.clear(&all, &[], &none)), (1, 0, 0));
    assert!(!stray.exists());
}

#[test]
fn two_attempts_of_a_job_share_its_source() {
    let b = Box_::new();
    let (first, second) = (b.job(1, 1, 0), b.job(1, 2, 0));
    b.clear(&[&first], &[&second], &ALL);
    assert!(!b.has(&first) && b.has(&second) && b.source(1).exists());
    b.clear(&[&second], &[], &ALL);
    assert!(!b.source(1).exists());

    // the second's record cannot be read: the source it may name stays
    let (first, second) = (b.job(2, 1, 0), b.job(2, 2, 0));
    let record = b.config.private_dir.join("transfers").join(format!("{second}.json"));
    let was = fs::read(&record).unwrap();
    fs::write(&record, b"{").unwrap();
    let c = b.clear(&[&first], &[], &ALL);
    assert!(!b.has(&first) && b.has(&second) && b.source(2).exists());
    assert!(c.taken == 1 && c.bytes < 200_000, "{c:?}");
    fs::write(&record, was).unwrap();
    b.clear(&[&second], &[], &ALL);
    assert!(!b.has(&second) && !b.source(2).exists());
    // its record is gone for good: the source goes once it is old
    let only = b.job(3, 1, 0);
    let other = b.config.private_dir.join("transfers").join(format!("{}.json", "ee".repeat(32)));
    fs::write(&other, b"{").unwrap();
    b.clear(&[&only], &[], &ALL);
    b.dated(&b.source(3), 20);
    b.clear(&[], &[], &ALL);
    assert!(b.source(3).exists());
    fs::remove_file(&other).unwrap();
    b.clear(&[], &[], &ALL);
    assert!(!b.source(3).exists());
}

#[test]
fn over_the_limits_the_oldest_goes_first() {
    let b = Box_::new();
    let ids: Vec<String> = [3, 1, 4, 2, 5].iter().map(|n| b.job(*n, 1, *n as u64)).collect();
    // five days ago, and four; the one before them is in use
    assert_eq!(why(&b.clear(&[], &[&ids[4]], &Most { jobs: 4, bytes: 1 << 40 })), (0, 0, 1));
    assert_eq!(ids.iter().map(|id| b.has(id)).collect::<Vec<_>>(), [true, true, false, true, true]);
    assert_eq!(why(&b.clear(&[], &[], &Most { jobs: 1000, bytes: 500_000 })), (0, 0, 2));
    assert_eq!(ids.iter().map(|id| b.has(id)).collect::<Vec<_>>(), [false, true, false, true, false]);
    // a date ahead of now is the newest, not the oldest
    let at = b.config.private_dir.join("transfers").join(format!("{}.json", ids[1]));
    fs::File::open(at).unwrap().set_modified(SystemTime::now() + Duration::from_secs(KEPT_SECONDS * 3)).unwrap();
    assert_eq!(why(&b.clear(&[], &[], &Most { jobs: 1, bytes: 1 << 40 })), (0, 0, 1));
    assert!(b.has(&ids[1]));
}

// What the CI user puts into its own folder leads nowhere else
#[test]
fn a_link_is_removed_and_not_followed() {
    let b = Box_::new();
    let id = b.job(1, 1, 0);
    let kept = b.dir.path().join("kept");
    fs::create_dir(&kept).unwrap();
    fs::write(kept.join("file"), b"the box's own").unwrap();
    let results = b.config.spool.join("outputs").join(&id);
    std::os::unix::fs::symlink(&kept, results.join("in")).unwrap();
    let other = b.job(2, 1, 0);
    let results = b.config.spool.join("outputs").join(&other);
    fs::remove_dir_all(&results).unwrap();
    std::os::unix::fs::symlink(&kept, &results).unwrap();
    assert_eq!(why(&b.clear(&[&id, &other], &[], &ALL)), (2, 0, 0));
    assert!(!b.has(&id) && fs::symlink_metadata(&results).is_err() && kept.join("file").exists());
    // a whole folder of it: nothing is looked at behind it
    b.job(3, 1, 20);
    b.dated(&kept.join("file"), 20);
    let inputs = b.config.spool.join("inputs");
    fs::rename(&inputs, b.dir.path().join("inputs")).unwrap();
    std::os::unix::fs::symlink(&kept, &inputs).unwrap();
    assert!(clear(&b.config, &Ask::default(), &ALL, b.now).is_err());
    assert!(kept.join("file").exists());
}

// On a full disk nothing can be written: the clearing needs no byte. The
// child may write none to any file (its pipe is no file)
#[test]
fn a_full_disk_is_cleared() {
    if let Ok(at) = std::env::var("COMMONTY_CLEAR_FULL") {
        let b = Box_ { dir: tempfile::Builder::new().tempdir_in(&at).unwrap(), config: serde_json::from_slice(&fs::read(PathBuf::from(&at).join("config")).unwrap()).unwrap(), now: host::now().unwrap() };
        assert!(fs::write(PathBuf::from(&at).join("probe"), b"x").is_err(), "the disk takes no byte");
        let taken = std::env::var("COMMONTY_CLEAR_TAKEN").unwrap();
        assert_eq!(why(&b.clear(&[&taken], &[], &Most { jobs: 1, bytes: 1 << 40 })), (1, 1, 1));
        return;
    }
    let b = Box_::new();
    let ids = [b.job(1, 1, 0), b.job(2, 1, 20), b.job(3, 1, 3), b.job(4, 1, 1)];
    fs::write(b.config.private_dir.join("activation.lock"), b"").unwrap();
    fs::write(b.dir.path().join("config"), serde_json::to_vec(&b.config).unwrap()).unwrap();
    let out = Command::new("/bin/sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 0; exec \"$0\" --exact a_full_disk_is_cleared --nocapture"])
        .arg(std::env::current_exe().unwrap())
        .env("COMMONTY_CLEAR_FULL", b.dir.path())
        .env("COMMONTY_CLEAR_TAKEN", &ids[0])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(ids.iter().map(|id| b.has(id)).collect::<Vec<_>>(), [false, false, false, true]);
}
