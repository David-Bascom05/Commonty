//! The app's Photos (docs/design/photos.md): the library opened on this
//! device, its pictures and videos, albums and shared albums, import,
//! backup of watched folders, mending, and the map
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e;
#[cfg(all(test, unix))]
mod e2e_added_away;
#[cfg(all(test, unix))]
mod e2e_takeout;
#[cfg(all(test, unix))]
mod e2e_album;
#[cfg(all(test, target_os = "linux"))]
mod e2e_tv;
#[cfg(all(test, unix))]
mod e2e_here;
#[cfg(all(test, unix))]
mod e2e_albums_saved;
#[cfg(all(test, unix))]
mod e2e_collage;
#[cfg(all(test, target_os = "linux"))]
mod e2e_collage_film;
#[cfg(all(test, unix))]
mod e2e_collage_agent;
#[cfg(all(test, unix))]
mod e2e_together;
#[cfg(all(test, unix))]
mod e2e_filing;
#[cfg(all(test, unix))]
mod e2e_locked;
#[cfg(all(test, target_os = "linux"))]
mod e2e_look;
#[cfg(all(test, target_os = "linux"))]
mod e2e_family_find;
#[cfg(all(test, unix))]
mod e2e_memories;
#[cfg(all(test, unix))]
mod e2e_portrait;
#[cfg(all(test, target_os = "linux"))]
mod e2e_portrait_film;
#[cfg(all(test, unix))]
mod e2e_people;
#[cfg(all(test, unix))]
mod e2e_used;
#[cfg(all(test, unix))]
mod e2e_family;
#[cfg(all(test, unix))]
mod e2e_giving;
#[cfg(all(test, unix))]
mod e2e_news;
#[cfg(all(test, unix))]
mod e2e_shared_view;
#[cfg(all(test, unix))]
mod e2e_large;
#[cfg(all(test, unix))]
mod e2e_copies;
#[cfg(all(test, unix))]
mod e2e_talk;
#[cfg(all(test, unix))]
mod e2e_words;
pub mod map;
// they stand on the test device, which is unix-only
#[cfg(all(test, unix))]
mod e2e_no_wait;
#[cfg(all(test, unix))]
mod e2e_relay;
pub mod photos;
pub mod photos_adding;
mod photos_after;
mod photos_parts;
pub mod photos_agent;
pub mod photos_albums;
pub mod photos_backup;
pub mod photos_collage;
mod photos_collage_agent;
mod photos_collage_film;
mod photos_collage_together;
mod photos_cutout;
mod photos_markup;
pub mod photos_phone;
mod photos_dates_shared;
mod photos_proposed;
pub mod photos_clean;
pub mod photos_compare;
pub mod photos_copy;
pub mod photos_crop;
pub mod photos_dates;
pub mod photos_dates_agent;
pub mod photos_filters;
pub mod streets;
pub mod towns;
pub mod photos_draft;
#[cfg(not(target_os = "android"))]
pub mod photos_export;
pub mod photos_filing;
pub mod photos_live;
pub mod photos_locked;
pub mod photos_fit;
pub mod photos_glance;
pub mod photos_here;
pub mod photos_import;
pub mod photos_film;
pub mod photos_import_own;
pub mod photos_like;
pub mod photos_look;
pub mod photos_many;
pub mod photos_memories;
pub mod photos_mend;
pub mod photos_on_tv;
mod photos_tv;
mod photos_giving;
mod photos_copies;
mod photos_looked;
mod photos_shared_view;
mod photos_undo;
pub mod photos_trim;
pub mod photos_named;
mod photos_family_find;
pub mod photos_by_look;
mod photos_find;
mod photos_news;
mod photos_saved;
pub mod photos_people;
pub mod photos_people_look;
pub mod photos_people_model;
pub mod photos_portrait;
pub mod photos_portrait_film;
pub mod photos_search;
mod photos_series;
mod photos_types;
pub mod photos_days;
pub mod photos_select;
pub mod photos_similar;
pub mod photos_switches;
pub mod photos_reader;
pub mod photos_talk;
pub mod photos_towns;
pub mod photos_words;
pub mod when;
pub mod photos_zoom;

use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::Sitting;
use commonty_app_device::tvs::TvPart;
use commonty_storage::client::Client;
use commonty_storage_net::tv_give::Giving;
use prelude::*;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::photos::PhotosExt;
    pub use crate::photos_adding::PhotosAddingExt;
    pub use crate::photos_agent::PhotosAgentExt;
    pub use crate::photos_albums::PhotosAlbumsExt;
    pub use crate::photos_backup::PhotosBackupExt;
    pub use crate::photos_phone::PhotosPhoneExt;
    pub use crate::photos_filing::PhotosFilingExt;
    pub use crate::photos_locked::PhotosLockedExt;
    pub use crate::photos_import::PhotosImportExt;
    pub use crate::photos_mend::PhotosMendExt;
    pub use crate::photos_talk::PhotosTalkExt;
}

struct Photos;

impl Service for Photos {
    fn keep_keys(&self, sitting: &Sitting, client: &Client) {
        photos::keep_keys(sitting, client);
    }
    // all it holds is in the device's memory (sitting.rs)
    fn forget(&self, _: &Device, _: u64) {}
    fn revoked(&self, device: &Device) { photos_family_find::remove(device); }
    fn held(&self, device: &Device) -> u64 {
        photos::recent_held(device)
    }
    fn after_unlock(&self, device: &Device) {
        // the weekly freeing pass, with storage just taken (photos.rs)
        device.photos_weekly();
        // photos picked before a lock or a stop (photos_adding.rs)
        device.photos_add_resume();
        // new files in the watched folders go up (photos_backup.rs)
        #[cfg(not(target_os = "android"))]
        device.photos_backup_pass(commonty_app_device::device::now() as i64);
        // and a phone's, behind the rest: a first backup takes hours
        #[cfg(target_os = "android")]
        photos_phone::send(device);
        // what a phone of the account sent while it was locked (photos_filing.rs)
        device.photos_file_in();
        // likes and comments not in their albums yet (photos_talk.rs)
        device.photos_talk_send();
        // news of shared albums that a lock left unsaid (photos_news.rs)
        photos_news::wait(device);
        // what arrived while the library was not being watched
        if photos::used_here(device) {
            photos::read_again(device);
            photos_switches::tidy(device);
            photos_by_look::watch(device);
        }
        // dates and pictures an earlier version left out (photos_mend.rs): it
        // may take long, so nothing waits for it
        device.photos_mend();
    }
    fn kept_files(&self, device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
        photos_here::kept_files(device, id)
    }
    fn synced(&self, device: &Device, services: &std::collections::BTreeSet<&'static str>) {
        if services.contains("photos") {
            photos::read_again(device);
            // one turned off on another device
            photos_switches::tidy(device);
            photos_collage::hide(device);
            photos_people::again(device);
        }
    }
    fn after_sync(&self, device: &Device) {
        // what waited for a box (photos_talk.rs)
        device.behind("photos", |s| { s.device().photos_talk_send(); photos_looked::again(s.device()); photos_giving::round(s.device()); });
    }
    fn finder(&self) -> Option<&'static dyn commonty_app_device::find::Finder> {
        Some(&photos_find::ALL)
    }
    fn tv_folders(&self) -> &'static [&'static str] {
        &["photos/"]
    }
    fn tv_part(&self, device: &Device, given: &serde_json::Value, giving: &mut Giving) -> Result<TvPart, String> {
        photos_tv::part(device, given, giving)
    }
    fn shared_changed(&self, device: &Device, ns: &Namespace) -> Option<Result<(), String>> {
        // an album read again into Photos' cache
        (ns.service == "photos").then(|| device.shared_album_changed(ns))
    }
}

// the map's tiles and glyphs, kept beside Photos' within the same budget
struct Map;

impl Service for Map {
    fn forget(&self, _: &Device, _: u64) {}
    fn held(&self, device: &Device) -> u64 {
        map::held(device)
    }
}

/// Photos and its map, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register("photos", &Photos);
    hooks::register("map", &Map);
}
