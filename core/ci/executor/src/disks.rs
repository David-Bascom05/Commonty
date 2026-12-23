//! Each attempt's disks live on a ZFS dataset of its own whose quota is the
//! job's scratch: a hard cap on what the job writes, however fast. It is
//! made, as root, before the attempt starts and destroyed after it stops,
//! each in a transient unit of its own (adapter.rs). A job is admitted only
//! while a quarter of the pool stays free, counting what the jobs running
//! beside it may still write; admission and its record are one step under
//! one lock.
//!
//! The datasets are mounted in a directory only root writes (`Config::disks`,
//! beside the spool, never in it: the CI user owns the spool and could swap
//! what is in it), and the promises are kept in a root-only directory there.
//! Nothing is created or followed through a link: the helper refuses an
//! attempt whose directory is already there, and hands the fresh dataset to
//! the CI user through a descriptor opened without following links.
use crate::adapter::Config;
use commonty_control_worker::protocol::reference;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};

// Linux's open(2) flags (x86_64 and aarch64 alike)
const O_NOFOLLOW: i32 = 0o400000;
const O_DIRECTORY: i32 = 0o200000;

/// The bytes a file takes on disk (a thin overlay's real size); a link is
/// never followed
pub fn written(path: &Path) -> std::io::Result<u64> {
    fs::symlink_metadata(path).map(|m| m.blocks().saturating_mul(512))
}

/// Where the attempts' promises are kept: root's alone
fn promises(disks: &Path) -> PathBuf {
    disks.join(".promises")
}

/// The scratch promised to an attempt, if it was admitted
pub fn promise(disks: &Path, id: &str) -> Option<u64> {
    fs::read_to_string(promises(disks).join(id)).ok().and_then(|s| s.trim().parse().ok())
}

fn fits(total: u64, available: u64, promised: u64, scratch: u64) -> bool {
    available.saturating_sub(promised) >= scratch.saturating_add(total / 4)
}

/// What the other attempts may still write: each one's promise less what
/// its directory holds already
fn promised(disks: &Path, id: &str) -> u64 {
    let mut promised = 0u64;
    for entry in fs::read_dir(promises(disks)).into_iter().flatten().flatten() {
        let Some(other) = entry.file_name().to_str().map(str::to_string) else { continue };
        if other == id {
            continue;
        }
        let Some(cap) = promise(disks, &other) else { continue };
        let used: u64 = fs::read_dir(disks.join(&other))
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| written(&f.path()).unwrap_or(0))
            .sum();
        promised = promised.saturating_add(cap.saturating_sub(used));
    }
    promised
}

fn open_dir(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_DIRECTORY)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The directory the datasets go in: a real directory of `owner`'s that no
/// one else writes
fn checked(disks: &Path, owner: u32) -> Result<(), String> {
    let meta = open_dir(disks)?.metadata().map_err(|e| e.to_string())?;
    if meta.uid() != owner || meta.mode() & 0o022 != 0 {
        return Err("the attempts' disk directory is not root's alone".into());
    }
    Ok(())
}

/// Records the promise: a new file, never through a link
fn record(disks: &Path, id: &str, scratch: u64) -> Result<(), String> {
    let dir = promises(disks);
    if fs::symlink_metadata(&dir).is_err() {
        fs::create_dir(&dir).map_err(|e| e.to_string())?;
        // whatever the umask: root writes it, the CI user reads its own
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o711)).map_err(|e| e.to_string())?;
    }
    let meta = open_dir(&dir)?.metadata().map_err(|e| e.to_string())?;
    if meta.mode() & 0o022 != 0 {
        return Err("the promises' directory is writable by others".into());
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .custom_flags(O_NOFOLLOW)
        .open(dir.join(id))
        .map_err(|e| format!("the attempt's promise: {e}"))?;
    // readable by the attempt, whatever the umask (the unit's is 0077)
    file.set_permissions(fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
    file.write_all(scratch.to_string().as_bytes()).map_err(|e| e.to_string())
}

/// Admits the job and records its promise as one step: `space` gives the
/// pool's (total, available), `make` makes the attempt's directory, which
/// must not be there yet. `owner` owns `disks` (root; the tests' own user).
pub fn admit(
    disks: &Path,
    owner: u32,
    id: &str,
    scratch: u64,
    space: impl Fn(&Path) -> Result<(u64, u64), String>,
    make: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    if !reference(id) {
        return Err("invalid attempt id".into());
    }
    checked(disks, owner)?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(disks.join(".admit.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let dir = disks.join(id);
    if fs::symlink_metadata(&dir).is_ok() || fs::symlink_metadata(promises(disks).join(id)).is_ok() {
        return Err("the attempt's disk directory is there already".into());
    }
    let (total, available) = space(disks)?;
    if !fits(total, available, promised(disks, id), scratch) {
        return Err("the pool cannot give this job its scratch and keep a quarter free".into());
    }
    record(disks, id, scratch)?;
    make(&dir)
}

/// Gives the attempt's fresh directory to the CI user, through a
/// descriptor: a link there is refused, never followed
pub fn hand_over(dir: &Path, uid: u32, gid: u32) -> Result<(), String> {
    let fd = open_dir(dir)?;
    std::os::unix::fs::fchown(&fd, Some(uid), Some(gid)).map_err(|e| e.to_string())?;
    fd.set_permissions(fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())
}

fn zfs(config: &Config) -> Result<&Path, String> {
    config
        .zfs
        .as_deref()
        .ok_or_else(|| "this box gives CI no ZFS: no hard cap on what a job writes".to_string())
}

fn disks_dir(config: &Config) -> Result<&Path, String> {
    config.disks.as_deref().ok_or_else(|| "this box gives CI no disk directory".to_string())
}

/// The dataset an attempt's disks live on: a child of the one holding the
/// disk directory
fn dataset(config: &Config, id: &str) -> Result<String, String> {
    if !reference(id) {
        return Err("invalid attempt id".into());
    }
    let out = Command::new(zfs(config)?)
        .env_clear()
        .args(["list", "-H", "-o", "name"])
        .arg(disks_dir(config)?)
        .output()
        .map_err(|e| e.to_string())?;
    let parent = String::from_utf8(out.stdout).map_err(|e| e.to_string())?.trim().to_string();
    if !out.status.success() || parent.is_empty() {
        return Err("the CI disk directory is not on ZFS: no hard cap on what a job writes".into());
    }
    Ok(format!("{parent}/ci-{id}"))
}

/// Before the attempt (as root): admitted, its dataset made with the job's
/// scratch as its quota, given to the CI user (the spool's owner)
pub fn create(config: &Config, id: &str, scratch: u64) -> Result<(), String> {
    let name = dataset(config, id)?;
    let disks = disks_dir(config)?;
    let user = fs::metadata(&config.spool).map_err(|e| e.to_string())?;
    let space = |p: &Path| -> Result<(u64, u64), String> {
        let s = rustix::fs::statvfs(p).map_err(|e| std::io::Error::from(e).to_string())?;
        Ok((s.f_blocks * s.f_frsize, s.f_bavail * s.f_frsize))
    };
    admit(disks, 0, id, scratch, space, |dir| {
        // its own encryption root, under a key made here and handed to ZFS
        // on a pipe, never written: gone with the dataset or the box's next
        // start, so nothing the job wrote is readable after. The job's disk
        // on Cloud Hypervisor is a plain overlay that relies on it; on QEMU
        // it is encrypted again by QEMU (vm.rs, create_disk)
        let mut key = zeroize::Zeroizing::new([0u8; 32]);
        getrandom::getrandom(&mut *key).map_err(|e| e.to_string())?;
        let mut child = Command::new(zfs(config)?)
            .env_clear()
            .arg("create")
            .args(["-o", "compression=off", "-o", "atime=off", "-o", "setuid=off", "-o", "devices=off"])
            .args(["-o", "encryption=aes-256-gcm", "-o", "keyformat=raw", "-o", "keylocation=prompt"])
            .arg("-o")
            .arg(format!("quota={scratch}"))
            .arg("-o")
            .arg(format!("mountpoint={}", dir.display()))
            .arg(&name)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let fed = child.stdin.take().ok_or("no pipe to zfs")?.write_all(&*key);
        let status = child.wait().map_err(|e| e.to_string())?;
        if fed.is_err() || !status.success() {
            return Err("the attempt's dataset was not made".into());
        }
        hand_over(dir, user.uid(), user.gid())
    })
}

/// After the attempt (as root), whatever its end: its dataset and promise
/// gone
pub fn destroy(config: &Config, id: &str) -> Result<(), String> {
    let name = dataset(config, id)?;
    let disks = disks_dir(config)?;
    let exists = Command::new(zfs(config)?)
        .env_clear()
        .args(["list", "-H", "-o", "name"])
        .arg(&name)
        .output()
        .map_err(|e| e.to_string())?
        .status
        .success();
    if exists {
        let status = Command::new(zfs(config)?)
            .env_clear()
            .args(["destroy", "-f", "-r"])
            .arg(&name)
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("the attempt's dataset was not destroyed".into());
        }
    }
    let _ = fs::remove_dir(disks.join(id));
    let _ = fs::remove_file(promises(disks).join(id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    fn me(dir: &Path) -> u32 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o711)).unwrap();
        fs::metadata(dir).unwrap().uid()
    }
    fn id(c: char) -> String {
        c.to_string().repeat(64)
    }

    // the pool keeps a quarter free, and what running jobs may still write
    // is promised to them
    #[test]
    fn the_pool_keeps_a_quarter_free() {
        let g = 1u64 << 30;
        assert!(fits(100 * g, 60 * g, 0, 35 * g));
        assert!(!fits(100 * g, 60 * g, 0, 36 * g));
        assert!(!fits(100 * g, 60 * g, 10 * g, 30 * g));
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (id('a'), id('b'));
        fs::create_dir_all(promises(dir.path())).unwrap();
        fs::write(promises(dir.path()).join(&b), (8 << 20).to_string()).unwrap();
        fs::create_dir(dir.path().join(&b)).unwrap();
        fs::write(dir.path().join(&b).join("guest.qcow2"), vec![1u8; 2 << 20]).unwrap();
        // another job's promise less what it wrote; its own never counts
        let left = promised(dir.path(), &a);
        assert!(((5 << 20)..=(6 << 20)).contains(&left), "{left}");
        assert_eq!(promised(dir.path(), &b), 0);
    }

    // two jobs asking at once, near the budget: one is admitted, never both
    #[test]
    fn two_admissions_at_once_take_the_budget_once() {
        for _ in 0..20 {
            let dir = tempfile::tempdir().unwrap();
            let owner = me(dir.path());
            let disks = dir.path().to_path_buf();
            let barrier = Arc::new(Barrier::new(2));
            let threads: Vec<_> = ['a', 'b']
                .into_iter()
                .map(|c| {
                    let (disks, barrier) = (disks.clone(), Arc::clone(&barrier));
                    std::thread::spawn(move || {
                        barrier.wait();
                        // a pool of 100 GiB, all free: 75 GiB may be promised
                        admit(&disks, owner, &id(c), 40 << 30, |_| Ok((100 << 30, 100 << 30)), |d| {
                            std::thread::sleep(std::time::Duration::from_millis(20));
                            fs::create_dir(d).map_err(|e| e.to_string())
                        })
                        .is_ok()
                    })
                })
                .collect();
            let admitted = threads.into_iter().map(|t| t.join().unwrap()).filter(|ok| *ok).count();
            assert_eq!(admitted, 1);
        }
    }

    // a link planted where the attempt's directory or promise goes is
    // refused, and what it points at is left alone
    #[test]
    fn planted_links_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let owner = me(dir.path());
        let group = fs::metadata(dir.path()).unwrap().gid();
        let outside = tempfile::tempdir().unwrap();
        fs::set_permissions(outside.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let free = |_: &Path| Ok((100 << 30, 100 << 30));
        let made = |d: &Path| fs::create_dir(d).map_err(|e| e.to_string());
        // at the attempt's directory
        let a = id('a');
        std::os::unix::fs::symlink(outside.path(), dir.path().join(&a)).unwrap();
        assert!(admit(dir.path(), owner, &a, 1 << 30, free, made).is_err());
        assert!(hand_over(&dir.path().join(&a), owner, group).is_err());
        assert_eq!(fs::metadata(outside.path()).unwrap().mode() & 0o777, 0o755);
        // at its promise
        let b = id('b');
        fs::create_dir_all(promises(dir.path())).unwrap();
        fs::set_permissions(promises(dir.path()), fs::Permissions::from_mode(0o711)).unwrap();
        let target = outside.path().join("file");
        fs::write(&target, "kept").unwrap();
        std::os::unix::fs::symlink(&target, promises(dir.path()).join(&b)).unwrap();
        assert!(admit(dir.path(), owner, &b, 1 << 30, free, made).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "kept");
        assert!(fs::symlink_metadata(dir.path().join(&b)).is_err());
        // the directory itself as a link, or writable by others
        let link = outside.path().join("disks");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        assert!(admit(&link, owner, &id('c'), 1 << 30, free, made).is_err());
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o777)).unwrap();
        assert!(admit(dir.path(), owner, &id('c'), 1 << 30, free, made).is_err());
        // a fresh directory is handed over
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o711)).unwrap();
        admit(dir.path(), owner, &id('d'), 1 << 30, free, made).unwrap();
        hand_over(&dir.path().join(id('d')), owner, group).unwrap();
        assert_eq!(fs::metadata(dir.path().join(id('d'))).unwrap().mode() & 0o777, 0o700);
        assert_eq!(promise(dir.path(), &id('d')), Some(1 << 30));
        assert_eq!(fs::metadata(promises(dir.path()).join(id('d'))).unwrap().mode() & 0o777, 0o644);
    }
}
