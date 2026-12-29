//! The app's side of device backups (docs/design/device-backups.md): folders
//! read live from the disk, and the store the engine writes through (the
//! storage client, lent one step at a time). Putting files back is the
//! engine's (`engine::files`); `place` says where an entry was. Nothing here
//! touches the window.

pub mod folders;
pub mod place;
pub mod progress;
pub mod store;

pub use commonty_backup as engine;

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
