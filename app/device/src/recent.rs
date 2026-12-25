//! "Space for recent things" (Settings, This device): one budget for what
//! this device keeps of things opened or viewed lately and held on the boxes,
//! the drive's files, Photos' and Movies' pictures, the map's tiles,
//! Git's copies and Games' covers. Each takes what the others leave (each
//! service's held, hooks.rs); files kept on this device (pinned) count
//! against none of it.
use crate::device::Device;
use commonty_drive::cache::{default_budget, MB};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// The budget in bytes: the person's choice, else 5 GB or a tenth of the
/// disk, whichever is smaller
pub fn budget(device: &Device) -> u64 {
    device.settings().recent_mb.map_or_else(|| default_mb(device) * MB, |mb| mb.saturating_mul(MB))
}

/// The budget's default here, in MB: the disk's size read once a run, so
/// the status (read every few seconds) asks the disk nothing
pub fn default_mb(device: &Device) -> u64 {
    static TOTALS: OnceLock<Mutex<HashMap<PathBuf, u64>>> = OnceLock::new();
    let totals = TOTALS.get_or_init(Default::default);
    let known = totals.lock().unwrap_or_else(|e| e.into_inner()).get(&device.dir).copied();
    let total = known.unwrap_or_else(|| {
        let t = commonty_storage::boxes::disk_space(&device.dir).map_or(0, |s| s.1);
        totals.lock().unwrap_or_else(|e| e.into_inner()).insert(device.dir.clone(), t);
        t
    });
    default_budget(total) / MB
}

/// What every cache but the service `name`'s holds now
pub fn others(device: &Device, name: &str) -> u64 {
    crate::hooks::held_except(device, &[name])
}

/// What the service `name` may hold now: the budget less what the others hold
pub fn share(device: &Device, name: &str) -> u64 {
    budget(device).saturating_sub(others(device, name))
}

/// What all of them hold now
pub fn used(device: &Device) -> u64 {
    crate::hooks::held_except(device, &[])
}

#[cfg(test)]
mod tests {
    use commonty_drive::cache::{default_budget, MB};

    // David (2026-12-20): 5 GB or a tenth of the disk, whichever is smaller
    #[test]
    fn the_default_is_five_gb_or_a_tenth_of_the_disk() {
        assert_eq!(default_budget(2_000_000 * MB), 5000 * MB);
        assert_eq!(default_budget(20_000 * MB), 2000 * MB);
    }
}
