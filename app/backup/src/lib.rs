//! The app's side of device backups (docs/design/device-backups.md): folders
//! read live from the disk, the store the engine writes through (the storage
//! client, lent one step at a time), the settings every device shares, when a
//! scheduled backup may start, and the shapes the page draws from. Putting files back is the
//! engine's (`engine::files`); `place` says where an entry was. Nothing here
//! touches the window.

pub mod again;
pub mod folders;
pub mod place;
pub mod progress;
pub mod schedule;
pub mod settings;
pub mod store;
pub mod view;

pub use commonty_backup as engine;

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
