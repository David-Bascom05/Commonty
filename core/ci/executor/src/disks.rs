//! Each attempt's disks live on a ZFS dataset of its own whose quota is the
//! job's scratch: a hard cap on what the job writes, however fast. It is
//! made, as root, before the attempt starts (`ExecStartPre=+`, adapter.rs)
//! and destroyed after it stops (`ExecStopPost=+`). A job is admitted only
//! while a quarter of the pool stays free, counting what the jobs running
//! beside it may still write; admission and its record are one step under
//! one lock.
use crate::adapter::Config;
use commonty_control_worker::protocol::reference;
use fs2::FileExt;
use std::{
    fs::{self, OpenOptions},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
    process::Command,
};

/// The bytes a file takes on disk (a thin overlay's real size)
pub fn written(path: &Path) -> std::io::Result<u64> {
    fs::metadata(path).map(|m| m.blocks().saturating_mul(512))
}

fn fits(total: u64, available: u64, promised: u64, scratch: u64) -> bool {
    available.saturating_sub(promised) >= scratch.saturating_add(total / 4)
}

/// What the other attempts may still write: each one's directory holds its
/// promise in `scratch`, less what it wrote already
fn promised(disks: &Path, id: &str) -> u64 {
    let mut promised = 0u64;
    for entry in fs::read_dir(disks).into_iter().flatten().flatten() {
        if entry.file_name().to_str() == Some(id) {
            continue;
        }
        let dir = entry.path();
        let Some(cap) = fs::read_to_string(dir.join("scratch")).ok().and_then(|s| s.trim().parse::<u64>().ok()) else {
            continue;
        };
        let used: u64 = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.file_name() != "scratch")
            .map(|f| written(&f.path()).unwrap_or(0))
            .sum();
        promised = promised.saturating_add(cap.saturating_sub(used));
    }
    promised
}

/// Admits the job and records its promise as one step: `space` gives the
/// pool's (total, available), `make` makes the attempt's directory
pub fn admit(
    disks: &Path,
    id: &str,
    scratch: u64,
    space: impl Fn(&Path) -> Result<(u64, u64), String>,
    make: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(disks.join(".admit.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock_exclusive().map_err(|e| e.to_string())?;
    let (total, available) = space(disks)?;
    if !fits(total, available, promised(disks, id), scratch) {
        return Err("the pool cannot give this job its scratch and keep a quarter free".into());
    }
    let dir = disks.join(id);
    make(&dir)?;
    crate::atomic_write(&dir.join("scratch"), scratch.to_string().as_bytes())
}

fn zfs(config: &Config) -> Result<&Path, String> {
    config
        .zfs
        .as_deref()
        .ok_or_else(|| "this box gives CI no ZFS: no hard cap on what a job writes".to_string())
}

/// The dataset an attempt's disks live on: a child of the spool's own
fn dataset(config: &Config, id: &str) -> Result<String, String> {
    if !reference(id) {
        return Err("invalid attempt id".into());
    }
    let out = Command::new(zfs(config)?)
        .env_clear()
        .args(["list", "-H", "-o", "name"])
        .arg(&config.spool)
        .output()
        .map_err(|e| e.to_string())?;
    let parent = String::from_utf8(out.stdout).map_err(|e| e.to_string())?.trim().to_string();
    if !out.status.success() || parent.is_empty() {
        return Err("the CI spool is not on ZFS: no hard cap on what a job writes".into());
    }
    Ok(format!("{parent}/ci-{id}"))
}

/// Before the attempt (as root): admitted, its dataset made with the job's
/// scratch as its quota, given to the CI user
pub fn create(config: &Config, id: &str, scratch: u64) -> Result<(), String> {
    let name = dataset(config, id)?;
    let disks = config.spool.join("disks");
    fs::create_dir_all(&disks).map_err(|e| e.to_string())?;
    let owner = fs::metadata(&config.spool).map_err(|e| e.to_string())?;
    let space = |p: &Path| -> Result<(u64, u64), String> {
        Ok((
            fs2::total_space(p).map_err(|e| e.to_string())?,
            fs2::available_space(p).map_err(|e| e.to_string())?,
        ))
    };
    admit(&disks, id, scratch, space, |dir| {
        let status = Command::new(zfs(config)?)
            .env_clear()
            .arg("create")
            .args(["-o", "compression=off", "-o", "atime=off"])
            .arg("-o")
            .arg(format!("quota={scratch}"))
            .arg("-o")
            .arg(format!("mountpoint={}", dir.display()))
            .arg(&name)
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("the attempt's dataset was not made".into());
        }
        std::os::unix::fs::chown(dir, Some(owner.uid()), Some(owner.gid())).map_err(|e| e.to_string())?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())
    })?;
    let promise = disks.join(id).join("scratch");
    std::os::unix::fs::chown(&promise, Some(owner.uid()), Some(owner.gid())).map_err(|e| e.to_string())
}

/// After the attempt (as root), whatever its end: its dataset gone
pub fn destroy(config: &Config, id: &str) -> Result<(), String> {
    let name = dataset(config, id)?;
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
    let _ = fs::remove_dir(config.spool.join("disks").join(id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    // the pool keeps a quarter free, and what running jobs may still write
    // is promised to them
    #[test]
    fn the_pool_keeps_a_quarter_free() {
        let g = 1u64 << 30;
        assert!(fits(100 * g, 60 * g, 0, 35 * g));
        assert!(!fits(100 * g, 60 * g, 0, 36 * g));
        assert!(!fits(100 * g, 60 * g, 10 * g, 30 * g));
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("b")).unwrap();
        fs::write(dir.path().join("b/scratch"), (8 << 20).to_string()).unwrap();
        fs::write(dir.path().join("b/guest.qcow2"), vec![1u8; 2 << 20]).unwrap();
        // another job's promise less what it wrote; its own never counts
        let left = promised(dir.path(), "a");
        assert!(((5 << 20)..=(6 << 20)).contains(&left), "{left}");
        assert_eq!(promised(dir.path(), "b"), 0);
    }

    // two jobs asking at once, near the budget: one is admitted, never both
    #[test]
    fn two_admissions_at_once_take_the_budget_once() {
        for _ in 0..20 {
            let dir = tempfile::tempdir().unwrap();
            let disks = dir.path().to_path_buf();
            let barrier = Arc::new(Barrier::new(2));
            let threads: Vec<_> = ["a", "b"]
                .into_iter()
                .map(|id| {
                    let (disks, barrier) = (disks.clone(), Arc::clone(&barrier));
                    std::thread::spawn(move || {
                        barrier.wait();
                        // a pool of 100 GiB, all free: 75 GiB may be promised
                        admit(&disks, id, 40 << 30, |_| Ok((100 << 30, 100 << 30)), |d| {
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
}
