//! The app's side of device backups (docs/design/device-backups.md): the
//! settings every device shares (names, folders, schedule, retention, pins),
//! when a scheduled backup may start, folder backups read live from the
//! disk, single-file and folder restores, the store the engine writes
//! through (the storage client, lent one step at a time), and the shapes the
//! Backups page draws from. Nothing here touches the window.

pub mod computer;
pub mod folders;
pub mod phone;
pub mod progress;
pub mod restore;
pub mod schedule;
pub mod settings;
pub mod staging;
pub mod store;
pub mod view;

pub use commonty_backup as engine;

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
