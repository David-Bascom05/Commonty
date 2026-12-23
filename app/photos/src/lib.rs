//! The app's Photos (docs/design/photos.md): the library opened on this
//! device, its pictures and videos, albums and shared albums, import,
//! backup of watched folders, mending, and the map
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e;
pub mod map;
pub mod photos;
pub mod photos_agent;
pub mod photos_albums;
pub mod photos_backup;
pub mod photos_fit;
pub mod photos_import;
pub mod photos_mend;

use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_storage::client::Client;
use prelude::*;
use std::path::Path;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::photos::PhotosExt;
    pub use crate::photos_agent::PhotosAgentExt;
    pub use crate::photos_albums::PhotosAlbumsExt;
    pub use crate::photos_backup::PhotosBackupExt;
    pub use crate::photos_import::PhotosImportExt;
    pub use crate::photos_mend::PhotosMendExt;
}

struct Photos;

impl Service for Photos {
    fn keep_keys(&self, dir: &Path, client: &Client, epoch: u64) {
        photos::keep_keys(dir, client, epoch);
    }
    fn forget(&self, device: &Device, ended: u64) {
        photos::forget(device, ended);
    }
    fn held(&self, device: &Device) -> u64 {
        photos::recent_held(device)
    }
    fn after_unlock(&self, device: &Device) {
        // the weekly freeing pass, with storage just taken (photos.rs)
        device.photos_weekly();
        // new files in the watched folders go up (photos_backup.rs)
        device.photos_backup_pass(commonty_app_device::device::now() as i64);
        // dates and pictures an earlier version left out (photos_mend.rs)
        device.photos_mend();
        // what arrived while the library was not being watched
        if photos::used_here(device) {
            photos::read_again(device);
        }
    }
    fn synced(&self, device: &Device, services: &std::collections::BTreeSet<&'static str>) {
        if services.contains("photos") {
            photos::read_again(device);
        }
    }
    fn shared_changed(&self, device: &Device, ns: &Namespace) -> Option<Result<(), String>> {
        // an album read again into Photos' cache
        (ns.service == "photos").then(|| device.shared_album_changed(ns))
    }
}

// the map's tiles and glyphs, kept beside Photos' within the same budget
struct Map;

impl Service for Map {
    fn forget(&self, device: &Device, _: u64) {
        map::forget(device);
    }
    fn held(&self, device: &Device) -> u64 {
        map::held(device)
    }
}

/// Photos and its map, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("photos", &Photos);
    hooks::register("map", &Map);
}
